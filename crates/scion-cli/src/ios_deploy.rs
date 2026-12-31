//! Pure-Rust iOS target discovery, Phonycode cross-build, signing, installation, launch,
//! screenshots, and log streaming (`scion devices --ios`, `scion deploy --ios`,
//! `scion run --ios --device`, `scion phonycode ...`) powered by `scion-ios-deploy`.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use plist::Value;
use scion_ios_deploy::{
    DEPLOYMENT_TARGET_ENV, IosTarget, LaunchOptions, P12_PASSWORD_ENV, PhonycodeToolchainStatus,
    ProviderDiscoveryStatus, SignOptions, SigningPolicy, TargetPolicy, check_release_252_compliance,
    default_phonycode_cache_dir, default_sdks_config_path, detect_phonycode_toolchain, discover_all_targets,
    install_profile, materialize_shims, package_app_to_ipa, parse_env_pair, phonycode_build_env, provider_for,
    resolve_p12_password, select_target, should_use_phonycode,
    sign_app_bundle, sign_app_bundle_adhoc, stream_stdio, validate_signing_policy,
};
use serde::Serialize;

use crate::app_icon;
use crate::app_identity::AppIdentity;
use crate::plugin::{discover_app_plugins, merge_ios_plist};
use crate::ship::{IosSigningConfig, ShipOptions, ShipPlatform, brand_ios_template, ios_plist, raise_minimum_os};
use crate::signing::SigningState;
use crate::store_audit::{MIN_IOS_VERSION, parse_version};

/// Environment variable for the default PKCS#12 signing identity path.
pub const P12_PATH_ENV: &str = "SCION_IOS_P12";
/// Environment variable for the default `.mobileprovision` path.
pub const PROFILE_PATH_ENV: &str = "SCION_IOS_PROFILE";

/// Why nothing is linked against Apple's SDK, or signed, on a computer that is not Apple's.
const APPLE_HOST_ONLY: &str = "iOS apps are linked and signed on an Apple computer only: Apple's Xcode and SDK \
     agreement excludes using its SDK on another one, and Scion does not offer that pending legal review. \
     Nothing was compiled, linked, signed or imported. Build on a Mac; `scion check`, `scion verify` and \
     `cargo test` work here, and an .ipa that a Mac signed can be installed from here with --no-sign";

/// An operation that did not pass: the state it ended in, and why.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NotPassed {
    pub(crate) state: &'static str,
    pub(crate) error: String,
}

impl NotPassed {
    pub(crate) fn new(state: &'static str, error: impl Into<String>) -> Self {
        Self { state, error: error.into() }
    }

    /// The error of the command. With `--json` stdout gets the state as well: the summary of a
    /// command that never started is not printed.
    pub(crate) fn report(&self, as_json: bool) -> String {
        if as_json {
            println!("{}", serde_json::json!({ "state": self.state, "signed": false, "error": self.error }));
        }
        self.to_string()
    }
}

impl fmt::Display for NotPassed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.state, self.error)
    }
}

/// Refuses to link or sign for iOS on a `host` (as in [`std::env::consts::OS`]) that is not a Mac.
pub(crate) fn require_apple_host(host: &str) -> Result<(), NotPassed> {
    if host == "macos" { Ok(()) } else { Err(NotPassed::new("blocked", APPLE_HOST_ONLY)) }
}

/// Refuses `scion ship --platform ios` on such a `host`. A plan and a build in the cloud link nothing here.
pub fn require_ship_host(host: &str, opts: &ShipOptions) -> Result<(), String> {
    if opts.platform != ShipPlatform::Ios || opts.dry_run || opts.cloud {
        return Ok(());
    }
    require_apple_host(host).map_err(|stopped| stopped.to_string())
}

/// Refuses an `--app` that signing and packaging would pass over: they work on a bundle directory.
pub(crate) fn require_bundle(app: &Path) -> Result<(), NotPassed> {
    if app.is_dir() {
        return Ok(());
    }
    let missing = !app.exists();
    let app = app.display();
    if missing {
        return Err(NotPassed::new("not executed", format!("{app} does not exist, so nothing was signed or packaged")));
    }
    Err(NotPassed::new(
        "unsupported",
        format!(
            "{app} is not a .app bundle, and a packaged .ipa cannot be signed again: nothing was signed and no .ipa \
             was written. Unpack it (`unzip {app} -d unpacked`) and pass `--app unpacked/Payload/<name>.app`"
        ),
    ))
}

/// Refuses what cannot or may not be done, before a device is looked for or anything is compiled.
pub(crate) fn require_possible(host: &str, opts: &IosDeployCliOptions) -> Result<(), NotPassed> {
    require_target(opts.target_selector())?;
    let needs_artifact = opts.sign_only || !opts.no_install;
    let Some(app) = &opts.app_path else {
        return if needs_artifact { require_apple_host(host) } else { Ok(()) };
    };
    // The certificate in the environment is a default, and a signed archive needs none. One that was
    // named is a request to sign.
    let named = |path: &Option<PathBuf>, env: &str| path.is_some() && *path != std::env::var_os(env).map(PathBuf::from);
    let signs = !opts.no_sign && (named(&opts.p12_path, P12_PATH_ENV) || named(&opts.profile_path, PROFILE_PATH_ENV));
    if signs || opts.sign_only || opts.out_ipa.is_some() {
        require_bundle(app)?;
    }
    if needs_artifact && !opts.no_sign && app.is_dir() { require_apple_host(host) } else { Ok(()) }
}

/// Refuses a `--target` whose class may not be used, before the list of targets is even read.
fn require_target(selector: Option<&str>) -> Result<(), NotPassed> {
    TargetPolicy::CURRENT.require_selector(selector).map_err(|refused| match refused {
        scion_ios_deploy::DeployError::Blocked(why) => NotPassed::new("blocked", why),
        other => NotPassed::new("failed", other.to_string()),
    })
}

/// Parsed options for `scion deploy --ios` / `scion run --ios --device` / `scion phonycode run`.
#[derive(Clone, Debug)]
pub struct IosDeployCliOptions {
    /// Path to an existing `.app` bundle or `.ipa` archive. When `None`, builds `package`.
    pub app_path: Option<PathBuf>,
    /// Cargo package to build when `app_path` is omitted.
    pub package: Option<String>,
    /// Additional Cargo `--features` when building from source.
    pub features: Option<String>,
    /// Path to `.p12` signing identity (optional for ad-hoc deploys to a Simulator).
    pub p12_path: Option<PathBuf>,
    /// Explicit `.p12` password override (otherwise reads `SCION_IOS_P12_PASSWORD`).
    pub p12_password: Option<scion_core::Redacted<String>>,
    /// Path to `.mobileprovision` profile.
    pub profile_path: Option<PathBuf>,
    /// Optional explicit `CFBundleIdentifier` override.
    pub bundle_id: Option<String>,
    /// Legacy alias for `--target` (physical iOS device UDID).
    pub udid: Option<String>,
    /// Unified target selector (`id`, `name`, or kind: `usb`, `wifi`, `sim`).
    pub target: Option<String>,
    /// Build/audit in `--release` mode (requires `.p12` + `.mobileprovision` and enforces 2.5.2).
    pub release: bool,
    /// Force Xcode-free Phonycode build mode (`clang` + `lld` + imported `iPhoneOS.sdk`).
    pub phonycode: bool,
    /// Optional minimum iOS deployment target override (`--min-ios <ver>`, e.g. `16.0`, `18.0`).
    pub min_ios: Option<String>,
    /// Optional `.ipa` output path to write after signing.
    pub out_ipa: Option<PathBuf>,
    /// Install the `.mobileprovision` profile on device via `misagent` before installing app.
    pub install_profile: bool,
    /// Sign the `.app` bundle (and optionally package `.ipa`) without installing or launching.
    pub sign_only: bool,
    /// Skip code signing (bundle or IPA is already signed).
    pub no_sign: bool,
    /// Skip installation (useful with `--launch` to run an already-installed bundle ID).
    pub no_install: bool,
    /// Launch the app on the selected target after installing.
    pub launch: bool,
    /// Stream target logs (or attached app PTY stdio) after launch.
    pub logs: bool,
    /// Optional maximum log-streaming duration in seconds.
    pub timeout_secs: Option<u64>,
    /// Optional stop marker: exit log streaming cleanly once a line contains this substring.
    pub stop_on: Option<String>,
    /// Arguments passed to the launched app.
    pub launch_args: Vec<String>,
    /// Environment variables (`KEY=VALUE`) passed to the launched app.
    pub launch_env: Vec<(String, String)>,
    /// Emit structured JSON summary instead of human-readable text.
    pub json: bool,
}

