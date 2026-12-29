//! `scion phonycode <doctor|devices|build|run|screenshot>` — Xcode-free cross-platform iOS
//! developer surface powered by `scion-ios-deploy` (`apple-codesign`, `idevice`, and `clang`/`lld`
//! against an `iPhoneOS.sdk`). A build is for an Apple computer.
//!
//! A command that did not do what it was asked for says which state it ended in (*failed*,
//! *unsupported*, *not executed*, *blocked* or *inconclusive*) and exits with a failure.

use std::path::{Path, PathBuf};

use scion_ios_deploy::{
    PhonycodeToolchainStatus, default_sdks_config_path, detect_phonycode_toolchain, import_ios_sdk,
    should_use_phonycode,
};
use serde::Serialize;

use crate::ios_deploy::{
    IosDoctorReport, NotPassed, collect_ios_doctor_report, parse_deploy_args, require_apple_host,
    require_possible, resolve_deploy_signing_policy, run_deploy_ios, run_devices_ios, run_screenshot_ios,
    toolchain_verdict,
};

/// Result emitted by `scion phonycode screenshot --json`.
#[derive(Clone, Debug, Serialize)]
pub struct ScreenshotResult {
    /// `true` when the screenshot file was written.
    pub ok: bool,
    /// Target identifier that captured the screenshot.
    pub target_id: String,
    /// Target kind (`sim`, `usb`, `wifi`).
    pub target_kind: String,
    /// Output image path on disk.
    pub path: String,
}

/// Entry point for `scion phonycode <doctor|devices|build|run|screenshot>`.
pub fn run(args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first().map(String::as_str) else {
        print_help();
        return Ok(());
    };
    if matches!(sub, "-h" | "--help" | "help") {
        print_help();
        return Ok(());
    }
    let rest = &args[1..];
    match sub {
        "doctor" => run_doctor(rest),
        "devices" => run_devices_ios(rest),
        "build" => run_build(rest),
        "run" => run_run(rest),
        "screenshot" => run_screenshot(rest),
        other => Err(format!(
            "unknown `scion phonycode` subcommand '{other}' (expected doctor|devices|build|run|screenshot)"
        )),
    }
}

fn print_help() {
    println!(
        r#"scion phonycode — Xcode-free iOS build, signing & target driver

USAGE:
    scion phonycode <SUBCOMMAND> [OPTIONS]

SUBCOMMANDS:
    doctor [--json]
        Verify the iPhoneOS.sdk, aarch64-apple-ios target, clang/lld, and active usbmuxd /
        simctl target providers. Fails when a build could not run here, and says why.
    devices [--json]
        List all discovered iOS targets (usb, wifi, sim).
    build --package <pkg> [--release] [--out <ipa>] [--p12 <path> --profile <path>]
          [--bundle-id <id>] [--features <csv>] [--min-ios <ver>] [--phonycode] [--json]
        Cross-compile aarch64-apple-ios, sign (.p12 for --release, ad-hoc for dev),
        and package an .ipa archive. On a Mac only; `--app <bundle.app>` skips the compile.
    run --package <pkg> [--target <id|usb|sim>] [--release] [--logs]
        [--timeout <secs>] [--p12 <path> --profile <path>] [--bundle-id <id>]
        [--min-ios <ver>] [--phonycode] [--json]
        Build, sign, install, launch, and optionally stream logs on the chosen iOS target.
    screenshot --target <id|sim> --out <png|jpg> [--json]
        Capture a screenshot from a running Simulator.

A virtual iPhone is blocked on every host while its licence question is under legal review:
nothing looks for one, and --target vphone is refused.
"#
    );
}

/// Runs `scion phonycode doctor [--json]`.
///
/// # Errors
/// When a build could not run on this computer, with what is missing and how to get it.
pub fn run_doctor(args: &[String]) -> Result<(), String> {
    let report = collect_ios_doctor_report()?;
    if args.iter().any(|a| a == "--json") {
        let out = serde_json::to_string_pretty(&report)
            .map_err(|e| format!("failed to serialize doctor report: {e}"))?;
        println!("{out}");
    } else {
        print_doctor(&report);
    }
    if report.ok { Ok(()) } else { Err(format!("{}: {}", report.state, report.toolchain.diagnostics.join("; "))) }
}

