//! SCION026 and SCION027 rejecting: every dependency that a layer may not have is put into a generated
//! app, seen there by Cargo, and has to be named by `scion check`. A rule that was only ever seen to
//! pass could be one that cannot fail.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use scion_cli::check::run_check;
use scion_cli::scaffold::{Architecture, ScionSource, scaffold_project_with_architecture};

/// An app of the `fullstack` profile, which has a crate of every layer.
struct App {
    home: PathBuf,
    root: PathBuf,
}

impl App {
    fn new() -> Self {
        let home = empty_dir();
        let source = ScionSource::built_from().unwrap();
        let root = scaffold_project_with_architecture(&home, "demo", &source, Architecture::Fullstack).unwrap().root;
        Self { home, root }
    }

    /// Adds `lines` below `[dependencies]` of `manifest`, and gives what Cargo then has there and what
    /// `scion check` says. The manifest is as it was afterwards.
    fn plant(&self, manifest: &str, lines: &str) -> (Vec<String>, Vec<String>) {
        let path = self.root.join(manifest);
        let written = fs::read_to_string(&path).unwrap();
        assert_eq!(written.matches("[dependencies]\n").count(), 1, "{manifest}");
        fs::write(&path, written.replace("[dependencies]\n", &format!("[dependencies]\n{lines}\n"))).unwrap();
        let answer = (self.cargo_sees(manifest), self.findings());
        fs::write(&path, written).unwrap();
        answer
    }

    fn cargo_sees(&self, manifest: &str) -> Vec<String> {
        let out = Command::new("cargo")
            .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
            .current_dir(&self.root)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let packages = metadata["packages"].as_array().unwrap();
        let package = packages.iter().find(|p| p["manifest_path"].as_str().unwrap().replace('\\', "/").ends_with(&format!("demo/{manifest}")));
        let dependencies = package.expect(manifest)["dependencies"].as_array().unwrap();
        dependencies.iter().filter(|d| d["kind"].is_null()).map(|d| d["name"].as_str().unwrap().to_string()).collect()
    }