impl IosDeployCliOptions {
    /// Returns the effective target selector (`--target` taking precedence over `--udid`).
    pub fn target_selector(&self) -> Option<&str> {
        self.target.as_deref().or(self.udid.as_deref())
    }
}

/// Summary printed by `scion deploy --ios` / `scion phonycode build` / `scion phonycode run`.
#[derive(Clone, Debug, Serialize)]
pub struct DeploySummary {
    /// Target bundle identifier.
    pub bundle_id: Option<String>,
    /// Path to the `.app` or `.ipa` deployed.
    pub artifact: Option<String>,
    /// Path to the generated `.ipa` archive when `--out` was supplied.
    pub ipa: Option<String>,
    /// Selected target identifier, if a target was resolved.
    pub target_id: Option<String>,
    /// Selected target kind label (`usb`, `wifi`, `sim`), if a target was resolved.
    pub target_kind: Option<String>,
    /// Signing mode applied (`"p12"`, `"ad-hoc"`, or `"none"`).
    pub signing_mode: String,
    /// Whether signing ran.
    pub signed: bool,
    /// Whether installation ran.
    pub installed: bool,
    /// Launched PID (if `--launch` was requested).
    pub pid: Option<u64>,
    /// Launch transport used (e.g. `"core_device.appservice"`, `"dvt.processcontrol"`, `"simctl"`).
    pub launch_method: Option<String>,
}

/// Structured report combining Phonycode toolchain status and live iOS target discovery.
#[derive(Clone, Debug, Serialize)]
pub struct IosDoctorReport {
    /// `passed` when an iOS build can run here, or `blocked`.
    pub state: &'static str,
    /// `true` when it passed.
    pub ok: bool,
    /// Host OS (`macos`, `linux`, `windows`).
    pub host_os: String,
    /// Phonycode SDK + `clang` + `lld` + `aarch64-apple-ios` target readiness.
    pub toolchain: PhonycodeToolchainStatus,
    /// Discovered iOS targets across all providers (`usb`, `wifi`, `sim`).
    pub targets: Vec<IosTarget>,
    /// Per-provider discovery statuses (errors are non-fatal diagnostics), and the blocked class.
    pub providers: Vec<ProviderDiscoveryStatus>,
}

/// Structured discovery payload for MCP and JSON consumers.
#[derive(Clone, Debug, Serialize)]
pub struct IosDevicesPayload {
    /// Aggregated targets across `usbmuxd` and `simctl`.
    pub targets: Vec<IosTarget>,
    /// Per-provider discovery statuses, and the class that is blocked.
    pub providers: Vec<ProviderDiscoveryStatus>,
}

fn block_on<F: std::future::Future>(fut: F) -> Result<F::Output, String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to start async runtime: {e}"))?;
    Ok(rt.block_on(fut))
}

/// Formats discovered [`IosTarget`] entries as a human-readable table with a `KIND` column.
pub fn format_targets_table(targets: &[IosTarget]) -> String {
    if targets.is_empty() {
        return "No iOS targets discovered (checked usbmuxd and simctl).".to_string();
    }
    let mut out = String::new();
    out.push_str(&format!(
        "{:<8} {:<40} {:<22} {:<8} {:<10} TRANSPORT\n",
        "KIND", "ID", "NAME", "IOS", "STATE"
    ));
    for target in targets {
        out.push_str(&format!(
            "{:<8} {:<40} {:<22} {:<8} {:<10} {}\n",
            target.kind.short_label(),
            truncate(&target.id, 40),
            truncate(&target.name, 22),
            truncate(&target.ios_version, 8),
            truncate(&target.state, 10),
            target.transport_endpoint
        ));
    }
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Serializes discovered [`IosTarget`] entries to pretty JSON.
pub fn format_targets_json(targets: &[IosTarget]) -> Result<String, String> {
    serde_json::to_string_pretty(targets)
        .map_err(|e| format!("failed to serialize iOS target list: {e}"))
}

/// Discovers all iOS targets across `usbmuxd` and `simctl` synchronously.
pub fn discover_ios_targets_payload() -> Result<IosDevicesPayload, String> {
    let (targets, providers) = block_on(discover_all_targets())?;
    Ok(IosDevicesPayload { targets, providers })
}

/// What keeps a build from running on `host`, if anything does.
///
/// Off a Mac it is the host itself: `toolchain` then loses the advice on how to complete it there, which
/// would be advice to install Apple's SDK.
pub(crate) fn toolchain_verdict(host: &str, toolchain: &mut PhonycodeToolchainStatus) -> Result<(), NotPassed> {
    if let Err(blocked) = require_apple_host(host) {
        toolchain.ready = false;
        toolchain.diagnostics = vec![blocked.error.clone()];
        return Err(blocked);
    }
    if toolchain.ready {
        return Ok(());
    }
    Err(NotPassed::new("blocked", format!("an iOS build cannot run here: {}", toolchain.diagnostics.join("; "))))
}

/// Collects the combined Phonycode toolchain and iOS target discovery doctor report.
pub fn collect_ios_doctor_report() -> Result<IosDoctorReport, String> {
    let mut toolchain = detect_phonycode_toolchain(&default_sdks_config_path());
    let verdict = toolchain_verdict(std::env::consts::OS, &mut toolchain);
    let (targets, providers) = block_on(discover_all_targets())?;
    Ok(IosDoctorReport {
        state: verdict.as_ref().map_or_else(|stopped| stopped.state, |()| "passed"),
        ok: verdict.is_ok(),
        host_os: std::env::consts::OS.to_string(),
        toolchain,
        targets,
        providers,
    })
}

/// Refuses a `--release` app, or an `.ipa` of one, that breaks guideline 2.5.2 (SCION016).
fn audit_release_artifact(artifact: &Path) -> Result<(), String> {
    if artifact.is_dir() {
        return check_release_252_compliance(artifact).map_err(|e| e.to_string());
    }
    let unpacked = crate::ship::TempDirGuard::new("deploy_audit")?;
    let package = unpacked.path().join("package");
    crate::release::unzip(artifact, &package)?;
    let app = crate::release::find_by_extension(&package.join("Payload"), "app")?;
    check_release_252_compliance(&app).map_err(|e| e.to_string())
}

/// Runs `scion devices --ios [--json]` across `usbmuxd` and `simctl`.
pub fn run_devices_ios(args: &[String]) -> Result<(), String> {
    let json = args.iter().any(|a| a == "--json");
    let payload = discover_ios_targets_payload()?;
    if json {
        println!("{}", format_targets_json(&payload.targets)?);
        return Ok(());
    }
    print!("{}", format_targets_table(&payload.targets));
    if payload.targets.is_empty() {
        println!();
    }
    for status in &payload.providers {
        if let Some(ref note) = status.note {
            eprintln!("note ({}): {note}", status.provider);
        }
    }
    Ok(())
}

/// Parses CLI arguments for `scion deploy --ios` / `scion run --ios --device` / `scion phonycode`.
pub fn parse_deploy_args(args: &[String]) -> Result<IosDeployCliOptions, String> {
    let mut opts = IosDeployCliOptions {
        app_path: None,
        package: None,
        features: None,
        p12_path: std::env::var_os(P12_PATH_ENV).map(PathBuf::from),
        p12_password: None,
        profile_path: std::env::var_os(PROFILE_PATH_ENV)
            .or_else(|| std::env::var_os("SCION_BENCH_PROFILE"))
            .map(PathBuf::from),
        bundle_id: None,
        udid: None,
        target: None,
        release: false,
        phonycode: false,
        min_ios: None,
        out_ipa: None,
        install_profile: false,
        sign_only: false,
        no_sign: false,
        no_install: false,
        launch: false,
        logs: false,
        timeout_secs: None,
        stop_on: None,
        launch_args: Vec::new(),
        launch_env: Vec::new(),
        json: false,
    };

    crate::signing::refuse_secret_arguments(args)?;
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--ios" | "--device" => {}
            "--app" | "--ipa" => {
                let val = next_val(args, &mut i, flag)?;
                opts.app_path = Some(PathBuf::from(val));
            }
            "--package" | "-p" => {
                opts.package = Some(next_val(args, &mut i, flag)?.to_string());
            }
            "--features" => {
                opts.features = Some(next_val(args, &mut i, flag)?.to_string());
            }
            "--p12" => {
                opts.p12_path = Some(PathBuf::from(next_val(args, &mut i, flag)?));
            }
            "--profile" => {
                opts.profile_path = Some(PathBuf::from(next_val(args, &mut i, flag)?));
            }
            "--bundle-id" => {
                opts.bundle_id = Some(next_val(args, &mut i, flag)?.to_string());
            }
            "--udid" => {
                let val = next_val(args, &mut i, flag)?.to_string();
                opts.udid = Some(val.clone());
                if opts.target.is_none() {
                    opts.target = Some(val);
                }
            }
            "--target" | "-t" => {
                opts.target = Some(next_val(args, &mut i, flag)?.to_string());
            }
            "--out" | "-o" => {
                opts.out_ipa = Some(PathBuf::from(next_val(args, &mut i, flag)?));
            }
            "--min-ios" => {
                opts.min_ios = Some(next_val(args, &mut i, flag)?.to_string());
            }
            "--release" => opts.release = true,
            "--phonycode" => opts.phonycode = true,
            "--install-profile" => opts.install_profile = true,
            "--sign-only" => opts.sign_only = true,
            "--no-sign" => opts.no_sign = true,
            "--no-install" => opts.no_install = true,
            "--launch" => opts.launch = true,
            "--logs" => opts.logs = true,
            "--timeout" => {
                let raw = next_val(args, &mut i, flag)?;
                let secs = raw
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --timeout '{raw}': expected integer seconds"))?;
                opts.timeout_secs = Some(secs);
            }
            "--stop-on" => {
                opts.stop_on = Some(next_val(args, &mut i, flag)?.to_string());
            }
            "--arg" => {
                opts.launch_args
                    .push(next_val(args, &mut i, flag)?.to_string());
            }
            "--env" => {
                let raw = next_val(args, &mut i, flag)?;
                let pair = parse_env_pair(raw).map_err(|e| e.to_string())?;
                opts.launch_env.push(pair);
            }
            "--json" => opts.json = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown flag '{other}' for `scion deploy --ios`"));
            }
            positional => {
                if opts.app_path.is_none() {
                    opts.app_path = Some(PathBuf::from(positional));
                } else {
                    return Err(format!(
                        "unexpected positional argument '{positional}' for `scion deploy --ios`"
                    ));
                }
            }
        }
        i += 1;
    }

    Ok(opts)
}

