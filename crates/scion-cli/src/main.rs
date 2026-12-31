//! `scion` CLI binary entry point.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use scion_cli::check::{GateStatus, Skip, run_check, run_check_strict};
use scion_cli::dev::{DevOptions, run_dev, run_gc};
use scion_cli::device::{boot_device, list_devices, screenshot_device, tap_device};
use scion_cli::docs::{
    TOPICS, generate_llms_index, generate_llms_txt, generate_topic_reference,
};
use scion_cli::doctor::run_doctor_in;
use scion_cli::mcp::McpServer;
use scion_cli::project_docs::write_project_docs;
use scion_cli::receipts::ReceiptStore;
use scion_cli::paths::shared_target_dir;
use scion_cli::scaffold::{
    Architecture, ScionSource, scaffold_project_with_architecture, scaffold_project_with_template,
};
use scion_cli::sdlc::Methodology;
use scion_cli::templates::Template;
use scion_cli::sdk::{inspect_sdk_status, verify_sdk_lockfile, write_sdk_lockfile};
use scion_cli::skills::{
    BUNDLED_SKILLS, SkillTarget, find_skill, install_selected, install_skills, write_agents_md,
};
use scion_cli::release::{BuildStage, run_release};
use scion_cli::ship::{AndroidFormat, ShipOptions, ShipPlatform, run_ship};
use scion_cli::verify::{
    VerifyScope, audit_hello_lippie_scoped, is_framework_checkout, resolve_initial_screen, run_verify_hello_lippie,
    run_verify_project_scoped,
};

fn main() -> ExitCode {
    let code = dispatch();
    if code != ExitCode::SUCCESS && scion_cli::build_lock::contended() {
        return ExitCode::from(scion_cli::build_lock::CONTENTION_EXIT);
    }
    code
}

fn dispatch() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return ExitCode::SUCCESS;
    }
    if matches!(args[0].as_str(), "-V" | "--version") {
        println!("scion {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if let Some(usage) = scion_cli::help::requested(&help_text(), &args) {
        print!("{usage}");
        return ExitCode::SUCCESS;
    }

    if let Err(err) = known_options(&args) {
        if args[0] == "verify" {
            // Its stdout is a report either way.
            println!("{}", serde_json::json!({ "passed": false, "error": err }));
        }
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }

    // A script that asks can tell a no from a `scion` that does not know the question.
    let refused = if args[0] == "lock" && has_flag(&args, "--check") { ExitCode::from(3) } else { ExitCode::FAILURE };
    if let Err(err) = look_at_the_repository(&args) {
        if args[0] == "verify" {
            println!("{}", serde_json::json!({ "passed": false, "error": err }));
        }
        eprintln!("error: {err}");
        return refused;
    }

    if args[0] == "storage" && args.get(1).is_some_and(|sub| sub == "guard") {
        // Its exit code is that of the command it runs.
        return ExitCode::from(u8::try_from(scion_cli::storage::guard::run(&args[2..])).unwrap_or(1));
    }
    match args[0].as_str() {
        "api" | "web" | "ota" | "ai" | "go" | "cache" | "storage" | "clean" | "plugin" | "diagnose"
        | "knowledge" | "compose" | "handoff" => {
            let result = match args[0].as_str() {
                "api" => scion_cli::api::run(&args[1..]).map_err(|err| format!("error: {err}").into()),
                "web" => scion_cli::web::run(&args[1..]),
                "ota" => scion_cli::ota::run(&args[1..]),
                "ai" => scion_cli::ai::run(&args[1..]),
                "cache" => scion_cli::cache::run(&args[1..]),
                "storage" => scion_cli::storage::run(&args[1..]),
                "clean" => scion_cli::cache::run_clean(&args[1..]),
                "plugin" => scion_cli::plugin::run(&args[1..]).map_err(Into::into),
                "diagnose" => scion_cli::diagnose::run(&args[1..]),
                "knowledge" => scion_cli::knowledge::run(&args[1..]),
                "compose" => scion_cli::compose::run(&args[1..]),
                "handoff" => scion_cli::handoff::run(&args[1..]),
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
        "lock" => match scion_cli::lockfile::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                refused
            }
        },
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
        "build-lock" => ExitCode::from(u8::try_from(scion_cli::build_lock::run(&args[1..])).unwrap_or(1)),
        other => {
            eprintln!("{}", scion_cli::help::unknown_command(&help_text(), other));
            ExitCode::FAILURE
        }
    }
}

