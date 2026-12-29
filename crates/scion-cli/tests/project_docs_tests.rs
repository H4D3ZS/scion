//! `scion docs --write` and the `SCION013` drift check.

use std::fs;
use std::path::{Path, PathBuf};

use scion_cli::check::{LINTS, run_check, run_check_strict};
use scion_cli::project_docs::{generate_project_docs, stale_project_docs, write_project_docs};
use scion_plugin::PluginCatalog;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("scion-docs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let project = Self(root);
        project.write("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
        project.write(
            "crates/ui-app/Cargo.toml",
            "[package]\nname = \"ui-app\"\n[dependencies]\ndomain-cart = { path = \"../domain-cart\" }\n",
        );
        project.write("crates/ui-app/src/lib.rs", "//! Screens.\n\npub fn home() {}\n");
        project.write("crates/domain-cart/Cargo.toml", "[package]\nname = \"domain-cart\"\n");
        project.write("crates/domain-cart/src/lib.rs", "//! Cart rules.\n\npub struct Cart;\n");
        project
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
        fs::write(path, contents).expect("write");
    }

    fn drift(&self) -> Vec<String> {
        run_check_strict(&self.0, false)
            .diagnostics
            .into_iter()
            .filter(|d| d.code == "SCION013")
            .map(|d| d.file)
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
}

#[test]
fn committed_docs_match_this_repository() {
    let stale = stale_project_docs(workspace_root()).expect("generate docs");
    assert!(stale.is_empty(), "{stale:?} out of date; run `scion docs --write`");
}

#[test]
fn docs_cover_every_crate_lint_and_plugin() {
    let docs = generate_project_docs(workspace_root()).expect("generate docs");
    let [architecture, llms] = &docs[..] else {
        panic!("expected two documents");
    };
    for lint in LINTS {
        assert!(architecture.contents.contains(lint.code));
        assert!(llms.contents.contains(lint.code));
    }
    for entry in fs::read_dir(workspace_root().join("crates")).expect("crates") {
        let path = entry.expect("entry").path();
        let manifest = fs::read_to_string(path.join("Cargo.toml")).expect("crate Cargo.toml");
        let name = manifest
            .lines()
            .find_map(|line| {
                let rest = line.trim().strip_prefix("name")?;
                let rest = rest.trim_start().strip_prefix('=')?;
                Some(rest.trim().trim_matches('"').to_string())
            })
            .expect("package name in Cargo.toml");
        assert!(architecture.contents.contains(&format!("| `{name}` |")), "{name}");
        assert!(llms.contents.contains(&format!("### {name} ")), "{name}");
    }
    for plugin in PluginCatalog::builtin().expect("catalog").entries() {
        assert!(llms.contents.contains(&format!("{}({})", plugin.slug, plugin.tier)));
    }
    // Sits after a doc comment that mentions `#[cfg(test)]`, and after a field of tuple type.
    for item in ["validate_fetch_url", "macho_build_versions"] {
        assert!(llms.contents.contains(item), "{item}");
    }
    assert!(architecture.contents.contains("scion-ui --> scion-core"));
    assert!(architecture.contents.contains("scion-ui --> scion-ios"), "target-gated dependency");
    assert!(!architecture.contents.contains("scion-core --> "));
    // `scion` and `apple-codesign` are what the workspace calls these two.
    for edge in ["scion-finance --> scion-framework", "scion-travel --> scion-framework", "scion-ios-deploy --> scion-codesign"] {
        assert!(architecture.contents.contains(edge), "{edge}");
    }
}

#[test]
fn writing_is_idempotent_and_clears_the_drift() {
    let project = Project::new("write");
    let written = write_project_docs(&project.0).expect("write");
    assert_eq!(written.len(), 2);
    assert!(write_project_docs(&project.0).expect("rewrite").is_empty());
    assert!(project.drift().is_empty());

    let architecture = fs::read_to_string(project.0.join("ARCHITECTURE.md")).expect("read");
    assert!(architecture.contains("ui-app --> domain-cart"));
    assert!(architecture.contains("| `domain-cart` | Cart rules. | 1 |"));
}

#[test]
fn only_changes_to_the_public_api_count_as_drift() {
    let project = Project::new("drift");
    write_project_docs(&project.0).expect("write");
    let lib = "crates/domain-cart/src/lib.rs";

    for private in [
        "//! Cart rules.\n\npub struct Cart;\nfn helper() {}\n",
        "//! Cart rules.\n\npub struct Cart;\npub(crate) fn helper() {}\n",
        "//! Cart rules.\n\n/// A cart.\npub struct Cart;\n#[cfg(test)]\nmod tests { pub fn t() {} }\n",
    ] {
        project.write(lib, private);
        assert!(project.drift().is_empty(), "{private}");
    }
    for public in [
        "//! Cart rules.\n\npub struct Cart;\npub fn total() {}\n",
        "//! Cart rules.\n\npub struct Cart { pub items: u32 }\n",
        "//! Cart rules.\n\npub struct Basket;\n",
        "//! Different words.\n\npub struct Cart;\n",
    ] {
        project.write(lib, public);
        assert_eq!(project.drift(), ["ARCHITECTURE.md", "llms.txt"], "{public}");
    }

    // A changed signature keeps every name, and a new enum variant is not marked `pub`.
    for (before, after) in [
        ("pub fn f(a: u8) {}", "pub fn f(a: u16) {}"),
        ("pub fn f(\n    a: u8,\n) {}", "pub fn f(\n    a: u16,\n) {}"),
        ("pub enum E {\n    A,\n}", "pub enum E {\n    A,\n    B,\n}"),
        ("pub use std::fmt::{self};", "pub use std::fmt::{self, Debug};"),
        ("impl X {\n    pub fn m() {}\n}", "impl X {\n    pub fn m(&self) {}\n}"),
    ] {
        project.write(lib, before);
        write_project_docs(&project.0).expect("write");
        assert!(project.drift().is_empty());
        project.write(lib, after);
        assert!(!project.drift().is_empty(), "{after}");
    }
}

#[test]
fn drift_is_reported_only_under_strict_and_only_where_docs_exist() {
    let project = Project::new("strict");
    assert!(project.drift().is_empty(), "never generated");

    write_project_docs(&project.0).expect("write");
    let path = project.0.join("llms.txt");
    let current = fs::read_to_string(&path).expect("read");
    fs::write(&path, format!("{current}edited\n")).expect("edit");
    assert_eq!(project.drift(), ["llms.txt"]);
    assert!(!run_check_strict(&project.0, false).passed);
    assert!(run_check(&project.0, false).passed);

    // A file that happens to share the name is the project's own.
    fs::write(&path, "my notes").expect("edit");
    assert!(project.drift().is_empty());
    assert!(write_project_docs(&project.0).is_err());
    assert_eq!(fs::read_to_string(&path).expect("read"), "my notes");

    // Git may check files out with Windows line endings.
    fs::write(&path, current.replace('\n', "\r\n")).expect("edit");
    assert!(project.drift().is_empty());
}