fn next_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("missing value for {flag}"))
}

/// Resolves the [`SigningPolicy`] for `target` and `opts`, failing fast on compliance errors
/// (e.g. `--release` without `.p12` + `.mobileprovision`, or a target of a blocked class).
pub fn resolve_deploy_signing_policy(
    target: Option<&IosTarget>,
    opts: &IosDeployCliOptions,
) -> Result<Option<SigningPolicy>, String> {
    if opts.no_sign {
        if let Some(target) = target {
            TargetPolicy::CURRENT.require(target.kind).map_err(|e| e.to_string())?;
        }
        return Ok(None);
    }
    let policy = validate_signing_policy(
        target,
        opts.release,
        opts.p12_path.is_some(),
        opts.profile_path.is_some(),
    )
    .map_err(|e| e.to_string())?;
    Ok(Some(policy))
}

/// Whether the project's `scion.toml` enables a module that needs Apple's push service (`[sdk] enabled = [... "push"]`).
fn push_enabled_in_project() -> bool {
    std::env::current_dir()
        .ok()
        .and_then(|dir| crate::scion_toml::ScionToml::load(&dir).ok())
        .map(|toml| push_enabled(&toml))
        .unwrap_or(false)
}

/// Whether a parsed `scion.toml` enables a module that needs Apple's push service.
fn push_enabled(toml: &crate::scion_toml::ScionToml) -> bool {
    toml.list("sdk.enabled").iter().any(|m| m == "push" || m == "background-push")
}

/// Whether a parsed `scion.toml` opts into the dev-host preview runtime (`[dev_host] dev_host = true`).
fn is_dev_host(toml: &crate::scion_toml::ScionToml) -> bool {
    toml.get("dev_host.dev_host").is_some_and(|v| v.trim() == "true")
}

/// The error a dev-host package must see if it asks for a `--release` iOS deploy, else `None`.
///
/// A dev-host preview harness (Scion Go) links the `wasmi` interpreter and dynamic loaders by
/// design, so a `--release` build can never satisfy App Store Guideline 2.5.2 — it only writes a
/// stale `target/aarch64-apple-ios/release/` artifact that later trips the `SCION016` audit. The
/// non-release deploy already uses the optimized `ios-deploy` profile, so `--release` buys nothing.
fn dev_host_release_conflict(toml: &crate::scion_toml::ScionToml, release: bool) -> Option<String> {
    (release && is_dev_host(toml)).then(|| {
        "`scion deploy --ios --release` is refused for a dev-host package (`[dev_host] dev_host = \
         true` in scion.toml): a dev-host preview harness links the wasmi interpreter and dynamic \
         code loaders and can never satisfy App Store Guideline 2.5.2, so a `--release` build only \
         leaves a stale `release/` artifact that trips `scion check --strict` (SCION016). Drop \
         `--release`: the normal deploy already builds the optimized `ios-deploy` profile \
         (opt-level 2, debug symbols kept) for a fast on-device dev build."
            .to_string()
    })
}

/// Loads the `scion.toml` for `package` (preferring `apps/<pkg>/scion.toml`, then the current
/// directory), for the dev-host deploy guard.
fn load_package_scion_toml(package: Option<&str>) -> Option<crate::scion_toml::ScionToml> {
    crate::scion_toml::ScionToml::load(&package_root(package)).ok()
}

/// The directory with the `scion.toml` of `package`: `apps/<pkg>`, `<pkg>`, or the current one.
fn package_root(package: Option<&str>) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    package
        .into_iter()
        .flat_map(|package| [cwd.join("apps").join(package), cwd.join(package)])
        .find(|root| root.join("scion.toml").is_file())
        .unwrap_or(cwd)
}

/// Whether the workspace `root` is in has a `[profile.ios-deploy]`.
fn defines_ios_deploy_profile(root: &Path) -> bool {
    root.ancestors().any(|dir| {
        fs::read_to_string(dir.join("Cargo.toml"))
            .is_ok_and(|manifest| manifest.lines().any(|line| line.trim() == "[profile.ios-deploy]"))
    })
}

/// The password of the `.p12` that `opts` names.
fn p12_password(opts: &IosDeployCliOptions) -> Result<String, String> {
    let given = match &opts.p12_password {
        Some(password) => Some(password.expose().clone()),
        None => crate::signing::secret(P12_PASSWORD_ENV)?,
    };
    resolve_p12_password(given.as_deref()).map_err(|e| e.to_string())
}

/// What is signed for distribution has to pass the checks of `scion ship` first, and the commands here run none.
const FOR_DISTRIBUTION: &str = "the certificate and the profile sign for distribution, and nothing was signed. An app \
     for distribution has to pass the checks of `scion ship` first: `scion ship --platform ios --package <name> --p12 \
     <path> --provisioning-profile <path>` runs them and makes the .ipa, and `scion deploy --ios --app <ipa> --no-sign` \
     installs it. For a development build pass a development certificate and its profile";

/// Whether the `.p12` and the profile that `opts` names sign for distribution.
///
/// # Errors
/// When one of them cannot be read. That is not a development certificate.
fn signs_for_distribution(opts: &IosDeployCliOptions) -> Result<bool, String> {
    let (Some(p12), Some(profile)) = (&opts.p12_path, &opts.profile_path) else { return Ok(false) };
    let signing = IosSigningConfig::P12 { path: p12.clone(), password: p12_password(opts)?, bundle_id: String::new() };
    let profile = fs::read(profile).map_err(|e| format!("cannot read {}: {e}", profile.display()))?;
    Ok(crate::signing::ios_state(&signing, Some(&profile))? == SigningState::ReleaseSigned)
}