/// Before any command starts the first Cargo: a file in the app can name the Cargo. A command that builds also says what else such a
/// file decides, and when the framework is not there. `scion dev` says when it is not the one that the app names.
fn look_at_the_repository(args: &[String]) -> Result<(), String> {
    let builds = ["ai", "bench", "build", "check", "deploy", "dev", "go", "lock", "mcp", "open", "ota", "plugin", "run", "ship", "verify", "web"];
    let named = flag_value(args, "--dir").or_else(|| flag_value(args, "--root")).map_or_else(|| PathBuf::from("."), PathBuf::from);
    // `scion check <path>`, wherever the path stands among its options.
    let operands = scion_cli::help::operands(args).ok().flatten().unwrap_or_default().into_iter().map(PathBuf::from).filter(|it| it.is_dir());
    for root in std::iter::once(named).chain(operands) {
        let decided = scion_cli::repository::look(&root)?;
        if !builds.contains(&args[0].as_str()) {
            continue;
        }
        for note in decided.notes {
            eprintln!("[scion {}] {note}", args[0]);
        }
        if let Some(missing) = scion_cli::framework_lock::missing(&root) {
            return Err(missing);
        }
        if args[0] == "dev"
            && let Some(difference) = scion_cli::framework_lock::difference(&root)?
        {
            eprintln!("[scion dev] {difference}");
        }
    }
    Ok(())
}

/// Refuses options that the command would ignore, and a password among them before anything repeats it.
fn known_options(args: &[String]) -> Result<(), String> {
    if args[0] == "ship" {
        scion_cli::signing::refuse_secret_arguments(&args[1..])?;
    }
    scion_cli::help::operands(args).map(|_| ())
}