/// Runs `scion sdk import-ios <path> [--json]` on `host`.
///
/// # Errors
/// *Blocked* off a Mac, before the path is looked at, and when it holds no complete SDK.
pub fn run_import_ios(host: &str, args: &[String]) -> Result<(), String> {
    let as_json = args.iter().any(|a| a == "--json");
    let refuse = |state: &'static str, error: String| {
        if as_json {
            eprintln!("{}", serde_json::json!({ "ok": false, "state": state, "error": error }));
        }
        format!("{state}: {error}")
    };
    require_apple_host(host).map_err(|stopped| refuse(stopped.state, stopped.error))?;
    let Some(path) = args.iter().find(|a| !a.starts_with('-')) else {
        return Err("usage: scion sdk import-ios <path-to-iPhoneOS.sdk> [--json]".to_string());
    };
    let config_path = default_sdks_config_path();
    let sdk = import_ios_sdk(Path::new(path), &config_path).map_err(|e| refuse("failed", e.to_string()))?;
    let toolchain = detect_phonycode_toolchain(&config_path);
    if as_json {
        let imported = serde_json::json!({
            "ok": true,
            "config_path": config_path.display().to_string(),
            "sdk": sdk,
            "toolchain": toolchain,
        });
        println!("{}", serde_json::to_string_pretty(&imported).unwrap_or_default());
        return Ok(());
    }
    println!(
        "Imported iPhoneOS SDK {} (deployment target >= {}) -> {}",
        sdk.version,
        sdk.deployment_target,
        config_path.display()
    );
    println!("  SDK path: {}", sdk.path.display());
    if toolchain.diagnostics.is_empty() {
        println!("  Phonycode cross-build toolchain: READY");
    } else {
        println!("  Remaining host setup:");
        for diag in &toolchain.diagnostics {
            println!("    - {diag}");
        }
    }
    Ok(())
}

/// Runs `scion sdk ios-status [--json]`.
///
/// # Errors
/// When the toolchain it shows could not build here. It exited 0 whatever it showed.
pub fn run_ios_status(args: &[String]) -> Result<(), String> {
    let mut toolchain = detect_phonycode_toolchain(&default_sdks_config_path());
    let verdict = toolchain_verdict(std::env::consts::OS, &mut toolchain);
    let state = verdict.as_ref().map_or_else(|stopped| stopped.state, |()| "passed");
    if args.iter().any(|a| a == "--json") {
        let mut out = serde_json::to_value(&toolchain).map_err(|e| format!("failed to serialize the status: {e}"))?;
        out["state"] = state.into();
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    } else {
        println!("Phonycode iOS SDK status (state={state}, config={})", toolchain.config_path);
        print_toolchain(std::env::consts::OS, &toolchain);
        for diag in &toolchain.diagnostics {
            println!("  hint:     {diag}");
        }
    }
    verdict.map_err(|stopped| stopped.to_string())
}

fn print_doctor(report: &IosDoctorReport) {
    println!("Phonycode iOS Doctor (host={}, state={})", report.host_os, report.state);
    print_toolchain(&report.host_os, &report.toolchain);
    println!("  Providers ({}):", report.providers.len());
    for p in &report.providers {
        match &p.note {
            Some(note) if p.state == "blocked" => println!("    - {}: {note}", p.provider),
            Some(note) => println!("    - {}: {} target(s) [note: {note}]", p.provider, p.count),
            None => println!("    - {}: {} target(s)", p.provider, p.count),
        }
    }
    if !report.toolchain.diagnostics.is_empty() {
        println!("  Diagnostics:");
        for diag in &report.toolchain.diagnostics {
            println!("    * {diag}");
        }
    }
}

fn print_toolchain(host: &str, toolchain: &PhonycodeToolchainStatus) {
    match &toolchain.sdk {
        Some(sdk) => println!(
            "  SDK:      {} (iOS {}, deployment target {}, source={})",
            sdk.path.display(),
            sdk.version,
            sdk.deployment_target,
            sdk.source
        ),
        None if host == "macos" => println!("  SDK:      <missing> (install Xcode, which contains it)"),
        None => println!("  SDK:      not used on this host"),
    }
    println!(
        "  Rust:     aarch64-apple-ios {}",
        if toolchain.rust_ios_target_installed {
            "installed"
        } else {
            "MISSING (run `rustup target add aarch64-apple-ios`)"
        }
    );
    println!(
        "  clang:    {}",
        toolchain.clang.as_deref().unwrap_or("<missing>")
    );
    println!(
        "  lld:      {}",
        toolchain.lld.as_deref().unwrap_or("<missing>")
    );
}

