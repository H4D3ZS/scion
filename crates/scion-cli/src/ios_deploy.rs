//! Pure-Rust iOS device discovery, signing, installation, launch, and log streaming
//! (`scion devices --ios`, `scion deploy --ios`, `scion run --ios --device`) powered by
//! `scion-ios-deploy`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use plist::Value;
use scion_ios_deploy::{
    LaunchOptions, P12_PASSWORD_ENV, SignOptions, install_app, install_profile, launch_app,
    list_devices, parse_env_pair, resolve_p12_password, sign_app_bundle, stream_logs, stream_stdio,
};
use serde::Serialize;

/// Environment variable for the default PKCS#12 signing identity path.
pub const P12_PATH_ENV: &str = "SCION_IOS_P12";
/// Environment variable for the default `.mobileprovision` path.
pub const PROFILE_PATH_ENV: &str = "SCION_IOS_PROFILE";

/// Parsed options for `scion deploy --ios` / `scion run --ios --device`.
#[derive(Clone, Debug)]
pub struct IosDeployCliOptions {
    /// Path to an existing `.app` bundle or `.ipa` archive. When `None`, builds `package`.
    pub app_path: Option<PathBuf>,
    /// Cargo package to build when `app_path` is omitted.
    pub package: Option<String>,
    /// Additional Cargo `--features` when building from source.
    pub features: Option<String>,
    /// Path to `.p12` signing identity (optional when `--no-sign` or `--no-install` is set).
    pub p12_path: Option<PathBuf>,
    /// Explicit `.p12` password override (otherwise reads `SCION_IOS_P12_PASSWORD`).
    pub p12_password: Option<String>,
    /// Path to `.mobileprovision` profile.
    pub profile_path: Option<PathBuf>,
    /// Optional explicit `CFBundleIdentifier` override.
    pub bundle_id: Option<String>,
    /// Target iOS device UDID (auto-selects when one device is attached).
    pub udid: Option<String>,
    /// Build/audit in `--release` mode (enforces App Store Guideline 2.5.2 check before signing).
    pub release: bool,
    /// Install the `.mobileprovision` profile on device via `misagent` before installing app.
    pub install_profile: bool,
    /// Sign the `.app` bundle in place and exit without installing or launching.
    pub sign_only: bool,
    /// Skip code signing (bundle or IPA is already signed).
    pub no_sign: bool,
    /// Skip installation (useful with `--launch` to run an already-installed bundle ID).
    pub no_install: bool,
    /// Launch the app on device after installing.
    pub launch: bool,
    /// Stream device logs (or attached app PTY stdio) after launch.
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

/// Summary printed by `scion deploy --ios`.
#[derive(Clone, Debug, Serialize)]
pub struct DeploySummary {
    /// Target bundle identifier.
    pub bundle_id: Option<String>,
    /// Path to the `.app` or `.ipa` deployed.
    pub artifact: Option<String>,
    /// Whether signing ran.
    pub signed: bool,
    /// Whether installation ran.
    pub installed: bool,
    /// Launched PID (if `--launch` was requested).
    pub pid: Option<u64>,
    /// Launch transport used (`"core_device.appservice"` or `"dvt.processcontrol"`).
    pub launch_method: Option<String>,
}

fn block_on<F: std::future::Future>(fut: F) -> Result<F::Output, String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to start async runtime: {e}"))?;
    Ok(rt.block_on(fut))
}

/// Runs `scion devices --ios [--json]` via `usbmuxd` (works on macOS, Linux, and Windows).
pub fn run_devices_ios(args: &[String]) -> Result<(), String> {
    let json = args.iter().any(|a| a == "--json");
    let devices = block_on(list_devices())?.map_err(|e| e.to_string())?;
    if json {
        let out = serde_json::to_string_pretty(&devices)
            .map_err(|e| format!("failed to serialize device list: {e}"))?;
        println!("{out}");
        return Ok(());
    }
    if devices.is_empty() {
        println!("No physical iOS devices connected via usbmuxd.");
        return Ok(());
    }
    println!(
        "{:<42} {:<20} {:<10} {:<14} TRANSPORT",
        "UDID", "NAME", "IOS", "PRODUCT"
    );
    for dev in &devices {
        println!(
            "{:<42} {:<20} {:<10} {:<14} {}",
            dev.udid, dev.name, dev.ios_version, dev.product_type, dev.connection_type
        );
    }
    Ok(())
}

/// Parses CLI arguments for `scion deploy --ios`.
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
        release: false,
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
                opts.udid = Some(next_val(args, &mut i, flag)?.to_string());
            }
            "--release" => opts.release = true,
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

