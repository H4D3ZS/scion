//! `scion new <name>` — Minimal Safe Rust project scaffolding with `.mcp.json`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::templates::Template;

/// Result of scaffolding a new Project Scion application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldResult {
    /// Root directory of the newly created project.
    pub root: PathBuf,
    /// List of created relative file paths.
    pub files: Vec<String>,
}

/// Scaffolds a minimal 3-file Safe Rust Project Scion application (`Cargo.toml`,
/// `src/lib.rs`, `src/main.rs`) plus `.mcp.json` pre-wired to `scion mcp`, from the default
/// flagship [`Template::Blank`] starter.
///
/// Generates zero Xcode, Gradle, Swift, or Kotlin files.
pub fn scaffold_project(parent_dir: &Path, name: &str) -> Result<ScaffoldResult, String> {
    scaffold_project_with_template(parent_dir, name, Template::Blank)
}

/// Like [`scaffold_project`], from the given starter [`Template`].
pub fn scaffold_project_with_template(
    parent_dir: &Path,
    name: &str,
    template: Template,
) -> Result<ScaffoldResult, String> {
    validate_package_name(name)?;

    let root = parent_dir.join(name);
    if root.exists() {
        return Err(format!("destination '{}' already exists", root.display()));
    }

    let lib_ident = name.replace('-', "_");
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir)
        .map_err(|e| format!("failed to create {}: {e}", src_dir.display()))?;

    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib_ident}"
crate-type = ["cdylib", "rlib"]

[dependencies]
scion-ui = "0.1"
"#
    );

    let lib_rs = template.lib_rs(name);

    let main_rs = format!(
        r#"//! Executable entry point for iOS and desktop headless preview.

#![forbid(unsafe_code)]

use {lib_ident}::build_app;
use scion_ui::prelude::*;

fn main() {{
    run_app(build_app);
}}
"#
    );

    let mcp_json = r#"{
  "mcpServers": {
    "scion": {
      "command": "scion",
      "args": ["mcp"],
      "env": {
        "CARGO_TARGET_DIR": "~/.scion/cache/target"
      }
    }
  }
}
"#;

    let files = [
        ("Cargo.toml", cargo_toml),
        ("src/lib.rs", lib_rs),
        ("src/main.rs", main_rs),
        (".mcp.json", mcp_json.to_string()),
    ];

    let mut created = Vec::with_capacity(files.len());
    for (rel, content) in files {
        let path = root.join(rel);
        fs::write(&path, content)
            .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
        created.push(rel.to_string());
    }

    Ok(ScaffoldResult {
        root,
        files: created,
    })
}

fn validate_package_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("project name must not be empty".to_string());
    }
    let valid = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
    if !valid {
        return Err(format!(
            "invalid project name '{name}': must start with a letter and contain only [a-zA-Z0-9_-]"
        ));
    }
    Ok(())
}
