//! `scion new <name>` — Minimal Safe Rust project scaffolding with `.mcp.json`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::templates::Template;

mod architecture;
pub use architecture::Architecture;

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

    /// The `[dependencies]` line declaring the batteries-included `scion-framework` crate
    /// (aliased as `scion` so `use scion::prelude::*;` works unchanged).
    pub fn scion_dependency(&self) -> String {
        match self {
            Self::GitTag { repo, tag } => {
                format!(
                    r#"scion = {{ package = "scion-framework", git = "{repo}", tag = "{tag}" }}"#
                )
            }
            Self::LocalPath(root) => format!(
                r#"scion = {{ package = "scion-framework", path = "{}" }}"#,
                root.join("crates").join("scion").display()
            ),
        }
    }
}

/// Scaffolds a Safe Rust Project Scion application from the default [`Template::Blank`]
/// starter, depending on the framework checkout this `scion` was built from
/// ([`ScionSource::built_from`]). The app depends only on `scion` and imports
/// `use scion::prelude::*;`.
///
/// The default starter is a modular workspace, so editing a screen rebuilds one small crate
/// instead of the whole app: the root package (`src/main.rs`, `src/lib.rs`) is the thin entry
/// point, `crates/app-shell` composes the tabs, `crates/design-tokens` owns the theme and
/// `crates/features/home` holds the first feature's screens. Plus `.cargo/config.toml`, a
/// `README.md` quick reference and `.mcp.json` pre-wired to `scion mcp`.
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

/// Cargo profiles every scaffold uses: small debug info, optimized dependencies, a lean release.
const PROFILES: &str = r#"[profile.dev]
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
"#;

const CARGO_CONFIG: &str = r#"# Leave macOS debug info in the object files so incremental links skip `dsymutil`.
[profile.dev]
split-debuginfo = "unpacked"
"#;

/// Guard appended only when the `huacnlee/cargo` fork is the active Cargo.
///
/// Upstream Cargo has no `build.gc` table and would warn `unused config key` on every single
/// command, so this is never emitted blindly — see `cargo_gc_guard`.
const CARGO_CONFIG_GC_GUARD: &str = r#"
# This machine's Cargo is the `huacnlee/cargo` fork, which garbage-collects "stale" build units
# during an ordinary build without scoping the sweep to the triple being built -- measured deleting
# iOS, Android and wasm artifacts that the triggering build never touched. Disk is bounded by
# `scion storage budget` / `scion storage clean` instead. Harmless to delete if you switch to
# upstream Cargo; `scion doctor` re-checks this.
[build.gc]
enabled = false
"#;

/// The scaffolded `.cargo/config.toml`, including the fork guard when the fork is in use.
///
/// `detect_fork` reports whether the active `cargo` is the artifact-sweeping fork. Emitting the
/// guard unconditionally would hand upstream users a config key their Cargo rejects.
pub fn cargo_gc_guard(detect_fork: impl Fn() -> bool) -> String {
    if detect_fork() {
        format!("{CARGO_CONFIG}{CARGO_CONFIG_GC_GUARD}")
    } else {
        CARGO_CONFIG.to_string()
    }
}

/// Whether the `cargo` on `PATH` is a fork that sweeps build artifacts.
pub fn active_cargo_sweeps_artifacts() -> bool {
    Command::new("cargo")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| crate::toolchain::is_fork(&String::from_utf8_lossy(&o.stdout)))
}

const MCP_JSON: &str = r#"{
  "mcpServers": {
    "scion": {
      "command": "scion",
      "args": ["mcp"]
    }
  }
}
"#;

/// What `scion dev` turns on in a debug build. As a feature of the app it is in the app's `Cargo.lock`, with all it brings.
const HOT_RELOAD: &str = "# For `scion dev`, in debug builds. It stands here so that Cargo.lock has what it brings.\nhot-reload = [\"scion/hot-reload\"]";

/// Build output, packages, and what Scion generates; plugins in `.scion/` are the app's own.
const GITIGNORE: &str = "/target\n/dist\n.scion/*\n!.scion/plugins/\n";

/// The scaffolded `scion.toml`: who the app is, on both platforms.
fn scion_toml(name: &str) -> String {
    let words: Vec<String> = name
        .split(['-', '_'])
        .filter(|word| !word.is_empty())
        .map(|word| word[..1].to_ascii_uppercase() + &word[1..])
        .collect();
    let id = words.concat().to_ascii_lowercase();
    format!(
        r##"# Settings of this app for `scion dev`, `scion deploy` and `scion ship`.
[app]
name = "{}"
# Yours for good once the app is in a store: put your own domain in it first.
bundle_id = "com.example.{id}"
version = "0.1.0"
# Goes up with every upload to a store.
build = 1
# A square PNG of 1024 pixels or more. Scion draws an icon if there is none.
# icon = "icon.png"
# The colour behind the app while it starts, in light and dark mode.
# splash_background = "#FFFFFF"
# splash_dark_background = "#101418"
"##,
        words.join(" ")
    )
}

