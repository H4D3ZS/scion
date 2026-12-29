//! SCION026 and SCION027: `scion check` proves the layers from the manifests.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use scion_cli::check::{CheckOutcome, CheckReport, run_check};
use scion_cli::project_docs::generate_project_docs;
use scion_cli::scaffold::scaffold_project;

/// A workspace of crates that are only manifests: the rules read nothing else.
struct Project(PathBuf);

impl Project {
    fn empty() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("scion-c4-layers-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        Self(root)
    }

    /// `workspace` is what goes in `[workspace.dependencies]`.
    fn new(workspace: &str, crates: &[(&str, &str)]) -> Self {
        let project = Self::empty();
        project.write("Cargo.toml", &format!("[workspace]\nmembers = [\"crates/*\"]\n[workspace.dependencies]\n{workspace}\n"));
        for (name, dependencies) in crates {
            let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n{dependencies}\n");
            project.write(&format!("crates/{name}/Cargo.toml"), &manifest);
        }
        project
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    /// The findings of the two rules, as `code file message`.
    fn findings(&self) -> Vec<String> {
        findings(&run_check(&self.0, false))
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn findings(report: &CheckReport) -> Vec<String> {
    let ours = report.diagnostics.iter().filter(|d| ["SCION026", "SCION027"].contains(&d.code.as_str()));
    ours.map(|d| format!("{} {} {}", d.code, d.file, d.message)).collect()
}

fn layers(report: &CheckReport) -> (CheckOutcome, &str) {
    let check = report.receipt.checks.iter().find(|check| check.name == "layers").expect("the layers check");
    (check.outcome, &check.detail)
}

#[test]
fn a_domain_crate_that_builds_against_the_outside_is_found_however_it_is_written() {
    for (dependency, package) in [
        ("[dependencies]\nscion = { package = \"scion-framework\", path = \"/scion/crates/scion\" }", "scion-framework"),
        ("[dependencies]\nscion.workspace = true", "scion-framework"),
        ("[dependencies]\nscion-ui = \"0.1\"", "scion-ui"),
        ("[dependencies]\nscion-net = \"0.1\"", "scion-net"),
        ("[dependencies]\nreqwest = { version = \"0.12\", optional = true }", "reqwest"),
        ("[dependencies]\nserde_json = { version = \"1\", package = \"reqwest\" }", "reqwest"),
        ("[dependencies.text]\nversion = \"0.12\"\npackage = \"reqwest\"", "reqwest"),
        ("[dependencies]\ntokio_postgres = \"0.7\"", "tokio_postgres"),
        ("[dependencies]\nrusqlite = \"0.32\"", "rusqlite"),
        ("[target.'cfg(target_os = \"ios\")'.dependencies]\nobjc2-ui-kit = \"0.3\"", "objc2-ui-kit"),
        ("[target.'cfg(target_os = \"android\")'.dependencies.jni]\nversion = \"0.22\"", "jni"),
    ] {
        let project = Project::new(
            "scion = { package = \"scion-framework\", path = \"/scion/crates/scion\" }",
            &[("domain-cart", dependency)],
        );
        let found = project.findings();
        assert_eq!(found.len(), 1, "{dependency}\n{found:?}");
        assert!(found[0].starts_with("SCION026 crates/domain-cart/Cargo.toml "), "{found:?}");
        assert!(found[0].contains(&format!("depends on `{package}`,")), "{found:?}");
        assert!(!run_check(&project.0, false).passed);
    }
}

#[test]
fn a_crate_in_between_does_not_hide_what_a_domain_crate_builds_against() {
    let project = Project::new(
        "money = { path = \"crates/money\" }",
        &[
            ("domain-cart", "[dependencies]\nmoney.workspace = true"),
            ("money", "[dependencies]\nrates = { path = \"../rates\" }"),
            ("rates", "[dependencies]\nureq = \"3\""),
        ],
    );
    let found = project.findings();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("`domain-cart` depends on `ureq` (through `money` and `rates`)"), "{found:?}");
}

#[test]
fn a_domain_crate_can_use_plain_crates_and_test_with_any() {
    let project = Project::new(
        "",
        &[
            ("domain", "[dependencies]\ndomain-money = { path = \"../domain-money\" }\nthiserror = \"2\"\n# reqwest = \"0.12\"\n"),
            ("domain-money", "[dependencies]\nrust_decimal = \"1\"\n\n[dev-dependencies]\nreqwest = \"0.12\"\n\n[build-dependencies]\nureq = \"3\""),
            // Not a crate of the framework, for all its name.
            ("domain-list", "[dependencies]\nscion-list-rules = { path = \"../scion-list-rules\" }"),
            ("scion-list-rules", ""),
        ],
    );
    let report = run_check(&project.0, false);
    assert!(findings(&report).is_empty(), "{:?}", findings(&report));
    assert_eq!(layers(&report), (CheckOutcome::Pass, "the dependencies of 3 crates with a layer (SCION026, SCION027)"));
}

#[test]
fn a_dependency_against_the_layers_is_found() {
    let path = |name: &str| format!("[dependencies]\n{name} = {{ path = \"../{name}\" }}\n");
    for (from, to, allowed) in [
        ("domain", "app-core", false),
        ("app-core", "infra-api", false),
        ("app-core", "ui-kit", false),
        ("infra-api", "ui-kit", false),
        ("ui-kit", "infra-api", false),
        ("ui-kit", "app-shell", false),
        ("app-shell", "backend", false),
        ("backend", "ui-kit", false),
        ("app-core", "domain", true),
        ("infra-api", "app-core", true),
        ("ui-kit", "app-core", true),
        ("app-shell", "infra-api", true),
        ("backend", "domain", true),
    ] {
        let direct = Project::new("", &[(from, &path(to)), (to, "")]).findings();
        let through = Project::new("", &[(from, &path("glue")), ("glue", &path(to)), (to, "")]).findings();
        assert_eq!((direct.is_empty(), through.is_empty()), (allowed, allowed), "{from} -> {to}\n{direct:?}\n{through:?}");
        if !allowed {
            assert!(direct[0].starts_with(&format!("SCION027 crates/{from}/Cargo.toml `{from}` (")), "{direct:?}");
            assert!(through[0].contains("(through `glue`)"), "{through:?}");
        }
    }
}

#[test]
fn a_manifest_can_name_the_layer_and_a_name_that_is_none_is_an_error() {
    let layer = |name: &str| format!("[package.metadata.scion]\nlayer = \"{name}\"\n");
    let rules = format!("{}\n[dependencies]\nsqlx = \"0.8\"\n", layer("domain"));
    let found = Project::new("", &[("cart-rules", &rules)]).findings();
    assert!(found.len() == 1 && found[0].starts_with("SCION026 crates/cart-rules/Cargo.toml"), "{found:?}");
    let found = Project::new("", &[("domain", &layer("domian"))]).findings();
    assert!(found.len() == 1 && found[0].contains("`domian` is not a layer"), "{found:?}");
}

#[test]
fn a_project_without_layers_is_not_called_checked() {
    let report = run_check(&Project::new("", &[("thing", "[dependencies]\nreqwest = \"0.12\"")]).0, false);
    assert!(findings(&report).is_empty());
    assert_eq!(layers(&report).0, CheckOutcome::Skipped);
}

#[test]
fn the_framework_and_a_new_app_keep_to_the_layers() {
    let framework = run_check(Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap(), false);
    assert!(findings(&framework).is_empty(), "{:?}", findings(&framework));
    let (outcome, detail) = layers(&framework);
    assert_eq!(outcome, CheckOutcome::Pass);
    let checked: usize = detail.split(' ').find_map(|word| word.parse().ok()).expect("a number of crates");
    assert!(checked >= 32, "{detail}");

    let home = Project::empty();
    fs::create_dir_all(&home.0).unwrap();
    let app = run_check(&scaffold_project(&home.0, "demo").unwrap().root, false);
    assert!(findings(&app).is_empty(), "{:?}", findings(&app));
    assert_eq!(layers(&app), (CheckOutcome::Pass, "the dependencies of 3 crates with a layer (SCION026, SCION027)"));
}

#[test]
fn a_framework_crate_that_reaches_outward_is_found() {
    let project = Project::new(
        "scion-ui = { path = \"crates/scion-ui\" }",
        &[("scion-core", "[dependencies]\nscion-ui.workspace = true"), ("scion-ui", ""), ("scion-new", "")],
    );
    let found = project.findings();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().any(|f| f.contains("`scion-core` (core) depends on `scion-ui` (ui)")), "{found:?}");
    assert!(found.iter().any(|f| f.contains("`scion-new` has no layer in the framework")), "{found:?}");
}

/// The rules are worth what their reader is: Cargo has to see the same dependencies in this repository.
#[test]
fn the_manifests_are_read_as_cargo_reads_them() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let out = std::process::Command::new("cargo")
        .args(["metadata", "--no-deps", "--offline", "--format-version", "1"])
        .current_dir(root)
        .output()
        .unwrap();
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let packages = metadata["packages"].as_array().unwrap();
    let name = |value: &serde_json::Value| value["name"].as_str().unwrap().to_string();
    let members: BTreeSet<String> = packages.iter().map(name).collect();
    let cargo: BTreeSet<String> = packages
        .iter()
        .flat_map(|p| p["dependencies"].as_array().unwrap().iter().map(move |d| (p, d)))
        .filter(|(_, d)| d["kind"].is_null() && members.contains(&name(d)))
        .map(|(p, d)| format!("{} --> {}", name(p), name(d)))
        .collect();
    let docs = generate_project_docs(root).unwrap();
    let ours = docs[0].contents.lines().map(str::trim).filter(|line| line.contains(" --> "));
    assert_eq!(ours.map(str::to_string).collect::<BTreeSet<_>>(), cargo);
    assert!(cargo.contains("scion-finance --> scion-framework"), "{cargo:?}");
}