/// The path among the arguments of `command`, else the current directory.
fn path_operand(command: &[&str], args: &[String]) -> PathBuf {
    let line: Vec<String> = command.iter().map(ToString::to_string).chain(args.iter().cloned()).collect();
    let given = scion_cli::help::operands(&line).ok().flatten().and_then(|found| found.first().map(PathBuf::from));
    given.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

fn print_help() {
    println!("{}", help_text());
}

fn help_text() -> String {
    format!(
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
    ai init|test                        `init` sets up nothing yet and says why; `test` runs AI tests (no --with-local-ai: unsupported)
    new screen <name> [--feature <name>]
                                        Add a screen and its test to a feature of this app
    new feature <name>                  Add a feature crate with a screen, a test and a tab
    new <name> [--dir <path>] [--scion-path <framework-dir>] [--with-skills]
        [--architecture <starter|standard|enterprise|fullstack>]
                                        Scaffold a minimal Safe Rust app + .mcp.json. An architecture
                                        adds crates for its layers: standard has the rules (domain),
                                        enterprise also ports and stores (app-core, infra-device),
                                        fullstack also a server (backend, api-contract, infra-api)
    lock [--dir <app>] [--check [--store]]
                                        Bring Cargo.lock along with a Cargo.toml that was changed by hand,
                                        and show what comes in. Take over the framework as it is now, in
                                        scion.lock, and show its commits. No build changes either file.
                                        --check changes nothing and says whether the framework is another
                                        one; with --store that is an error
    add <module...> | add --list        Enable native SDK modules (push, camera, photos, audio,
                                        biometrics, location, secure-store, sqlite, ...): writes the
                                        [sdk] block in scion.toml and reports the Cargo features,
                                        frameworks, permissions and privacy keys they introduce
    doctor [--dir <path>] [--json]      Verify toolchains, and audit the app against store rules
                                        (16 KB pages, manifests, privacy; also gates `ship`)
    check [path] [--strict] [--static-only] [--json] [--require-tools]
                                        Static guardrails + cargo check with a gate receipt
                                        (--strict adds docs-sync and the 2.5.2 release-binary
                                        audit; a check that could not run here, for want of an
                                        SDK or a built iOS release, reports DEGRADED, and
                                        --require-tools makes that a failure)
    diagnose [--log <file>|-] [--json] [--full] [--save]
                                        Classify a failed build, test or deploy from its log
                                        (--save keeps a local, unverified incident)
    knowledge search|show|list|validate|record|receipt|incidents|evaluate
                                        Verified past investigations, offline (--help for options)
    compose --plan <plan.json|-> [--out <path>] | --example <name> [--v2] | --schema [--v2] | --json-schema
                                        Render a screen from a plan of validated operations
                                        (state, derived, inputs, buttons, forms, grids, actions)
    handoff [--base <ref>] [--next <text>] [--out <file>] [--json]
                                        A compact record for the next session: commits, verified
                                        knowledge, what not to repeat, open items, next action
    api search <words> | show <item> | platforms [name] [--json]
                                        Look up the real API: signature, source line, example and
                                        iOS / Android / Web support (exit 1 when it does not exist)
    docs --task <text|file|-> [--budget <tokens>] [--error <log|text>] [--have <names>] [--json]
                                        What one task needs from the guide and the API: a recipe,
                                        exact signatures, platform limits (--section <name>, --guide)
    docs --llms [--index | --topic <name>]
                                        Emit llms.txt reference, root index, or one topic guide
                                        (an unknown topic lists them all)
    docs --write [--dir <path>]         Regenerate ARCHITECTURE.md and llms.txt from the code
    device <list|boot|screenshot|tap>   Unified JSON device hub (iOS simctl + Android adb/emulator)
    devices --ios [--json]              List all iOS targets (usb, wifi, sim) purely in Rust
    deploy --ios [--p12 <file> --profile <file>] [--app <bundle.app>|--package <name>]
                 [--target <id|name|kind>] [--bundle-id <id>] [--release] [--phonycode]
                 [--out <ipa>] [--launch] [--logs] [--timeout <N>] [--json]
                                        Sign (apple-codesign), install (usbmuxd/simctl), launch,
                                        and stream logs purely in Rust
    phonycode <doctor|devices|build|run|screenshot>
                                        Xcode-free iOS build and signing (on a Mac) & target driver
    run --ios [--device | --target <id|usb|sim>] [--p12 <file> --profile <file>]
              [--package <name>] [--release] [--phonycode] [--logs]
                                        Build and run on a physical iPhone or Simulator, from a Mac.
                                        A virtual iPhone is blocked, pending legal review
    dev [--device <sim|mac|ios|android|host:port>] [--package <name>] [--no-watch] [--no-install]
        [--window <phone|small|large|tablet|WxH>] [--guest <package>] [--entry <fn>] [--keys <rR...>] [--token <pairing token>]
        Interactive hot reload: r reload (keep state), R restart, p perf HUD, d DevTools,
        c clear, q quit. Builds, installs and launches the app on sim and android first
        (ANDROID_SERIAL names one of several). Saving .rs reloads; *.tokens.json / .metal / .agsl patch live.
                                        mac: the app in a window on this Mac, real UIKit without a
                                        Simulator. The default for iOS when no Simulator is booted
                                        and no iPhone is attached.
    dev --once --platform <ios|android> [--device mac] [--package <name>] [--screen <route>]
                                        Build and package a debug app once, and install and launch it
                                        on the booted Simulator or attached Android device, if there is
                                        one (--screen deep-launches a single screen, iOS only)
    mcp [--root <dir>] [--read-only] [--allow-network] [--host <addr>] [--port <n>]
                                        Start the JSON-RPC 2.0 MCP server (stdio by default;
                                        HTTP when --host is set; non-loopback hosts require a
                                        printed SCION_MCP_TOKEN bearer token). Workspace tools
                                        (search, patch_apply, scion_check, scion_verify) are
                                        confined to --root (default: cwd); --read-only refuses
                                        what writes and what runs the app. The app an agent drives
                                        reaches this computer only, on a Mac; --allow-network lets
                                        its requests out, and a tap can then order or pay
    build --release --platform <ios|android> [--package <name>] [--dir <path>] [--abi <list>]
                                        Release cross-compile with crash symbols exported to
                                        dist/symbols/ (iOS .dSYM, Android unstripped .so, manifest)
    ui list | eject <name>              List or copy a component's source into the app
    verify [--dir <path>] [--screen <route> | --all-screens] [--reference] [--summary]
                                        Multi-viewport + accessibility + parity layout audit (JSON)
                                        of every screen the app in the current project declares in
                                        Route::every_route (--all-screens: fail when it declares
                                        none; --screen: only that one; --reference: hello-lippie;
                                        --summary: failing scenarios in full, passing ones by name)
    verify --gate [--dir <path>]        The tests of the app, `scion check --strict` and every screen, with one
                                        short answer: what each found, and why where it failed
    verify --native [--dir <path>] [--screen <route>] [--look <name,...>] [--out <dir>]
           [--device mac|sim] [--baseline <dir> [--write-baseline]] [--summary]
                                        The same screens in the real UIKit host on this Mac, or on
                                        the booted Simulator (which has one size): a
                                        picture and the tree of native views of each, in light,
                                        dark, large type, right to left and four sizes; what is
                                        cut, covered, off the screen, too small or without a label
                                        there; and what changed since the pictures in --baseline
    devtools [--port 9339] [--http-port 9340] [--tui | --json [--seconds N]] [--no-open]
                                        Live profiler + inspector for a running debug app (browser
                                        dashboard; adb forward for Android, direct for Simulator)
    devtools --snapshot | --inspect <node> | --inspect-mode on|off | --overlay on|off
                                        One-shot inspector commands, printed as JSON
    bench [SCENARIO...] [--platform <ios|android|host>] [--seconds N] [--max-p99-ms 8.33]
          [--budget-multiplier 1.0] [--max-dropped N] [--hz 120 (host)] [--json]
                                        Frame-time benchmark: P50/P95/P99/P99.9, dropped vsyncs,
                                        motion-step and touch-to-frame time, CPU (device), startup,
                                        peak RSS; scenarios virtual_list_1000, theme_rebuild,
                                        hero_morph, glass_shader_scroll, motion_single,
                                        motion_swarm, scroll_motion_state, navigation_churn
    identity [--tolerance 0.5] [--width 360.0] [--json]
                                        Cross-platform frame-identity & 44x44 touch-target audit
    ship --platform <ios|android> [--format apk|aab] [--abi <list>] [--ad-hoc] [--dry-run] [--cloud] [--upload]
                                        Pre-flight audit, release build, pure-Rust iOS/Android signing
    ship --stage <dev|post-dev|production> --platform <ios|android> [--go] [--guest <pkg>|--wasm <file>] [--force-rebuild]
                                        Staged release: local build, TestFlight/Play Internal, or
                                        store. Reuses the cached native shell when nothing native
                                        changed
    ship --status [--json]              List the cached native shells
    open ios [--package <name>] [--new-extension <name>] [--no-open]
                                        Generate .scion/ios/App.xcodeproj and open it in Xcode
    sdk <status|verify|pin|import-ios|ios-status> [--dir <path>] [--json]
                                        Inspect/verify scion.lock runner checksums or import an external iPhoneOS.sdk
    plugin search [query] [--category <cat>] [--tier a|b|c] [--json]
                                        Search the 151-plugin catalog
    plugin info <slug>                  Show a plugin's permissions, secrets and Rust quickstart
    plugin add <slug>... [--dir <app>] [--force]
                                        Install plugins into Cargo.toml and scion.toml
    skills list | install [path] [--target claude|codex|agents|all] [--skill <name>|all]
                                        List or install the bundled skills + references + AGENTS.md
    cache status [--json]               Show disk usage of the shared caches and local target/ dirs
    cache prune [--days 7] [--max-gb 8] [--all] [--dry-run] [--json]
                                        Evict least-recently-used build artifacts
    storage [inspect|clean|reclaim|duplicates|budget|preflight|guard] [--json]
                                        What Scion and Cargo keep on disk, what of it can go, and the
                                        free space a build must leave (--help for options)
    clean [path]                        Remove a project's local target/ (keeps target/ship)
    gc [--max-age-days <N>] [--dry-run] Prune stale target cache & unavailable simulators
    build-lock run [--dir <path>] [--timeout <secs> | --no-wait] [--json] -- <command...>
                                        Run a cargo command that no scion build or cleanup can overlap
                                        (exits 75 if the lock stays busy)
    build-lock status [--dir <path>] [--json]
                                        Show who holds the build lock
"#,
        env!("CARGO_PKG_VERSION")
    )
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].clone())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