/// Executes `scion deploy --ios`: resolves the target, signs (or ad-hoc signs) the bundle, warns
/// when a push-enabled app is deployed unsigned, installs, optionally launches, and streams logs.
///
/// # Errors
/// When a step failed, and before any step when one could not be done: a virtual target, a link or a
/// signature off a Mac, an archive that was to be signed or packaged.
pub fn run_deploy_ios(opts: &IosDeployCliOptions) -> Result<DeploySummary, String> {
    require_possible(std::env::consts::OS, opts).map_err(|stopped| stopped.to_string())?;
    // Fail fast: a dev-host package cannot be `--release`-deployed (2.5.2 / SCION016). Reject
    // before building so no stale `release/` artifact is ever written.
    if let Some(toml) = load_package_scion_toml(opts.package.as_deref())
        && let Some(msg) = dev_host_release_conflict(&toml, opts.release)
    {
        return Err(msg);
    }
    let selected_target: Option<IosTarget> = if opts.sign_only {
        None
    } else {
        let (targets, statuses) = block_on(discover_all_targets())?;
        match select_target(&targets, opts.target_selector()) {
            Ok(target) => Some(target.clone()),
            Err(err) => {
                let notes: Vec<String> = statuses
                    .iter()
                    .filter(|s| s.state == "failed")
                    .filter_map(|s| s.note.as_ref().map(|e| format!("{}: {e}", s.provider)))
                    .collect();
                if notes.is_empty() {
                    return Err(err.to_string());
                }
                return Err(format!("{err} ({})", notes.join("; ")));
            }
        }
    };

    let need_artifact = opts.sign_only || !opts.no_install;
    let signing_policy = if need_artifact {
        resolve_deploy_signing_policy(selected_target.as_ref(), opts)?
    } else {
        None
    };

    // Compiling takes minutes. A key that cannot be read is an error where it signs.
    if signing_policy == Some(SigningPolicy::DeveloperP12) && signs_for_distribution(opts) == Ok(true) {
        return Err(FOR_DISTRIBUTION.to_string());
    }

    let artifact_path = if need_artifact {
        match &opts.app_path {
            Some(path) => Some(path.clone()),
            None => Some(build_ios_app_bundle(
                opts.package.as_deref(),
                opts.features.as_deref(),
                opts.release,
                opts.phonycode,
                opts.min_ios.as_deref(),
            )?),
        }
    } else {
        opts.app_path.clone()
    };

    let mut signed = false;
    let mut signing_mode = "none".to_string();
    let mut bundle_id = opts.bundle_id.clone();

    if let Some(ref artifact) = artifact_path
        && opts.release
    {
        // Whatever the signing policy, and whoever built it.
        audit_release_artifact(artifact)?;
    }
    if let Some(ref artifact) = artifact_path
        && artifact.is_dir()
    {
        match signing_policy {
            Some(SigningPolicy::DeveloperP12) => {
                let p12_path = opts.p12_path.as_ref().ok_or_else(|| {
                    format!(
                        "missing --p12 <path> (or set {P12_PATH_ENV}) to sign {}",
                        artifact.display()
                    )
                })?;
                let profile_path = opts.profile_path.as_ref().ok_or_else(|| {
                    format!(
                        "missing --profile <path> (or set {PROFILE_PATH_ENV}) to sign {}",
                        artifact.display()
                    )
                })?;
                if signs_for_distribution(opts)? {
                    return Err(FOR_DISTRIBUTION.to_string());
                }

                let report = sign_app_bundle(&SignOptions {
                    app_path: artifact.clone(),
                    p12_path: p12_path.clone(),
                    p12_password: p12_password(opts)?,
                    profile_path: profile_path.clone(),
                    bundle_id_override: opts.bundle_id.clone(),
                    release: opts.release,
                })
                .map_err(|e| e.to_string())?;
                signed = true;
                signing_mode = "p12".to_string();
                bundle_id = Some(report.bundle_id.clone());
                if !opts.json {
                    eprintln!(
                        "[scion deploy] signed '{}' (team {}, profile '{}', {} nested item(s))",
                        report.bundle_id,
                        report.team_id,
                        report.profile_name,
                        report.signed_nested_items.len()
                    );
                }
            }
            Some(SigningPolicy::AdHocDevOnly) => {
                let report = sign_app_bundle_adhoc(artifact, opts.bundle_id.as_deref())
                    .map_err(|e| e.to_string())?;
                signed = true;
                signing_mode = "ad-hoc".to_string();
                bundle_id = Some(report.bundle_id.clone());
                if !opts.json {
                    eprintln!(
                        "[scion deploy] ad-hoc signed '{}' for dev/emulator target ({} nested item(s))",
                        report.bundle_id,
                        report.signed_nested_items.len()
                    );
                }
            }
            None => {}
        }
    }

    // A signed `.mobileprovision` with `aps-environment` is required for APNs; an ad-hoc or
    // unsigned deploy of a push-enabled app cannot register for remote notifications.
    if signing_mode != "p12" && push_enabled_in_project() {
        eprintln!(
            "[scion deploy] warning: `push` is enabled in scion.toml but this is a {} deploy. \
             Remote notifications (APNs device tokens) need a signed deploy with a \
             `.mobileprovision` that carries `aps-environment`; pass --p12 and --profile. \
             Local notifications and the rest of the app still work.",
            if signing_mode == "none" { "unsigned" } else { "ad-hoc" }
        );
    }

    if bundle_id.is_none()
        && let Some(ref artifact) = artifact_path
        && artifact.is_dir()
    {
        bundle_id = read_bundle_id(artifact);
    }

    let mut ipa_written = None;
    if let Some(ref out_ipa) = opts.out_ipa
        && let Some(ref artifact) = artifact_path
        && artifact.is_dir()
    {
        let report = package_app_to_ipa(artifact, out_ipa).map_err(|e| e.to_string())?;
        ipa_written = Some(report.ipa_path.display().to_string());
        if !opts.json {
            eprintln!(
                "[scion deploy] packaged {} ({} files, {} bytes)",
                report.ipa_path.display(),
                report.entry_count,
                report.archive_bytes
            );
        }
    }

    if opts.sign_only {
        let summary = DeploySummary {
            bundle_id,
            artifact: artifact_path.map(|p| p.display().to_string()),
            ipa: ipa_written,
            target_id: None,
            target_kind: None,
            signing_mode,
            signed,
            installed: false,
            pid: None,
            launch_method: None,
        };
        emit_summary(&summary, opts.json)?;
        return Ok(summary);
    }

    let target = selected_target
        .ok_or_else(|| "internal error: no iOS target resolved for deploy".to_string())?;

    if opts.install_profile
        && target.capabilities.needs_p12_signing
        && let Some(ref profile_path) = opts.profile_path
    {
        let bytes = fs::read(profile_path).map_err(|e| {
            format!(
                "failed to read provisioning profile {}: {e}",
                profile_path.display()
            )
        })?;
        block_on(install_profile(Some(&target.id), bytes))?.map_err(|e| e.to_string())?;
        if !opts.json {
            eprintln!("[scion deploy] installed provisioning profile via misagent");
        }
    }

    let mut installed = false;
    if !opts.no_install {
        let artifact = artifact_path.as_ref().ok_or_else(|| {
            "no .app or .ipa specified (pass --app <path> or --package <name>)".to_string()
        })?;
        let quiet = opts.json;
        let progress_cb: scion_ios_deploy::ProgressCb = Arc::new(move |pct: u64| {
            if !quiet {
                eprintln!("[scion deploy] installing... {pct}%");
            }
        });
        block_on(provider_for(target.kind).map_err(|e| e.to_string())?.install(&target, artifact, progress_cb))?
            .map_err(|e| e.to_string())?;
        installed = true;
    }

    let mut pid = None;
    let mut launch_method = None;
    if opts.launch {
        let target_bundle = bundle_id.clone().ok_or_else(|| {
            "cannot launch app: unknown bundle identifier (pass --bundle-id <id> or --app <bundle.app>)"
                .to_string()
        })?;
        let launch_opts = LaunchOptions {
            bundle_id: target_bundle.clone(),
            args: opts.launch_args.clone(),
            env: opts.launch_env.clone(),
            kill_existing: true,
            attach_stdio: opts.logs,
        };
        let launched = block_on(provider_for(target.kind).map_err(|e| e.to_string())?.launch(&target, &launch_opts))?
            .map_err(|e| e.to_string())?;
        pid = Some(launched.pid);
        launch_method = Some(launched.method.clone());
        if !opts.json {
            eprintln!(
                "[scion deploy] launched '{}' on {} [{}] (pid {}, via {})",
                target_bundle,
                target.name,
                target.kind.short_label(),
                launched.pid,
                launched.method
            );
        }

        if opts.logs {
            let max_dur = opts.timeout_secs.map(Duration::from_secs);
            let stop_on = opts.stop_on.clone();
            if let Some(stdio) = launched.stdio {
                block_on(stream_stdio(stdio, max_dur, move |line| {
                    println!("{line}");
                    if let Some(ref marker) = stop_on
                        && line.contains(marker.as_str())
                    {
                        return false;
                    }
                    true
                }))?
                .map_err(|e| e.to_string())?;
            } else {
                let target_pid = u32::try_from(launched.pid).ok();
                stream_target_logs(
                    &target,
                    Some(target_bundle.as_str()),
                    target_pid,
                    max_dur,
                    stop_on,
                )?;
            }
        }
    } else if opts.logs {
        let max_dur = opts.timeout_secs.map(Duration::from_secs);
        stream_target_logs(
            &target,
            bundle_id.as_deref(),
            None,
            max_dur,
            opts.stop_on.clone(),
        )?;
    }

    let summary = DeploySummary {
        bundle_id,
        artifact: artifact_path.map(|p| p.display().to_string()),
        ipa: ipa_written,
        target_id: Some(target.id),
        target_kind: Some(target.kind.short_label().to_string()),
        signing_mode,
        signed,
        installed,
        pid,
        launch_method,
    };
    emit_summary(&summary, opts.json)?;
    Ok(summary)
}

