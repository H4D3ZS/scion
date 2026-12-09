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

/// The canonical public repository for Project Scion.
pub const SCION_REPO_URL: &str = "https://github.com/H4D3ZS/scion";

/// Where a scaffolded app gets the Project Scion crates from.
///
/// Scion is not published to crates.io, so a bare version requirement can never resolve, and its
/// repository uses git's SHA-256 object format, which cargo (libgit2) cannot fetch as a git
/// dependency even with `net.git-fetch-with-cli`. The only form that resolves today is a path
/// dependency on a local framework checkout; `scion new` resolves one from `--scion-path`, then the
/// `SCION_SRC` environment variable, then [`ScionSource::built_from`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScionSource {
    /// A git repository pinned to a tag. Not usable against the SHA-256 repository with current
    /// cargo; kept for when the crates are published or the history is SHA-1.
    GitTag {
        /// Repository URL.
        repo: String,
        /// Tag name.
        tag: String,
    },
    /// A local framework checkout: the absolute path of its root directory, under which the
    /// umbrella `crates/scion` crate is resolved.
    LocalPath(PathBuf),
}

impl ScionSource {
    /// The framework checkout this `scion` binary was built from — `CARGO_MANIFEST_DIR` of
    /// `scion-cli` is `<checkout>/crates/scion-cli` — validated to still contain `crates/scion`.
    pub fn built_from() -> Result<Self, String> {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| "cannot locate the framework checkout this scion was built from".to_string())?;
        Self::local_checkout(checkout)
    }

    /// A local framework checkout at `dir`, canonicalized and validated to contain
    /// `crates/scion/Cargo.toml` (what `--scion-path` and `SCION_SRC` resolve through).
    pub fn local_checkout(dir: &Path) -> Result<Self, String> {
        let abs = fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if !abs.join("crates").join("scion").join("Cargo.toml").is_file() {
            return Err(format!(
                "{} is not a Project Scion checkout (no crates/scion/Cargo.toml)",
                abs.display()
            ));
        }
        Ok(Self::LocalPath(abs))
    }

    /// The `[dependencies]` line declaring the batteries-included `scion` crate from this source.
    pub fn scion_dependency(&self) -> String {
        match self {
            Self::GitTag { repo, tag } => {
                format!(r#"scion = {{ git = "{repo}", tag = "{tag}" }}"#)
            }
            Self::LocalPath(root) => format!(
                r#"scion = {{ path = "{}" }}"#,
                root.join("crates").join("scion").display()
            ),
        }
    }
}

/// Scaffolds a minimal 3-file Safe Rust Project Scion application (`Cargo.toml`,
/// `src/lib.rs`, `src/main.rs`) plus `.cargo/config.toml`, a `README.md` quick reference and
/// `.mcp.json` pre-wired to `scion mcp`. The app depends only on `scion` and imports
/// `use scion::prelude::*;`,
/// from the default flagship [`Template::Blank`] starter, depending on the framework checkout this
/// `scion` was built from ([`ScionSource::built_from`]).
///
/// Generates zero Xcode, Gradle, Swift, or Kotlin files.
pub fn scaffold_project(parent_dir: &Path, name: &str) -> Result<ScaffoldResult, String> {
    scaffold_project_with(parent_dir, name, &ScionSource::built_from()?)
}

/// Like [`scaffold_project`], taking the framework from an explicit [`ScionSource`]
/// (`scion new --scion-path <dir>` uses [`ScionSource::LocalPath`]).
pub fn scaffold_project_with(
    parent_dir: &Path,
    name: &str,
    source: &ScionSource,
) -> Result<ScaffoldResult, String> {
    scaffold_project_with_template(parent_dir, name, source, Template::Blank)
}

/// Like [`scaffold_project_with`], from the given starter [`Template`].
pub fn scaffold_project_with_template(
    parent_dir: &Path,
    name: &str,
    source: &ScionSource,
    template: Template,
) -> Result<ScaffoldResult, String> {
    validate_package_name(name)?;
    let scion_dep = source.scion_dependency();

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
{scion_dep}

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

    let lib_rs = template.lib_rs(name);

    let main_rs = format!(
        r#"//! Executable entry point for iOS and desktop headless preview.

#![forbid(unsafe_code)]

use {lib_ident}::build_app;
use scion::prelude::*;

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

    let readme = readme(name, template);

    let cargo_config = r#"# Leave macOS debug info in the object files so incremental links skip `dsymutil`.
[profile.dev]
split-debuginfo = "unpacked"
"#;

    let files = [
        ("Cargo.toml", cargo_toml),
        (".cargo/config.toml", cargo_config.to_string()),
        ("src/lib.rs", lib_rs),
        ("src/main.rs", main_rs),
        ("README.md", readme),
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

/// The scaffolded `README.md`: a one-screen quick reference.
fn readme(name: &str, template: Template) -> String {
    format!(
        r#"# {name}

A [Project Scion](https://github.com/H4D3ZS/scion) app (`{template}` template): native iOS and
Android UI in 100% Safe Rust. Everything comes from one dependency and one import:

```rust
use scion::prelude::*;
```

## Run it

| Command | What it does |
|---------|--------------|
| `scion dev` | Builds for the booted iOS Simulator / Android emulator with hot reload |
| `cargo run` | Headless layout preview on your Mac |
| `scion check` | Lints for Scion rules (0 diagnostics expected) |
| `scion verify` | Phone + tablet, light + dark, 1.5x text audit as JSON |
| `scion ship` | Signed `.ipa` / `.aab` |

## Quick reference

```rust
let theme = Preset::Shadcn.resolve(cx);          // Editorial, Social, Fintech, Warm, Midnight, Shadcn, Material3
let count = cx.use_state(0);                     // useState
let label = cx.use_derived(move || count.get()); // useMemo
cx.use_effect(move || {{ let _ = count.get(); }});   // useEffect
Row::new(cx, |cx| {{ /* ... */ }});                 // Row / Column / Stack / Spacer
Pressable::new(cx, |cx| {{ /* ... */ }}).on_tap(|| {{}});
VirtualList::builder(|| 1_000, 56.0).build(cx, |cx, i| {{ /* ... */ }});
```

- **Copy a widget into your app to restyle it:** `scion ui list`, then `scion ui eject <component>`.
- **See every widget and preset live:** run `examples/scion-gallery` from the Scion checkout.
- **Coming from React Native or Flutter:** read `docs/MIGRATION.md` in the Scion checkout.
"#,
        template = template.name(),
    )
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
