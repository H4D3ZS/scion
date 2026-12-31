//! The parts of an app that are kept apart, each by a planted violation in an app that `scion new` wrote:
//! what a screen shows from how it looks, the steps from the ports, the ports from what is behind them, and
//! the server from the app. And that a small app is asked for none of it.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use scion_cli::check::{CheckOutcome, CheckReport, GateCheck, Skip, run_check};
use scion_cli::scaffold::{Architecture, ScionSource, scaffold_project_with_architecture};

const HOME: &str = "crates/features/home/src/screens/home.rs";
const HOME_LIB: &str = "crates/features/home/src/lib.rs";
const STATE: &str = "crates/features/home/src/state.rs";
const PORTS: &str = "crates/app-core/src/ports.rs";
const STEPS: &str = "crates/app-core/src/counters.rs";
const DOMAIN: &str = "crates/domain/src/lib.rs";
const CONTRACT: &str = "crates/api-contract/src/lib.rs";
const DEVICE: &str = "crates/infra-device/src/lib.rs";

struct App {
    home: PathBuf,
    root: PathBuf,
    files: Vec<String>,
}

impl App {
    fn new(architecture: Architecture) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("scion-a8-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let home = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let source = ScionSource::built_from().unwrap();
        let made = scaffold_project_with_architecture(&home, "demo", &source, architecture).unwrap();
        Self { home, root: made.root, files: made.files }
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.root.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// The findings with `edit` made to `file`, which is as it was afterwards.
    fn with(&self, file: &str, edit: impl Fn(&str) -> String) -> Vec<String> {
        let before = self.read(file);
        let after = edit(&before);
        assert_ne!(before, after, "{file}: nothing was planted");
        self.write(file, &after);
        let found = self.findings();
        self.write(file, &before);
        found
    }

    /// With `line` at the head of the code of `file`, below its attributes.
    fn planted(&self, file: &str, line: &str) -> Vec<String> {
        self.with(file, |text| {
            let at = text.find("\nuse ").or_else(|| text.starts_with("use ").then_some(0)).expect("a `use` in the template");
            format!("{}\n{line}\n{}", &text[..at], &text[at..])
        })
    }

    /// With `line` below `[dependencies]` of `manifest`; every finding has to name `package`.
    fn depending(&self, manifest: &str, line: &str, package: &str) -> Vec<String> {
        self.with(manifest, |text| {
            assert_eq!(text.matches("[dependencies]\n").count(), 1, "{manifest}");
            text.replace("[dependencies]\n", &format!("[dependencies]\n{line}\n"))
        })
        .into_iter()
        .inspect(|found| assert!(found.contains(&format!("`{package}`")), "{found}"))
        .collect()
    }

    fn check(&self) -> CheckReport {
        run_check(&self.root, false)
    }

    fn findings(&self) -> Vec<String> {
        self.check().diagnostics.iter().map(|d| format!("{} {}: {}", d.code, d.file, d.message)).collect()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn line<'a>(report: &'a CheckReport, name: &str) -> &'a GateCheck {
    report.receipt.checks.iter().find(|check| check.name == name).unwrap_or_else(|| panic!("no line for {name}"))
}

/// Exactly one finding, of `code` in `file`, that says each of `parts`.
#[track_caller]
fn assert_one(found: &[String], code: &str, file: &str, parts: &[&str]) {
    assert_eq!(found.len(), 1, "{code} {file}: {found:?}");
    assert!(found[0].starts_with(&format!("{code} {file}: ")), "{found:?}");
    for part in parts {
        assert!(found[0].contains(part), "`{part}` is not in {found:?}");
    }
}

/// A use against the layers, where the app has the use the other way: the layer in `file`, and the circle
/// that the two are. No third finding.
#[track_caller]
fn assert_wrong_way(found: &[String], file: &str, parts: &[&str], circle: &str) {
    let (circles, layers): (Vec<String>, Vec<String>) = found.iter().cloned().partition(|found| found.starts_with("SCION029 "));
    assert_one(&layers, "SCION027", file, parts);
    assert!(circles.len() == 1 && circles[0].contains(circle) && circles[0].contains("allows 0"), "{circle}: {found:?}");
}

#[test]
fn what_a_screen_shows_knows_no_screen() {
    let app = App::new(Architecture::Enterprise);
    assert_eq!(app.findings(), Vec::<String>::new());
    for line in [
        "use crate::screens::home::home_screen;",
        // By the name the crate root gives it.
        "use crate::home_screen;",
        "use super::screens;",
        "fn draw() { let _ = crate::screens::home::home_screen; }",
    ] {
        // The screen has the state already, so this is a circle as well, and both are said.
        let expected = ["`state` (state) of `feature-home` uses `screens", "(ui)"];
        assert_wrong_way(&app.planted(STATE, line), STATE, &expected, "`screens` -> `state` -> `screens`");
    }
    // A module between them that has no layer does not hide it.
    app.write("crates/features/home/src/glue.rs", "pub use crate::screens::home::home_screen;\n");
    let lib = app.read(HOME_LIB);
    app.write(HOME_LIB, &lib.replace("\nmod state;\n", "\nmod glue;\nmod state;\n"));
    assert_wrong_way(&app.planted(STATE, "use crate::glue::home_screen;"), STATE, &["(through `glue`)"], "`glue` -> `screens` -> `state` -> `glue`");
    app.write(HOME_LIB, &lib);

    let draws = "fn row(cx: &mut UiContext<'_>) -> NodeBuilder<'_> { cx.text(\"\") }";
    assert_one(&app.planted(STATE, draws), "SCION027", STATE, &["`state` (state)", "it draws"]);
    // Which way it goes: the screen has the state, and draws.
    assert!(app.read(HOME).contains("use crate::state::HomeState;") && app.read(HOME).contains("NodeBuilder"));
}

#[test]
fn a_port_knows_no_step_and_nothing_behind_it() {
    let app = App::new(Architecture::Fullstack);
    for line in ["use crate::Counters;", "use crate::counters::Counters;", "use super::Counters;"] {
        let expected = ["`ports` (ports) of `app-core` uses `counters` (app)", "may use only: domain, ports"];
        assert_wrong_way(&app.planted(PORTS, line), PORTS, &expected, "`counters` -> `ports` -> `counters`");
    }
    // The step uses the port already, and nothing is said of that way: an app as it was written has no finding.
    assert!(app.read(STEPS).contains("use crate::ports::"));
    assert_eq!(app.findings(), Vec::<String>::new());
    let nested = "crates/app-core/src/ports/goals.rs";
    assert_wrong_way(&app.planted(nested, "use crate::Counters;"), nested, &["`ports::goals` (ports)"], "`counters` -> `ports` -> `counters`");
}

/// The disk and the network of `std` are in no manifest.
#[test]
fn the_disk_and_the_network_are_reached_from_infra_alone() {
    let app = App::new(Architecture::Fullstack);
    for (file, line, path, layer) in [
        (DOMAIN, "use std::fs;", "std::fs", "domain"),
        (DOMAIN, "use std::{env, fmt::Debug};", "std::env", "domain"),
        (DOMAIN, "fn load() { let _ = ::std::net::TcpStream::connect(\"\"); }", "std::net", "domain"),
        (PORTS, "use std::net::TcpStream;", "std::net", "ports"),
        (CONTRACT, "use std::fs::File;", "std::fs", "contract"),
        (STEPS, "use std::fs::File;", "std::fs", "app"),
        (STEPS, "use std::process::Command;", "std::process", "app"),
        (STATE, "use std::fs;", "std::fs", "state"),
        (HOME, "use std::fs;", "std::fs", "ui"),
        (HOME, "use scion::net::fetch;", "scion::net", "ui"),
        (STATE, "use scion::storage;", "scion::storage", "state"),
    ] {
        let found = app.planted(file, line);
        assert_one(&found, "SCION026", file, &[&format!("({layer}) of "), &format!("uses `{path}`")]);
    }
    for (file, line) in [
        (DEVICE, "use std::fs;"),
        ("crates/infra-api/src/lib.rs", "use std::net::TcpStream;"),
        ("crates/app-shell/src/lib.rs", "use std::env;"),
        ("crates/backend/src/lib.rs", "use std::fs;"),
        (DOMAIN, "use std::collections::BTreeMap;"),
        (DOMAIN, "#[cfg(test)]\nuse std::fs;"),
        (DOMAIN, "// use std::fs;"),
    ] {
        assert_eq!(app.planted(file, line), Vec::<String>::new(), "{file}: {line}");
    }
}

#[test]
fn a_step_and_a_screen_leave_libraries_for_it_to_infra() {
    let app = App::new(Architecture::Fullstack);
    for (dir, line, package, layer) in [
        ("crates/app-core", "reqwest = \"0.12\"", "reqwest", "app"),
        ("crates/app-core", "rusqlite = \"0.32\"", "rusqlite", "app"),
        ("crates/features/home", "ureq = \"3\"", "ureq", "ui"),
        ("crates/features/home", "sqlx = \"0.8\"", "sqlx", "ui"),
        ("crates/api-contract", "reqwest = \"0.12\"", "reqwest", "contract"),
        ("crates/api-contract", "scion.workspace = true", "scion-framework", "contract"),
    ] {
        let manifest = format!("{dir}/Cargo.toml");
        let found = app.depending(&manifest, line, package);
        assert_one(&found, "SCION026", &manifest, &[&format!("{layer} crate `"), &format!("depends on `{package}`")]);
    }
    for (dir, line, package) in [
        ("crates/infra-api", "reqwest = \"0.12\"", "reqwest"),
        ("crates/infra-device", "rusqlite = \"0.32\"", "rusqlite"),
        ("crates/app-core", "scion.workspace = true", "scion-framework"),
        ("crates/backend", "axum = \"0.8\"", "axum"),
        ("crates/backend", "sqlx = \"0.8\"", "sqlx"),
    ] {
        assert_eq!(app.depending(&format!("{dir}/Cargo.toml"), line, package), Vec::<String>::new(), "{dir}: {line}");
    }
}

#[test]
fn a_server_is_built_with_no_part_of_the_app() {
    let app = App::new(Architecture::Fullstack);
    let manifest = "crates/backend/Cargo.toml";
    for (line, package) in [("scion.workspace = true", "scion-framework"), ("scion-core = \"0.1\"", "scion-core"), ("egui = \"0.30\"", "egui")] {
        assert_one(&app.depending(manifest, line, package), "SCION026", manifest, &["server `backend` is built with"]);
    }
    // An infra crate is allowed, and this one brings the framework.
    let found = app.depending(manifest, "infra-device.workspace = true", "infra-device");
    assert_one(&found, "SCION026", manifest, &["`backend` -> `infra-device` -> `scion-framework`"]);
    let found = app.depending(manifest, "feature-home.workspace = true", "feature-home");
    assert!(found.iter().any(|found| found.starts_with("SCION027")), "{found:?}");
}

/// Everything `package` is built with or tested with, down to the last crate of the workspace, as Cargo has it.
fn built_with(root: &Path, package: &str) -> BTreeSet<String> {
    let out = Command::new("cargo")
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let (mut found, mut pending) = (BTreeSet::new(), vec![package.to_string()]);
    while let Some(name) = pending.pop() {
        let Some(package) = packages.iter().find(|package| package["name"] == name.as_str()) else { continue };
        for dependency in package["dependencies"].as_array().unwrap() {
            let name = dependency["name"].as_str().unwrap().to_string();
            if found.insert(name.clone()) {
                pending.push(name);
            }
        }
    }
    found
}

/// A change to a crate rebuilds what is built with it. No screen, state or token is under the server, and the
/// server is under nothing.
#[test]
fn a_change_to_a_screen_reaches_no_server_and_the_rules_need_no_screen() {
    let app = App::new(Architecture::Fullstack);
    let server = built_with(&app.root, "backend");
    assert_eq!(server.iter().map(String::as_str).collect::<Vec<_>>(), ["api-contract", "domain", "serde", "serde_json"]);
    for part in ["demo", "app-shell", "feature-home", "design-tokens", "app-core", "infra-api", "infra-device"] {
        assert!(!built_with(&app.root, part).contains("backend"), "{part}");
    }
    assert_eq!(built_with(&app.root, "domain"), BTreeSet::new());
    assert_eq!(built_with(&app.root, "app-core"), BTreeSet::from(["domain".to_string()]));
}

/// Copies `crates` of the app into a workspace that has nothing else, and runs their tests there.
fn test_alone(app: &App, crates: &[&str]) -> Result<(), String> {
    let root = app.home.join("alone");
    let _ = fs::remove_dir_all(&root);
    for file in &app.files {
        if crates.iter().any(|name| file.starts_with(&format!("crates/{name}/"))) {
            let to = root.join(file);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(app.root.join(file), to).unwrap();
        }
    }
    let manifest = app.read("Cargo.toml");
    let kept = |line: &&str| {
        line.starts_with("serde") || crates.iter().any(|name| line.starts_with(&format!("{name} = ")))
    };
    let shared = manifest.lines().filter(kept).collect::<Vec<_>>().join("\n");
    fs::write(root.join("Cargo.toml"), format!("[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n\n[workspace.dependencies]\n{shared}\n")).unwrap();
    let out = Command::new("cargo")
        .args(["test", "--workspace", "--offline"])
        .current_dir(&root)
        .env("CARGO_TARGET_DIR", app.home.join("target"))
        .env("CARGO_BUILD_BUILD_DIR", app.home.join("build"))
        .output()
        .unwrap();
    let said = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() && said.contains("test result: ok.") { Ok(()) } else { Err(said) }
}

/// With every other crate deleted. Neither has a dependency, so this compiles in a second or two.
#[test]
fn the_rules_and_the_steps_are_tested_without_the_rest_of_the_app() {
    let app = App::new(Architecture::Enterprise);
    test_alone(&app, &["domain"]).unwrap();
    test_alone(&app, &["domain", "app-core"]).unwrap();
    // What this test can see: a rule that needs the framework.
    app.write(DOMAIN, &format!("{}\npub fn drawn() -> scion::prelude::Theme {{ todo!() }}\n", app.read(DOMAIN)));
    assert!(test_alone(&app, &["domain"]).is_err());
}

/// Slow, as it builds `serde`: `cargo test -p scion-cli --test a8_separation -- --ignored`.
#[test]
#[ignore = "slow: builds a server"]
fn a_server_is_tested_without_the_app_and_its_contract_without_either() {
    let app = App::new(Architecture::Fullstack);
    test_alone(&app, &["domain", "api-contract", "backend"]).unwrap();
    test_alone(&app, &["api-contract"]).unwrap();
    // A name that changes in the contract breaks a server in another language, and only `wire/` says so.
    app.write(CONTRACT, &app.read(CONTRACT).replace("pub taps: u32", "pub count: u32"));
    let said = test_alone(&app, &["api-contract"]).unwrap_err();
    assert!(said.contains("a_goal_is_written_as_the_example_says"), "{said}");
}

/// What `scion new` writes for a small app. An addition here has to be worth its place in every small app.
#[test]
fn a_starter_app_has_no_file_and_no_rule_of_a_larger_one() {
    let app = App::new(Architecture::Starter);
    let mut files: Vec<&str> = app.files.iter().map(String::as_str).collect();
    files.sort_unstable();
    assert_eq!(files, [
        ".cargo/config.toml", ".gitignore", ".mcp.json", "Cargo.lock", "Cargo.toml", "README.md", "crates/app-shell/Cargo.toml",
        "crates/app-shell/src/lib.rs", "crates/design-tokens/Cargo.toml", "crates/design-tokens/src/lib.rs",
        "crates/features/home/Cargo.toml", HOME_LIB, HOME, "scion.lock", "scion.toml", "src/lib.rs", "src/main.rs", "tests/app.rs",
    ]);
    assert!(!app.read("Cargo.toml").contains("metadata"));
    let report = app.check();
    assert!(report.passed && report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(line(&report, "limits").skip, Some(Skip::NothingToCheck));

    // Each of these is refused in an enterprise app. Here it is how a small app is written.
    let long = "// A long file.\n".repeat(600);
    for (file, line) in [
        (HOME, "use std::fs;"),
        (HOME, "use scion::net::fetch;"),
        (HOME, long.as_str()),
    ] {
        assert_eq!(app.planted(file, line), Vec::<String>::new(), "{line:.40}");
        assert_eq!(App::new(Architecture::Enterprise).planted(file, line).len(), 1, "{line:.40}");
    }
    let manifest = "crates/features/home/Cargo.toml";
    assert_eq!(app.depending(manifest, "reqwest = \"0.12\"", "reqwest"), Vec::<String>::new());
}

/// Which rules have something to hold on to in each profile. No profile has fewer than the one before it.
#[test]
fn each_profile_is_held_to_what_it_has() {
    // The last of each: the app has the use the other way, so the plant is a circle of modules as well.
    let plants = [
        ("the domain on a database", "crates/domain/Cargo.toml", "[dependencies]\nrusqlite = \"0.32\"\n", false),
        ("state on a screen", STATE, "use crate::home_screen;\n", true),
        ("a port on a step", PORTS, "use crate::Counters;\n", true),
        ("a step on the disk", STEPS, "use std::fs;\n", false),
        ("the server on the framework", "crates/backend/Cargo.toml", "[dependencies]\nscion.workspace = true\n", false),
        ("the contract on the disk", CONTRACT, "use std::fs;\n", false),
    ];
    let mut held = Vec::new();
    for profile in Architecture::ALL {
        let app = App::new(profile);
        let report = app.check();
        assert!(report.diagnostics.is_empty(), "{profile}: {:?}", report.diagnostics);
        assert_eq!(line(&report, "modules").outcome, CheckOutcome::Pass, "{profile}");
        let limited = line(&report, "limits").outcome == CheckOutcome::Pass;
        let caught = plants.iter().filter(|(what, file, plant, circle)| {
            if !app.root.join(file).is_file() {
                return false;
            }
            let found = match plant.strip_prefix("[dependencies]\n") {
                Some(line) => app.with(file, |text| text.replace("[dependencies]\n", &format!("[dependencies]\n{line}"))),
                None => app.planted(file, plant.trim_end()),
            };
            // One finding for what was planted, and where circles are counted, one for the circle it closes.
            assert_eq!(found.len(), 1 + usize::from(*circle && limited), "{profile}: {what}: {found:?}");
            true
        });
        held.push((caught.count(), limited));
    }
    assert_eq!(held, [(0, false), (1, false), (4, true), (6, true)]);
}

#[test]
fn a_circle_of_modules_and_a_long_file_are_found_where_a_limit_is_set() {
    let app = App::new(Architecture::Enterprise);
    let limits = line(&app.check(), "limits").clone();
    assert!(limits.outcome == CheckOutcome::Pass && limits.detail.contains("at most 500"), "{limits:?}");

    let lib = app.read(DEVICE);
    app.write("crates/infra-device/src/disk.rs", "use crate::cache::Cache;\npub struct Disk(pub Option<Box<Cache>>);\n");
    app.write("crates/infra-device/src/cache.rs", "pub struct Cache(pub Option<Box<crate::disk::Disk>>);\n");
    app.write(DEVICE, &lib.replacen("\nuse ", "\nmod cache;\nmod disk;\n\nuse ", 1));
    let circle = ["`cache` -> `disk` -> `cache`", "allows 0"];
    assert_one(&app.findings(), "SCION029", "crates/infra-device/src/cache.rs", &circle);
    let allowed = |from: &str, to: &str| app.with("Cargo.toml", |text| text.replace(from, to));
    assert_eq!(allowed("module_cycles = 0", "module_cycles = 1"), Vec::<String>::new());
    app.write(DEVICE, &lib);

    let long = "// A line.\n".repeat(500);
    let lines = app.read(DOMAIN).lines().count();
    app.write(DOMAIN, &format!("{}{long}", app.read(DOMAIN)));
    assert_one(&app.findings(), "SCION030", DOMAIN, &[&format!("{} lines", lines + 500), "allows 500"]);
    assert_eq!(allowed("file_lines = 500", "file_lines = 1_000"), Vec::<String>::new());

    // A limit that says nothing is no limit that passed.
    for (from, to) in [("file_lines = 500", "file_line = 500"), ("file_lines = 500", "file_lines = \"many\"")] {
        let found = allowed(from, to);
        assert!(found.iter().any(|found| found.starts_with("SCION028") && found.contains("limits")), "{to}: {found:?}");
    }
}

/// An app in one crate can say which of its modules is what.
#[test]
fn modules_can_be_given_a_layer_by_name() {
    let app = App::new(Architecture::Starter);
    let manifest = "crates/features/home/Cargo.toml";
    let declare = |modules: &str| {
        let text = app.read(manifest);
        let text = text.split("\n[package.metadata").next().unwrap().to_string();
        app.write(manifest, &format!("{text}\n[package.metadata.scion.modules]\n{modules}\n"));
    };
    let lib = app.read(HOME_LIB).replace("/// Screens", "mod store;\n\n/// Screens");
    app.write(HOME_LIB, &lib);
    app.write("crates/features/home/src/store.rs", "pub mod disk;\nuse disk::Disk;\npub struct Store(pub Disk);\n");
    let disk = "crates/features/home/src/store/disk.rs";
    app.write(disk, "pub struct Disk;\n");
    declare("store = \"app\"");
    assert_eq!(app.findings(), Vec::<String>::new());
    // The module below has the layer of the one around it.
    app.write(disk, "use crate::home_screen;\npub struct Disk;\n");
    let found = app.findings();
    assert!(found.iter().any(|found| found.contains("`store::disk` (app) of `feature-home` uses `screens::home` (ui)")), "{found:?}");
    app.write(disk, "pub struct Disk;\n");
    declare("store = \"app\"\n\"store::disk\" = \"infra\"");
    let found = app.findings();
    assert_one(&found, "SCION027", "crates/features/home/src/store.rs", &["`store` (app) of `feature-home` uses `store::disk` (infra)"]);

    declare("stores = \"app\"");
    assert_one(&app.findings(), "SCION027", manifest, &["no module `stores`"]);
    declare("store = \"aplication\"");
    assert_one(&app.findings(), "SCION027", manifest, &["`aplication` is not a layer"]);
}

#[test]
fn a_file_of_another_crate_is_no_way_around_its_layer() {
    let app = App::new(Architecture::Enterprise);
    let line = "#[path = \"../../../infra-device/src/lib.rs\"]\nmod borrowed;\n\npub mod screens";
    let found = app.with(HOME_LIB, |text| text.replace("pub mod screens", line));
    let expected = format!("SCION027 {DEVICE}: `feature-home` (ui) compiles this file of `infra-device` (infra)");
    assert!(found.iter().any(|found| found.starts_with(&expected)), "{found:?}");
}

/// What could not be read is no pass: neither of the layers of the modules nor of the limits.
#[test]
fn a_module_that_cannot_be_read_blocks_the_rules() {
    let app = App::new(Architecture::Enterprise);
    let text = app.read(STATE);
    app.write(STATE, &format!("mod gone;\n{text}"));
    for name in ["modules", "limits"] {
        let report = app.check();
        assert!(!report.passed);
        let line = line(&report, name);
        assert!(line.outcome == CheckOutcome::Fail && line.detail.starts_with("NOT COMPLETE: "), "{line:?}");
        let said = |d: &scion_cli::check::CheckDiagnostic| d.code == "SCION028" && d.message.contains("`mod gone;`");
        assert!(report.diagnostics.iter().any(said), "{:?}", report.diagnostics);
    }
}
