//! `scion new --architecture <profile>`: what each profile writes, and that it holds together.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use scion_cli::check::{CheckOutcome, run_check};
use scion_cli::grow::add_feature;
use scion_cli::scaffold::{
    Architecture, ScaffoldResult, ScionSource, scaffold_project, scaffold_project_with_architecture,
};
use serde_json::Value;

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("scion-c4-profiles-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn scaffold(&self, architecture: Architecture) -> ScaffoldResult {
        scaffold_project_with_architecture(&self.0, "demo", &ScionSource::built_from().unwrap(), architecture).unwrap()
    }

    fn scion_new(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_scion")).arg("new").args(args).current_dir(&self.0).output().unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What Cargo makes of the workspace at `root`.
fn cargo_metadata(root: &Path) -> Value {
    let out = Command::new("cargo")
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The dependencies of each member of the workspace at `root`, dev-dependencies as `(name)`.
fn cargo_graph(root: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let metadata = cargo_metadata(root);
    let name = |value: &Value| value["name"].as_str().unwrap().to_string();
    let dependency = |d: &Value| if d["kind"].is_null() { name(d) } else { format!("({})", name(d)) };
    let packages = metadata["packages"].as_array().unwrap().iter();
    packages.map(|p| (name(p), p["dependencies"].as_array().unwrap().iter().map(dependency).collect())).collect()
}

fn graph(crates: &[(&str, &[&str])]) -> BTreeMap<String, BTreeSet<String>> {
    crates.iter().map(|(name, used)| (name.to_string(), used.iter().map(ToString::to_string).collect())).collect()
}

fn assert_clean(root: &Path, crates_with_a_layer: usize) {
    let report = run_check(root, false);
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let layers = report.receipt.checks.iter().find(|check| check.name == "layers").unwrap();
    assert_eq!(layers.outcome, CheckOutcome::Pass);
    assert!(layers.detail.contains(&format!(" {crates_with_a_layer} crates ")), "{}", layers.detail);
}

#[test]
fn starter_is_what_scion_new_makes_without_a_profile() {
    let (plain, profile) = (Home::new(), Home::new());
    let plain = scaffold_project(&plain.0, "demo").map(|made| (plain, made)).unwrap();
    let made = profile.scaffold(Architecture::Starter);
    assert_eq!(plain.1.files, made.files);
    for file in &made.files {
        let read = |root: &Path| fs::read_to_string(root.join(file)).unwrap();
        assert_eq!(read(&plain.1.root), read(&made.root), "{file}");
    }
}

#[test]
fn each_profile_writes_the_crates_of_its_layers() {
    let starter = graph(&[
        ("demo", &["app-shell", "scion-framework"]),
        ("app-shell", &["design-tokens", "feature-home", "scion-framework"]),
        ("design-tokens", &["scion-framework"]),
        ("feature-home", &["scion-framework"]),
    ]);
    let standard = graph(&[
        ("demo", &["app-shell", "scion-framework"]),
        ("app-shell", &["design-tokens", "feature-home", "scion-framework"]),
        ("design-tokens", &["scion-framework"]),
        ("feature-home", &["domain", "scion-framework"]),
        ("domain", &[]),
    ]);
    let enterprise = graph(&[
        ("demo", &["app-shell", "scion-framework", "(app-core)", "(infra-device)"]),
        ("app-shell", &["app-core", "design-tokens", "feature-home", "infra-device", "scion-framework"]),
        ("design-tokens", &["scion-framework"]),
        ("feature-home", &["app-core", "domain", "scion-framework"]),
        ("domain", &[]),
        ("app-core", &["domain"]),
        ("infra-device", &["app-core", "domain", "scion-framework"]),
    ]);
    let fullstack = graph(&[
        ("demo", &["app-shell", "scion-framework", "(app-core)", "(domain)", "(infra-device)"]),
        ("app-shell", &["app-core", "design-tokens", "feature-home", "infra-api", "infra-device", "scion-framework"]),
        ("design-tokens", &["scion-framework"]),
        ("feature-home", &["app-core", "domain", "scion-framework"]),
        ("domain", &[]),
        ("app-core", &["domain"]),
        ("infra-device", &["app-core", "domain", "scion-framework"]),
        ("infra-api", &["api-contract", "app-core", "domain", "scion-framework"]),
        ("api-contract", &["serde", "(serde_json)"]),
        ("backend", &["api-contract", "domain", "serde_json"]),
    ]);
    for (profile, expected) in Architecture::ALL.into_iter().zip([starter, standard, enterprise, fullstack]) {
        let home = Home::new();
        let made = home.scaffold(profile);
        assert_eq!(cargo_graph(&made.root), expected, "{profile}");
        // All but the root package have a layer.
        assert_clean(&made.root, expected.len() - 1);
        let readme = fs::read_to_string(made.root.join("README.md")).unwrap();
        for name in expected.keys().filter(|name| made.root.join(format!("crates/{name}")).is_dir()) {
            assert!(readme.contains(&format!("`crates/{name}`")), "{profile}: the README does not name {name}");
        }
        for file in &made.files {
            assert!(!fs::read_to_string(made.root.join(file)).unwrap().contains("__SCION"), "{profile}: {file}");
        }
        // `scion new feature` still finds its places in the shell and the manifests.
        let added = add_feature(&made.root, "trips").unwrap();
        assert!(added.next.contains("`Trips` tab"), "{profile}: {}", added.next);
        assert_clean(&made.root, expected.len());
    }
}

#[test]
fn a_profile_is_held_to_its_layers() {
    let home = Home::new();
    let root = home.scaffold(Architecture::Enterprise).root;
    for (manifest, dependency, code) in [
        ("crates/domain/Cargo.toml", "scion.workspace = true", "SCION026"),
        ("crates/features/home/Cargo.toml", "infra-device.workspace = true", "SCION027"),
        ("crates/app-core/Cargo.toml", "infra-device.workspace = true", "SCION027"),
    ] {
        let written = fs::read_to_string(root.join(manifest)).unwrap();
        fs::write(root.join(manifest), format!("{written}{dependency}\n")).unwrap();
        let found: Vec<(String, String)> =
            run_check(&root, false).diagnostics.into_iter().map(|d| (d.code, d.file)).collect();
        assert_eq!(found, [(code.to_string(), manifest.to_string())]);
        fs::write(root.join(manifest), written).unwrap();
    }
}

#[test]
fn the_command_takes_a_profile_and_refuses_what_is_none() {
    let home = Home::new();
    for (args, reason) in [
        (&["demo", "--architecture", "layered"][..], "expected one of: starter, standard, enterprise, fullstack"),
        (&["demo", "--architecture"], "--architecture expects a value"),
        (&["demo", "--architecure", "standard"], "unknown option '--architecure'"),
        (&["demo", "--architecture", "standard", "--template", "commerce"], "one crate"),
        (&["domain", "--architecture", "standard"], "cannot be called `domain`"),
    ] {
        let out = home.scion_new(args);
        assert!(!out.status.success(), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains(reason), "{args:?}: {out:?}");
        assert!(fs::read_dir(&home.0).unwrap().next().is_none(), "{args:?} left files behind");
    }
    let out = home.scion_new(&["demo", "--architecture", "enterprise"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("architecture: enterprise"), "{out:?}");
    assert!(home.0.join("demo/crates/infra-device/src/lib.rs").is_file());
}

/// Builds every profile, runs its tests and lints it as its README and `AGENTS.md` ask for. Slow, so
/// opt-in: `cargo test -p scion-cli --test c4_architecture_profiles -- --ignored`.
#[test]
#[ignore = "slow: builds three scaffolded apps"]
fn every_profile_builds_and_passes_its_own_tests() {
    let home = Home::new();
    for profile in [Architecture::Standard, Architecture::Enterprise, Architecture::Fullstack] {
        let root = home.scaffold(profile).root;
        // Where Cargo keeps the intermediates, which can be outside of the project.
        let intermediates = cargo_metadata(&root)["build_directory"].as_str().map(PathBuf::from);
        for args in [
            &["test", "--workspace"][..],
            &["clippy", "--workspace", "--all-targets", "--no-deps", "--", "-D", "warnings"],
        ] {
            let out = Command::new("cargo")
                .args(args)
                .current_dir(&root)
                .env("CARGO_TARGET_DIR", home.0.join("target"))
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{profile}: cargo {args:?}\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        fs::remove_dir_all(&root).unwrap();
        let ours = |dir: &PathBuf| dir.file_name().is_some_and(|name| name.to_string_lossy().starts_with("demo-"));
        if let Some(dir) = intermediates.filter(ours) {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