fn stream_target_logs(
    target: &IosTarget,
    bundle_id: Option<&str>,
    pid: Option<u32>,
    max_dur: Option<Duration>,
    stop_on: Option<String>,
) -> Result<(), String> {
    let cb = Box::new(move |line: &str| -> bool {
        println!("{line}");
        if let Some(ref marker) = stop_on
            && line.contains(marker.as_str())
        {
            return false;
        }
        true
    });
    let provider = provider_for(target.kind).map_err(|e| e.to_string())?;
    block_on(provider.stream_logs(target, bundle_id, pid, max_dur, cb))?.map_err(|e| e.to_string())
}

/// Captures a screenshot from the selected iOS target (a Simulator) to `out_path`.
pub fn run_screenshot_ios(
    target_selector: Option<&str>,
    out_path: &Path,
) -> Result<(IosTarget, PathBuf), String> {
    require_target(target_selector).map_err(|stopped| stopped.to_string())?;
    let (targets, _) = block_on(discover_all_targets())?;
    let target = select_target(&targets, target_selector)
        .map_err(|e| e.to_string())?
        .clone();
    let provider = provider_for(target.kind).map_err(|e| e.to_string())?;
    let path = block_on(provider.screenshot(&target, out_path))?.map_err(|e| e.to_string())?;
    Ok((target, path))
}

/// Executes `scion run --ios --device [...]` or `scion run --ios --target <sel> [...]`:
/// - Routes through pure-Rust `scion-ios-deploy` when `--p12` / `SCION_IOS_P12`, `--target`,
///   `--phonycode`, or a non-macOS host is active.
/// - Otherwise falls back cleanly to `xcrun devicectl` on macOS.
pub fn run_ios_device(args: &[String]) -> Result<(), String> {
    let mut opts = parse_deploy_args(args)?;
    opts.launch = true;
    require_possible(std::env::consts::OS, &opts).map_err(|stopped| stopped.to_string())?;

    let names_simulator =
        opts.target_selector().is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "sim" | "simulator"));

    if opts.p12_path.is_some()
        || opts.phonycode
        || names_simulator
        || !cfg!(target_os = "macos")
    {
        run_deploy_ios(&opts)?;
        return Ok(());
    }

    // On macOS without `--p12`, check if `--target` matches a Simulator by its id or name before
    // falling back to `xcrun devicectl`.
    if let Some(sel) = opts.target_selector()
        && let Ok((targets, _)) = block_on(discover_all_targets())
        && let Ok(matched) = select_target(&targets, Some(sel))
        && !matched.capabilities.needs_p12_signing
    {
        run_deploy_ios(&opts)?;
        return Ok(());
    }

    // Fallback on macOS: build .app bundle and deploy via `xcrun devicectl`.
    let app = match &opts.app_path {
        Some(p) => p.clone(),
        None => build_ios_app_bundle(
            opts.package.as_deref(),
            opts.features.as_deref(),
            opts.release,
            opts.phonycode,
            opts.min_ios.as_deref(),
        )?,
    };
    let udid = opts
        .target_selector()
        .map(ToString::to_string)
        .or_else(first_devicectl_device)
        .ok_or_else(|| {
            "no physical iOS device found via `xcrun devicectl` (or pass --p12 + --profile, or --target sim)"
                .to_string()
        })?;
    let bundle_id = opts
        .bundle_id
        .clone()
        .or_else(|| read_bundle_id(&app))
        .ok_or_else(|| format!("Info.plist missing CFBundleIdentifier in {}", app.display()))?;

    let install_status = Command::new("xcrun")
        .args([
            "devicectl",
            "device",
            "install",
            "app",
            "--device",
            &udid,
            &app.display().to_string(),
        ])
        .status()
        .map_err(|e| format!("failed to run xcrun devicectl install: {e}"))?;
    if !install_status.success() {
        return Err("xcrun devicectl device install app failed".into());
    }

    let mut launch = Command::new("xcrun");
    launch.args([
        "devicectl",
        "device",
        "process",
        "launch",
        "--device",
        &udid,
        "--terminate-existing",
    ]);
    if opts.logs {
        launch.arg("--console");
    }
    launch.arg(&bundle_id);
    let launch_status = launch
        .status()
        .map_err(|e| format!("failed to run xcrun devicectl launch: {e}"))?;
    if !launch_status.success() {
        return Err("xcrun devicectl device process launch failed".into());
    }
    Ok(())
}

