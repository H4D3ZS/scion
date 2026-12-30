//! `scion_layer`: the layer table against this repository's real dependencies, and the answers for an app.

use std::fs;
use std::path::{Path, PathBuf};

use scion_cli::context_layers::framework_layer_of;
use scion_cli::context_scope::report;
use scion_cli::workspace::Workspace;
use serde_json::{Value, json};

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("workspace root")
}

fn ask(root: &Path, path: Option<&str>) -> Result<Value, String> {
    report(&Workspace::open(root, true).expect("workspace"), path)
}

fn list(value: &Value) -> Vec<&str> {
    value.as_array().unwrap_or_else(|| panic!("not a list: {value}")).iter().filter_map(Value::as_str).collect()
}

#[test]
fn the_framework_keeps_its_own_layers() {
    let all = ask(repo(), None).unwrap();
    // A new crate has to be given a layer, and an edge the table forbids has to be argued for.
    assert_eq!(all["no_layer"], Value::Null, "add these to `framework_layer_of`");
    assert_eq!(all["against_the_rule"], json!([]));
    for dir in fs::read_dir(repo().join("crates")).unwrap().map(|e| e.unwrap().path()) {
        let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        let name = manifest.lines().find_map(|l| l.strip_prefix("name = \"")).unwrap().trim_end_matches('"');
        assert!(framework_layer_of(name, "crates/x").is_some(), "{name}");
    }
}

#[test]
fn a_renamed_dependency_is_still_a_dependency() {
    // `scion` is the package `scion-framework`.
    let travel = ask(repo(), Some("scion-travel")).unwrap();
    assert!(list(&travel["depends_on"]).contains(&"scion-framework"), "{travel}");
}

#[test]
fn a_file_is_answered_by_the_crate_that_holds_it() {
    let host = ask(repo(), Some("crates/scion-android/src/not_written_yet.rs")).unwrap();
    assert_eq!((&host["crate"], &host["layer"]), (&json!("scion-android"), &json!("host")));
    let may = list(&host["may_depend_on"]["crates"]);
    assert!(may.contains(&"scion-core") && !may.contains(&"scion-ios") && !may.contains(&"scion-ui"), "{may:?}");
    assert!(list(&host["used_by"]).contains(&"scion-ui"));
    // `scion-net` builds against neither, and `scion-ota` builds against it.
    let net = ask(repo(), Some("./crates/scion-net")).unwrap();
    let may = list(&net["may_depend_on"]["crates"]);
    assert!(may.contains(&"scion-router") && !may.contains(&"scion-ota"), "a cycle is not allowed: {may:?}");

    let domain = ask(repo(), Some("examples/scion-travel/src/domain/x.rs")).unwrap();
    assert!(domain["directory"].as_str().unwrap().starts_with("domain:"));
    assert!(ask(repo(), Some("../elsewhere")).is_err());
    assert!(ask(repo(), Some("LICENSE-MIT")).unwrap_err().contains("scion-core"));
}

struct Project(PathBuf);

impl Project {
    /// `crates`: directory, package, what it depends on, and the layer it declares.
    fn new(name: &str, crates: &[(&str, &str, &[&str], &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("scion-d2-layers-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let members: Vec<String> = crates.iter().map(|(dir, ..)| format!("\"{dir}\"")).collect();
        fs::write(root.join("Cargo.toml"), format!("[workspace]\nmembers = [{}]\n", members.join(", "))).unwrap();
        for (dir, package, uses, layer) in crates {
            let uses: String = uses.iter().map(|dep| format!("{dep} = \"1\"\n")).collect();
            let layer = if layer.is_empty() { String::new() } else { format!("[package.metadata.scion]\nlayer = \"{layer}\"\n") };
            let dir = root.join(dir);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("Cargo.toml"), format!("[package]\nname = \"{package}\"\n{layer}[dependencies]\n{uses}")).unwrap();
        }
        Self(root)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_app_is_told_what_points_the_wrong_way() {
    let project = Project::new(
        "app",
        &[
            ("crates/domain-cart", "domain-cart", &["scion"], ""),
            ("crates/infra-http", "infra-http", &["domain-cart"], ""),
            ("crates/features/cart", "feature-cart", &["domain-cart", "infra-http", "scion"], ""),
            ("crates/app-shell", "app-shell", &["feature-cart", "infra-http", "scion"], ""),
            ("crates/api", "api", &["domain-cart"], "backend"),
            ("crates/tools", "tools", &["api"], ""),
        ],
    );
    let all = ask(&project.0, None).unwrap();
    assert_eq!(
        list(&all["against_the_rule"]),
        ["domain-cart (domain) -> scion (the framework)", "feature-cart (ui) -> infra-http (infra)"]
    );
    assert_eq!(list(&all["no_layer"]), ["tools"]);

    let cart = ask(&project.0, Some("crates/features/cart/src/lib.rs")).unwrap();
    assert_eq!(cart["layer"], "ui");
    assert_eq!(cart["may_depend_on"], json!({ "layers": ["domain", "ports", "app", "state", "ui"], "crates": ["domain-cart"], "scion": true }));
    assert_eq!(list(&cart["against_the_rule"]), ["feature-cart (ui) -> infra-http (infra)"]);
    assert!(list(&ask(&project.0, Some("app-shell")).unwrap()["may_depend_on"]["layers"]).iter().all(|l| *l != "backend"));
    // The manifest says what the name does not.
    assert_eq!(ask(&project.0, Some("api")).unwrap()["layer"], "backend");
    assert!(ask(&project.0, Some("tools")).unwrap()["layer"].as_str().unwrap().contains("[package.metadata.scion]"));
}

#[test]
fn a_layer_that_does_not_exist_is_reported() {
    let project = Project::new("typo", &[("crates/x", "x", &[], "presentation")]);
    let all = ask(&project.0, None).unwrap();
    assert!(list(&all["against_the_rule"])[0].contains("`presentation` is not a layer"), "{all}");
}

/// An app can have many plugins, and a list of them says nothing about its layers.
#[test]
fn many_plugins_are_one_line_and_a_few_are_named() {
    let names = ["a", "b", "c", "d"].map(|name| (format!("plugins/{name}"), format!("scion-plugin-{name}")));
    for (count, said) in [(3, "scion-plugin-c"), (4, "scion-plugin-* (4)")] {
        let crates: Vec<_> = names[..count].iter().map(|(dir, name)| (dir.as_str(), name.as_str(), &[] as &[&str], "")).collect();
        let project = Project::new(&format!("plugins_{count}"), &crates);
        let all = ask(&project.0, None).unwrap().to_string();
        assert!(all.contains(said) && (count == 3) == all.contains("scion-plugin-a"), "{all}");
        assert!(ask(&project.0, Some("scion-plugin-a")).is_ok());
    }
}

#[test]
fn answers_stay_small() {
    // 1,800 for the 37 crates of 30 December 2026, and the names of the eight that came with purchases.
    let size = ask(repo(), None).unwrap().to_string().len();
    assert!(size < 1_970, "all layers: {size} bytes");
    for (name, limit) in [("scion-core", 800), ("scion-ui", 800), ("scion-travel", 800), ("scion-cli", 800)] {
        let size = ask(repo(), Some(name)).unwrap().to_string().len();
        assert!(size < limit, "{name}: {size} bytes");
    }
}