/// `scion new screen` and `scion new feature`, in the app the current directory is in.
fn cmd_new_part(kind: &str, args: &[String]) -> ExitCode {
    let Some(name) = args.first().filter(|a| !a.starts_with('-')) else {
        eprintln!("usage: scion new screen <name> [--feature <name>]\n       scion new feature <name>");
        return ExitCode::FAILURE;
    };
    let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let added = match kind {
        "screen" => scion_cli::grow::add_screen(&dir, name, flag_value(args, "--feature").as_deref()),
        _ => scion_cli::grow::add_feature(&dir, name),
    };
    match added {
        Ok(added) => {
            print!("{added}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_new(args: &[String]) -> ExitCode {
    if let Some(kind @ ("screen" | "feature")) = args.first().map(String::as_str) {
        return cmd_new_part(kind, &args[1..]);
    }
    let Some(name) = args.first().filter(|a| !a.starts_with('-')) else {
        eprintln!("usage: scion new <name> [--dir <parent>] [--scion-path <framework-dir>] [--template <blank|commerce|social|dashboard>] [--architecture <starter|standard|enterprise|fullstack>] [--methodology <waterfall|agile|scrum|kanban|hybrid|devops>] [--with-skills]");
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
    let architecture = match flag_value(args, "--architecture") {
        Some(_) if template != Template::Blank => {
            Err(format!("the {} template is one crate, so it takes no --architecture", template.name()))
        }
        Some(raw) => Architecture::parse(&raw).map(Some),
        None => Ok(None),
    };
    let architecture = match architecture {
        Ok(architecture) => architecture,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let methodology = match flag_value(args, "--methodology").as_deref().map(Methodology::parse).transpose() {
        Ok(methodology) => methodology,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let created = match architecture {
        Some(architecture) => scaffold_project_with_architecture(&parent, name, &source, architecture),
        None => scaffold_project_with_template(&parent, name, &source, template),
    };
    match created {
        Ok(res) => {
            println!(
                "Created Scion project at {} (template: {}{})",
                res.root.display(),
                template.name(),
                architecture.map(|profile| format!(", architecture: {profile}")).unwrap_or_default()
            );
            for f in &res.files {
                println!("  + {f}");
            }
            if let Some(methodology) = methodology {
                match scion_cli::sdlc::begin(&res.root, methodology) {
                    Ok(files) => files.iter().for_each(|file| println!("  + {file}")),
                    Err(err) => {
                        eprintln!("error: {err}");
                        return ExitCode::FAILURE;
                    }
                }
                if let Some(next) = scion_cli::sdlc::judge(&res.root, &ReceiptStore::default()).and_then(|judged| judged.next) {
                    println!("Next: {next}");
                }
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
            let project_root = path_operand(&["skills", "install"], rest);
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
    let project_root = path_operand(&["check"], args);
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
        let not_run = report.receipt.checks.iter().filter(|check| check.skip == Some(Skip::NotRun));
        let not_run: Vec<&str> = not_run.map(|check| check.name).collect();
        if !not_run.is_empty() {
            println!("  NOT RUN: {}", not_run.join(", "));
        }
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
        for binary in &report.receipt.release_binaries {
            println!("    audited {}  {}", binary.sha256, binary.path);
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
    if scion_cli::task_context::handles(args) {
        return match scion_cli::task_context::run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    const FLAGS: &[&str] = &["--llms", "--index", "--topic", "--write", "--dir"];
    if let Some(flag) = args.iter().find(|a| a.starts_with('-') && !FLAGS.contains(&a.as_str())) {
        eprintln!("error: unknown option '{flag}' (expected one of: {})", FLAGS.join(" "));
        return ExitCode::FAILURE;
    }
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
        eprintln!("usage: scion docs --task <text> | --llms [--index | --topic <name>] | --write [--dir <path>]");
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
            "usage: scion run --ios [--device | --target <id|name|usb|sim>] \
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
        let line: Vec<String> = std::iter::once("dev".to_string()).chain(dev_args.iter().cloned()).collect();
        if let Err(err) = scion_cli::help::operands(&line) {
            eprintln!("error: {err}\n  Without --device or --target, `scion run --ios` is `scion dev` on the Simulator.");
            return ExitCode::FAILURE;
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
    let package = scion_cli::ship::resolve_package(
        &project_root,
        flag_value(args, "--package").or_else(|| from_toml("dev.package")),
    );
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
    let mac = match mac_window(args) {
        Ok(mac) => mac,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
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
        mac,
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// The window on this Mac that `scion dev` shows the app in: with `--device mac`, and for an iOS app that no device was
/// named for when this Mac is the only place it can go to.
fn mac_window(args: &[String]) -> Result<Option<scion_cli::mac_host::Window>, String> {
    use scion_cli::mac_host::{self, Window};
    let platform = flag_value(args, "--platform");
    let ios = platform.as_deref().is_none_or(|platform| platform == "ios");
    let chosen = match flag_value(args, "--host").or_else(|| flag_value(args, "--device")) {
        Some(device) if device == mac_host::DEVICE && !ios => {
            return Err(format!("--device {} shows iOS apps, not --platform {}", mac_host::DEVICE, platform.unwrap_or_default()));
        }
        Some(device) => device == mac_host::DEVICE,
        None => ios && mac_host::is_the_default(),
    };
    let window = flag_value(args, "--window").map(|value| Window::parse(&value)).transpose()?;
    if !chosen {
        return match window {
            Some(_) => Err(format!("--window sizes the window of `--device {}`", mac_host::DEVICE)),
            None => Ok(None),
        };
    }
    if !args.iter().any(|arg| arg == "--device" || arg == "--host") {
        eprintln!("scion dev: {}", mac_host::DEFAULT_NOTE);
    }
    Ok(Some(window.unwrap_or_default()))
}

/// `scion dev`: the interactive hot-reload loop.
fn cmd_hot_dev(args: &[String], project_root: PathBuf, package: String, entry: Option<String>, guest: Option<String>) -> ExitCode {
    use scion_cli::hot_dev::{Device, HotDevOptions};
    let port = flag_value(args, "--port").and_then(|p| p.parse().ok()).unwrap_or(scion_core::devtools::DEFAULT_PORT);
    let mac = match mac_window(args) {
        Ok(mac) => mac,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let device = match (flag_value(args, "--host"), flag_value(args, "--device"), flag_value(args, "--platform")) {
        _ if mac.is_some() => Ok(Device::Mac(mac.unwrap_or_default())),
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
    let mut server = McpServer::new_hello_lippie().with_workspace(workspace).allow_network(has_flag(args, "--allow-network"));
    if let Some(network) = server.network() {
        eprintln!("scion mcp: network {network}");
    }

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

/// `scion verify --native`: every screen in the UIKit host, on this Mac or on the booted Simulator.
fn cmd_verify_native(args: &[String], project_root: &std::path::Path) -> ExitCode {
    use scion_cli::verify::native::{NativeOptions, verify_native};
    let simulator = match flag_value(args, "--device").as_deref() {
        None | Some("mac") => false,
        Some("sim") => true,
        Some(other) => {
            eprintln!("error: `scion verify --native --device` is `mac` or `sim`, not `{other}`");
            return ExitCode::FAILURE;
        }
    };
    let options = NativeOptions {
        simulator,
        screen: resolve_initial_screen(flag_value(args, "--screen").as_deref()),
        looks: flag_value(args, "--look").iter().flat_map(|names| names.split(',')).map(|name| name.trim().to_string()).collect(),
        out: flag_value(args, "--out").map(PathBuf::from),
        baseline: flag_value(args, "--baseline").map(PathBuf::from),
        write_baseline: has_flag(args, "--write-baseline"),
    };
    match verify_native(project_root, &options) {
        Ok(report) => {
            eprintln!(
                "scion verify --native: {} screens, {} pictures in {}, {} blocking findings (tier: {})",
                report.screens.len(),
                report.total_scenarios,
                report.pictures,
                report.total_violations,
                report.tier
            );
            let passed = report.passed;
            let report = serde_json::to_value(&report).unwrap_or_default();
            let report = if has_flag(args, "--summary") { scion_cli::mcp::compact_verify_report(report) } else { report };
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            if passed { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(err) => {
            println!("{}", serde_json::json!({ "passed": false, "error": err }));
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_verify(args: &[String]) -> ExitCode {
    let project_root = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    if has_flag(args, "--gate") {
        if let Some(other) = args.iter().find(|arg| arg.starts_with("--") && !matches!(arg.as_str(), "--gate" | "--dir")) {
            eprintln!("error: --gate runs everything, and {other} belongs to `scion verify` alone");
            return ExitCode::FAILURE;
        }
        return match scion_cli::gate::run(&project_root) {
            Ok(stages) => {
                print!("{}", scion_cli::gate::render(&stages));
                if scion_cli::gate::passed(&stages) { ExitCode::SUCCESS } else { ExitCode::FAILURE }
            }
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if has_flag(args, "--native") {
        return cmd_verify_native(args, &project_root);
    }
    if let Some(native) = ["--look", "--out", "--device", "--baseline", "--write-baseline"].into_iter().find(|flag| args.iter().any(|arg| arg == flag)) {
        let err = format!("{native} belongs to `scion verify --native`");
        println!("{}", serde_json::json!({ "passed": false, "error": err }));
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }
    let scope = match resolve_initial_screen(flag_value(args, "--screen").as_deref()) {
        Some(_) if has_flag(args, "--all-screens") => {
            let err = "--screen and --all-screens ask for different things: give one of them";
            println!("{}", serde_json::json!({ "passed": false, "error": err }));
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
        Some(id) => VerifyScope::Screen(id),
        None if has_flag(args, "--all-screens") => VerifyScope::AllScreens,
        None => VerifyScope::Declared,
    };
    let covered = |routes: Option<String>| {
        if let Some(line) = routes {
            eprintln!("scion verify: {line}");
        }
    };
    let print = |report: serde_json::Value| {
        // A failed audit names what it is and what is known about it, on stderr so stdout stays JSON.
        if report["passed"] == false {
            let found = scion_cli::diagnose::retrieve(&report.to_string(), Some(&project_root));
            if !found.is_empty() {
                eprint!("{}", found.render());
            }
        }
        let report = if has_flag(args, "--summary") { scion_cli::mcp::compact_verify_report(report) } else { report };
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    };
    // Inside the framework checkout (or with --reference) the audit covers the reference app;
    // in an app it covers that app's `build_app`.
    if has_flag(args, "--reference") || is_framework_checkout(&project_root) {
        let report = match scope {
            VerifyScope::Declared => run_verify_hello_lippie(),
            other => audit_hello_lippie_scoped(&other),
        };
        covered(Some(report.routes.summary.clone()));
        print(serde_json::to_value(&report).unwrap_or_default());
        return if report.passed { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    match run_verify_project_scoped(&project_root, &scope) {
        Ok(report) => {
            let passed = report["passed"] == true;
            covered(report["routes"]["summary"].as_str().map(str::to_string));
            print(report);
            if passed { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Err(err) => {
            // stdout is JSON either way: an app that does not compile has a report too.
            print(serde_json::json!({ "passed": false, "error": err }));
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `scion build --ios [...]` (Phonycode/pure-Rust iOS `.app`+`.ipa` build) or
/// `scion build --release --platform <ios|android>`: the release cross-compile `scion ship` does,
/// stopping before packaging, with the symbols exported to `dist/symbols/`.
fn cmd_build(args: &[String]) -> ExitCode {
    if has_flag(args, "--with-local-ai") {
        eprintln!("error: {}", scion_cli::ai::local_ai_refusal("scion build"));
        return ExitCode::FAILURE;
    }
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
    let package = scion_cli::ship::resolve_package(&project_root, flag_value(args, "--package"));
    let mut opts = match ShipOptions::for_app(platform, package, project_root) {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(err) = opts.refuse_another_app() {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }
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
    if has_flag(args, "--with-local-ai") {
        eprintln!("error: {}", scion_cli::ai::local_ai_refusal("scion ship"));
        return ExitCode::FAILURE;
    }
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

    let project_root = flag_value(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let package = scion_cli::ship::resolve_package(&project_root, flag_value(args, "--package"));

    if let Err(err) = scion_cli::signing::refuse_secret_arguments(args) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }
    let mut opts = match ShipOptions::for_app(platform, package, project_root) {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(out) = flag_value(args, "--out-dir") {
        opts.out_dir = PathBuf::from(out);
    }
    if let Some(ver) = flag_value(args, "--version") {
        opts.version = ver;
    }
    if has_flag(args, "--build-number") {
        let Some(number) = flag_value(args, "--build-number").and_then(|v| v.parse::<u32>().ok())
        else {
            eprintln!(
                "error: --build-number expects a whole number from 0 to {}",
                u32::MAX
            );
            return ExitCode::FAILURE;
        };
        opts.build_number = number;
    }
    if let Some(id) = flag_value(args, "--bundle-id") {
        if let Err(err) = scion_cli::app_identity::check_bundle_id(&id, platform) {
            eprintln!("error: --bundle-id: {err}");
            return ExitCode::FAILURE;
        }
        opts.bundle_id = Some(id);
    }
    opts.dry_run = has_flag(args, "--dry-run");
    opts.strict = has_flag(args, "--strict");
    opts.ad_hoc = has_flag(args, "--ad-hoc");
    opts.static_check_only = has_flag(args, "--static-only");
    opts.cloud = has_flag(args, "--cloud");
    if let Some(img) = flag_value(args, "--tart-image") {
        opts.tart_image = img;
    }
    opts.p12_path = flag_value(args, "--p12").map(PathBuf::from);
    opts.cert_path = flag_value(args, "--cert").map(PathBuf::from);
    opts.key_path = flag_value(args, "--key").map(PathBuf::from);
    opts.provisioning_profile = flag_value(args, "--provisioning-profile").map(PathBuf::from);
    opts.export_archive = has_flag(args, "--export-archive");
    opts.upload = has_flag(args, "--upload");
    opts.allow_provisioning_updates = has_flag(args, "--allow-provisioning-updates");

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

    opts.stage = stage;
    opts.force_rebuild = has_flag(args, "--force-rebuild");
    opts.signing_identity = flag_value(args, "--identity");
    opts.team_id = flag_value(args, "--team-id");
    opts.guest = flag_value(args, "--guest");
    opts.wasm = flag_value(args, "--wasm").map(PathBuf::from);
    if stage.is_some() && !has_flag(args, "--format") {
        opts.android_format = AndroidFormat::Aab;
    }

    if let Err(err) = opts.refuse_another_app() {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
    }
    if let Err(err) = scion_cli::ios_deploy::require_ship_host(std::env::consts::OS, &opts) {
        eprintln!("error: {err}");
        return ExitCode::FAILURE;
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
        "import-ios" | "ios-status" => {
            let done = if action == "import-ios" {
                scion_cli::phonycode_cli::run_import_ios(std::env::consts::OS, rest)
            } else {
                scion_cli::phonycode_cli::run_ios_status(rest)
            };
            match done {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("error: {err}");
                    ExitCode::FAILURE
                }
            }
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
                // The table is there to be read, and a script reads the exit code.
                match verify_sdk_lockfile(&project_root) {
                    Ok(_) => ExitCode::SUCCESS,
                    Err(err) => {
                        eprintln!("scion sdk status: {err}");
                        ExitCode::FAILURE
                    }
                }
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
    let _lock = match (!dry_run).then(|| scion_cli::build_lock::hold_for_cleanup("scion gc")).transpose() {
        Ok(lock) => lock,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let report = run_gc(&shared_target_dir(), max_age_days, dry_run);
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    ExitCode::SUCCESS
}
