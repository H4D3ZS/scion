//! `scion` CLI binary entry point.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use scion_cli::check::run_check;
use scion_cli::dev::{DevOptions, run_dev, run_gc};
use scion_cli::device::{boot_device, list_devices, screenshot_device, tap_device};
use scion_cli::docs::generate_llms_txt;
use scion_cli::doctor::run_doctor;
use scion_cli::mcp::McpServer;
use scion_cli::paths::shared_target_dir;
use scion_cli::scaffold::scaffold_project;
use scion_cli::verify::run_verify_hello_lippie;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return ExitCode::SUCCESS;
    }
    if matches!(args[0].as_str(), "-V" | "--version") {
        println!("scion {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    match args[0].as_str() {
        "new" => cmd_new(&args[1..]),
        "doctor" => cmd_doctor(&args[1..]),
        "check" => cmd_check(&args[1..]),
        "docs" => cmd_docs(&args[1..]),
        "device" => cmd_device(&args[1..]),
        "dev" => cmd_dev(&args[1..]),
        "mcp" => cmd_mcp(),
        "verify" => cmd_verify(&args[1..]),
        "gc" => cmd_gc(&args[1..]),
        other => {
            eprintln!("error: unknown subcommand '{other}'\n");
            print_help();
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    println!(
        r#"scion {} — Project Scion direct-runtime mobile UI CLI

USAGE:
    scion <COMMAND> [OPTIONS]

COMMANDS:
    new <name> [--dir <path>]           Scaffold a minimal Safe Rust app + .mcp.json
    doctor [--json]                     Verify iOS/Android toolchains and print fix commands
    check [path] [--static-only] [--json]
                                        Run fast static guardrail diagnostics and cargo check
    docs --llms                         Emit machine-readable llms.txt widget & API reference
    device <list|boot|screenshot|tap>   Unified JSON device hub (iOS simctl + Android adb/emulator)
    dev --platform <ios|android> [--package <name>] [--once]
                                        Incremental build/package loop using ~/.scion/cache/target
    mcp                                 Start JSON-RPC 2.0 stdio MCP server for coding agents
    verify [path]                       Autonomous multi-viewport + parity layout audit (JSON)
    gc [--max-age-days <N>] [--dry-run] Prune stale target cache & unavailable simulators
"#,
        env!("CARGO_PKG_VERSION")
    );
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn cmd_new(args: &[String]) -> ExitCode {
    let Some(name) = args.first().filter(|a| !a.starts_with('-')) else {
        eprintln!("usage: scion new <name> [--dir <parent>]");
        return ExitCode::FAILURE;
    };
    let parent = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    match scaffold_project(&parent, name) {
        Ok(res) => {
            println!("Created Scion project at {}", res.root.display());
            for f in &res.files {
                println!("  + {f}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_doctor(args: &[String]) -> ExitCode {
    let report = run_doctor();
    if has_flag(args, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        println!("Scion Doctor (CARGO_TARGET_DIR={})", report.shared_target_dir);
        for check in &report.checks {
            let icon = if check.ok { "OK" } else { "MISSING" };
            println!("  [{icon:7}] {:28} {}", check.name, check.detail);
            if let Some(ref fix) = check.fix {
                println!("            fix: {fix}");
            }
        }
    }
    if report.all_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn cmd_check(args: &[String]) -> ExitCode {
    let project_root = args
        .iter()
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let static_only = has_flag(args, "--static-only");
    let report = run_check(&project_root, !static_only);

    if has_flag(args, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        for diag in &report.diagnostics {
            eprintln!("{:?} [{}] {}: {}", diag.severity, diag.code, diag.file, diag.message);
        }
        println!(
            "scion check: {} ({} Rust files scanned, {} diagnostics)",
            if report.passed { "PASS" } else { "FAIL" },
            report.rust_files_scanned,
            report.diagnostics.len()
        );
    }

    if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn cmd_docs(args: &[String]) -> ExitCode {
    if has_flag(args, "--llms") || args.is_empty() {
        print!("{}", generate_llms_txt());
        ExitCode::SUCCESS
    } else {
        eprintln!("usage: scion docs --llms");
        ExitCode::FAILURE
    }
}

fn cmd_device(args: &[String]) -> ExitCode {
    let Some(action) = args.first().map(String::as_str) else {
        eprintln!("usage: scion device <list|boot|screenshot|tap>");
        return ExitCode::FAILURE;
    };
    let rest = &args[1..];
    match action {
        "list" => {
            let devices = list_devices();
            println!(
                "{}",
                serde_json::to_string_pretty(&devices).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        "boot" => {
            let platform = flag_value(rest, "--platform").unwrap_or_default();
            let id = flag_value(rest, "--id").unwrap_or_default();
            if platform.is_empty() || id.is_empty() {
                eprintln!("usage: scion device boot --platform <ios|android> --id <id>");
                return ExitCode::FAILURE;
            }
            match boot_device(&platform, &id) {
                Ok(msg) => {
                    println!("{}", serde_json::json!({ "ok": true, "message": msg }));
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{}", serde_json::json!({ "ok": false, "error": err }));
                    ExitCode::FAILURE
                }
            }
        }
        "screenshot" => {
            let platform = flag_value(rest, "--platform").unwrap_or_default();
            let id = flag_value(rest, "--id").unwrap_or_default();
            let out = flag_value(rest, "--out").unwrap_or_else(|| "screenshot.png".to_string());
            if platform.is_empty() || id.is_empty() {
                eprintln!(
                    "usage: scion device screenshot --platform <ios|android> --id <id> --out <path>"
                );
                return ExitCode::FAILURE;
            }
            match screenshot_device(&platform, &id, &PathBuf::from(out)) {
                Ok(path) => {
                    println!("{}", serde_json::json!({ "ok": true, "path": path }));
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{}", serde_json::json!({ "ok": false, "error": err }));
                    ExitCode::FAILURE
                }
            }
        }
        "tap" => {
            let platform = flag_value(rest, "--platform").unwrap_or_default();
            let id = flag_value(rest, "--id").unwrap_or_default();
            let x: f32 = flag_value(rest, "--x")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let y: f32 = flag_value(rest, "--y")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            if platform.is_empty() || id.is_empty() {
                eprintln!(
                    "usage: scion device tap --platform <ios|android> --id <id> --x <x> --y <y>"
                );
                return ExitCode::FAILURE;
            }
            match tap_device(&platform, &id, x, y) {
                Ok(msg) => {
                    println!("{}", serde_json::json!({ "ok": true, "message": msg }));
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{}", serde_json::json!({ "ok": false, "error": err }));
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("unknown device subcommand '{other}' (expected list|boot|screenshot|tap)");
            ExitCode::FAILURE
        }
    }
}

fn cmd_dev(args: &[String]) -> ExitCode {
    let platform = flag_value(args, "--platform").unwrap_or_else(|| "ios".to_string());
    let package = flag_value(args, "--package").unwrap_or_else(|| "hello-lippie".to_string());
    let project_root = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let once = has_flag(args, "--once");

    match run_dev(&DevOptions {
        platform,
        package,
        project_root,
        once,
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_mcp() -> ExitCode {
    let mut server = McpServer::new_hello_lippie();
    match server.run_stdio() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("scion mcp error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_verify(_args: &[String]) -> ExitCode {
    let report = run_verify_hello_lippie();
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn cmd_gc(args: &[String]) -> ExitCode {
    let max_age_days = flag_value(args, "--max-age-days")
        .and_then(|v| v.parse().ok())
        .unwrap_or(7);
    let dry_run = has_flag(args, "--dry-run");
    let report = run_gc(&shared_target_dir(), max_age_days, dry_run);
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    ExitCode::SUCCESS
}
