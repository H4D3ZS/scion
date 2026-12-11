//! `scion` CLI binary entry point.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use scion_cli::check::{GateStatus, run_check, run_check_strict};
use scion_cli::dev::{DevOptions, run_dev, run_gc};
use scion_cli::device::{boot_device, list_devices, screenshot_device, tap_device};
use scion_cli::docs::{
    TOPICS, generate_llms_index, generate_llms_txt, generate_topic_reference,
};
use scion_cli::doctor::run_doctor_in;
use scion_cli::mcp::McpServer;
use scion_cli::project_docs::write_project_docs;
use scion_cli::paths::shared_target_dir;
use scion_cli::scaffold::{ScionSource, scaffold_project_with_template};
use scion_cli::templates::Template;
use scion_cli::sdk::{inspect_sdk_status, verify_sdk_lockfile, write_sdk_lockfile};
use scion_cli::skills::{
    BUNDLED_SKILLS, SkillTarget, find_skill, install_selected, install_skills, write_agents_md,
};
use scion_cli::release::{BuildStage, run_release};
use scion_cli::ship::{AndroidFormat, ShipOptions, ShipPlatform, run_ship};
use scion_cli::verify::{
    is_framework_checkout, run_verify_hello_lippie, run_verify_hello_lippie_on_screen, run_verify_project,
};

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
        "web" | "ota" | "ai" | "go" | "cache" | "clean" | "plugin" => {
            let result = match args[0].as_str() {
                "web" => scion_cli::web::run(&args[1..]),
                "ota" => scion_cli::ota::run(&args[1..]),
                "ai" => scion_cli::ai::run(&args[1..]),
                "cache" => scion_cli::cache::run(&args[1..]),
                "clean" => scion_cli::cache::run_clean(&args[1..]),
                "plugin" => scion_cli::plugin::run(&args[1..]).map_err(Into::into),
                _ => scion_cli::go::run(&args[1..]),
            };
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("{err}");
                    ExitCode::FAILURE
                }
            }
        }
        "new" => cmd_new(&args[1..]),
        "add" => match scion_cli::sdk_modules::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        "doctor" => cmd_doctor(&args[1..]),
        "check" => cmd_check(&args[1..]),
        "docs" => cmd_docs(&args[1..]),
        "ui" => ExitCode::from(u8::try_from(scion_cli::eject::run(&args[1..])).unwrap_or(1)),
        "devtools" => ExitCode::from(u8::try_from(scion_cli::devtools::run(&args[1..])).unwrap_or(1)),
        "bench" => ExitCode::from(u8::try_from(scion_cli::bench::main(&args[1..])).unwrap_or(1)),
        "device" => cmd_device(&args[1..]),
        "devices" => cmd_devices(&args[1..]),
        "deploy" => cmd_deploy(&args[1..]),
        "phonycode" => match scion_cli::phonycode_cli::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        "run" => cmd_run(&args[1..]),
        "dev" => cmd_dev(&args[1..]),
        "mcp" => cmd_mcp(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "identity" => cmd_identity(&args[1..]),
        "ship" => cmd_ship(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "open" => match scion_cli::xcode::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        "sdk" => cmd_sdk(&args[1..]),
        "skills" => cmd_skills(&args[1..]),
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
    web build|dev PACKAGE [DIR]         Package or serve a browser preview
    go [PACKAGE] [--host <ip>] [--port <n>]
                                        Live device preview: QR + USB forwarding, no .ipa/.apk
    ota keygen|build|verify              Sign and validate interpreted updates
    ota publish --stage <post-dev|production> --version <v> [--package <name>|--wasm <file>] [--push]
                                        Sign a .wasm patch onto the stage's OTA channel, without
                                        Xcode or Gradle
    ai init|test                        Set up native AI, or run AI tests (--with-local-ai adds GGUF)
    new <name> [--dir <path>] [--scion-path <framework-dir>] [--with-skills]
                                        Scaffold a minimal Safe Rust app + .mcp.json
    add <module...> | add --list        Enable native SDK modules (push, camera, photos, audio,
                                        biometrics, location, secure-store, sqlite, ...): writes the
                                        [sdk] block in scion.toml and reports the Cargo features,
                                        frameworks, permissions and privacy keys they introduce
    doctor [--dir <path>] [--json]      Verify toolchains, and audit the app against store rules
                                        (16 KB pages, manifests, privacy; also gates `ship`)
    check [path] [--strict] [--static-only] [--json] [--require-tools]
                                        Static guardrails + cargo check with a gate receipt
                                        (--strict adds docs-sync and the 2.5.2 release-binary
                                        audit; a missing SDK reports DEGRADED, --require-tools
                                        makes that a failure)
    docs --llms [--index | --topic <name>]
                                        Emit llms.txt reference, root index, or a topic-scoped
                                        (layout|state|navigation|data|ai|security|ota|shipping|plugins)
                                        guide
    docs --write [--dir <path>]         Regenerate ARCHITECTURE.md and llms.txt from the code
    device <list|boot|screenshot|tap>   Unified JSON device hub (iOS simctl + Android adb/emulator)
    devices --ios [--json]              List all iOS targets (usb, wifi, sim, vphone) purely in Rust
    deploy --ios [--p12 <file> --profile <file>] [--app <bundle.app>|--package <name>]
                 [--target <id|name|kind>] [--bundle-id <id>] [--release] [--phonycode]
                 [--out <ipa>] [--launch] [--logs] [--timeout <N>] [--json]
                                        Sign (apple-codesign), install (usbmuxd/simctl/vphone), launch,
                                        and stream logs purely in Rust
    phonycode <doctor|devices|build|run|screenshot>
                                        Xcode-free cross-platform iOS build, signing & target driver
    run --ios [--device | --target <id|vphone|usb|sim>] [--p12 <file> --profile <file>]
              [--package <name>] [--release] [--phonycode] [--logs]
                                        Build and run on a physical iPhone, Simulator, or vphone VM
    dev [--device <sim|ios|android|host:port>] [--package <name>] [--no-watch] [--no-install]
        [--guest <package>] [--entry <fn>] [--keys <rR...>] [--token <pairing token>]
        Interactive hot reload: r reload (keep state), R restart, p perf HUD, d DevTools,
        c clear, q quit. Saving .rs reloads; *.tokens.json / .metal / .agsl patch live.
    dev --once --platform <ios|android> [--package <name>] [--screen <route>]
                                        Incremental build/package loop using the shared cache
                                        (--screen deep-launches a single screen)
    mcp [--root <dir>] [--read-only] [--host <addr>] [--port <n>]
                                        Start the JSON-RPC 2.0 MCP server (stdio by default;
                                        HTTP when --host is set; non-loopback hosts require a
                                        printed SCION_MCP_TOKEN bearer token). Workspace tools
                                        (search, patch_apply, scion_check, scion_verify) are
                                        confined to --root (default: cwd); --read-only disables
                                        patch_apply
    build --release --platform <ios|android> [--package <name>] [--dir <path>] [--abi <list>]
                                        Release cross-compile with crash symbols exported to
                                        dist/symbols/ (iOS .dSYM, Android unstripped .so, manifest)
    verify [--dir <path>] [--screen <route>] [--reference]
                                        Multi-viewport + accessibility + parity layout audit (JSON)
                                        of the app in the current project (--reference: hello-lippie)
    devtools [--port 9339] [--http-port 9340] [--tui | --json [--seconds N]] [--no-open]
                                        Live profiler + inspector for a running debug app (browser
                                        dashboard; adb forward for Android, direct for Simulator)
    devtools --snapshot | --inspect <node> | --inspect-mode on|off | --overlay on|off
                                        One-shot inspector commands, printed as JSON
    bench [SCENARIO...] [--platform <ios|android|host>] [--seconds N] [--max-p99-ms 8.33]
          [--budget-multiplier 1.0] [--max-dropped N] [--hz 120 (host)] [--json]
                                        Frame-time benchmark: P50/P95/P99/P99.9, dropped vsyncs,
                                        peak RSS; scenarios virtual_list_1000, theme_rebuild,
                                        hero_morph, glass_shader_scroll
    identity [--tolerance 0.5] [--width 360.0] [--json]
                                        Cross-platform frame-identity & 44x44 touch-target audit
    ship --platform <ios|android> [--format apk|aab] [--abi <list>] [--ad-hoc] [--dry-run] [--cloud] [--upload] [--with-local-ai]
                                        Pre-flight audit, release build, pure-Rust iOS/Android signing
    ship --stage <dev|post-dev|production> --platform <ios|android> [--go] [--guest <pkg>|--wasm <file>] [--force-rebuild]
                                        Staged release: local build, TestFlight/Play Internal, or
                                        store. Reuses the cached native shell when nothing native
                                        changed
    ship --status [--json]              List the cached native shells
    open ios [--package <name>] [--no-open]
                                        Generate .scion/ios/App.xcodeproj and open it in Xcode
    sdk <status|verify|pin|import-ios|ios-status> [--dir <path>] [--json]
                                        Inspect/verify scion.lock runner checksums or import an external iPhoneOS.sdk
    plugin search [query] [--category <cat>] [--tier a|b|c] [--json]
                                        Search the 150-plugin catalog
    plugin info <slug>                  Show a plugin's permissions, secrets and Rust quickstart
    plugin add <slug>... [--dir <app>] [--force]
                                        Install plugins into Cargo.toml and scion.toml
    skills list | install [path] [--target claude|codex|agents|all] [--skill <name>|all]
                                        List or install the 6 bundled skills + references + AGENTS.md
    cache status [--json]               Show disk usage of the shared caches and local target/ dirs
    cache prune [--days 7] [--max-gb 8] [--all] [--dry-run] [--json]
                                        Evict least-recently-used build artifacts
    clean [path]                        Remove a project's local target/ (keeps target/ship)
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
        eprintln!("usage: scion new <name> [--dir <parent>] [--scion-path <framework-dir>] [--template <blank|commerce|social|dashboard>] [--with-skills]");
        return ExitCode::FAILURE;
    };
    let parent = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    // Scion is not on crates.io and cargo cannot fetch its SHA-256 git repository, so a new app
    // needs a path dependency on a local checkout: --scion-path, then $SCION_SRC, then the checkout
    // this binary was built from. Never emit a dependency that cannot resolve.
    let source = match flag_value(args, "--scion-path") {
        Some(raw) => ScionSource::local_checkout(std::path::Path::new(&raw)),
        None => match std::env::var("SCION_SRC") {
            Ok(env_src) => ScionSource::local_checkout(std::path::Path::new(&env_src)),
            Err(_) => ScionSource::built_from(),
        },
    };
    let source = match source {
        Ok(source) => source,
        Err(err) => {
            eprintln!(
                "error: {err}\n  Scion is not published to crates.io and cargo cannot fetch its SHA-256 git repository,\n  so `scion new` depends on a local framework checkout: pass --scion-path <dir> or set SCION_SRC."
            );
            return ExitCode::FAILURE;
        }
    };

    let template = match flag_value(args, "--template").as_deref().map(Template::parse).transpose() {
        Ok(t) => t.unwrap_or_default(),
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    match scaffold_project_with_template(&parent, name, &source, template) {
        Ok(res) => {
            println!(
                "Created Scion project at {} (template: {})",
                res.root.display(),
                template.name()
            );
            for f in &res.files {
                println!("  + {f}");
            }
            if has_flag(args, "--with-skills") {
                match install_skills(&res.root, &[SkillTarget::Claude, SkillTarget::Agents]) {
                    Ok(installed) => {
                        for s in &installed {
                            println!(
                                "  + {}",
                                s.path
                                    .strip_prefix(&res.root)
                                    .unwrap_or(&s.path)
                                    .display()
                            );
                        }
                    }
                    Err(err) => {
                        eprintln!("error: {err}");
                        return ExitCode::FAILURE;
                    }
                }
                match write_agents_md(&res.root) {
                    Ok(path) => println!(
                        "  + {}",
                        path.strip_prefix(&res.root).unwrap_or(&path).display()
                    ),
                    Err(err) => {
                        eprintln!("error: {err}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_skills(args: &[String]) -> ExitCode {
    let Some(action) = args.first().map(String::as_str) else {
        eprintln!("usage: scion skills <list|install> [path] [--target claude|codex|agents|all] [--skill <name>|all]");
        return ExitCode::FAILURE;
    };
    let rest = &args[1..];
    match action {
        "list" => {
            println!("Project Scion bundled skills ({}):\n", BUNDLED_SKILLS.len());
            for s in BUNDLED_SKILLS {
                println!("  {}\n    {}\n", s.name, s.description);
            }
            ExitCode::SUCCESS
        }
        "install" => {
            let project_root = rest
                .iter()
                .find(|a| !a.starts_with('-'))
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let target_raw = flag_value(rest, "--target").unwrap_or_else(|| "all".to_string());
            let targets = match SkillTarget::parse(&target_raw) {
                Ok(t) => t,
                Err(err) => {
                    eprintln!("error: {err}");
                    return ExitCode::FAILURE;
                }
            };
            // Optional single-skill selection; default installs all of them.
            let selected: Vec<_> = match flag_value(rest, "--skill") {
                None => BUNDLED_SKILLS.to_vec(),
                Some(ref name) if name == "all" => BUNDLED_SKILLS.to_vec(),
                Some(ref name) => match find_skill(name) {
                    Some(s) => vec![*s],
                    None => {
                        eprintln!(
                            "error: unknown skill '{name}' (run `scion skills list` to see all)"
                        );
                        return ExitCode::FAILURE;
                    }
                },
            };
            match install_selected(&project_root, &targets, &selected) {
                Ok(installed) => {
                    println!(
                        "Installed {} skill file(s) under {}",
                        installed.len(),
                        project_root.display()
                    );
                    for s in &installed {
                        println!("  + {}", s.path.display());
                    }
                    match write_agents_md(&project_root) {
                        Ok(path) => println!("  + {}", path.display()),
                        Err(err) => {
                            eprintln!("error: {err}");
                            return ExitCode::FAILURE;
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("error: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("unknown skills subcommand '{other}' (expected list|install)");
            ExitCode::FAILURE
        }
    }
}

fn cmd_doctor(args: &[String]) -> ExitCode {
    let project_root = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let report = run_doctor_in(&project_root);
    if has_flag(args, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        println!("Scion Doctor (CARGO_TARGET_DIR={})", report.shared_target_dir);
        for check in &report.checks {
            let icon = if check.ok {
                "OK"
            } else if check.optional {
                "OPT"
            } else if check.name.starts_with("store:") {
                "FAIL"
            } else {
                "MISSING"
            };
            println!("  [{icon:7}] {:28} {}", check.name, check.detail);
            if let Some(ref fix) = check.fix {
                println!("            fix: {fix}");
            }
        }
        println!("scion doctor: {}", if report.all_ok { "PASS" } else { "FAIL" });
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
    if let Some(backend) = resolve_dev_backend(args) {
        eprintln!("scion check: codegen backend -> {}", backend.label());
    }
    let report = if has_flag(args, "--strict") {
        run_check_strict(&project_root, !static_only)
    } else {
        run_check(&project_root, !static_only)
    };

    if has_flag(args, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        for diag in &report.diagnostics {
            eprintln!("{:?} [{}] {}: {}", diag.severity, diag.code, diag.file, diag.message);
        }
        let status = match report.status {
            GateStatus::Pass => "PASS",
            GateStatus::Fail => "FAIL",
            GateStatus::Degraded => "DEGRADED",
        };
        println!(
            "scion check: {status} ({} Rust files scanned, {} diagnostics)",
            report.rust_files_scanned,
            report.diagnostics.len()
        );
        // The receipt: which tree, and what ran or was skipped and why.
        let tree = match (&report.receipt.git_head, report.receipt.git_dirty) {
            (Some(head), dirty) => format!(
                "{}{}",
                head.get(..12).unwrap_or(head),
                if dirty == Some(true) { " (dirty)" } else { "" }
            ),
            (None, _) => "not a git checkout".to_string(),
        };
        println!("  receipt: tree {tree}");
        for check in &report.receipt.checks {
            println!("    {:<22} {:<8} {}", check.name, format!("{:?}", check.outcome).to_lowercase(), check.detail);
        }
    }

    match report.status {
        GateStatus::Pass => ExitCode::SUCCESS,
        GateStatus::Degraded if has_flag(args, "--require-tools") => ExitCode::FAILURE,
        GateStatus::Degraded => ExitCode::SUCCESS,
        GateStatus::Fail => ExitCode::FAILURE,
    }
}

fn cmd_docs(args: &[String]) -> ExitCode {
    if has_flag(args, "--write") {
        let project_root = flag_value(args, "--dir")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        return match write_project_docs(&project_root) {
            Ok(written) if written.is_empty() => {
                println!("scion docs: up to date");
                ExitCode::SUCCESS
            }
            Ok(written) => {
                for path in written {
                    println!("wrote {}", path.display());
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if !(has_flag(args, "--llms") || args.is_empty()) {
        eprintln!("usage: scion docs --llms [--index | --topic <name>] | --write [--dir <path>]");
        return ExitCode::FAILURE;
    }
    if let Some(topic) = flag_value(args, "--topic") {
        match generate_topic_reference(&topic) {
            Some(body) => {
                print!("{body}");
                ExitCode::SUCCESS
            }
            None => {
                eprintln!(
                    "error: unknown topic '{topic}' (expected one of: {})",
                    TOPICS.join(", ")
                );
                ExitCode::FAILURE
            }
        }
    } else if has_flag(args, "--index") {
        print!("{}", generate_llms_index());
        ExitCode::SUCCESS
    } else {
        print!("{}", generate_llms_txt());
        ExitCode::SUCCESS
    }
}

fn cmd_devices(args: &[String]) -> ExitCode {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!("usage: scion devices [--ios] [--json]");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--ios") {
        return match scion_cli::ios_deploy::run_devices_ios(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    let devices = list_devices();
    println!(
        "{}",
        serde_json::to_string_pretty(&devices).unwrap_or_default()
    );
    ExitCode::SUCCESS
}

fn cmd_deploy(args: &[String]) -> ExitCode {
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!(
            "usage: scion deploy --ios [--p12 <path> --profile <path>] [--app <bundle.app>|--package <name>] \
             [--target <id|name|kind>|--udid <udid>] [--bundle-id <id>] [--release] [--phonycode] \
             [--out <ipa>] [--install-profile] [--sign-only] [--no-sign] [--no-install] \
             [--launch] [--logs] [--timeout <secs>] [--stop-on <marker>] \
             [--env KEY=VAL]... [--arg ARG]... [--json]"
        );
        return ExitCode::SUCCESS;
    }
    if !args.iter().any(|a| a == "--ios") {
        eprintln!("error: `scion deploy` currently requires `--ios`");
        return ExitCode::FAILURE;
    }
    match scion_cli::ios_deploy::parse_deploy_args(args)
        .and_then(|opts| scion_cli::ios_deploy::run_deploy_ios(&opts).map(|_| ()))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_run(args: &[String]) -> ExitCode {
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!(
            "usage: scion run --ios [--device | --target <id|name|usb|sim|vphone>] \
             [--p12 <path> --profile <path>] [--package <name>] [--features <csv>] \
             [--bundle-id <id>] [--udid <udid>] [--release] [--phonycode] [--logs] \
             [--timeout <secs>] [--env KEY=VAL]... [--arg ARG]..."
        );
        return ExitCode::SUCCESS;
    }
    if !args.iter().any(|a| a == "--ios") {
        eprintln!("error: `scion run` requires `--ios` (use `scion dev` for interactive hot reload)");
        return ExitCode::FAILURE;
    }
    let has_target_route = args.iter().any(|a| {
        matches!(
            a.as_str(),
            "--device" | "--target" | "-t" | "--udid" | "--p12" | "--phonycode"
        )
    });
    if !has_target_route {
        // Without `--device`/`--target`/`--phonycode`, hand off to `scion dev --device sim`.
        let mut dev_args = vec!["--device".to_string(), "sim".to_string()];
        for a in args {
            if a != "--ios" {
                dev_args.push(a.clone());
            }
        }
        return cmd_dev(&dev_args);
    }
    match scion_cli::ios_deploy::run_ios_device(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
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

/// Resolves the `--backend` flag (default `auto`) to a concrete host codegen driver, probing
/// `PATH` for `flint` / `rustc_codegen_cranelift`. Returns `None` only when an explicit value is
/// unrecognized (so the caller can keep its default behavior).
fn resolve_dev_backend(args: &[String]) -> Option<scion_cli::backend::ResolvedBackend> {
    let requested = match flag_value(args, "--backend") {
        Some(v) => scion_cli::backend::parse_backend(&v)?,
        None => scion_cli::backend::DevBackend::Auto,
    };
    Some(scion_cli::backend::resolve_backend_on_path(requested))
}

fn cmd_dev(args: &[String]) -> ExitCode {
    let project_root = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let toml = scion_cli::scion_toml::ScionToml::load(&project_root).ok();
    let from_toml = |key: &str| toml.as_ref().and_then(|t| t.get(key)).map(|v| v.trim_matches('"').to_string());
    let package = flag_value(args, "--package").or_else(|| from_toml("dev.package")).unwrap_or_else(|| "hello-lippie".to_string());
    let once = has_flag(args, "--once");
    if has_flag(args, "--qr") {
        let port = flag_value(args, "--port")
            .and_then(|p| p.parse().ok())
            .unwrap_or(8787u16);
        let host = flag_value(args, "--host");
        return match scion_cli::go::run_dev_qr(&project_root, &package, host.as_deref(), port, once) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if !once {
        return cmd_hot_dev(args, project_root, package, from_toml("dev.entry"), from_toml("dev.guest"));
    }
    let platform = flag_value(args, "--platform").unwrap_or_else(|| "ios".to_string());
    let initial_screen = scion_cli::verify::resolve_initial_screen(flag_value(args, "--screen").as_deref());
    if let Some(screen) = initial_screen.as_deref() {
        eprintln!("scion dev: deep-launching screen -> {screen}");
    }
    if let Some(backend) = resolve_dev_backend(args) {
        eprintln!("scion dev: codegen backend -> {}", backend.label());
    }

    match run_dev(&DevOptions {
        platform,
        package,
        project_root,
        once,
        initial_screen,
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `scion dev`: the interactive hot-reload loop.
fn cmd_hot_dev(args: &[String], project_root: PathBuf, package: String, entry: Option<String>, guest: Option<String>) -> ExitCode {
    use scion_cli::hot_dev::{Device, HotDevOptions};
    let port = flag_value(args, "--port").and_then(|p| p.parse().ok()).unwrap_or(scion_core::devtools::DEFAULT_PORT);
    let device = match (flag_value(args, "--host"), flag_value(args, "--device"), flag_value(args, "--platform")) {
        (Some(host), _, _) | (None, Some(host), _) => Device::parse(&host, port),
        (None, None, Some(platform)) => Device::parse(if platform == "ios" { "sim" } else { &platform }, port),
        (None, None, None) => Ok(Device::Simulator),
    };
    let device = match device {
        Ok(device) => device,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let options = HotDevOptions {
        package,
        project_root,
        device,
        port,
        token: flag_value(args, "--token").or_else(|| std::env::var("SCION_DEV_TOKEN").ok()),
        no_watch: has_flag(args, "--no-watch"),
        no_install: has_flag(args, "--no-install"),
        guest: flag_value(args, "--guest").or(guest),
        entry: flag_value(args, "--entry").or(entry).unwrap_or_else(|| "build_app".to_string()),
        keys: flag_value(args, "--keys"),
    };
    match scion_cli::hot_dev::run(options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_mcp(args: &[String]) -> ExitCode {
    // The workspace tools are confined to `--root` (default: the current directory).
    let root = flag_value(args, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let workspace = match scion_cli::workspace::Workspace::open(&root, has_flag(args, "--read-only")) {
        Ok(ws) => ws,
        Err(err) => {
            eprintln!("scion mcp error: {err}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!(
        "scion mcp: workspace root {}{}",
        workspace.root().display(),
        if workspace.is_read_only() { " (read-only)" } else { "" }
    );
    let mut server = McpServer::new_hello_lippie().with_workspace(workspace);

    // Default (no `--host`): line-delimited JSON-RPC over stdio for local coding agents.
    let Some(host) = flag_value(args, "--host") else {
        return match server.run_stdio() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("scion mcp error: {err}");
                ExitCode::FAILURE
            }
        };
    };

    let port: u16 = match flag_value(args, "--port").map(|p| p.parse()) {
        Some(Ok(p)) => p,
        Some(Err(_)) => {
            eprintln!("scion mcp error: invalid --port");
            return ExitCode::FAILURE;
        }
        None => 7332,
    };

    // A non-loopback bind is remotely reachable: require a random bearer session token.
    let token = if scion_cli::mcp::is_loopback_host(&host) {
        None
    } else {
        match scion_ota::random_hex_32() {
            Ok(tok) => {
                println!("SCION_MCP_TOKEN={tok}");
                println!(
                    "scion mcp: non-loopback host {host}; clients must send `Authorization: Bearer {tok}`"
                );
                Some(tok)
            }
            Err(err) => {
                eprintln!("scion mcp error: failed to generate session token: {err}");
                return ExitCode::FAILURE;
            }
        }
    };

    eprintln!("scion mcp: serving HTTP JSON-RPC on http://{host}:{port}");
    match server.serve_http(&host, port, token) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("scion mcp error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_verify(args: &[String]) -> ExitCode {
    let project_root = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let screen = flag_value(args, "--screen");
    // Inside the framework checkout (or with --reference) the audit covers the reference app;
    // in an app it covers that app's `build_app`.
    if has_flag(args, "--reference") || is_framework_checkout(&project_root) {
        let report = match screen {
            Some(screen) => run_verify_hello_lippie_on_screen(Some(&screen)),
            None => run_verify_hello_lippie(),
        };
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
        return if report.passed { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    match run_verify_project(&project_root, screen.as_deref()) {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            if report["passed"] == true { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `scion build --ios [...]` (Phonycode/pure-Rust iOS `.app`+`.ipa` build) or
/// `scion build --release --platform <ios|android>`: the release cross-compile `scion ship` does,
/// stopping before packaging, with the symbols exported to `dist/symbols/`.
fn cmd_build(args: &[String]) -> ExitCode {
    if has_flag(args, "--ios") {
        return match scion_cli::phonycode_cli::run_build(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if !has_flag(args, "--release") {
        eprintln!("usage: scion build --release --platform <ios|android> [--package <name>] [--dir <path>] [--abi <list>]\n       scion build --ios --package <name> [--release] [--phonycode] [--out <ipa>] [--p12 <path> --profile <path>]\n  (debug builds: `scion dev`)");
        return ExitCode::FAILURE;
    }
    let platform_raw = flag_value(args, "--platform").unwrap_or_else(|| "ios".to_string());
    let platform = match ShipPlatform::parse(&platform_raw) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let project_root = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let package = flag_value(args, "--package").unwrap_or_else(|| {
        std::fs::read_to_string(project_root.join("Cargo.toml"))
            .ok()
            .and_then(|toml| {
                toml.lines()
                    .skip_while(|l| l.trim() != "[package]")
                    .find_map(|l| l.trim().strip_prefix("name").and_then(|r| r.trim().strip_prefix('=')).map(|v| v.trim().trim_matches('"').to_string()))
            })
            .unwrap_or_else(|| "hello-lippie".to_string())
    });
    let mut opts = ShipOptions::new(platform, package, project_root);
    opts.with_local_ai = has_flag(args, "--with-local-ai");
    if let Some(abi_raw) = flag_value(args, "--abi") {
        opts.android_abis = abi_raw.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    }
    match scion_cli::ship::build_release_with_symbols(&opts) {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_identity(args: &[String]) -> ExitCode {
    match scion_cli::identity::run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_ship_status(args: &[String]) -> ExitCode {
    let rows = scion_cli::shell_cache::ship_status(&scion_cli::paths::scion_home());
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&rows).unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    if rows.is_empty() {
        println!("No native shells cached. `scion ship --stage post-dev` caches one.");
    }
    for row in rows {
        println!(
            "{:<10} {:<7} {:<12} {:>10} {:>5}h  {} {}",
            row.stage,
            row.platform,
            row.fingerprint.get(..12).unwrap_or(&row.fingerprint),
            scion_cli::ship::format_bytes(row.bytes),
            row.age_secs / 3600,
            row.package.as_deref().unwrap_or("(unfinished)"),
            row.version.unwrap_or_default(),
        );
    }
    ExitCode::SUCCESS
}

fn cmd_ship(args: &[String]) -> ExitCode {
    if has_flag(args, "--status") {
        return cmd_ship_status(args);
    }
    let stage = match flag_value(args, "--stage").map(|raw| BuildStage::parse(&raw)).transpose() {
        Ok(stage) if stage.is_some() || !has_flag(args, "--stage") => stage,
        Ok(_) => {
            eprintln!("error: --stage expects dev, post-dev or production");
            return ExitCode::FAILURE;
        }
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    if stage == Some(BuildStage::Dev) && has_flag(args, "--go") {
        let package = flag_value(args, "--guest").into_iter().collect::<Vec<_>>();
        return match scion_cli::go::run(&package) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        };
    }
    let platform_raw = flag_value(args, "--platform").unwrap_or_else(|| "ios".to_string());
    let platform = match ShipPlatform::parse(&platform_raw) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };

    let package = flag_value(args, "--package").unwrap_or_else(|| "hello-lippie".to_string());
    let project_root = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let mut opts = ShipOptions::new(platform, package, project_root);
    if let Some(out) = flag_value(args, "--out-dir") {
        opts.out_dir = PathBuf::from(out);
    }
    if let Some(ver) = flag_value(args, "--version") {
        opts.version = ver;
    }
    if let Some(bn) = flag_value(args, "--build-number").and_then(|v| v.parse::<u32>().ok()) {
        opts.build_number = bn;
    }
    opts.bundle_id = flag_value(args, "--bundle-id");
    opts.dry_run = has_flag(args, "--dry-run");
    opts.strict = has_flag(args, "--strict");
    opts.ad_hoc = has_flag(args, "--ad-hoc");
    opts.static_check_only = has_flag(args, "--static-only");
    opts.with_local_ai = has_flag(args, "--with-local-ai");
    opts.cloud = has_flag(args, "--cloud");
    if let Some(img) = flag_value(args, "--tart-image") {
        opts.tart_image = img;
    }
    opts.p12_path = flag_value(args, "--p12").map(PathBuf::from);
    opts.p12_password = flag_value(args, "--p12-password");
    opts.cert_path = flag_value(args, "--cert").map(PathBuf::from);
    opts.key_path = flag_value(args, "--key").map(PathBuf::from);
    opts.provisioning_profile = flag_value(args, "--provisioning-profile").map(PathBuf::from);
    opts.export_archive = has_flag(args, "--export-archive");
    opts.upload = has_flag(args, "--upload");

    if let Some(fmt_raw) = flag_value(args, "--format") {
        match AndroidFormat::parse(&fmt_raw) {
            Ok(fmt) => opts.android_format = fmt,
            Err(err) => {
                eprintln!("error: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(abi_raw) = flag_value(args, "--abi") {
        opts.android_abis = abi_raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
    opts.keystore_path = flag_value(args, "--keystore").map(PathBuf::from);
    opts.keystore_alias = flag_value(args, "--ks-alias");
    opts.keystore_pass = flag_value(args, "--ks-pass");
    opts.key_pass = flag_value(args, "--key-pass");

    opts.stage = stage;
    opts.force_rebuild = has_flag(args, "--force-rebuild");
    opts.signing_identity = flag_value(args, "--identity");
    opts.team_id = flag_value(args, "--team-id");
    opts.guest = flag_value(args, "--guest");
    opts.wasm = flag_value(args, "--wasm").map(PathBuf::from);
    if stage.is_some() && !has_flag(args, "--format") {
        opts.android_format = AndroidFormat::Aab;
    }

    let shipped = match stage {
        Some(_) => run_release(&opts).map(|report| (report.ok, serde_json::to_string_pretty(&report))),
        None => run_ship(&opts).map(|report| (report.ok, serde_json::to_string_pretty(&report))),
    };
    // A dev build does not reach users, so patches need not match it.
    let releases = !opts.dry_run && stage != Some(BuildStage::Dev);
    match shipped {
        Ok((ok, report)) => {
            if ok && releases
                && let Err(err) = std::fs::write(
                    opts.project_root.join("scion-abi.lock"),
                    scion_wasm_abi::native_abi_fingerprint(),
                ) {
                    eprintln!("{err}");
                    return ExitCode::FAILURE;
                }
            if ok && releases {
                scion_cli::cache::spawn_background_eviction(Some(&opts.package));
            }

            println!("{}", report.unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!(
                "{}",
                serde_json::json!({ "ok": false, "error": err })
            );
            ExitCode::FAILURE
        }
    }
}

fn cmd_sdk(args: &[String]) -> ExitCode {
    let Some(action) = args.first().map(String::as_str) else {
        eprintln!("usage: scion sdk <status|verify|pin|import-ios|ios-status> [--dir <path>] [--json]");
        return ExitCode::FAILURE;
    };
    let rest = &args[1..];
    let project_root = flag_value(rest, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let as_json = has_flag(rest, "--json");

    match action {
        "import-ios" => {
            let Some(sdk_arg) = rest.iter().find(|a| !a.starts_with('-')) else {
                eprintln!("usage: scion sdk import-ios <path-to-iPhoneOS.sdk> [--json]");
                return ExitCode::FAILURE;
            };
            let config_path = scion_ios_deploy::default_sdks_config_path();
            match scion_ios_deploy::import_ios_sdk(std::path::Path::new(sdk_arg), &config_path) {
                Ok(imported) => {
                    let toolchain = scion_ios_deploy::detect_phonycode_toolchain(&config_path);
                    if as_json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "ok": true,
                                "config_path": config_path.display().to_string(),
                                "sdk": imported,
                                "toolchain": toolchain,
                            }))
                            .unwrap_or_default()
                        );
                    } else {
                        println!(
                            "Imported iPhoneOS SDK {} (deployment target >= {}) -> {}",
                            imported.version,
                            imported.deployment_target,
                            config_path.display()
                        );
                        println!("  SDK path: {}", imported.path.display());
                        if !toolchain.diagnostics.is_empty() {
                            println!("  Remaining host setup:");
                            for diag in &toolchain.diagnostics {
                                println!("    - {diag}");
                            }
                        } else {
                            println!("  Phonycode cross-build toolchain: READY");
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    if as_json {
                        eprintln!("{}", serde_json::json!({ "ok": false, "error": err.to_string() }));
                    } else {
                        eprintln!("error: {err}");
                    }
                    ExitCode::FAILURE
                }
            }
        }
        "ios-status" => {
            let config_path = scion_ios_deploy::default_sdks_config_path();
            let status = scion_ios_deploy::detect_phonycode_toolchain(&config_path);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).unwrap_or_default()
                );
            } else {
                println!(
                    "Phonycode iOS SDK status (ready={}, config={})",
                    status.ready,
                    config_path.display()
                );
                match &status.sdk {
                    Some(sdk) => println!(
                        "  SDK:    {} (iOS {}, deployment target {}, source={})",
                        sdk.path.display(),
                        sdk.version,
                        sdk.deployment_target,
                        sdk.source
                    ),
                    None => println!("  SDK:    <not configured>"),
                }
                println!(
                    "  Target: aarch64-apple-ios ({})",
                    if status.rust_ios_target_installed { "installed" } else { "missing" }
                );
                println!("  clang:  {}", status.clang.as_deref().unwrap_or("<missing>"));
                println!("  lld:    {}", status.lld.as_deref().unwrap_or("<missing>"));
                for diag in &status.diagnostics {
                    println!("  hint:   {diag}");
                }
            }
            ExitCode::SUCCESS
        }
        "status" => match inspect_sdk_status(&project_root) {
            Ok(report) => {
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report).unwrap_or_default()
                    );
                } else {
                    println!(
                        "Scion SDK status (lockfile={}, ok={})",
                        report.lockfile_path, report.ok
                    );
                    for a in &report.artifacts {
                        println!(
                            "  [{}] {:12} {} (actual={})",
                            if a.matches { "OK" } else { "DIFF" },
                            a.name,
                            a.path,
                            a.actual_sha256.as_deref().unwrap_or("<missing>")
                        );
                    }
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        "verify" => match verify_sdk_lockfile(&project_root) {
            Ok(report) => {
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report).unwrap_or_default()
                    );
                } else {
                    println!(
                        "scion sdk verify: PASS ({} pinned runner artifacts verified)",
                        report.artifacts.len()
                    );
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                if as_json {
                    eprintln!("{}", serde_json::json!({ "ok": false, "error": err }));
                } else {
                    eprintln!("scion sdk verify: FAIL — {err}");
                }
                ExitCode::FAILURE
            }
        },
        "pin" => match write_sdk_lockfile(&project_root) {
            Ok(lock) => {
                if as_json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&lock).unwrap_or_default()
                    );
                } else {
                    println!(
                        "Pinned scion.lock (ios_shell={}, android_aar={}, android_dex={})",
                        &lock.ios_shell_sha256[..12],
                        &lock.android_aar_sha256[..12],
                        &lock.android_dex_sha256[..12],
                    );
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        },
        other => {
            eprintln!("unknown sdk subcommand '{other}' (expected status|verify|pin|import-ios|ios-status)");
            ExitCode::FAILURE
        }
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