/// Executes `scion deploy --ios`: optionally builds, signs via `apple-codesign`, installs via
/// AFC/`installation_proxy`, launches via CoreDevice/DVT, and streams logs/stdio purely in Rust.
pub fn run_deploy_ios(opts: &IosDeployCliOptions) -> Result<DeploySummary, String> {
    let need_artifact = opts.sign_only || !opts.no_install;
    let artifact_path = if need_artifact {
        match &opts.app_path {
            Some(path) => Some(path.clone()),
            None => Some(build_ios_app_bundle(
                opts.package.as_deref(),
                opts.features.as_deref(),
                opts.release,
            )?),
        }
    } else {
        opts.app_path.clone()
    };

    let mut signed = false;
    let mut bundle_id = opts.bundle_id.clone();

    if !opts.no_sign
        && let Some(ref artifact) = artifact_path
        && artifact.is_dir()
    {
        let p12_path = opts.p12_path.as_ref().ok_or_else(|| {
            format!("missing --p12 <path> (or set {P12_PATH_ENV}) to sign {}", artifact.display())
        })?;
        let profile_path = opts.profile_path.as_ref().ok_or_else(|| {
            format!(
                "missing --profile <path> (or set {PROFILE_PATH_ENV}) to sign {}",
                artifact.display()
            )
        })?;
        let p12_password =
            resolve_p12_password(opts.p12_password.as_deref()).map_err(|e| e.to_string())?;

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

    if bundle_id.is_none()
        && let Some(ref artifact) = artifact_path
        && artifact.is_dir()
    {
        bundle_id = read_bundle_id(artifact);
    }

    if opts.sign_only {
        let summary = DeploySummary {
            bundle_id,
            artifact: artifact_path.map(|p| p.display().to_string()),
            signed,
            installed: false,
            pid: None,
            launch_method: None,
        };
        emit_summary(&summary, opts.json)?;
        return Ok(summary);
    }

    if opts.install_profile
        && let Some(ref profile_path) = opts.profile_path
    {
        let bytes = fs::read(profile_path).map_err(|e| {
            format!(
                "failed to read provisioning profile {}: {e}",
                profile_path.display()
            )
        })?;
        block_on(install_profile(opts.udid.as_deref(), bytes))?.map_err(|e| e.to_string())?;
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
        block_on(install_app(opts.udid.as_deref(), artifact, move |pct| {
            if !quiet {
                eprintln!("[scion deploy] installing... {pct}%");
            }
        }))?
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
        let launched =
            block_on(launch_app(opts.udid.as_deref(), &launch_opts))?.map_err(|e| e.to_string())?;
        pid = Some(launched.pid);
        launch_method = Some(launched.method.clone());
        if !opts.json {
            eprintln!(
                "[scion deploy] launched '{}' (pid {}, via {})",
                target_bundle, launched.pid, launched.method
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
                block_on(stream_logs(
                    opts.udid.as_deref(),
                    Some(target_bundle.as_str()),
                    target_pid,
                    max_dur,
                    move |line| {
                        println!("{line}");
                        if let Some(ref marker) = stop_on
                            && line.contains(marker.as_str())
                        {
                            return false;
                        }
                        true
                    },
                ))?
                .map_err(|e| e.to_string())?;
            }
        }
    } else if opts.logs {
        let max_dur = opts.timeout_secs.map(Duration::from_secs);
        let stop_on = opts.stop_on.clone();
        block_on(stream_logs(
            opts.udid.as_deref(),
            bundle_id.as_deref(),
            None,
            max_dur,
            move |line| {
                println!("{line}");
                if let Some(ref marker) = stop_on
                    && line.contains(marker.as_str())
                {
                    return false;
                }
                true
            },
        ))?
        .map_err(|e| e.to_string())?;
    }

    let summary = DeploySummary {
        bundle_id,
        artifact: artifact_path.map(|p| p.display().to_string()),
        signed,
        installed,
        pid,
        launch_method,
    };
    emit_summary(&summary, opts.json)?;
    Ok(summary)
}

/// Executes `scion run --ios --device [...]`:
/// - Uses pure-Rust `scion-ios-deploy` when `--p12` or `SCION_IOS_P12` is configured.
/// - Otherwise falls back cleanly to `xcrun devicectl` on macOS.
pub fn run_ios_device(args: &[String]) -> Result<(), String> {
    let mut opts = parse_deploy_args(args)?;
    opts.launch = true;

    if opts.p12_path.is_some() {
        run_deploy_ios(&opts)?;
        return Ok(());
    }

    if !cfg!(target_os = "macos") {
        return Err(format!(
            "`scion run --ios --device` on non-macOS hosts requires pure-Rust signing: \
             pass --p12 <path> --profile <path> (or set {P12_PATH_ENV}, {P12_PASSWORD_ENV}, {PROFILE_PATH_ENV})."
        ));
    }

    // Fallback on macOS: build .app bundle and deploy via `xcrun devicectl`.
    let app = match &opts.app_path {
        Some(p) => p.clone(),
        None => build_ios_app_bundle(
            opts.package.as_deref(),
            opts.features.as_deref(),
            opts.release,
        )?,
    };
    let udid = opts
        .udid
        .clone()
        .or_else(first_devicectl_device)
        .ok_or_else(|| {
            "no physical iOS device found via `xcrun devicectl` (or pass --p12 + --profile for pure-Rust deploy)"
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

/// Builds a Rust binary for `aarch64-apple-ios` and packages it into a staged `.app` bundle
/// using Cargo's `--message-format=json` output (safe with the huacnlee cargo fork).
fn build_ios_app_bundle(
    package: Option<&str>,
    features: Option<&str>,
    release: bool,
) -> Result<PathBuf, String> {
    let mut cmd = Command::new("cargo");
    cmd.args([
        "build",
        "--target",
        "aarch64-apple-ios",
        "--message-format=json",
    ]);
    if release {
        cmd.arg("--release");
    }
    if let Some(pkg) = package {
        cmd.args(["-p", pkg, "--bin", pkg]);
    }
    if let Some(feats) = features {
        cmd.args(["--features", feats]);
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
    } else {
        default_ios_info_plist(exe_name)
    };
    fs::write(staging.join("Info.plist"), plist_xml)
        .map_err(|e| format!("failed to write Info.plist into {}: {e}", staging.display()))?;

    Ok(staging)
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
        assert!(opts.release);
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
    fn rejects_unknown_deploy_flag() {
        let args = vec!["--ios".to_string(), "--bogus".to_string()];
        assert!(parse_deploy_args(&args).is_err());
    }
}
