//! Pure-Rust iOS target discovery, Phonycode cross-build, signing, installation, launch,
//! screenshots, and log streaming (`scion devices --ios`, `scion deploy --ios`,
//! `scion run --ios --device`, `scion phonycode ...`) powered by `scion-ios-deploy`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use plist::Value;
use scion_ios_deploy::{
    DEPLOYMENT_TARGET_ENV, IosTarget, IosTargetKind, IosTargetProvider, LaunchOptions,
    PhonycodeToolchainStatus, ProviderDiscoveryStatus, SignOptions, SigningPolicy, UsbmuxdProvider,
    VPhoneProvider, XcodeSimProvider, check_release_252_compliance, default_phonycode_cache_dir,
    default_sdks_config_path, detect_phonycode_toolchain, discover_all_targets, install_profile,
    materialize_shims, package_app_to_ipa, parse_env_pair, phonycode_build_env,
    resolve_deployment_target, resolve_p12_password, select_target, should_use_phonycode,
    sign_app_bundle, sign_app_bundle_adhoc, stream_stdio, validate_signing_policy,
};
use serde::Serialize;

/// Environment variable for the default PKCS#12 signing identity path.
pub const P12_PATH_ENV: &str = "SCION_IOS_P12";
/// Environment variable for the default `.mobileprovision` path.
pub const PROFILE_PATH_ENV: &str = "SCION_IOS_PROFILE";

/// Parsed options for `scion deploy --ios` / `scion run --ios --device` / `scion phonycode run`.
#[derive(Clone, Debug)]
pub struct IosDeployCliOptions {
    /// Path to an existing `.app` bundle or `.ipa` archive. When `None`, builds `package`.
    pub app_path: Option<PathBuf>,
    /// Cargo package to build when `app_path` is omitted.
    pub package: Option<String>,
    /// Additional Cargo `--features` when building from source.
    pub features: Option<String>,
    /// Path to `.p12` signing identity (optional for dev simulator / `vphone` ad-hoc deploys).
    pub p12_path: Option<PathBuf>,
    /// Explicit `.p12` password override (otherwise reads `SCION_IOS_P12_PASSWORD`).
    pub p12_password: Option<String>,
    /// Path to `.mobileprovision` profile.
    pub profile_path: Option<PathBuf>,
    /// Optional explicit `CFBundleIdentifier` override.
    pub bundle_id: Option<String>,
    /// Legacy alias for `--target` (physical iOS device UDID).
    pub udid: Option<String>,
    /// Unified target selector (`id`, `name`, or kind: `usb`, `wifi`, `sim`, `vphone`).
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
    /// Selected target kind label (`usb`, `wifi`, `sim`, `vphone`), if a target was resolved.
    pub target_kind: Option<String>,
    /// Signing mode applied (`"p12"`, `"ad-hoc"`, or `"none"`).
    pub signing_mode: String,
    /// Whether signing ran.
    pub signed: bool,
    /// Whether installation ran.
    pub installed: bool,
    /// Launched PID (if `--launch` was requested).
    pub pid: Option<u64>,
    /// Launch transport used (e.g. `"core_device.appservice"`, `"dvt.processcontrol"`, `"simctl"`, `"vphoned"`).
    pub launch_method: Option<String>,
}

/// Structured report combining Phonycode toolchain status and live iOS target discovery.
#[derive(Clone, Debug, Serialize)]
pub struct IosDoctorReport {
    /// `true` when the Phonycode cross-build toolchain is ready or Xcode is available on macOS.
    pub ok: bool,
    /// Host OS (`macos`, `linux`, `windows`).
    pub host_os: String,
    /// Phonycode SDK + `clang` + `lld` + `aarch64-apple-ios` target readiness.
    pub toolchain: PhonycodeToolchainStatus,
    /// Discovered iOS targets across all providers (`usb`, `wifi`, `sim`, `vphone`).
    pub targets: Vec<IosTarget>,
    /// Per-provider discovery statuses (errors are non-fatal diagnostics).
    pub providers: Vec<ProviderDiscoveryStatus>,
}