pub(crate) fn first_devicectl_device() -> Option<String> {
    let out = Command::new("xcrun")
        .args(["devicectl", "list", "devices"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.contains("available (paired)") {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if let Some(id) = cols.get(2) {
                return Some((*id).to_string());
            }
        }
    }
    None
}

fn read_bundle_id(app_dir: &Path) -> Option<String> {
    Value::from_file(app_dir.join("Info.plist"))
        .ok()?
        .as_dictionary()?
        .get("CFBundleIdentifier")?
        .as_string()
        .map(ToString::to_string)
}

fn emit_summary(summary: &DeploySummary, as_json: bool) -> Result<(), String> {
    if as_json {
        let out = serde_json::to_string_pretty(summary)
            .map_err(|e| format!("failed to serialize deploy summary: {e}"))?;
        println!("{out}");
    }
    Ok(())
}

/// Synthesizes Phonycode cross-build environment variables when Phonycode mode is active
/// (`--phonycode`, or `SCION_IOS_PHONYCODE=1`). *Blocked* off a Mac, in any mode: what follows links.
///
/// Always resolves `IPHONEOS_DEPLOYMENT_TARGET` cleanly: explicit `min_ios` (`--min-ios`) >
/// `IPHONEOS_DEPLOYMENT_TARGET` env var > [`MIN_IOS_VERSION`], below which neither may go.
pub fn prepare_phonycode_env(
    force_phonycode: bool,
    min_ios: Option<&str>,
) -> Result<Vec<(String, String)>, String> {
    require_apple_host(std::env::consts::OS).map_err(|stopped| stopped.to_string())?;
    let deployment = deployment_target(min_ios, std::env::var(DEPLOYMENT_TARGET_ENV).ok().as_deref())?;
    if !should_use_phonycode(force_phonycode) {
        return Ok(vec![(DEPLOYMENT_TARGET_ENV.to_string(), deployment)]);
    }
    let status = detect_phonycode_toolchain(&default_sdks_config_path());
    if !status.ready {
        return Err(format!(
            "Phonycode toolchain is incomplete:\n  - {}",
            status.diagnostics.join("\n  - ")
        ));
    }
    let mut sdk = status
        .sdk
        .clone()
        .ok_or_else(|| "no iPhoneOS.sdk configured — run `scion sdk import-ios <path>`".to_string())?;
    sdk.deployment_target = deployment;
    let clang = status
        .clang
        .as_deref()
        .ok_or_else(|| "clang not found on PATH".to_string())?;
    let lld = status
        .lld
        .as_deref()
        .ok_or_else(|| "lld / rust-lld not found".to_string())?;

    let shims = materialize_shims(&sdk, clang, lld, &default_phonycode_cache_dir())
        .map_err(|e| e.to_string())?;
    let existing_path = std::env::var("PATH").ok();
    Ok(
        phonycode_build_env(&sdk, &shims, clang, existing_path.as_deref())
            .into_iter()
            .collect(),
    )
}

/// The iOS version to build for: `explicit`, then `env`, then [`MIN_IOS_VERSION`].
fn deployment_target(explicit: Option<&str>, env: Option<&str>) -> Result<String, String> {
    let given = [explicit, env].into_iter().flatten().map(str::trim).find(|version| !version.is_empty());
    let target = given.unwrap_or(MIN_IOS_VERSION);
    match parse_version(target) {
        None => Err(format!("`{target}` is not an iOS version")),
        version if version < parse_version(MIN_IOS_VERSION) => {
            Err(format!("cannot build for iOS {target}: the runtime needs iOS {MIN_IOS_VERSION} or later"))
        }
        Some(_) => Ok(target.to_string()),
    }
}

/// `plist`, asking for at least the iOS version that `build_env` compiles for.
fn with_minimum_os(plist: &str, build_env: &[(String, String)]) -> Result<String, String> {
    let fail = |e: plist::Error| format!("the Info.plist cannot be read: {e}");
    let mut info = Value::from_reader_xml(plist.as_bytes()).map_err(fail)?;
    let keys = info.as_dictionary_mut().ok_or("the Info.plist is not a dictionary")?;
    if let Some((_, version)) = build_env.iter().find(|(name, _)| name == DEPLOYMENT_TARGET_ENV) {
        raise_minimum_os(keys, version);
    }
    let mut xml = Vec::new();
    info.to_writer_xml(&mut xml).map_err(fail)?;
    String::from_utf8(xml).map_err(|e| e.to_string())
}

/// Builds a Rust binary for `aarch64-apple-ios` and packages it into a staged `.app` bundle
/// using Cargo's `--message-format=json` output (safe with the huacnlee cargo fork).
///
/// When `use_phonycode` is true (or with `SCION_IOS_PHONYCODE=1`), automatically
/// injects `SDKROOT`, `IPHONEOS_DEPLOYMENT_TARGET`, `CARGO_TARGET_AARCH64_APPLE_IOS_LINKER`,
/// `CC_aarch64_apple_ios`, `CFLAGS_aarch64_apple_ios`, and the generated `xcrun` shim into `PATH`.
pub fn build_ios_app_bundle(
    package: Option<&str>,
    features: Option<&str>,
    release: bool,
    use_phonycode: bool,
    min_ios: Option<&str>,
) -> Result<PathBuf, String> {
    let root = package_root(package);
    // Read first: compiling takes minutes.
    let identity = AppIdentity::load(&root, ShipPlatform::Ios)?;
    if let Some(note) = crate::xcode::extension::left_out(&root, package.unwrap_or_default())? {
        eprintln!("[scion deploy] {note}");
    }
    let build_env = prepare_phonycode_env(use_phonycode, min_ios)?;
    let app = crate::ship::resolve_package(&root, package.map(str::to_string));
    let minimum = build_env.iter().find(|(name, _)| name == DEPLOYMENT_TARGET_ENV).map_or(MIN_IOS_VERSION, |(_, it)| it);
    let target = crate::xcode::adapters::Target { triple: "aarch64-apple-ios", optimized: true, minimum };
    let adapters = crate::xcode::adapters::prepare("scion deploy", &root, &app, target)?;

    if let Some(features) = features {
        crate::lockfile::require_features(&root, &app, features, "aarch64-apple-ios")?;
    }
    let runner = crate::build_cache::ScionCargoRunner::detect(crate::build_cache::BuildKind::Cross, &root);
    let mut cmd = runner.command();
    cmd.args([
        adapters.verb(),
        "--target",
        "aarch64-apple-ios",
        "--message-format=json",
    ]);
    if release {
        cmd.arg("--release");
    } else {
        // A non-release device deploy uses the optimized dev-host profile (opt-level 2, debug
        // symbols + `debug_assertions` kept) so the app reaches first frame fast on device while
        // staying a dev build (preview runtime / hot-reload intact, outside the 2.5.2 `release/`
        // audit). A workspace that does not define the profile gets it on the command line.
        cmd.arg("--profile=ios-deploy");
        if !defines_ios_deploy_profile(&root) {
            cmd.args(["--config", "profile.ios-deploy.inherits=\"dev\""]);
            cmd.args(["--config", "profile.ios-deploy.opt-level=2"]);
        }
    }
    if let Some(pkg) = package {
        cmd.args(["-p", pkg, "--bin", pkg]);
    }
    if let Some(feats) = features {
        cmd.args(["--features", feats]);
    }
    for (key, val) in &build_env {
        cmd.env(key, val);
    }
    adapters.finish(&mut cmd, &app);

    let lock = crate::build_lock::hold(Path::new("."), Some(runner.target_dir()), "scion deploy --ios")?;
    let output = crate::build_lock::output(&mut cmd)
        .map_err(|e| format!("failed to invoke cargo build for aarch64-apple-ios: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if crate::lockfile::is_stale(&stderr) {
            return Err(crate::lockfile::refusal(&root));
        }
        return Err(format!("cargo build --target aarch64-apple-ios failed:\n{stderr}"));
    }

    let mut executable: Option<PathBuf> = None;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if val.get("reason").and_then(serde_json::Value::as_str) == Some("compiler-artifact")
            && let Some(exe) = val.get("executable").and_then(serde_json::Value::as_str)
        {
            executable = Some(PathBuf::from(exe));
        }
    }

    let exe_path = executable.ok_or_else(|| {
        "cargo build produced no executable artifact (pass --package <bin-crate> or --app <bundle.app>)"
            .to_string()
    })?;
    if release {
        crate::release_audit::require_ahead_of_time(&exe_path)?;
    }
    let exe_name = exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("scion-app");

    let staging = std::env::temp_dir()
        .join("scion-ios-deploy")
        .join(format!("{exe_name}.app"));
    if staging.exists() {
        fs::remove_dir_all(&staging)
            .map_err(|e| format!("failed to reset {}: {e}", staging.display()))?;
    }
    fs::create_dir_all(&staging)
        .map_err(|e| format!("failed to create {}: {e}", staging.display()))?;

    fs::copy(&exe_path, staging.join(exe_name)).map_err(|e| {
        format!(
            "failed to copy {} into {}: {e}",
            exe_path.display(),
            staging.display()
        )
    })?;
    drop(lock);

    let mut app = ShipOptions::new(ShipPlatform::Ios, exe_name, root.clone());
    app.app_name = Some(humanize_app_name(exe_name));
    let has_bundle_id = identity.bundle_id.is_some();
    identity.apply(&mut app);
    let icon = app_icon::source(&app)?;
    let plist_xml = if let Some(template) = find_ios_shell_plist() {
        let raw = fs::read_to_string(&template)
            .map_err(|e| format!("failed to read {}: {e}", template.display()))?;
        let mut raw = raw.replace("<string>scion-app</string>", &format!("<string>{exe_name}</string>"));
        if has_bundle_id {
            let id = format!("<string>{}</string>", app.resolved_bundle_id());
            raw = raw.replace("<string>com.scion.app</string>", &id);
        }
        merge_ios_plist(&brand_ios_template(&raw, &app)?, &discover_app_plugins(&root, exe_name)?)
    } else {
        ios_plist(&app, &discover_app_plugins(&root, exe_name)?)
    };
    let plist_xml = with_minimum_os(&plist_xml, &build_env)?;
    fs::write(staging.join("Info.plist"), plist_xml)
        .map_err(|e| format!("failed to write Info.plist into {}: {e}", staging.display()))?;
    if let Some(lacks) = app_icon::brand_ios_app(&staging, &icon, app.splash, "iphoneos")? {
        println!("[scion deploy] {lacks}");
    }

    let assets = if root.join(crate::app_assets::DIR).is_dir() { root.as_path() } else { Path::new(".") };
    crate::app_assets::copy_to(assets, &staging)?;

    Ok(staging)
}