/// Like [`scaffold_project_with`], from the given starter [`Template`]. [`Template::Blank`]
/// scaffolds the modular workspace; the `commerce`, `social` and `dashboard` starters are one
/// screen-heavy crate.
pub fn scaffold_project_with_template(
    parent_dir: &Path,
    name: &str,
    source: &ScionSource,
    template: Template,
) -> Result<ScaffoldResult, String> {
    validate_package_name(name)?;
    let root = parent_dir.join(name);
    if root.exists() {
        return Err(format!("destination '{}' already exists", root.display()));
    }
    if template == Template::Blank {
        return scaffold_workspace(&root, name, source, Architecture::Starter);
    }
    let scion_dep = source.scion_dependency();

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

[features]
{HOT_RELOAD}

[dependencies]
{scion_dep}

{PROFILES}"#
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

    let files = [
        ("Cargo.toml", cargo_toml),
        (".cargo/config.toml", cargo_gc_guard(active_cargo_sweeps_artifacts)),
        ("src/lib.rs", lib_rs),
        ("src/main.rs", main_rs),
        ("README.md", readme(name, template)),
        ("scion.toml", scion_toml(name)),
        (".gitignore", GITIGNORE.to_string()),
        (".mcp.json", MCP_JSON.to_string()),
    ];
    Ok(with_versions_of(source, write_files(root, &files)?))
}

/// Like [`scaffold_project_with`], with the crates `architecture` asks for.
pub fn scaffold_project_with_architecture(
    parent_dir: &Path,
    name: &str,
    source: &ScionSource,
    architecture: Architecture,
) -> Result<ScaffoldResult, String> {
    validate_package_name(name)?;
    if let Some(taken) = architecture.members().iter().find(|member| member.package == name.replace('_', "-")) {
        return Err(format!("the app cannot be called `{}`: a crate of its `{architecture}` architecture is", taken.package));
    }
    let root = parent_dir.join(name);
    if root.exists() {
        return Err(format!("destination '{}' already exists", root.display()));
    }
    scaffold_workspace(&root, name, source, architecture)
}

