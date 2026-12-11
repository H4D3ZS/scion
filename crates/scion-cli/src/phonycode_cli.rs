//! `scion phonycode <doctor|devices|build|run|screenshot>` — Xcode-free cross-platform iOS
//! developer surface powered by `scion-ios-deploy` (`apple-codesign`, `idevice`, `vphone`, and
//! `clang`/`lld` against a user-imported `iPhoneOS.sdk`).

use std::path::PathBuf;

use scion_ios_deploy::package_app_to_ipa;
use serde::Serialize;

use crate::ios_deploy::{
    collect_ios_doctor_report, parse_deploy_args, run_deploy_ios, run_devices_ios,
    run_screenshot_ios,
};

/// Result emitted by `scion phonycode screenshot --json`.
#[derive(Clone, Debug, Serialize)]
pub struct ScreenshotResult {
    /// `true` when the screenshot file was written.
    pub ok: bool,
    /// Target identifier that captured the screenshot.
    pub target_id: String,
    /// Target kind (`sim`, `vphone`, `usb`, `wifi`).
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
        Verify imported iPhoneOS.sdk, aarch64-apple-ios target, clang/lld, and active
        usbmuxd / simctl / vphone target providers.
    devices [--json]
        List all discovered iOS targets (usb, wifi, sim, vphone).
    build --package <pkg> [--release] [--out <ipa>] [--p12 <path> --profile <path>]
          [--bundle-id <id>] [--features <csv>] [--min-ios <ver>] [--phonycode] [--json]
        Cross-compile aarch64-apple-ios, sign (.p12 for --release, ad-hoc for dev),
        and package an .ipa archive.
    run --package <pkg> [--target <id|vphone|usb|sim>] [--release] [--logs]
        [--timeout <secs>] [--p12 <path> --profile <path>] [--bundle-id <id>]
        [--min-ios <ver>] [--phonycode] [--json]
        Build, sign, install, launch, and optionally stream logs on the chosen iOS target.
    screenshot --target <id|vphone|sim> --out <png|jpg> [--json]
        Capture a screenshot from a running virtual iPhone (vphone) or Simulator.
"#
    );
}

/// Runs `scion phonycode doctor [--json]`.
pub fn run_doctor(args: &[String]) -> Result<(), String> {
    let as_json = args.iter().any(|a| a == "--json");
    let report = collect_ios_doctor_report()?;
    if as_json {
        let out = serde_json::to_string_pretty(&report)
            .map_err(|e| format!("failed to serialize doctor report: {e}"))?;
        println!("{out}");
        return Ok(());
    }

    println!(
        "Phonycode iOS Doctor (host={}, ready={})",
        report.host_os, report.toolchain.ready
    );
    match &report.toolchain.sdk {
        Some(sdk) => println!(
            "  SDK:      {} (iOS {}, deployment target {}, source={})",
            sdk.path.display(),
            sdk.version,
            sdk.deployment_target,
            sdk.source
        ),
        None => println!("  SDK:      <missing> (run `scion sdk import-ios <path-to-iPhoneOS.sdk>`)"),
    }
    println!(
        "  Rust:     aarch64-apple-ios {}",
        if report.toolchain.rust_ios_target_installed {
            "installed"
        } else {
            "MISSING (run `rustup target add aarch64-apple-ios`)"
        }
    );
    println!(
        "  clang:    {}",
        report.toolchain.clang.as_deref().unwrap_or("<missing>")
    );
    println!(
        "  lld:      {}",
        report.toolchain.lld.as_deref().unwrap_or("<missing>")
    );
    println!("  Providers ({}):", report.providers.len());
    for p in &report.providers {
        match &p.note {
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
    Ok(())
}

/// Runs `scion phonycode build --package <pkg> [--release] [--out <ipa>] ...`.
///
/// Also invoked by `scion build --ios [...]`.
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

    if opts.app_path.is_none() && opts.package.is_none() {
        return Err("missing --package <pkg> (or --app <bundle.app>) for iOS build".to_string());
    }

    // Default `.ipa` output path when `--out` wasn't passed so `build` always emits a packaged `.ipa`.
    let default_out_ipa = opts.out_ipa.is_none().then(|| {
        let name = opts
            .package
            .as_deref()
            .or_else(|| {
                opts.app_path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .and_then(|s| s.to_str())
            })
            .unwrap_or("scion-app");
        std::env::temp_dir()
            .join("scion-ios-deploy")
            .join(format!("{name}.ipa"))
    });
    if opts.out_ipa.is_none() {
        opts.out_ipa = default_out_ipa;
    }

    let summary = run_deploy_ios(&opts)?;
    // If `--no-sign` was set on a pre-built `.app` and `--out` was requested, ensure `.ipa` exists.
    if summary.ipa.is_none()
        && let Some(ref out_ipa) = opts.out_ipa
        && let Some(ref artifact) = summary.artifact
    {
        let art_path = PathBuf::from(artifact);
        if art_path.is_dir() {
            let _ = package_app_to_ipa(&art_path, out_ipa).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Runs `scion phonycode run --package <pkg> [--target <id|vphone|usb|sim>] [--logs] ...`.
pub fn run_run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!(
            "usage: scion phonycode run --package <pkg> [--target <id|vphone|usb|sim>] \
             [--release] [--logs] [--timeout <secs>] [--p12 <path> --profile <path>] [--phonycode] [--json]"
        );
        return Ok(());
    }
    let mut opts = parse_deploy_args(args)?;
    opts.launch = true;
    let _ = run_deploy_ios(&opts)?;
    Ok(())
}

/// Runs `scion phonycode screenshot --target <id|vphone|sim> --out <png|jpg> [--json]`.
pub fn run_screenshot(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!("usage: scion phonycode screenshot --target <id|vphone|sim> --out <png|jpg> [--json]");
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
