//! `scion new <name>` — Minimal Safe Rust project scaffolding with `.mcp.json`.

use std::fs;
use std::path::{Path, PathBuf};

/// Result of scaffolding a new Project Scion application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldResult {
    /// Root directory of the newly created project.
    pub root: PathBuf,
    /// List of created relative file paths.
    pub files: Vec<String>,
}

/// The canonical public repository for Project Scion.
pub const SCION_REPO_URL: &str = "https://github.com/H4D3ZS/scion";

/// Where a scaffolded app gets the Project Scion crates from.
///
/// Scion is not published to crates.io, so a bare version requirement can never resolve. The
/// default pins the public repository to the release tag matching this CLI's own version, which
/// compiles anywhere with network access and stays version-coherent with the toolchain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScionSource {
    /// A git repository pinned to a tag (e.g. `v0.3.0`).
    GitTag {
        /// Repository URL.
        repo: String,
        /// Tag name.
        tag: String,
    },
    /// A local framework checkout (framework developers / offline work): the absolute path of its
    /// root directory, under which `crates/scion-ui` is resolved.
    LocalPath(PathBuf),
}

impl Default for ScionSource {
    /// The public repository at `v<CARGO_PKG_VERSION>`.
    fn default() -> Self {
        Self::GitTag {
            repo: SCION_REPO_URL.to_string(),
            tag: format!("v{}", env!("CARGO_PKG_VERSION")),
        }
    }
}

impl ScionSource {
    /// The `[dependencies]` line declaring `scion-ui` from this source.
    pub fn scion_ui_dependency(&self) -> String {
        match self {
            Self::GitTag { repo, tag } => {
                format!(r#"scion-ui = {{ git = "{repo}", tag = "{tag}" }}"#)
            }
            Self::LocalPath(root) => format!(
                r#"scion-ui = {{ path = "{}" }}"#,
                root.join("crates").join("scion-ui").display()
            ),
        }
    }
}

/// Scaffolds a minimal 3-file Safe Rust Project Scion application (`Cargo.toml`,
/// `src/lib.rs`, `src/main.rs`) plus `.cargo/config.toml` and `.mcp.json` pre-wired to `scion mcp`,
/// taking the framework from [`ScionSource::default`] (the public repo at this CLI's release tag).
///
/// Generates zero Xcode, Gradle, Swift, or Kotlin files.
pub fn scaffold_project(parent_dir: &Path, name: &str) -> Result<ScaffoldResult, String> {
    scaffold_project_with(parent_dir, name, &ScionSource::default())
}

/// Like [`scaffold_project`], taking the framework from an explicit [`ScionSource`]
/// (`scion new --scion-path <dir>` uses [`ScionSource::LocalPath`]).
pub fn scaffold_project_with(
    parent_dir: &Path,
    name: &str,
    source: &ScionSource,
) -> Result<ScaffoldResult, String> {
    validate_package_name(name)?;
    let scion_ui_dep = source.scion_ui_dependency();

    let root = parent_dir.join(name);
    if root.exists() {
        return Err(format!("destination '{}' already exists", root.display()));
    }

    let lib_ident = name.replace('-', "_");
    for dir in [root.join("src"), root.join(".cargo")] {
        fs::create_dir_all(&dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    }

    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib_ident}"
crate-type = ["cdylib", "rlib"]

[dependencies]
{scion_ui_dep}

[profile.dev]
debug = "line-tables-only"
incremental = true

[profile.dev.package."*"]
debug = 0
opt-level = 1

[profile.release]
opt-level = "z"
lto = "thin"
codegen-units = 1
strip = "symbols"
panic = "abort"
"#
    );

    let lib_rs = format!(
        r#"//! `{name}` — Project Scion application (100% Safe Rust, zero transpilation).

#![deny(unsafe_code)]

use scion_ui::prelude::*;

/// Constructs the root UI tree for `{name}`.
pub fn build_app(rt: &mut Runtime) {{
    let count = rt.create_signal(0i32);

    rt.build(|cx| {{
        cx.screen(|cx| {{
            cx.vstack(|cx| {{
                cx.text("{name}")
                    .tag("title")
                    .font_size(28.0)
                    .font_weight(700)
                    .text_color(0x1118_27FF);

                cx.reactive_text(move || format!("Taps: {{}}", count.get()))
                    .tag("counter")
                    .font_size(18.0)
                    .text_color(0x4B55_63FF);

                cx.button("Increment (+1)")
                    .tag("increment")
                    .font_size(17.0)
                    .font_weight(600)
                    .text_color(0xFFFF_FFFF)
                    .background(0x2563_EBFF)
                    .corner_radius(12.0)
                    .height(Dimension::Px(48.0))
                    .on_tap(move || count.update(|n| *n += 1));
            }})
            .padding_all(20.0)
            .gap(16.0)
            .width(Dimension::Percent(100.0));
        }})
        .background(0xF6F7_FBFF)
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    }});
}}

scion_ui::android_entry!(build_app);
"#
    );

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
      "args": ["mcp"]
    }
  }
}
"#;

    let cargo_config = r#"# Leave macOS debug info in the object files so incremental links skip `dsymutil`.
[profile.dev]
split-debuginfo = "unpacked"

# Project Scion's repository uses git's SHA-256 object format, which cargo's built-in (libgit2)
# fetch cannot clone ("unknown remote object format 'sha256'"). Fetching with the system `git`
# CLI works, so the `scion-ui` git dependency above resolves.
[net]
git-fetch-with-cli = true
"#;

    let files = [
        ("Cargo.toml", cargo_toml),
        (".cargo/config.toml", cargo_config.to_string()),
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
