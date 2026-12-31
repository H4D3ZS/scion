//! Which Cargo and rustc a build really uses, and whether Scion supports that combination.
//!
//! Upstream Cargo, reached through the rustup proxy, is the supported default. The
//! `huacnlee/cargo` fork is optional, and behaves differently enough that Scion has to know when it
//! is active: it ignores `CARGO_TARGET_DIR`, garbage-collects build units, replaces the rustup
//! proxy and updates itself. See `docs/BUILD_TOOLCHAIN.md` for the evidence behind each statement.
//!
//! [`toolchain_checks`] turns that knowledge into `scion doctor` checks. It is a pure function of
//! [`ToolchainFacts`], so every unsupported configuration is testable without installing it.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::build_cache::{EnvLookup, SCCACHE_OPT_IN, cargo_configs, cargo_home};
use crate::doctor::DoctorCheck;

/// Oldest Cargo and rustc that can build the workspace.
///
/// This is the highest `rust-version` declared by a locked dependency (`notify` 9.0.0, reached
/// through `scion-cli`); edition 2024 alone would allow 1.85. Re-derive it from `cargo metadata`
/// when `Cargo.lock` changes.
pub const MIN_RUST: (u32, u32) = (1, 91);

/// Restores the rustup proxy on a host where the fork's own installer replaced it. The fork's own way back is a script from the
/// network, piped into a shell. A proxy is rustup itself under another name.
const FORK_UNINSTALL: &str = if cfg!(windows) {
    "copy \"%USERPROFILE%\\.cargo\\bin\\rustup.exe\" \"%USERPROFILE%\\.cargo\\bin\\cargo.exe\""
} else {
    "ln -sf rustup \"${CARGO_HOME:-$HOME/.cargo}/bin/cargo\""
};

/// `<version> <component> <target> <sha256>`, made by `scripts/rust-release.py`.
const RELEASES: &str = include_str!("../bundled/rust/releases.sha256");