/// The modular workspace behind `scion new <name>`: a thin root package plus `app-shell`,
/// `design-tokens` and `features/home` crates (`crates/scion-cli/templates/workspace/`), and those of
/// its architecture.
fn scaffold_workspace(
    root: &Path,
    name: &str,
    source: &ScionSource,
    architecture: Architecture,
) -> Result<ScaffoldResult, String> {
    let lib_ident = name.replace('-', "_");
    let scion_dep = source.scion_dependency();
    let render = |src: &str| src.replace(crate::templates::APP_NAME_PLACEHOLDER, name);
    let architecture::Manifests { members, paths, dev, home, shell, limits } = architecture.manifests();

    let cargo_toml = format!(
        r#"# `{name}`: a Project Scion app. Each screen lives in its own small crate, so editing one
# rebuilds that crate and relinks the app instead of recompiling everything.
[workspace]
members = ["crates/app-shell", "crates/design-tokens", "crates/features/home"{members}]

[workspace.dependencies]
{scion_dep}
app-shell = {{ path = "crates/app-shell" }}
design-tokens = {{ path = "crates/design-tokens" }}
feature-home = {{ path = "crates/features/home" }}
{paths}{limits}
[package]
name = "{name}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib_ident}"
crate-type = ["cdylib", "rlib"]

[features]
{HOT_RELOAD}

[dependencies]
scion.workspace = true
app-shell.workspace = true
{dev}
{PROFILES}"#
    );

    let lib_rs = format!(
        r#"//! `{name}` — Project Scion application (100% Safe Rust, zero transpilation).
//!
//! The entry point only re-exports the shell: screens live in `crates/features/*`, the theme in
//! `crates/design-tokens`, and `crates/app-shell` composes them.

#![deny(unsafe_code)]

pub use app_shell::build_app;

scion::android_entry!(build_app);
"#
    );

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

    let files = vec![
        ("Cargo.toml", cargo_toml),
        (".cargo/config.toml", cargo_gc_guard(active_cargo_sweeps_artifacts)),
        ("src/lib.rs", lib_rs),
        ("src/main.rs", main_rs),
        (
            "crates/design-tokens/Cargo.toml",
            member_manifest("design-tokens", "design_tokens", "scion.workspace = true
"),
        ),
        (
            "crates/design-tokens/src/lib.rs",
            render(include_str!("../templates/workspace/design_tokens.rs")),
        ),
        (
            "crates/features/home/Cargo.toml",
            member_manifest(
                "feature-home",
                "feature_home",
                &format!("scion.workspace = true\n{home}"),
            ),
        ),
        (
            "crates/features/home/src/lib.rs",
            render(include_str!("../templates/workspace/feature_home.rs")),
        ),
        (
            "crates/features/home/src/screens/home.rs",
            render(include_str!("../templates/workspace/home_screen.rs")),
        ),
        (
            "crates/app-shell/Cargo.toml",
            member_manifest(
                "app-shell",
                "app_shell",
                &format!("scion.workspace = true\ndesign-tokens.workspace = true\nfeature-home.workspace = true\n{shell}"),
            ),
        ),
        (
            "crates/app-shell/src/lib.rs",
            render(include_str!("../templates/workspace/app_shell.rs")),
        ),
        (
            "tests/app.rs",
            include_str!("../templates/workspace/app_test.rs").replace("__SCION_APP_LIB__", &lib_ident),
        ),
        ("README.md", readme(name, Template::Blank)),
        ("scion.toml", scion_toml(name)),
        (".gitignore", GITIGNORE.to_string()),
        (".mcp.json", MCP_JSON.to_string()),
    ];
    let mut files = files.into_iter().map(|(file, text)| (file.to_string(), text)).collect();
    architecture.apply(&mut files, render)?;
    Ok(with_versions_of(source, write_files(root.to_path_buf(), &files)?))
}

/// Starts the app on the versions the framework is built and tested with, and not on the newest of the day. Those can be missing
/// on this machine, and then neither a build without a network nor `scion check` can say what the app compiles.
///
/// Every build holds the app to its lockfile, so it begins with one. Where Cargo cannot make it, which takes a computer without a
/// network that never built the framework, the first build says `scion lock`.
fn with_versions_of(source: &ScionSource, mut made: ScaffoldResult) -> ScaffoldResult {
    let ScionSource::LocalPath(framework) = source else { return made };
    if framework.join("Cargo.lock").is_file() && crate::lockfile::bring_along(&made.root).is_ok() {
        made.files.push("Cargo.lock".to_string());
        if crate::framework_lock::take_over(&made.root).is_ok_and(|said| !said.is_empty()) {
            made.files.push(crate::framework_lock::LOCK.to_string());
        }
    }
    made
}

/// Whether `text` is the home screen `scion new` wrote, under any app name and not edited since. Only
/// those that another screen can stand in for: they take a theme and nothing else.
pub(crate) fn is_starter_home(text: &str) -> bool {
    [include_str!("../templates/workspace/home_screen.rs"), architecture::STANDARD_HOME].into_iter().any(|template| {
        let Some((before, after)) = template.split_once(crate::templates::APP_NAME_PLACEHOLDER) else { return text == template };
        text.strip_prefix(before).and_then(|rest| rest.strip_suffix(after)).is_some_and(|name| validate_package_name(name).is_ok())
    })
}

/// The `Cargo.toml` of a crate of a generated workspace.
pub(crate) fn member_manifest(package: &str, lib: &str, deps: &str) -> String {
    format!(
        r#"[package]
name = "{package}"
version = "0.1.0"
edition = "2024"

[lib]
name = "{lib}"

[dependencies]
{deps}"#
    )
}

fn write_files(root: PathBuf, files: &[(impl AsRef<str>, String)]) -> Result<ScaffoldResult, String> {
    let mut created = Vec::with_capacity(files.len());
    for (rel, content) in files {
        let rel = rel.as_ref();
        let path = root.join(rel);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
        }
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
{tests}| `scion docs --task "<what you want to build>"` | What that task needs: a compiled recipe, signatures, platform limits |
| `scion api search <words>` | Finds a widget or modifier: signature, example, platform support |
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

- **Name, icon, splash colour, version:** `[app]` in `scion.toml`. Images go in `assets/`.
{layout}- **Copy a widget into your app to restyle it:** `scion ui list`, then `scion ui eject <component>`.
- **See every widget and preset live:** run `examples/scion-gallery` from the Scion checkout.
- **Coming from React Native or Flutter:** read `docs/MIGRATION.md` in the Scion checkout.
"#,
        template = template.name(),
        tests = if template == Template::Blank {
            "| `cargo test` | Drives the screens headless (`tests/app.rs`) |\n"
        } else {
            ""
        },
        layout = if template == Template::Blank {
            "- **Where things go:** `crates/features/<name>/src/screens/` for screens (the UI lints run
  there), `crates/design-tokens` for the theme, `crates/app-shell` to compose them; `src/` only
  re-exports `build_app`.
- **Add to it:** `scion new feature <name>` makes a feature crate with a screen, a test and a tab;
  `scion new screen <name> --feature <feature>` adds a screen and its test to a feature.
"
        } else {
            ""
        },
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

#[cfg(test)]
mod gc_guard_tests {
    use super::*;

    #[test]
    fn fork_hosts_get_the_guard_and_upstream_hosts_do_not() {
        let forked = cargo_gc_guard(|| true);
        assert!(forked.contains("[build.gc]"), "fork host must be protected");
        assert!(forked.contains("enabled = false"));
        // Upstream Cargo rejects `build.gc`, so emitting it would warn on every command.
        let upstream = cargo_gc_guard(|| false);
        assert!(!upstream.contains("build.gc"), "upstream must not get fork-only keys");
        // Both keep the shared profile settings.
        assert!(forked.contains("split-debuginfo"));
        assert!(upstream.contains("split-debuginfo"));
    }
}