/// Structured discovery payload for MCP and JSON consumers.
#[derive(Clone, Debug, Serialize)]
pub struct IosDevicesPayload {
    /// Aggregated targets across `usbmuxd`, `simctl`, and `vphone`.
    pub targets: Vec<IosTarget>,
    /// Per-provider discovery statuses.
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
        return "No iOS targets discovered (checked usbmuxd, simctl, and vphone).".to_string();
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

/// Discovers all iOS targets across `usbmuxd`, `simctl`, and `vphone` synchronously.
pub fn discover_ios_targets_payload() -> Result<IosDevicesPayload, String> {
    let (targets, providers) = block_on(discover_all_targets())?;
    Ok(IosDevicesPayload { targets, providers })
}

/// Collects the combined Phonycode toolchain and iOS target discovery doctor report.
pub fn collect_ios_doctor_report() -> Result<IosDoctorReport, String> {
    let toolchain = detect_phonycode_toolchain(&default_sdks_config_path());
    let (targets, providers) = block_on(discover_all_targets())?;
    Ok(IosDoctorReport {
        ok: toolchain.ready,
        host_os: std::env::consts::OS.to_string(),
        toolchain,
        targets,
        providers,
    })
}

/// Runs `scion devices --ios [--json]` across `usbmuxd`, `simctl`, and `vphone`.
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
            "--p12-password" => {
                opts.p12_password = Some(next_val(args, &mut i, flag)?.to_string());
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
/// (e.g. `--release` targeting `vphone` or missing `.p12` + `.mobileprovision`).
pub fn resolve_deploy_signing_policy(
    target: Option<&IosTarget>,
    opts: &IosDeployCliOptions,
) -> Result<Option<SigningPolicy>, String> {
    if opts.no_sign {
        if opts.release
            && target.is_some_and(|t| t.kind == IosTargetKind::VPhone)
        {
            return Err(
                "--release signing/deploy is not permitted for `vphone` targets: production \
                 releases must be signed with an official Apple Developer `.p12` + \
                 `.mobileprovision` for physical iOS hardware or App Store distribution."
                    .to_string(),
            );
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

/// Executes `scion deploy --ios`: resolves the target across `usbmuxd`/`simctl`/`vphone`,
/// optionally builds (via Xcode or Phonycode), enforces signing/2.5.2 policy, signs, packages
/// `.ipa` when `--out` is given, installs, launches, and streams logs purely in Rust.
/// Whether the project's `scion.toml` enables the `push` SDK module (`[sdk] enabled = [... "push"]`).
fn push_enabled_in_project() -> bool {
    std::env::current_dir()
        .ok()
        .and_then(|dir| crate::scion_toml::ScionToml::load(&dir).ok())
        .map(|toml| push_enabled(&toml))
        .unwrap_or(false)
}

/// Whether a parsed `scion.toml` enables the `push` SDK module.
fn push_enabled(toml: &crate::scion_toml::ScionToml) -> bool {
    toml.list("sdk.enabled").iter().any(|m| m == "push")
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
    let cwd = std::env::current_dir().ok()?;
    if let Some(pkg) = package {
        for root in [cwd.join("apps").join(pkg), cwd.join(pkg)] {
            if let Ok(toml) = crate::scion_toml::ScionToml::load(&root) {
                return Some(toml);
            }
        }
    }
    crate::scion_toml::ScionToml::load(&cwd).ok()
}

/// Executes `scion deploy --ios`: resolves the target, signs (or ad-hoc signs) the bundle, warns
/// when a push-enabled app is deployed unsigned, installs, optionally launches, and streams logs.
pub fn run_deploy_ios(opts: &IosDeployCliOptions) -> Result<DeploySummary, String> {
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
        && artifact.is_dir()
    {
        if opts.release && opts.no_sign {
            // Even with `--no-sign`, never bypass App Store Guideline 2.5.2 on `--release`.
            check_release_252_compliance(artifact).map_err(|e| e.to_string())?;
        }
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
                let p12_password = resolve_p12_password(opts.p12_password.as_deref())
                    .map_err(|e| e.to_string())?;

                let report = sign_app_bundle(&SignOptions {
                    app_path: artifact.clone(),
                    p12_path: p12_path.clone(),
                    p12_password,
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
        block_on(async {
            match target.kind {
                IosTargetKind::PhysicalUsb | IosTargetKind::PhysicalWifi => {
                    UsbmuxdProvider.install(&target, artifact, progress_cb).await
                }
                IosTargetKind::XcodeSimulator => {
                    XcodeSimProvider
                        .install(&target, artifact, progress_cb)
                        .await
                }
                IosTargetKind::VPhone => {
                    VPhoneProvider::from_env()
                        .install(&target, artifact, progress_cb)
                        .await
                }
            }
        })?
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
        let launched = block_on(async {
            match target.kind {
                IosTargetKind::PhysicalUsb | IosTargetKind::PhysicalWifi => {
                    UsbmuxdProvider.launch(&target, &launch_opts).await
                }
                IosTargetKind::XcodeSimulator => {
                    XcodeSimProvider.launch(&target, &launch_opts).await
                }
                IosTargetKind::VPhone => {
                    VPhoneProvider::from_env()
                        .launch(&target, &launch_opts)
                        .await
                }
            }
        })?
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
    block_on(async {
        match target.kind {
            IosTargetKind::PhysicalUsb | IosTargetKind::PhysicalWifi => {
                UsbmuxdProvider
                    .stream_logs(target, bundle_id, pid, max_dur, cb)
                    .await
            }
            IosTargetKind::XcodeSimulator => {
                XcodeSimProvider
                    .stream_logs(target, bundle_id, pid, max_dur, cb)
                    .await
            }
            IosTargetKind::VPhone => {
                VPhoneProvider::from_env()
                    .stream_logs(target, bundle_id, pid, max_dur, cb)
                    .await
            }
        }
    })?
    .map_err(|e| e.to_string())
}

/// Captures a screenshot from the selected iOS target (`vphone`, `sim`, etc.) to `out_path`.
pub fn run_screenshot_ios(
    target_selector: Option<&str>,
    out_path: &Path,
) -> Result<(IosTarget, PathBuf), String> {
    let (targets, _) = block_on(discover_all_targets())?;
    let target = select_target(&targets, target_selector)
        .map_err(|e| e.to_string())?
        .clone();
    let path = block_on(async {
        match target.kind {
            IosTargetKind::PhysicalUsb | IosTargetKind::PhysicalWifi => {
                UsbmuxdProvider.screenshot(&target, out_path).await
            }
            IosTargetKind::XcodeSimulator => {
                XcodeSimProvider.screenshot(&target, out_path).await
            }
            IosTargetKind::VPhone => {
                VPhoneProvider::from_env()
                    .screenshot(&target, out_path)
                    .await
            }
        }
    })?
    .map_err(|e| e.to_string())?;
    Ok((target, path))
}

/// Executes `scion run --ios --device [...]` or `scion run --ios --target <sel> [...]`:
/// - Routes through pure-Rust `scion-ios-deploy` when `--p12` / `SCION_IOS_P12`, `--target`,
///   `--phonycode`, or a non-macOS host is active.
/// - Otherwise falls back cleanly to `xcrun devicectl` on macOS.
pub fn run_ios_device(args: &[String]) -> Result<(), String> {
    let mut opts = parse_deploy_args(args)?;
    opts.launch = true;

    let explicit_virtual_target = opts
        .target_selector()
        .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "vphone" | "sim" | "simulator"));

    if opts.p12_path.is_some()
        || opts.phonycode
        || explicit_virtual_target
        || !cfg!(target_os = "macos")
    {
        run_deploy_ios(&opts)?;
        return Ok(());
    }

    // On macOS without `--p12`, check if `--target` matches a discovered non-physical target
    // (like a booted `vphone` or simulator) before falling back to `xcrun devicectl`.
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
            "no physical iOS device found via `xcrun devicectl` (or pass --p12 + --profile or --target vphone)"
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

fn first_devicectl_device() -> Option<String> {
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
/// (non-macOS host, `--phonycode`, or `SCION_IOS_PHONYCODE=1`).
///
/// Always resolves `IPHONEOS_DEPLOYMENT_TARGET` cleanly: explicit `min_ios` (`--min-ios`) >
/// `IPHONEOS_DEPLOYMENT_TARGET` env var > `"16.0"` (capped at SDK version only if SDK < 16.0).
pub fn prepare_phonycode_env(
    force_phonycode: bool,
    min_ios: Option<&str>,
) -> Result<Vec<(String, String)>, String> {
    if !should_use_phonycode(force_phonycode) {
        let deployment = resolve_deployment_target("16.0", min_ios);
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
    sdk.deployment_target = resolve_deployment_target(&sdk.version, min_ios);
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

/// Builds a Rust binary for `aarch64-apple-ios` and packages it into a staged `.app` bundle
/// using Cargo's `--message-format=json` output (safe with the huacnlee cargo fork).
///
/// When `use_phonycode` is true (or on non-macOS hosts / `SCION_IOS_PHONYCODE=1`), automatically
/// injects `SDKROOT`, `IPHONEOS_DEPLOYMENT_TARGET`, `CARGO_TARGET_AARCH64_APPLE_IOS_LINKER`,
/// `CC_aarch64_apple_ios`, `CFLAGS_aarch64_apple_ios`, and the generated `xcrun` shim into `PATH`.
pub fn build_ios_app_bundle(
    package: Option<&str>,
    features: Option<&str>,
    release: bool,
    use_phonycode: bool,
    min_ios: Option<&str>,
) -> Result<PathBuf, String> {
    let build_env = prepare_phonycode_env(use_phonycode, min_ios)?;

    let mut cmd = Command::new("cargo");
    cmd.args([
        "build",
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
        // audit). Falls back to plain `dev` if an older workspace lacks the profile.
        cmd.arg("--profile=ios-deploy");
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

    let output = cmd
        .output()
        .map_err(|e| format!("failed to invoke cargo build for aarch64-apple-ios: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo build --target aarch64-apple-ios failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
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

    let plist_template = find_ios_shell_plist();
    let plist_xml = if let Some(template) = plist_template {
        let raw = fs::read_to_string(&template)
            .map_err(|e| format!("failed to read {}: {e}", template.display()))?;
        raw.replace("<string>scion-app</string>", &format!("<string>{exe_name}</string>"))
            .replace(
                "<string>ScionApp</string>",
                &format!("<string>{}</string>", humanize_app_name(exe_name)),
            )
    } else {
        default_ios_info_plist(exe_name)
    };
    fs::write(staging.join("Info.plist"), plist_xml)
        .map_err(|e| format!("failed to write Info.plist into {}: {e}", staging.display()))?;

    // Copy optional `assets/` directory if present in cwd so bundled icons/fonts ship inside `.app`.
    if let Ok(cwd) = std::env::current_dir() {
        let assets_src = cwd.join("assets");
        if assets_src.is_dir() {
            copy_dir_recursive(&assets_src, &staging.join("assets"))?;
        }
    }

    Ok(staging)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("read dir entry in {}: {e}", src.display()))?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if path.is_file() {
            fs::copy(&path, &target)
                .map_err(|e| format!("copy {} -> {}: {e}", path.display(), target.display()))?;
        }
    }
    Ok(())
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

fn default_ios_info_plist(executable: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleExecutable</key>
    <string>{executable}</string>
    <key>CFBundleIdentifier</key>
    <string>dev.scion.{executable}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>{executable}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>1.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSRequiresIPhoneOS</key>
    <true/>
    <key>MinimumOSVersion</key>
    <string>16.0</string>
    <key>UIDeviceFamily</key>
    <array><integer>1</integer><integer>2</integer></array>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_ios_deploy::IosTargetCapabilities;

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
            "--p12-password",
            "pw",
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
        assert_eq!(opts.p12_password.as_deref(), Some("pw"));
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
        let args: Vec<String> = ["--ios", "--target", "vphone"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let opts = parse_deploy_args(&args).expect("parse target flag");
        assert_eq!(opts.target_selector(), Some("vphone"));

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
    fn release_guardrail_rejects_vphone_and_adhoc_signing() {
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

        // Release on vphone is always rejected even with --p12 or --no-sign.
        assert!(resolve_deploy_signing_policy(Some(&vphone_target), &opts).is_err());
        opts.p12_path = Some(PathBuf::from("/tmp/dev.p12"));
        opts.profile_path = Some(PathBuf::from("/tmp/dev.mobileprovision"));
        assert!(resolve_deploy_signing_policy(Some(&vphone_target), &opts).is_err());

        opts.no_sign = true;
        assert!(resolve_deploy_signing_policy(Some(&vphone_target), &opts).is_err());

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