/// Which Rust builds the project at `root`, for a report, and whether it is the release that it says it is: rustup keeps the
/// manifest that it installed from, with the SHA-256 of every archive.
///
/// # Errors
/// When one of them is not the one of that release.
pub(crate) fn held_rust(root: &Path) -> Result<String, String> {
    let ask = |args: &[&str]| {
        let out = Command::new("rustc").args(args).current_dir(root).output().ok().filter(|out| out.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let Some((line, sysroot)) = ask(&["-V"]).zip(ask(&["--print", "sysroot"])) else { return Err("rustc does not say which it is".into()) };
    let version = line.split(' ').nth(1).unwrap_or_default().to_string();
    let manifest = std::fs::read_to_string(Path::new(&sysroot).join("lib/rustlib/multirust-channel-manifest.toml")).unwrap_or_default();
    compared_rust(&version, &manifest, RELEASES)
}

fn compared_rust(version: &str, manifest: &str, releases: &str) -> Result<String, String> {
    let mut installed: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut at = None;
    for line in manifest.lines() {
        if let Some(table) = line.strip_prefix("[pkg.").and_then(|rest| rest.strip_suffix(']')) {
            at = table.split_once(".target.").map(|(part, target)| (part.trim_matches('"').to_string(), target.trim_matches('"').to_string()));
        } else if line.starts_with('[') {
            at = None;
        } else if let Some((at, sha256)) = at.clone().zip(line.strip_prefix("xz_hash = \"").and_then(|rest| rest.strip_suffix('"'))) {
            installed.insert(at, sha256.to_string());
        }
    }
    let listed: Vec<Vec<&str>> = releases.lines().filter(|line| !line.starts_with('#')).map(|line| line.split(' ').collect()).filter(|row: &Vec<&str>| row[0] == version).collect();
    if listed.is_empty() {
        return Ok(format!("built with Rust {version}, a release that Scion has no checksums of"));
    }
    if installed.is_empty() {
        return Ok(format!("built with Rust {version}, which rustup did not install: nothing says what it is made of"));
    }
    for row in listed {
        let found = installed.get(&(row[1].to_string(), row[2].to_string()));
        if found.is_some_and(|found| found != row[3]) {
            return Err(format!("the installed Rust {version} is not the release: its manifest has another {} for {}. Install it again: rustup toolchain uninstall {version}, and then install it", row[1], row[2]));
        }
    }
    Ok(format!("built with Rust {version}, whose archives are those of the release"))
}

/// Whether a `cargo --version` line comes from the `huacnlee/cargo` fork.
pub fn is_fork(version_line: &str) -> bool {
    version_line.contains("huacnlee")
}

/// Whether the `cargo` on `PATH` is the fork. Asked once per process.
pub fn active_cargo_is_fork() -> bool {
    static FORK: OnceLock<bool> = OnceLock::new();
    *FORK.get_or_init(crate::scaffold::active_cargo_sweeps_artifacts)
}

/// The `major.minor` in a `cargo --version` or `rustc --version` line.
pub fn parse_version(version_line: &str) -> Option<(u32, u32)> {
    let mut parts = version_line.split_whitespace().nth(1)?.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// The artifact directory Cargo itself reports for the project in `project_root`.
///
/// The fork always answers `<workspace root>/target`, whatever `CARGO_TARGET_DIR` says.
pub fn reported_target_dir(project_root: &Path) -> Option<PathBuf> {
    let out = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(project_root)
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    metadata["target_directory"].as_str().map(PathBuf::from)
}

/// Everything [`toolchain_checks`] decides from.
#[derive(Clone, Debug, Default)]
pub struct ToolchainFacts {
    /// `cargo --version` in the project, or `None` when Cargo cannot be run.
    pub cargo: Option<String>,
    /// `rustc --version` in the project, or `None` when rustc cannot be run.
    pub rustc: Option<String>,
    /// An upstream Cargo of at least [`MIN_RUST`] in a rustup toolchain.
    pub upstream_cargo: Option<PathBuf>,
    /// `$CARGO_HOME/bin/cargo`, when rustup is installed there and `cargo` is not its proxy.
    pub replaced_proxy: Option<PathBuf>,
    /// The fork updates itself unattended on this host.
    pub self_updates: bool,
    /// The project has a `rust-toolchain` file, which outranks the default toolchain.
    pub pinned: bool,
    /// `CARGO_TARGET_DIR` exactly as set.
    pub target_dir: Option<OsString>,
    /// Why Cargo could not create artifacts in `CARGO_TARGET_DIR`.
    pub target_dir_error: Option<String>,
    /// Configured rustc wrappers that do not exist, as `(where it is configured, wrapper)`.
    pub missing_wrappers: Vec<(String, String)>,
    /// `SCION_SCCACHE` asks for `sccache`.
    pub sccache_opted_in: bool,
    /// `sccache` on `PATH`.
    pub sccache: Option<PathBuf>,
    /// The wrapper Scion will install.
    pub active_wrapper: Option<PathBuf>,
}

impl ToolchainFacts {
    /// Probes the host for the project in `project_root`. Changes nothing except for a temporary
    /// file in `CARGO_TARGET_DIR`, removed again, to see whether it is writable.
    pub fn detect(project_root: &Path) -> Self {
        let env: EnvLookup<'_> = &|key| std::env::var_os(key);
        let target_dir = env("CARGO_TARGET_DIR");
        let root = std::path::absolute(project_root).unwrap_or_else(|_| project_root.to_path_buf());
        Self {
            cargo: version_line(Path::new("cargo"), project_root),
            rustc: version_line(Path::new("rustc"), project_root),
            upstream_cargo: upstream_cargo(&rustup_home(env)),
            replaced_proxy: replaced_proxy(&cargo_home(env).join("bin")),
            self_updates: self_updates(env),
            pinned: root.ancestors().any(|dir| {
                dir.join("rust-toolchain.toml").is_file() || dir.join("rust-toolchain").is_file()
            }),
            target_dir_error: target_dir
                .as_deref()
                .filter(|dir| !dir.is_empty())
                .and_then(|dir| unusable_dir(Path::new(dir))),
            target_dir,
            missing_wrappers: missing_wrappers(project_root, env, &|name| {
                crate::paths::find_tool_in_path(name)
                    .or_else(|| crate::paths::find_tool_in_path(&exe(name)))
                    .is_some()
            }),
            sccache_opted_in: env(SCCACHE_OPT_IN).is_some_and(|v| v == "1" || v == "true"),
            sccache: crate::paths::find_tool_in_path("sccache"),
            active_wrapper: crate::build_cache::ScionCargoRunner::detect(
                crate::build_cache::BuildKind::Host,
                project_root,
            )
            .rustc_wrapper()
            .map(Path::to_path_buf),
        }
    }

    fn fork(&self) -> bool {
        self.cargo.as_deref().is_some_and(is_fork)
    }
}

/// The toolchain checks of `scion doctor`. The ids and their order are the same on every host, so
/// `--json` consumers can rely on each being present.
pub fn toolchain_checks(facts: &ToolchainFacts) -> Vec<DoctorCheck> {
    vec![
        cargo_check(facts),
        version_check("build:cargo-version", "cargo", facts.cargo.as_deref(), facts.pinned),
        version_check("build:rustc-version", "rustc", facts.rustc.as_deref(), facts.pinned),
        proxy_check(facts),
        self_update_check(facts),
        target_dir_check(facts),
        wrapper_check(facts),
        sccache_check(facts),
    ]
}

fn check(name: &str, optional: bool, detail: String, fix: Option<String>) -> DoctorCheck {
    DoctorCheck { name: name.to_string(), ok: fix.is_none(), optional, detail, fix }
}

fn cargo_check(facts: &ToolchainFacts) -> DoctorCheck {
    let (detail, fix) = match (&facts.cargo, &facts.upstream_cargo) {
        (None, _) => (
            "cargo not found".to_string(),
            Some("install rustup from https://rustup.rs, then: rustup default stable".to_string()),
        ),
        (Some(line), Some(upstream)) if facts.fork() => {
            (format!("{line} (fork; upstream fallback at {})", upstream.display()), None)
        }
        (Some(line), None) if facts.fork() => (
            format!(
                "{line} (fork, and NO upstream cargo {}.{} or newer found to fall back to)",
                MIN_RUST.0, MIN_RUST.1
            ),
            Some("rustup toolchain install stable".to_string()),
        ),
        (Some(line), _) => (line.clone(), None),
    };
    check("build:cargo", false, detail, fix)
}

fn version_check(name: &str, tool: &str, line: Option<&str>, pinned: bool) -> DoctorCheck {
    let (major, minor) = MIN_RUST;
    let remedy = if pinned {
        // A directory override outranks the `rust-toolchain` file that selected this version.
        "rustup toolchain install stable && rustup override set stable"
    } else {
        "rustup update stable && rustup default stable"
    };
    let (detail, fix) = match line {
        None => (format!("{tool} not found"), Some(remedy.to_string())),
        Some(line) => match parse_version(line) {
            Some(version) if version < MIN_RUST => (
                format!("{line} is too old: the workspace needs {major}.{minor} or newer"),
                Some(remedy.to_string()),
            ),
            Some(_) => (format!("{line} (needs {major}.{minor} or newer)"), None),
            None => (
                format!("cannot read a version from '{line}' (needs {major}.{minor} or newer)"),
                None,
            ),
        },
    };
    check(name, false, detail, fix)
}

fn proxy_check(facts: &ToolchainFacts) -> DoctorCheck {
    let (detail, fix) = match &facts.replaced_proxy {
        None => ("rustup selects the cargo for each toolchain".to_string(), None),
        Some(cargo) if facts.fork() => (
            format!(
                "{} is the fork, not the rustup proxy: `cargo +<toolchain>` and rust-toolchain.toml \
                 select rustc but keep this cargo; `rustup run <toolchain> cargo` runs upstream",
                cargo.display()
            ),
            Some(FORK_UNINSTALL.to_string()),
        ),
        Some(cargo) => (
            format!(
                "{} is not the rustup proxy: `cargo +<toolchain>` and rust-toolchain.toml cannot \
                 select a cargo",
                cargo.display()
            ),
            Some("rustup self update".to_string()),
        ),
    };
    check("build:cargo-proxy", true, detail, fix)
}

fn self_update_check(facts: &ToolchainFacts) -> DoctorCheck {
    let (detail, fix) = match (facts.fork(), facts.self_updates) {
        (false, _) => ("upstream cargo changes only when rustup updates it".to_string(), None),
        (true, false) => ("the fork's unattended self-update is off".to_string(), None),
        (true, true) => (
            "the fork replaces itself with its latest release about once a day, so builds are not \
             reproducible over time"
                .to_string(),
            Some("export CARGO_FORK_AUTO_UPDATE=0".to_string()),
        ),
    };
    check("build:cargo-self-update", true, detail, fix)
}

fn target_dir_check(facts: &ToolchainFacts) -> DoctorCheck {
    let unset = || Some("unset CARGO_TARGET_DIR".to_string());
    let Some(raw) = &facts.target_dir else {
        return check("build:target-dir", false, "CARGO_TARGET_DIR is not set".to_string(), None);
    };
    let dir = Path::new(raw);
    let shown = dir.display();
    // Only the first two stop a build; the others put artifacts somewhere surprising.
    let (optional, detail, fix) = if raw.is_empty() {
        (false, "CARGO_TARGET_DIR is set but empty, which cargo refuses".to_string(), unset())
    } else if facts.fork() {
        (
            true,
            format!("CARGO_TARGET_DIR={shown} is ignored: the fork always builds into ./target"),
            unset(),
        )
    } else if let Some(error) = &facts.target_dir_error {
        (false, format!("CARGO_TARGET_DIR={shown} is unusable: {error}"), unset())
    } else if dir.starts_with("~") {
        (
            true,
            format!("CARGO_TARGET_DIR={shown} has a literal `~`: plain cargo creates a `~` directory"),
            Some(format!(
                "export CARGO_TARGET_DIR=\"$HOME/{}\"",
                dir.strip_prefix("~").unwrap_or(dir).display()
            )),
        )
    } else if dir.is_relative() {
        (
            true,
            format!("CARGO_TARGET_DIR={shown} is relative: it names a new directory wherever cargo runs"),
            Some(format!("export CARGO_TARGET_DIR=\"$PWD/{shown}\"")),
        )
    } else {
        (false, format!("CARGO_TARGET_DIR={shown}"), None)
    };
    check("build:target-dir", optional, detail, fix)
}

fn wrapper_check(facts: &ToolchainFacts) -> DoctorCheck {
    let missing = &facts.missing_wrappers;
    let (detail, fix) = match missing.first() {
        None => ("no missing rustc wrapper".to_string(), None),
        Some((source, wrapper)) => (
            missing
                .iter()
                .map(|(source, wrapper)| format!("{source} names '{wrapper}', which does not exist"))
                .collect::<Vec<_>>()
                .join("; ")
                + "; every build fails",
            Some(if Path::new(source).is_absolute() {
                format!("install '{wrapper}', or delete its line from {source}")
            } else {
                format!("unset {source}")
            }),
        ),
    };
    check("build:rustc-wrapper", false, detail, fix)
}

/// `sccache` is opt-in: measured to cost more than it saves on this workload, so "installed but
/// inactive" is the intended healthy state. Only asking for it without having it is a problem.
fn sccache_check(facts: &ToolchainFacts) -> DoctorCheck {
    let (detail, fix) = match (&facts.active_wrapper, &facts.sccache, facts.sccache_opted_in) {
        (Some(active), _, _) => (format!("active: {}", active.display()), None),
        (None, None, true) => (
            format!("{SCCACHE_OPT_IN} is set but sccache is not installed; building without it"),
            Some(format!("unset {SCCACHE_OPT_IN}")),
        ),
        (None, Some(_), true) => (
            format!(
                "{SCCACHE_OPT_IN} is set, but a configured rustc wrapper or CARGO_INCREMENTAL=1 \
                 takes precedence"
            ),
            None,
        ),
        (None, Some(path), false) => (
            format!(
                "installed at {} but not enabled; opt in with {SCCACHE_OPT_IN}=1 (measured \
                 ~0.03-0.06s slower per incremental build on this workload)",
                path.display()
            ),
            None,
        ),
        (None, None, false) => ("not installed; optional and off by default".to_string(), None),
    };
    check("build:sccache", true, detail, fix)
}

/// `<tool> --version` as run in `dir`, where a `rust-toolchain` file may select another version.
fn version_line(tool: &Path, dir: &Path) -> Option<String> {
    Command::new(tool)
        .arg("--version")
        .current_dir(dir)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn rustup_home(env: EnvLookup<'_>) -> PathBuf {
    env("RUSTUP_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(|| crate::build_cache::home(env).join(".rustup"), PathBuf::from)
}

/// A Cargo in a rustup toolchain that is not the fork and can build the workspace. A toolchain that
/// is broken or too old is skipped. Names are tried in reverse order, so `stable` comes first.
fn upstream_cargo(rustup_home: &Path) -> Option<PathBuf> {
    let mut toolchains = crate::cache::children(&rustup_home.join("toolchains"));
    toolchains.sort();
    toolchains.into_iter().rev().map(|dir| dir.join("bin").join(exe("cargo"))).find(|cargo| {
        version_line(cargo, Path::new(".")).is_some_and(|line| {
            !is_fork(&line) && parse_version(&line).is_some_and(|version| version >= MIN_RUST)
        })
    })
}

/// `bin/cargo` when rustup lives in `bin` and `cargo` is something else than its proxy.
///
/// rustup installs proxies as links to (or, where links are unavailable, copies of) itself.
fn replaced_proxy(bin: &Path) -> Option<PathBuf> {
    let (cargo, rustup) = (bin.join(exe("cargo")), bin.join(exe("rustup")));
    if !cargo.is_file() || !rustup.is_file() {
        return None;
    }
    let same_path = matches!((cargo.canonicalize(), rustup.canonicalize()), (Ok(a), Ok(b)) if a == b);
    let same_len = matches!((cargo.metadata(), rustup.metadata()), (Ok(a), Ok(b)) if a.len() == b.len());
    let proxy = same_path
        || (same_len
            && matches!((std::fs::read(&cargo), std::fs::read(&rustup)), (Ok(a), Ok(b)) if a == b));
    (!proxy).then_some(cargo)
}

/// The fork checks for a new release unless `CI` or `CARGO_FORK_AUTO_UPDATE=0` is set.
fn self_updates(env: EnvLookup<'_>) -> bool {
    env("CI").is_none() && !env("CARGO_FORK_AUTO_UPDATE").is_some_and(|v| v == "0" || v == "false")
}

/// Why artifacts cannot be created in `dir`, judged on its nearest existing ancestor.
fn unusable_dir(dir: &Path) -> Option<String> {
    let dir = std::path::absolute(dir).ok()?;
    let existing = dir.ancestors().find(|d| d.exists())?;
    if !existing.is_dir() {
        return Some(format!("{} is a file", existing.display()));
    }
    let probe = existing.join(format!(".scion-doctor-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            None
        }
        Err(e) => Some(format!("cannot write to {}: {e}", existing.display())),
    }
}

/// Rustc wrappers that are configured but do not exist. Cargo takes the first that is configured:
/// the environment, then the closest config file. An empty value turns the wrapper off.
fn missing_wrappers(
    project_root: &Path,
    env: EnvLookup<'_>,
    on_path: &dyn Fn(&str) -> bool,
) -> Vec<(String, String)> {
    let configs = cargo_configs(project_root, env);
    let mut missing = Vec::new();
    for (key, vars) in [
        ("rustc-wrapper", ["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"]),
        (
            "rustc-workspace-wrapper",
            ["RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER"],
        ),
    ] {
        let from_env = vars.iter().find_map(|var| {
            env(var).map(|v| (var.to_string(), v.to_string_lossy().into_owned(), PathBuf::new()))
        });
        let configured = from_env.or_else(|| {
            configs.iter().find_map(|(path, text)| {
                let value = crate::build_cache::build_string(text, key)?;
                // A path in a config file is relative to the directory that holds `.cargo/`.
                let base = path.parent().and_then(Path::parent).unwrap_or(Path::new(""));
                Some((path.display().to_string(), value, base.to_path_buf()))
            })
        });
        if let Some((source, wrapper, base)) = configured
            && !wrapper.is_empty()
        {
            let is_path = Path::new(&wrapper).components().count() > 1;
            let exists = if is_path { base.join(&wrapper).is_file() } else { on_path(&wrapper) };
            if !exists {
                missing.push((source, wrapper));
            }
        }
    }
    missing
}

fn exe(tool: &str) -> String {
    format!("{tool}{}", std::env::consts::EXE_SUFFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_of_rust_is_the_one_that_is_listed() {
        let list = |sum: &str| format!("# a comment\n1.98.1 rustc aarch64-apple-darwin {sum}\n1.98.1 rust-std aarch64-apple-ios bbbb\n");
        let manifest = "date = \"2026-09-03\"\n[pkg.rustc]\nversion = \"1\"\n[pkg.rustc.target.aarch64-apple-darwin]\nhash = \"zz\"\nxz_hash = \"aaaa\"\n[pkg.other]\nxz_hash = \"cccc\"\n";
        assert!(compared_rust("1.98.1", manifest, &list("aaaa")).unwrap().ends_with("whose archives are those of the release"));
        let error = compared_rust("1.98.1", manifest, &list("dddd")).unwrap_err();
        assert!(error.contains("is not the release") && error.contains("rustc for aarch64-apple-darwin"), "{error}");
        // What cannot be compared is said, and is no reason to stop: a newer Rust comes every six weeks.
        assert!(compared_rust("1.99.0", manifest, &list("aaaa")).unwrap().contains("no checksums of"));
        assert!(compared_rust("1.98.1", "", &list("aaaa")).unwrap().contains("rustup did not install"));
        // The one that this repository is accepted with is on the list.
        let versions = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/setup/versions.env")).unwrap();
        let accepted = versions.lines().find_map(|line| line.strip_prefix("RUST_TOOLCHAIN=")).unwrap();
        assert!(RELEASES.lines().any(|line| line.starts_with(&format!("{accepted} rustc "))), "scripts/rust-release.py --make {accepted}");
    }
    use std::fs;

    const FORK: &str = "cargo 1.102.0 (6ac1245fa 2026-12-14) (huacnlee/cargo 0.103.0-3, https://huacnlee.github.io/cargo/)";

    fn healthy() -> ToolchainFacts {
        ToolchainFacts {
            cargo: Some("cargo 1.98.1 (797e8a9bc 2026-08-05)".to_string()),
            rustc: Some("rustc 1.98.1 (48a229cea 2026-09-01)".to_string()),
            ..ToolchainFacts::default()
        }
    }

    fn fork() -> ToolchainFacts {
        ToolchainFacts {
            cargo: Some(FORK.to_string()),
            upstream_cargo: Some("/tc/stable/bin/cargo".into()),
            ..healthy()
        }
    }

    fn get(facts: &ToolchainFacts, name: &str) -> DoctorCheck {
        toolchain_checks(facts).into_iter().find(|c| c.name == name).expect("check present")
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scion_toolchain_{}_{name}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn upstream_through_the_proxy_is_healthy_and_ids_never_vary() {
        let ids = |facts: &ToolchainFacts| {
            toolchain_checks(facts).into_iter().map(|c| c.name).collect::<Vec<_>>()
        };
        assert!(toolchain_checks(&healthy()).iter().all(|c| c.ok && c.fix.is_none()));
        assert_eq!(ids(&healthy()), ids(&fork()));
        assert_eq!(ids(&healthy()), ids(&ToolchainFacts::default()));
        // A failing check always says how to clear it.
        for facts in [fork(), ToolchainFacts::default()] {
            assert!(toolchain_checks(&facts).iter().all(|c| c.ok == c.fix.is_none()));
        }
    }

    #[test]
    fn versions_are_read_from_upstream_fork_and_prerelease_lines() {
        assert_eq!(parse_version("cargo 1.98.1 (797e8a9bc 2026-08-05)"), Some((1, 98)));
        assert_eq!(parse_version(FORK), Some((1, 102)));
        assert_eq!(parse_version("cargo 1.101.0-beta.5 (x 2026-11-01)"), Some((1, 101)));
        assert_eq!(parse_version("cargo"), None);
    }

    #[test]
    fn a_missing_or_outdated_toolchain_fails() {
        let missing = ToolchainFacts::default();
        assert!(!get(&missing, "build:cargo").ok && !get(&missing, "build:rustc-version").ok);

        let mut old = healthy();
        old.cargo = Some("cargo 1.90.0 (x 2025-09-01)".to_string());
        old.rustc = Some("rustc 1.56.0 (09c42c458 2021-10-18)".to_string());
        for id in ["build:cargo-version", "build:rustc-version"] {
            let check = get(&old, id);
            assert!(!check.ok && !check.optional, "{id}");
            assert_eq!(check.fix.as_deref(), Some("rustup update stable && rustup default stable"));
        }
        // `rustup default` loses to a `rust-toolchain` file; only an override outranks it.
        old.pinned = true;
        assert!(get(&old, "build:rustc-version").fix.is_some_and(|f| f.contains("override set")));
        // The minimum itself is accepted.
        old.rustc = Some(format!("rustc {}.{}.0 (x 2025-10-30)", MIN_RUST.0, MIN_RUST.1));
        assert!(get(&old, "build:rustc-version").ok);
    }

    #[test]
    fn the_fork_needs_an_upstream_fallback_and_reports_its_side_effects() {
        let mut facts = fork();
        assert!(get(&facts, "build:cargo").ok);
        facts.upstream_cargo = None;
        let check = get(&facts, "build:cargo");
        assert!(!check.ok && !check.optional);

        // Side effects are advice: they never fail the report on their own.
        facts.replaced_proxy = Some("/c/bin/cargo".into());
        facts.self_updates = true;
        facts.target_dir = Some("/shared".into());
        for id in ["build:cargo-proxy", "build:cargo-self-update", "build:target-dir"] {
            let check = get(&facts, id);
            assert!(!check.ok && check.optional, "{id}");
        }
        assert!(get(&facts, "build:cargo-proxy").fix.is_some_and(|f| f.contains("rustup") && !f.contains("http")));
        // Another binary in the proxy's place has nothing to uninstall.
        facts.cargo = healthy().cargo;
        assert_eq!(get(&facts, "build:cargo-proxy").fix.as_deref(), Some("rustup self update"));
        assert!(get(&facts, "build:cargo-self-update").ok);
        assert!(get(&facts, "build:target-dir").ok);
    }

    #[test]
    fn self_update_follows_the_forks_own_switches() {
        let with = |vars: &'static [(&str, &str)]| {
            self_updates(&|key| vars.iter().find(|(k, _)| *k == key).map(|(_, v)| v.into()))
        };
        assert!(with(&[]));
        assert!(with(&[("CARGO_FORK_AUTO_UPDATE", "1")]));
        assert!(!with(&[("CARGO_FORK_AUTO_UPDATE", "0")]));
        assert!(!with(&[("CI", "")]));
    }

    #[test]
    fn hostile_target_directories_are_told_apart() {
        let check = |dir: &str, error: Option<&str>| {
            let mut facts = healthy();
            facts.target_dir = Some(dir.into());
            facts.target_dir_error = error.map(str::to_string);
            get(&facts, "build:target-dir")
        };
        // Cargo refuses to build with these.
        for bad in [check("", None), check("/ro/t", Some("denied"))] {
            assert!(!bad.ok && !bad.optional);
        }
        // These build, into a surprising place.
        let tilde = check("~/t", None);
        assert!(!tilde.ok && tilde.optional);
        assert_eq!(tilde.fix.as_deref(), Some("export CARGO_TARGET_DIR=\"$HOME/t\""));
        let relative = check("out", None);
        assert!(!relative.ok && relative.optional);
        let absolute = if cfg!(windows) { "C:\\t" } else { "/t" };
        assert!(check(absolute, None).ok);
    }

    #[test]
    fn unusable_directories_are_found_without_leaving_anything_behind() {
        let root = temp("dirs");
        fs::write(root.join("file"), "x").expect("write");
        assert!(unusable_dir(&root.join("file/target")).is_some_and(|e| e.contains("is a file")));
        assert_eq!(unusable_dir(&root.join("new/target")), None);
        assert_eq!(fs::read_dir(&root).expect("read").count(), 1, "the probe file is removed");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_configured_wrapper_must_exist() {
        let root = temp("wrapper");
        fs::create_dir_all(root.join(".cargo")).expect("mkdir");
        fs::create_dir_all(root.join("tools")).expect("mkdir");
        fs::write(root.join("tools/wrap"), "").expect("write");
        let config = root.join(".cargo/config.toml");
        let home = root.join("home").into_os_string();
        let missing = |text: &str, var: Option<(&str, &str)>| {
            fs::write(&config, text).expect("write");
            let env = |key: &str| match var {
                Some((name, value)) if name == key => Some(OsString::from(value)),
                _ => (key == "CARGO_HOME").then(|| home.clone()),
            };
            missing_wrappers(&root, &env, &|name| name == "sccache")
        };
        assert!(missing("", None).is_empty());
        assert!(missing("[build]\nrustc-wrapper = \"sccache\"\n", None).is_empty());
        assert!(missing("[build]\nrustc-wrapper = \"tools/wrap\"\n", None).is_empty());
        let from_config = missing("[build]\nrustc-wrapper = \"kache\"\n", None);
        assert_eq!(from_config, [(config.canonicalize().expect("config").display().to_string(), "kache".to_string())]);
        // The environment outranks the config file, and an empty value turns the wrapper off.
        let off = missing("[build]\nrustc-wrapper = \"kache\"\n", Some(("RUSTC_WRAPPER", "")));
        assert!(off.is_empty());
        let from_env = missing("", Some(("RUSTC_WORKSPACE_WRAPPER", "/no/such")));
        assert_eq!(from_env, [("RUSTC_WORKSPACE_WRAPPER".to_string(), "/no/such".to_string())]);

        let mut facts = healthy();
        facts.missing_wrappers = from_env;
        let check = get(&facts, "build:rustc-wrapper");
        assert!(!check.ok && !check.optional);
        assert_eq!(check.fix.as_deref(), Some("unset RUSTC_WORKSPACE_WRAPPER"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn asking_for_an_absent_sccache_is_reported_and_its_absence_alone_is_not() {
        let mut facts = healthy();
        assert!(get(&facts, "build:sccache").ok);
        facts.sccache_opted_in = true;
        let check = get(&facts, "build:sccache");
        assert!(!check.ok && check.optional);
        facts.sccache = Some("/bin/sccache".into());
        facts.active_wrapper = facts.sccache.clone();
        assert!(get(&facts, "build:sccache").detail.starts_with("active"));
    }

    #[cfg(unix)]
    #[test]
    fn the_fallback_skips_broken_old_and_forked_toolchains() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp("toolchains");
        let install = |name: &str, script: &str| {
            let bin = root.join("toolchains").join(name).join("bin");
            fs::create_dir_all(&bin).expect("mkdir");
            fs::write(bin.join("cargo"), format!("#!/bin/sh\n{script}\n")).expect("write");
            fs::set_permissions(bin.join("cargo"), fs::Permissions::from_mode(0o755)).expect("chmod");
            bin.join("cargo")
        };
        install("zz-broken", "exit 1");
        install("zz-forked", &format!("echo '{FORK}'"));
        install("1.56.0", "echo 'cargo 1.56.0 (4ed5d137b 2021-10-04)'");
        assert_eq!(upstream_cargo(&root), None);
        let good = install("1.99.1", "echo 'cargo 1.99.1 (x 2026-10-01)'");
        assert_eq!(upstream_cargo(&root), Some(good));
        let stable = install("stable", "echo 'cargo 1.98.1 (x 2026-08-05)'");
        assert_eq!(upstream_cargo(&root), Some(stable));
        fs::remove_dir_all(&root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_real_binary_in_the_proxys_place_is_detected() {
        let bin = temp("proxy");
        // Without rustup there is no proxy to replace (Homebrew, a distribution package).
        fs::write(bin.join("cargo"), "cargo binary").expect("write");
        assert_eq!(replaced_proxy(&bin), None);
        fs::write(bin.join("rustup"), "rustup binary").expect("write");
        assert_eq!(replaced_proxy(&bin), Some(bin.join("cargo")));
        // Proxies are links to rustup, or copies of it.
        fs::remove_file(bin.join("cargo")).expect("rm");
        std::os::unix::fs::symlink("rustup", bin.join("cargo")).expect("symlink");
        assert_eq!(replaced_proxy(&bin), None);
        fs::remove_file(bin.join("cargo")).expect("rm");
        fs::copy(bin.join("rustup"), bin.join("cargo")).expect("copy");
        assert_eq!(replaced_proxy(&bin), None);
        fs::remove_dir_all(&bin).ok();
    }
}