    /// Everything `scion check` has against the app, as `code file: message`.
    fn findings(&self) -> Vec<String> {
        let report = run_check(&self.root, false);
        let found: Vec<String> = report.diagnostics.iter().map(|d| format!("{} {}: {}", d.code, d.file, d.message)).collect();
        assert_eq!(report.passed, found.is_empty(), "{found:?}");
        found
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn empty_dir() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let name = format!("scion-p5-rejections-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let dir = std::env::temp_dir().join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Adds a crate of `layer` to the workspace, for the layers no generated crate has: they are modules there.
fn add_member(app: &App, package: &str, layer: &str) {
    let dir = app.root.join("crates").join(package);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/lib.rs"), "").unwrap();
    let manifest = format!(
        "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[package.metadata.scion]\nlayer = \"{layer}\"\n\n[dependencies]\n"
    );
    fs::write(dir.join("Cargo.toml"), manifest).unwrap();
    let workspace = fs::read_to_string(app.root.join("Cargo.toml")).unwrap();
    assert_eq!(workspace.matches("\nmembers = [").count(), 1);
    let workspace = workspace.replace("\nmembers = [", &format!("\nmembers = [\"crates/{package}\", "));
    fs::write(app.root.join("Cargo.toml"), workspace).unwrap();
}

/// Written out here and not read from `context_layers.rs`, so that a layer that is let through there by
/// mistake is found.
#[test]
fn every_pair_of_layers_is_allowed_or_rejected_as_the_architecture_says() {
    let app = App::new();
    add_member(&app, "home-ports", "ports");
    add_member(&app, "home-state", "state");
    assert_eq!(app.findings(), Vec::<String>::new());
    let layers = [
        ("domain", "crates/domain", "domain", "domain"),
        ("ports", "crates/home-ports", "home-ports", "domain ports"),
        ("app", "crates/app-core", "app-core", "domain ports app"),
        ("state", "crates/home-state", "home-state", "domain ports app state"),
        ("contract", "crates/api-contract", "api-contract", "contract"),
        ("infra", "crates/infra-device", "infra-device", "domain ports app contract infra"),
        ("ui", "crates/features/home", "feature-home", "domain ports app state ui"),
        ("shell", "crates/app-shell", "app-shell", "domain ports app state contract infra ui shell"),
        ("backend", "crates/backend", "backend", "domain ports app contract infra backend"),
    ];
    let mut rejected = 0;
    for (from, dir, package, may_use) in layers {
        for (to, ..) in layers {
            // A crate that nothing leads back from, or Cargo would refuse the circle before we do.
            let planted = format!("planted-{to}");
            let crate_dir = app.root.join("crates").join(&planted);
            fs::create_dir_all(crate_dir.join("src")).unwrap();
            fs::write(crate_dir.join("src/lib.rs"), "").unwrap();
            let manifest = format!(
                "[package]\nname = \"{planted}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[package.metadata.scion]\nlayer = \"{to}\"\n"
            );
            fs::write(crate_dir.join("Cargo.toml"), manifest).unwrap();

            let up = if dir == "crates/features/home" { "../.." } else { ".." };
            let file = format!("{dir}/Cargo.toml");
            let (cargo, found) = app.plant(&file, &format!("{planted} = {{ path = \"{up}/{planted}\" }}"));
            assert!(cargo.contains(&planted), "{from} -> {to}: Cargo has no such dependency: {cargo:?}");
            if may_use.split(' ').any(|layer| layer == to) {
                assert_eq!(found, Vec::<String>::new(), "{from} -> {to}");
            } else {
                let expected = format!(
                    "SCION027 {file}: `{package}` ({from}) depends on `{planted}` ({to}); a crate of this layer may use only: {}; ",
                    may_use.replace(' ', ", ")
                );
                // And then what to do about it.
                let fix = found[0].strip_prefix(&expected).unwrap_or_else(|| panic!("{found:?}\n{expected}"));
                assert!(found.len() == 1 && fix.split(' ').count() > 5, "{found:?}");
                rejected += 1;
            }
            fs::remove_dir_all(crate_dir).unwrap();
        }
    }
    assert_eq!(rejected, 46);
    assert_eq!(app.findings(), Vec::<String>::new());
}

/// What the domain must not depend on, each kind by more than one name.
#[test]
fn the_domain_is_kept_from_screens_platforms_networks_and_databases() {
    let app = App::new();
    let only_on = |os: &str, package: &str| format!("\n[target.'cfg(target_os = \"{os}\")'.dependencies]\n{package} = \"1\"");
    let framework = "part of the Scion framework";
    let platform = "a binding to the platform's own API";
    let (network, database) = ("an HTTP library", "a database library");
    for (lines, package, what) in [
        ("scion.workspace = true".to_string(), "scion-framework", framework),
        ("scion-ui = \"0.1\"".to_string(), "scion-ui", framework),
        ("scion-net = \"0.1\"".to_string(), "scion-net", framework),
        ("scion-platform = \"0.1\"".to_string(), "scion-platform", framework),
        (only_on("ios", "objc2-ui-kit"), "objc2-ui-kit", platform),
        ("objc2 = \"0.6\"".to_string(), "objc2", platform),
        (only_on("android", "jni"), "jni", platform),
        ("ndk = \"0.9\"".to_string(), "ndk", platform),
        ("reqwest = \"0.12\"".to_string(), "reqwest", network),
        ("text = { package = \"ureq\", version = \"3\" }".to_string(), "ureq", network),
        ("hyper-util = \"0.1\"".to_string(), "hyper-util", network),
        ("rusqlite = \"0.32\"".to_string(), "rusqlite", database),
        ("sqlx = { version = \"0.8\", optional = true }".to_string(), "sqlx", database),
        ("diesel = \"2\"".to_string(), "diesel", database),
        ("redb = \"2\"".to_string(), "redb", database),
    ] {
        let (cargo, found) = app.plant("crates/domain/Cargo.toml", &lines);
        assert!(cargo.iter().any(|name| name == package), "{package}: Cargo has no such dependency: {cargo:?}");
        assert_eq!(found.len(), 1, "{package}: {found:?}");
        let expected = format!("SCION026 crates/domain/Cargo.toml: domain crate `domain` depends on `{package}`, {what};");
        assert!(found[0].starts_with(&expected), "{found:?}");
    }
}

#[test]
fn a_crate_keeps_its_layer_when_it_is_renamed() {
    let app = App::new();
    for (file, before, after) in [
        ("crates/domain/Cargo.toml", "name = \"domain\"", "name = \"rules\""),
        ("Cargo.toml", "domain = { path = \"crates/domain\" }", "domain = { path = \"crates/domain\", package = \"rules\" }"),
    ] {
        let text = fs::read_to_string(app.root.join(file)).unwrap();
        assert!(text.contains(before), "{file}");
        // The library keeps its name.
        fs::write(app.root.join(file), text.replacen(before, after, 1)).unwrap();
    }
    assert_eq!(app.findings(), Vec::<String>::new());
    let (_, found) = app.plant("crates/domain/Cargo.toml", "reqwest = \"0.12\"");
    assert!(found.len() == 1 && found[0].contains("domain crate `rules` depends on `reqwest`"), "{found:?}");
}

#[test]
fn an_architecture_that_is_not_given_right_makes_no_app() {
    let home = empty_dir();
    let scion_new = |args: &[&str]| -> Output {
        Command::new(env!("CARGO_BIN_EXE_scion")).arg("new").args(args).current_dir(&home).output().unwrap()
    };
    let one_of = "expected one of: starter, standard, enterprise, fullstack";
    for (args, reason) in [
        (&["demo", "--architecture", "layered"][..], one_of),
        (&["demo", "--architecture", "Enterprise"], one_of),
        (&["demo", "--architecture", ""], one_of),
        (&["demo", "--architecture"], "--architecture expects a value"),
        (&["demo", "--architecture", "--with-skills"], "--architecture expects a value"),
        (&["demo", "--architecture=enterprise"], "as an argument of its own"),
        (&["demo", "--architecture", "starter", "--architecture", "enterprise"], "--architecture is given twice"),
        (&["demo", "--architecture", "enterprise", "--architecture", "enterprise"], "--architecture is given twice"),
        (&["demo", "--arch", "enterprise"], "unknown option '--arch'"),
        (&["demo", "--architecture", "standard", "enterprise"], "unexpected argument 'enterprise'"),
    ] {
        let out = scion_new(args);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(1), "{args:?}: {said}");
        assert!(said.contains(reason), "{args:?}: {said}");
        assert!(fs::read_dir(&home).unwrap().next().is_none(), "{args:?} left files behind");
    }
    fs::remove_dir_all(home).unwrap();
}