/// Runs `scion phonycode build --package <pkg> [--release] [--out <ipa>] ...`.
///
/// Also invoked by `scion build --ios [...]`.
///
/// # Errors
/// When the `.ipa` was not built, or was not signed although `--no-sign` was not given.
pub fn run_build(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!(
            "usage: scion phonycode build --package <pkg> [--release] [--out <ipa>] \
             [--p12 <path> --profile <path>] [--bundle-id <id>] [--features <csv>] [--phonycode] [--json]"
        );
        return Ok(());
    }
    let mut opts = parse_deploy_args(args)?;
    opts.sign_only = true;
    opts.launch = false;
    opts.logs = false;
    require_possible(std::env::consts::OS, &opts).map_err(|stopped| stopped.report(opts.json))?;

    match (&opts.app_path, &opts.package) {
        (Some(_), _) => {}
        (None, Some(_)) => require_toolchain(opts.phonycode).map_err(|stopped| stopped.report(opts.json))?,
        (None, None) => return Err("missing --package <pkg> (or --app <bundle.app>) for iOS build".to_string()),
    }
    resolve_deploy_signing_policy(None, &opts)
        .map_err(|why| NotPassed::new("blocked", why).report(opts.json))?;

    // `build` always emits a packaged `.ipa`, to a default path without `--out`.
    let out_ipa = opts.out_ipa.take().unwrap_or_else(|| {
        let name = opts
            .package
            .as_deref()
            .or_else(|| opts.app_path.as_ref()?.file_stem()?.to_str())
            .unwrap_or("scion-app");
        std::env::temp_dir().join("scion-ios-deploy").join(format!("{name}.ipa"))
    });
    opts.out_ipa = Some(out_ipa.clone());

    let summary = run_deploy_ios(&opts).map_err(|err| {
        let state = if crate::build_lock::contended() { "blocked" } else { "failed" };
        NotPassed::new(state, err).to_string()
    })?;
    if opts.no_sign {
        eprintln!("[scion phonycode] {} is not signed (--no-sign): no device installs it", out_ipa.display());
    }
    require_built(summary.signed || opts.no_sign, summary.ipa.is_some() && out_ipa.is_file(), &out_ipa)
        .map_err(|stopped| stopped.to_string())
}

/// Refuses a package build whose cross-build toolchain is incomplete. The host's own toolchain, the
/// default on a Mac, reports what it lacks itself.
fn require_toolchain(phonycode: bool) -> Result<(), NotPassed> {
    if !should_use_phonycode(phonycode) {
        return Ok(());
    }
    let toolchain = detect_phonycode_toolchain(&default_sdks_config_path());
    if toolchain.ready {
        return Ok(());
    }
    Err(NotPassed::new("blocked", format!("the cross-build toolchain is incomplete: {}", toolchain.diagnostics.join("; "))))
}

/// Holds the build to what it was asked for, whatever the steps before it passed over.
fn require_built(signed: bool, packaged: bool, out_ipa: &Path) -> Result<(), NotPassed> {
    let out_ipa = out_ipa.display();
    match (signed, packaged) {
        (true, true) => Ok(()),
        (false, _) => Err(NotPassed::new("not executed", format!("the app was not signed; do not ship {out_ipa}"))),
        (true, false) => Err(NotPassed::new("not executed", format!("{out_ipa} was not written"))),
    }
}

/// Runs `scion phonycode run --package <pkg> [--target <id|usb|sim>] [--logs] ...`.
pub fn run_run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!(
            "usage: scion phonycode run --package <pkg> [--target <id|usb|sim>] \
             [--release] [--logs] [--timeout <secs>] [--p12 <path> --profile <path>] [--phonycode] [--json]"
        );
        return Ok(());
    }
    let mut opts = parse_deploy_args(args)?;
    require_possible(std::env::consts::OS, &opts).map_err(|stopped| stopped.report(opts.json))?;
    opts.launch = true;
    let _ = run_deploy_ios(&opts)?;
    Ok(())
}