/// Turn a package/binary name like `scion-go` into a home-screen display name
/// like `Scion Go` (title-cases each `-`/`_`-separated word).
fn humanize_app_name(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn find_ios_shell_plist() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    for ancestor in cwd.ancestors() {
        let candidate = ancestor.join("templates/ios-shell.app/Info.plist");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_ios_deploy::{IosTargetCapabilities, IosTargetKind, VIRTUAL_IOS_NOT_AUTHORIZED};

    fn options(args: &[&str]) -> IosDeployCliOptions {
        parse_deploy_args(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>()).unwrap()
    }

    /// Off a Mac nothing is linked or signed, by any command: each goes through this or through
    /// `prepare_phonycode_env`. What a Mac has signed is only carried to the phone.
    #[test]
    fn off_a_mac_nothing_is_linked_or_signed_and_a_signed_archive_is_installed() {
        let dir = std::env::temp_dir().join(format!("scion_off_mac_{}", std::process::id()));
        let app = dir.join("X.app");
        fs::create_dir_all(&app).unwrap();
        let ipa = dir.join("X.ipa");
        fs::write(&ipa, b"PK").unwrap();
        let (app, ipa) = (app.display().to_string(), ipa.display().to_string());
        let state = |host: &str, args: &[&str]| {
            require_possible(host, &options(args)).map_or_else(|stopped| stopped.state, |()| "passed")
        };
        for pc in ["windows", "linux"] {
            for stopped in [&["--package", "x"][..], &["--package", "x", "--phonycode"], &["--app", &app], &["--app", &app, "--sign-only"]] {
                assert_eq!(state(pc, stopped), "blocked", "{pc}: {stopped:?}");
                assert_eq!(state("macos", stopped), "passed", "{stopped:?}");
            }
            assert_eq!(state(pc, &["--app", &ipa, "--no-sign"]), "passed", "{pc}");
            assert_eq!(state(pc, &["--no-install", "--launch", "--bundle-id", "a.b"]), "passed", "{pc}");
        }

        let ship = |platform, cloud, dry_run| {
            let mut opts = ShipOptions::new(platform, "x", dir.clone());
            (opts.cloud, opts.dry_run) = (cloud, dry_run);
            opts
        };
        let ios = ShipPlatform::Ios;
        assert!(require_ship_host("windows", &ship(ios, false, false)).unwrap_err().starts_with("blocked: "));
        for (host, opts) in [
            ("macos", ship(ios, false, false)),
            ("windows", ship(ios, true, false)),
            ("windows", ship(ios, false, true)),
            ("windows", ship(ShipPlatform::Android, false, false)),
        ] {
            assert_eq!(require_ship_host(host, &opts), Ok(()));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// `--sign-only --app X.ipa --p12 ..` exited 0 and signed nothing: signing skips a file.
    #[test]
    fn an_archive_that_was_to_be_signed_or_packaged_is_refused() {
        let ipa = std::env::temp_dir().join(format!("scion_archive_{}.ipa", std::process::id()));
        fs::write(&ipa, b"PK").unwrap();
        let path = ipa.display().to_string();
        let state = |more: &[&str]| {
            let args = [&["--app", &path][..], more].concat();
            require_possible("macos", &options(&args)).map_or_else(|stopped| stopped.state, |()| "passed")
        };
        assert_eq!(state(&["--sign-only", "--p12", "k.p12", "--profile", "p.mobileprovision"]), "unsupported");
        assert_eq!(state(&["--sign-only", "--no-sign"]), "unsupported");
        assert_eq!(state(&["--p12", "k.p12", "--profile", "p.mobileprovision"]), "unsupported");
        assert_eq!(state(&["--out", "/tmp/Y.ipa"]), "unsupported");
        assert_eq!(state(&["--no-sign"]), "passed");
        let _ = fs::remove_file(&ipa);
        assert_eq!(state(&["--sign-only"]), "not executed");
    }

    /// `scion build --ios --release --p12 dist.p12` made a package for the App Store that nobody had audited.
    #[cfg(target_os = "macos")]
    #[test]
    fn nothing_is_signed_for_distribution_without_the_checks_of_ship() {
        let made = crate::ship::release_path_tests::Distribution::new(false, None);
        let path = |name: &str| made.dir.path().join(name);
        let exported = Command::new("/usr/bin/openssl")
            .args(["pkcs12", "-export", "-passout", "pass:throwaway", "-inkey"])
            .arg(path("key.pem"))
            .arg("-in")
            .arg(path("cert.pem"))
            .arg("-out")
            .arg(path("dist.p12"))
            .output()
            .unwrap();
        assert!(exported.status.success(), "{}", String::from_utf8_lossy(&exported.stderr));
        let profile = |name: &str, allows_debugger: &str| {
            let store = String::from_utf8(crate::signing::tests::profile("com.example.app", "")).unwrap();
            let text = store.replace("<key>get-task-allow</key><false/>", &format!("<key>get-task-allow</key><{allows_debugger}/>"));
            fs::write(path(name), text).unwrap();
        };
        profile("store.mobileprovision", "false");
        profile("development.mobileprovision", "true");
        let app = path("Payload/Demo.app");
        let deploy = |profile: &str, password: &str| {
            let args = ["--app", "--p12", "--profile"].into_iter().zip([app.clone(), path("dist.p12"), path(profile)]);
            let args: Vec<String> = args.flat_map(|(flag, value)| [flag.to_string(), value.display().to_string()]).collect();
            let mut opts = options(&[&["--sign-only", "--release"][..], &args.iter().map(String::as_str).collect::<Vec<_>>()].concat());
            opts.p12_password = Some(scion_core::Redacted::new(password.to_string()));
            opts
        };
        let decided = |profile: &str, password: &str| signs_for_distribution(&deploy(profile, password));
        assert_eq!(decided("store.mobileprovision", "throwaway"), Ok(true));
        assert_eq!(decided("development.mobileprovision", "throwaway"), Ok(false));
        // What cannot be read is not taken for a development certificate, and nothing is signed with it.
        let before = fs::read(app.join("demo")).unwrap();
        for (profile, password) in [("store.mobileprovision", "wrong"), ("absent.mobileprovision", "throwaway")] {
            assert!(decided(profile, password).is_err(), "{profile}");
            assert!(run_deploy_ios(&deploy(profile, password)).is_err(), "{profile}");
        }
        assert_eq!(run_deploy_ios(&deploy("store.mobileprovision", "throwaway")).unwrap_err(), FOR_DISTRIBUTION);
        assert_eq!(fs::read(app.join("demo")).unwrap(), before);
    }

    #[test]
    fn a_virtual_target_is_refused_first_whatever_else_is_asked() {
        for args in [
            &["--target", "vphone", "--package", "x"][..],
            &["--target", "vphone", "--app", "/nowhere/X.app"],
            &["--udid", "vphone:127.0.0.1:1339", "--no-install", "--launch"],
            &["--target", "virtual", "--sign-only", "--app", "/nowhere/X.app"],
        ] {
            for host in ["macos", "windows", "linux"] {
                let stopped = require_possible(host, &options(args)).unwrap_err();
                assert_eq!(stopped.state, "blocked", "{host}: {args:?}");
                assert!(stopped.error.contains(VIRTUAL_IOS_NOT_AUTHORIZED), "{host}: {stopped}");
            }
        }
    }

    #[test]
    fn a_build_never_targets_an_ios_older_than_the_runtime_and_its_plist_says_the_same() {
        assert_eq!(deployment_target(None, None).as_deref(), Ok(MIN_IOS_VERSION));
        assert_eq!(deployment_target(Some(" "), Some("")).as_deref(), Ok(MIN_IOS_VERSION));
        assert_eq!(deployment_target(None, Some("17.0")).as_deref(), Ok("17.0"));
        assert_eq!(deployment_target(Some("18.0"), Some("17.0")).as_deref(), Ok("18.0"));
        assert!(deployment_target(Some("14.9"), None).unwrap_err().contains(MIN_IOS_VERSION));
        assert!(deployment_target(None, Some("latest")).is_err());

        let minimum = |plist: &str, target: &str| {
            let env = [(DEPLOYMENT_TARGET_ENV.to_string(), target.to_string())];
            let xml = with_minimum_os(plist, &env).unwrap();
            let info = Value::from_reader_xml(xml.as_bytes()).unwrap();
            info.as_dictionary().unwrap()["MinimumOSVersion"].as_string().unwrap().to_string()
        };
        let plist = |body: &str| format!("<plist version=\"1.0\"><dict>{body}</dict></plist>");
        assert_eq!(minimum(&plist(""), "17.0"), "17.0");
        let asks = plist("<key>MinimumOSVersion</key><string>16.4</string>");
        assert_eq!(minimum(&asks, "17.0"), "17.0");
        assert_eq!(minimum(&asks, "15.0"), "16.4");
    }

    #[test]
    fn dev_host_release_deploy_is_refused_but_debug_and_non_dev_host_pass() {
        let dev_host = crate::scion_toml::ScionToml::parse("[dev_host]\ndev_host = true\nallow_wasmi_binaries = [\"scion-go\"]\n");
        // --release on a dev-host package is refused with an actionable message.
        let err = dev_host_release_conflict(&dev_host, true).expect("should refuse");
        assert!(err.contains("2.5.2") && err.contains("ios-deploy"));
        // A non-release (debug / ios-deploy) deploy of the same package is allowed.
        assert!(dev_host_release_conflict(&dev_host, false).is_none());
        // A normal App Store ship app (no dev_host) may still --release.
        let ship = crate::scion_toml::ScionToml::parse("[ios]\nteam_id = \"ABC\"\n");
        assert!(!is_dev_host(&ship));
        assert!(dev_host_release_conflict(&ship, true).is_none());
    }

    #[test]
    fn humanize_app_name_title_cases_each_word() {
        assert_eq!(humanize_app_name("scion-go"), "Scion Go");
        assert_eq!(humanize_app_name("scion_remote"), "Scion Remote");
        assert_eq!(humanize_app_name("hello-lippie"), "Hello Lippie");
        assert_eq!(humanize_app_name("app"), "App");
        // Empty / separator-only segments are dropped, not turned into blank words.
        assert_eq!(humanize_app_name("scion--go"), "Scion Go");
    }

    #[test]
    fn push_warning_triggers_only_when_push_is_enabled() {
        let with_push = crate::scion_toml::ScionToml::parse("[sdk]\nenabled = [\"camera\", \"push\"]\n");
        assert!(push_enabled(&with_push));
        let without = crate::scion_toml::ScionToml::parse("[sdk]\nenabled = [\"camera\", \"haptics\"]\n");
        assert!(!push_enabled(&without));
        let none = crate::scion_toml::ScionToml::parse("[ios]\nteam_id = \"ABC\"\n");
        assert!(!push_enabled(&none));
    }

    #[test]
    fn parses_deploy_ios_flags_cleanly() {
        let args: Vec<String> = [
            "--ios",
            "--app",
            "/tmp/Demo.app",
            "--p12",
            "/tmp/dev.p12",
            "--profile",
            "/tmp/dev.mobileprovision",
            "--bundle-id",
            "com.example.demo",
            "--udid",
            "00008020-1234",
            "--release",
            "--phonycode",
            "--min-ios",
            "17.0",
            "--out",
            "/tmp/Demo.ipa",
            "--launch",
            "--logs",
            "--timeout",
            "15",
            "--stop-on",
            "SCION_FRAMES",
            "--env",
            "SCION_BENCH=theme_rebuild",
            "--arg",
            "-SCION_BENCH",
            "--json",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();

        let opts = parse_deploy_args(&args).expect("parse deploy args");
        assert_eq!(opts.app_path, Some(PathBuf::from("/tmp/Demo.app")));
        assert_eq!(opts.p12_path, Some(PathBuf::from("/tmp/dev.p12")));
        let password = ["--p12-password".to_string(), "hunter2".to_string()];
        let refused = parse_deploy_args(&password).expect_err("a password on the command line");
        assert!(refused.contains("SCION_IOS_P12_PASSWORD") && !refused.contains("hunter2"), "{refused}");
        assert_eq!(opts.profile_path, Some(PathBuf::from("/tmp/dev.mobileprovision")));
        assert_eq!(opts.bundle_id.as_deref(), Some("com.example.demo"));
        assert_eq!(opts.udid.as_deref(), Some("00008020-1234"));
        assert_eq!(opts.target_selector(), Some("00008020-1234"));
        assert!(opts.release);
        assert!(opts.phonycode);
        assert_eq!(opts.min_ios.as_deref(), Some("17.0"));
        assert_eq!(opts.out_ipa, Some(PathBuf::from("/tmp/Demo.ipa")));
        assert!(opts.launch);
        assert!(opts.logs);
        assert_eq!(opts.timeout_secs, Some(15));
        assert_eq!(opts.stop_on.as_deref(), Some("SCION_FRAMES"));
        assert_eq!(
            opts.launch_env,
            vec![("SCION_BENCH".to_string(), "theme_rebuild".to_string())]
        );
        assert_eq!(opts.launch_args, vec!["-SCION_BENCH".to_string()]);
        assert!(opts.json);
    }

    #[test]
    fn target_flag_overrides_legacy_udid_and_rejects_unknown_flag() {
        let args: Vec<String> = ["--ios", "--target", "sim"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let opts = parse_deploy_args(&args).expect("parse target flag");
        assert_eq!(opts.target_selector(), Some("sim"));

        let bad = vec!["--ios".to_string(), "--bogus".to_string()];
        assert!(parse_deploy_args(&bad).is_err());
    }

    #[test]
    fn formats_multi_provider_targets_table_and_json() {
        let targets = vec![
            IosTarget {
                id: "00008020-DEV-PHONE".to_string(),
                name: "Dev-iPhone".to_string(),
                kind: IosTargetKind::PhysicalUsb,
                ios_version: "18.3".to_string(),
                product_type: "iPhone11,8".to_string(),
                state: "connected".to_string(),
                transport_endpoint: "usb".to_string(),
                capabilities: IosTargetCapabilities {
                    needs_p12_signing: true,
                    supports_screenshots: false,
                    supports_logs: true,
                    foldable: false,
                },
            },
            IosTarget {
                id: "SIM-16-PRO".to_string(),
                name: "Scion-iPhone16Pro".to_string(),
                kind: IosTargetKind::XcodeSimulator,
                ios_version: "18.2".to_string(),
                product_type: "iPhone16Pro".to_string(),
                state: "Shutdown".to_string(),
                transport_endpoint: "simctl".to_string(),
                capabilities: IosTargetCapabilities {
                    needs_p12_signing: false,
                    supports_screenshots: true,
                    supports_logs: true,
                    foldable: false,
                },
            },
            IosTarget {
                id: "vphone-127-0-0-1-1339".to_string(),
                name: "iPhone Duo (vphone)".to_string(),
                kind: IosTargetKind::VPhone,
                ios_version: "18.4".to_string(),
                product_type: "iPhoneDuo".to_string(),
                state: "booted".to_string(),
                transport_endpoint: "tcp://127.0.0.1:1339".to_string(),
                capabilities: IosTargetCapabilities {
                    needs_p12_signing: false,
                    supports_screenshots: true,
                    supports_logs: true,
                    foldable: true,
                },
            },
        ];

        let table = format_targets_table(&targets);
        assert!(table.contains("KIND"));
        assert!(table.contains("usb"));
        assert!(table.contains("sim"));
        assert!(table.contains("vphone"));
        assert!(table.contains("Dev-iPhone"));
        assert!(table.contains("iPhone Duo (vphone)"));

        let json_str = format_targets_json(&targets).expect("json");
        let parsed: serde_json::Value = serde_json::from_str(&json_str).expect("parse json");
        assert_eq!(parsed.as_array().expect("array").len(), 3);
        assert_eq!(parsed[2]["capabilities"]["foldable"], true);
    }

    #[test]
    fn release_guardrail_rejects_adhoc_signing_and_any_virtual_target() {
        let vphone_target = IosTarget {
            id: "vphone:tcp".to_string(),
            name: "vphone".to_string(),
            kind: IosTargetKind::VPhone,
            ios_version: "18.4".to_string(),
            product_type: "iPhone16".to_string(),
            state: "ready".to_string(),
            transport_endpoint: "tcp:127.0.0.1:1339".to_string(),
            capabilities: IosTargetCapabilities {
                needs_p12_signing: false,
                supports_screenshots: true,
                supports_logs: true,
                foldable: false,
            },
        };
        let usb_target = IosTarget {
            id: "00008020-DEV-PHONE".to_string(),
            name: "Dev-iPhone".to_string(),
            kind: IosTargetKind::PhysicalUsb,
            ios_version: "18.3".to_string(),
            product_type: "iPhone11,8".to_string(),
            state: "connected".to_string(),
            transport_endpoint: "usbmuxd:usb".to_string(),
            capabilities: IosTargetCapabilities {
                needs_p12_signing: true,
                supports_screenshots: false,
                supports_logs: true,
                foldable: false,
            },
        };

        let mut opts = parse_deploy_args(&["--ios".to_string(), "--release".to_string()])
            .expect("parse release");
        opts.p12_path = None;
        opts.profile_path = None;

        // A virtual target is always rejected, also with --p12 or --no-sign.
        assert!(resolve_deploy_signing_policy(Some(&vphone_target), &opts).is_err());
        opts.p12_path = Some(PathBuf::from("/tmp/dev.p12"));
        opts.profile_path = Some(PathBuf::from("/tmp/dev.mobileprovision"));
        assert!(resolve_deploy_signing_policy(Some(&vphone_target), &opts).is_err());

        opts.no_sign = true;
        assert!(resolve_deploy_signing_policy(Some(&vphone_target), &opts).is_err());
        opts.release = false;
        assert!(resolve_deploy_signing_policy(Some(&vphone_target), &opts).is_err());
        opts.release = true;

        // Release on physical device requires both p12 and profile.
        opts.no_sign = false;
        opts.p12_path = None;
        assert!(resolve_deploy_signing_policy(Some(&usb_target), &opts).is_err());

        opts.p12_path = Some(PathBuf::from("/tmp/dev.p12"));
        assert_eq!(
            resolve_deploy_signing_policy(Some(&usb_target), &opts).expect("valid"),
            Some(SigningPolicy::DeveloperP12)
        );
    }
}