/// Runs `scion phonycode screenshot --target <id|sim> --out <png|jpg> [--json]`.
pub fn run_screenshot(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!("usage: scion phonycode screenshot --target <id|sim> --out <png|jpg> [--json]");
        return Ok(());
    }
    let mut target: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--target" | "-t" | "--udid" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value for --target".to_string())?;
                target = Some(val.clone());
            }
            "--out" | "-o" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value for --out".to_string())?;
                out = Some(PathBuf::from(val));
            }
            "--json" => as_json = true,
            other => {
                return Err(format!(
                    "unknown argument '{other}' for `scion phonycode screenshot`"
                ));
            }
        }
        i += 1;
    }

    let out_path = out.ok_or_else(|| {
        "missing --out <png|jpg> for `scion phonycode screenshot`".to_string()
    })?;
    let (resolved, written) = run_screenshot_ios(target.as_deref(), &out_path)?;
    if as_json {
        let payload = ScreenshotResult {
            ok: true,
            target_id: resolved.id,
            target_kind: resolved.kind.short_label().to_string(),
            path: written.display().to_string(),
        };
        let rendered = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("failed to serialize screenshot result: {e}"))?;
        println!("{rendered}");
    } else {
        println!(
            "Saved screenshot from {} [{}] -> {}",
            resolved.name,
            resolved.kind.short_label(),
            written.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toolchain(ready: bool, diagnostics: &[&str]) -> PhonycodeToolchainStatus {
        PhonycodeToolchainStatus {
            sdk: None,
            config_path: String::new(),
            clang: None,
            lld: None,
            rust_ios_target_installed: ready,
            ready,
            diagnostics: diagnostics.iter().map(|d| d.to_string()).collect(),
        }
    }

    #[test]
    fn a_build_off_a_mac_is_blocked_and_says_why() {
        assert_eq!(require_apple_host("macos"), Ok(()));
        for host in ["windows", "linux"] {
            let blocked = require_apple_host(host).unwrap_err();
            assert_eq!(blocked.state, "blocked");
            assert!(blocked.error.contains("legal review") && blocked.error.contains("Build on a Mac"), "{blocked}");
            assert!(!blocked.error.contains("import-ios"), "no advice to bring an SDK: {blocked}");
        }
    }

    #[test]
    fn a_toolchain_that_lacks_something_does_not_pass() {
        assert_eq!(toolchain_verdict("macos", &mut toolchain(true, &[])), Ok(()));
        let fix = "run `rustup target add aarch64-apple-ios`";
        let missing = toolchain_verdict("macos", &mut toolchain(false, &[fix])).unwrap_err();
        assert_eq!(missing.state, "blocked");
        assert!(missing.error.contains(fix), "{missing}");
    }

    /// A complete toolchain on a PC, an SDK included, changes nothing.
    #[test]
    fn a_toolchain_off_a_mac_is_blocked_and_nobody_is_asked_for_an_sdk() {
        for ready in [true, false] {
            let mut pc = toolchain(ready, &["no iPhoneOS.sdk configured: run `scion sdk import-ios <path>`"]);
            assert_eq!(toolchain_verdict("windows", &mut pc).unwrap_err().state, "blocked");
            let json = serde_json::to_value(&pc).unwrap();
            assert_eq!(json["ready"], false);
            assert!(!json.to_string().contains("import-ios"), "{json}");
        }
    }

    /// It registered the SDK, and named what was left to install for linking with it.
    #[test]
    fn an_sdk_is_not_imported_off_a_mac() {
        for host in ["windows", "linux"] {
            let refused = run_import_ios(host, &["/nowhere/iPhoneOS.sdk".to_string()]).unwrap_err();
            assert!(refused.starts_with("blocked: ") && !refused.contains("/nowhere"), "{refused}");
        }
        let looked = run_import_ios("macos", &["/nowhere/iPhoneOS.sdk".to_string()]).unwrap_err();
        assert!(looked.starts_with("failed: ") && looked.contains("/nowhere"), "{looked}");
    }

    #[test]
    fn a_build_that_signed_or_wrote_nothing_was_not_executed() {
        let ipa = Path::new("out.ipa");
        assert_eq!(require_built(true, true, ipa), Ok(()));
        for (signed, packaged, says) in [(false, true, "not signed"), (true, false, "not written"), (false, false, "not signed")] {
            let stopped = require_built(signed, packaged, ipa).unwrap_err();
            assert_eq!(stopped.state, "not executed");
            assert!(stopped.error.contains(says), "{stopped}");
        }
    }
}
