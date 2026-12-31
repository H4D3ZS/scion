//! Unified Cargo invocation policy for every `scion` subcommand that compiles Rust.
//!
//! [`ScionCargoRunner`] routes builds into one versioned machine-wide artifact directory
//! (`~/.scion/cache/target/v<cli version>`), isolates `wasm32-unknown-unknown` guests in
//! `~/.scion/cache/wasm-target`, uses `mold` when installed, and adds `sccache` on request
//! ([`SCCACHE_OPT_IN`]).
//!
//! The `huacnlee/cargo` fork ignores `CARGO_TARGET_DIR` and always builds into the workspace's
//! `target/`. There the runner reports the directory Cargo really uses, so the artifacts are found.
//!
//! `RUSTFLAGS` is never touched: it is part of every Cargo fingerprint, so setting it here would
//! force a full rebuild whenever the user alternates between `scion` and plain `cargo`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::paths::find_tool_in_path;

/// Environment lookup used by the pure resolvers, so tests can pass a fake map.
pub type EnvLookup<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// What a [`ScionCargoRunner`] is about to compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildKind {
    /// Code for the machine running `scion` (`scion check`, `scion ai test`).
    Host,
    /// An iOS or Android cross-compile (`scion dev`, `scion ship`).
    Cross,
    /// A `wasm32-unknown-unknown` guest (`scion web`, `scion go`, `scion ota build`).
    Wasm,
}

/// Fast linker detected on a Linux host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FastLinker {
    /// `mold`, enabled by running Cargo under `mold -run`.
    Mold(PathBuf),
    /// `lld`. Reported only: rustc already links with its bundled `rust-lld` on
    /// `x86_64-unknown-linux-gnu`, and selecting a system one would require `RUSTFLAGS`.
    Lld(PathBuf),
}

/// Resolves the Cargo artifact directory for a build.
///
/// 1. A non-empty `CARGO_TARGET_DIR` always wins (a leading `~/` is expanded).
/// 2. `SCION_LOCAL_TARGET=1` selects the project-local `target/` (returned as a relative path).
/// 3. Otherwise wasm guests use `~/.scion/cache/wasm-target` and everything else uses
///    `~/.scion/cache/target/v<cli version>`.
pub fn resolve_target_dir(env: EnvLookup<'_>, is_wasm: bool) -> PathBuf {
    if let Some(explicit) = explicit_target_dir(env) {
        return match explicit.strip_prefix("~") {
            Ok(rest) => home(env).join(rest),
            Err(_) => explicit,
        };
    }
    if env("SCION_LOCAL_TARGET").is_some_and(|v| v == "1" || v == "true") {
        return PathBuf::from("target");
    }
    let cache = home(env).join(".scion").join("cache");
    if is_wasm {
        cache.join("wasm-target")
    } else {
        cache
            .join("target")
            .join(concat!("v", env!("CARGO_PKG_VERSION")))
    }
}

/// Ceiling Scion gives `sccache` when it installs it as `RUSTC_WRAPPER` (its own default is 10 GiB).
pub const DEFAULT_SCCACHE_CACHE_SIZE: &str = "2G";

/// Environment switch that opts a host into the `sccache` compiler cache.
pub const SCCACHE_OPT_IN: &str = "SCION_SCCACHE";

/// Decides whether `sccache` should be installed as `RUSTC_WRAPPER`.
///
/// **Opt-in.** Merely having `sccache` on `PATH` is not enough: `SCION_SCCACHE` must be set to `1`
/// or `true`. Benchmarking on the reference host measured the cache reaching almost nothing while
/// costing 0.03–0.06 s per incremental build, because `[profile.dev] incremental = true` makes every
/// workspace crate non-cacheable and the Cargo fork's `shared-deps` store already keeps
/// dependencies from recompiling. Forcing that cost on every developer who happens to have
/// `sccache` installed is not justified; cold/CI builds that do benefit can opt in.
/// See `docs/RSI_BUILD_GC_INCIDENT.md` for the measurements.
///
/// Returns `None` when the user already configured a wrapper through the environment (an empty
/// value counts: it is how wrappers are disabled) or through any of `cargo_configs`, because
/// `RUSTC_WRAPPER` would silently override that choice. Also returns `None` when incremental
/// compilation is forced on, which `sccache` refuses to run under.
pub fn resolve_rustc_wrapper(
    env: EnvLookup<'_>,
    cargo_configs: &[String],
    sccache: Option<PathBuf>,
) -> Option<PathBuf> {
    let opted_in = env(SCCACHE_OPT_IN).is_some_and(|v| v == "1" || v == "true");
    let configured = ["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"]
        .iter()
        .any(|var| env(var).is_some())
        || cargo_configs.iter().any(|c| declares_rustc_wrapper(c));
    let forced_incremental = ["CARGO_INCREMENTAL", "CARGO_BUILD_INCREMENTAL"]
        .iter()
        .any(|var| env(var).is_some_and(|v| v == "1"));
    if !opted_in || configured || forced_incremental {
        None
    } else {
        sccache
    }
}

/// Picks the fastest available linker on Linux hosts (`mold`, then `lld`); `None` elsewhere.
pub fn resolve_linker(
    is_linux: bool,
    find: impl Fn(&str) -> Option<PathBuf>,
) -> Option<FastLinker> {
    if !is_linux {
        return None;
    }
    find("mold")
        .map(FastLinker::Mold)
        .or_else(|| find("ld.lld").or_else(|| find("lld")).map(FastLinker::Lld))
}

/// A resolved Cargo invocation policy; see the [module docs](self).
#[derive(Clone, Debug)]
pub struct ScionCargoRunner {
    kind: BuildKind,
    target_dir: PathBuf,
    rustc_wrapper: Option<PathBuf>,
    linker: Option<FastLinker>,
    /// The active Cargo is the fork, and `target_dir` is the one directory it builds into.
    fork_layout: bool,
}

impl ScionCargoRunner {
    /// Resolves the policy for `kind` from the process environment, for the project at
    /// `project_root`.
    pub fn detect(kind: BuildKind, project_root: &Path) -> Self {
        let env: EnvLookup<'_> = &|key| std::env::var_os(key);
        let fork_layout = crate::toolchain::active_cargo_is_fork();
        let dir = if fork_layout {
            fork_target_dir(project_root, crate::toolchain::reported_target_dir)
        } else {
            resolve_target_dir(env, kind == BuildKind::Wasm)
        };
        // A relative `CARGO_TARGET_DIR` is relative to where the user ran `scion`; the local
        // `target/` is relative to the project. Both must be absolute because Cargo may run in a
        // different directory from the code that later reads its artifacts.
        let dir = if !fork_layout && explicit_target_dir(env).is_some() {
            dir
        } else {
            project_root.join(dir)
        };
        Self {
            kind,
            target_dir: std::path::absolute(&dir).unwrap_or(dir),
            rustc_wrapper: resolve_rustc_wrapper(
                env,
                &cargo_configs(project_root, env)
                    .into_iter()
                    .map(|(_, text)| text)
                    .collect::<Vec<_>>(),
                find_tool_in_path("sccache"),
            ),
            linker: resolve_linker(cfg!(target_os = "linux"), find_tool_in_path),
            fork_layout,
        }
    }

    /// Replaces the artifact directory. The fork ignores it: read what was built from Cargo's JSON
    /// messages instead of from this directory.
    pub fn with_target_dir(mut self, target_dir: impl Into<PathBuf>) -> Self {
        self.target_dir = target_dir.into();
        self.fork_layout = false;
        self
    }

    /// Absolute artifact directory this runner builds into.
    pub fn target_dir(&self) -> &Path {
        &self.target_dir
    }

    /// Compiler cache this runner adds as `RUSTC_WRAPPER`, if any.
    pub fn rustc_wrapper(&self) -> Option<&Path> {
        self.rustc_wrapper.as_deref()
    }

    /// Fast linker detected on this host, if any.
    pub fn linker(&self) -> Option<&FastLinker> {
        self.linker.as_ref()
    }

    /// Returns a `cargo` command carrying this policy; callers append the subcommand and flags. It changes no lockfile
    /// ([`crate::lockfile`]).
    pub fn command(&self) -> Command {
        let mut cmd = match (&self.linker, self.kind) {
            // `mold -run` intercepts every `ld` a child spawns, including the NDK's, so it is
            // limited to host builds.
            (Some(FastLinker::Mold(mold)), BuildKind::Host) => {
                let mut cmd = Command::new(mold);
                cmd.args(["-run", "cargo"]);
                cmd
            }
            _ => Command::new("cargo"),
        };
        cmd.arg("--locked");
        if self.fork_layout {
            // The fork would only warn about `CARGO_TARGET_DIR`. Its GC deletes other targets'
            // artifacts, and a project created on an upstream host has no config guard against it.
            if std::env::var_os("CARGO_BUILD_GC_ENABLED").is_none() {
                cmd.env("CARGO_BUILD_GC_ENABLED", "false");
            }
        } else {
            cmd.env("CARGO_TARGET_DIR", &self.target_dir);
        }
        if let Some(wrapper) = &self.rustc_wrapper {
            cmd.env("RUSTC_WRAPPER", wrapper);
            // `sccache` defaults to a 10 GiB cache, which is more than Scion's whole artifact
            // budget and is read only when its server first starts. Cap it unless the user chose
            // a size, so enabling the compiler cache can never quietly outgrow the disk reserve.
            if std::env::var_os("SCCACHE_CACHE_SIZE").is_none() {
                cmd.env("SCCACHE_CACHE_SIZE", DEFAULT_SCCACHE_CACHE_SIZE);
            }
        }
        cmd
    }
}

/// Removes what Cargo keeps outside the project at `root` for it, which is there after the project is gone. For tests, which
/// build an app in a temporary directory: it does nothing for a project anywhere else.
#[doc(hidden)]
pub fn forget_build_files(root: &Path) {
    let temporary = std::env::temp_dir().canonicalize().ok();
    let Some(root) = root.canonicalize().ok().filter(|root| temporary.is_some_and(|dir| root.starts_with(dir))) else { return };
    let out = Command::new("cargo").args(["metadata", "--no-deps", "--offline", "--format-version", "1"]).current_dir(&root).output();
    let metadata = out.ok().and_then(|out| serde_json::from_slice::<serde_json::Value>(&out.stdout).ok()).unwrap_or_default();
    let store = cargo_home(&|key| std::env::var_os(key)).join("targets");
    let kept = metadata["build_directory"].as_str().map(PathBuf::from).filter(|dir| dir.parent() == Some(&store));
    if let Some(dir) = kept {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn explicit_target_dir(env: EnvLookup<'_>) -> Option<PathBuf> {
    env("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The artifact directory of the fork for `project_root`: the one Cargo reports, or the project's
/// own `target/` when Cargo cannot say (no manifest yet).
fn fork_target_dir(
    project_root: &Path,
    reported: impl Fn(&Path) -> Option<PathBuf>,
) -> PathBuf {
    reported(project_root).unwrap_or_else(|| PathBuf::from("target"))
}

pub(crate) fn home(env: EnvLookup<'_>) -> PathBuf {
    env("HOME")
        .or_else(|| env("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// `$CARGO_HOME`, or `~/.cargo`.
pub(crate) fn cargo_home(env: EnvLookup<'_>) -> PathBuf {
    env("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(|| home(env).join(".cargo"), PathBuf::from)
}

/// Every Cargo config file that applies to `project_root` with its contents, closest first.
pub(crate) fn cargo_configs(project_root: &Path, env: EnvLookup<'_>) -> Vec<(PathBuf, String)> {
    // Cargo goes up from where the directory is, and not from where a link to it is.
    let root = project_root.canonicalize().or_else(|_| std::path::absolute(project_root)).unwrap_or_else(|_| project_root.to_path_buf());
    root.ancestors()
        .map(|dir| dir.join(".cargo"))
        .chain([cargo_home(env)])
        .flat_map(|dir| [dir.join("config.toml"), dir.join("config")])
        .filter_map(|path| std::fs::read_to_string(&path).ok().map(|text| (path, text)))
        .collect()
}

/// Whether a Cargo config sets `rustc-wrapper` (under `[build]` or as `build.rustc-wrapper`).
fn declares_rustc_wrapper(config: &str) -> bool {
    build_string(config, "rustc-wrapper").is_some()
}

/// The string a Cargo config assigns to `key` under `[build]`, or as `build.<key>`.
pub(crate) fn build_string(config: &str, key: &str) -> Option<String> {
    config.lines().find_map(|line| {
        let (name, value) = line.split('#').next()?.split_once('=')?;
        let name = name.trim();
        (name == key || name.strip_prefix("build.") == Some(key))
            .then(|| value.trim().trim_matches(['"', '\'']).to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(vars: &[(&str, &str)], is_wasm: bool) -> PathBuf {
        resolve_target_dir(&|key| lookup(vars, key), is_wasm)
    }

    fn lookup(vars: &[(&str, &str)], key: &str) -> Option<OsString> {
        vars.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| OsString::from(v))
    }

    /// Whoever calls it for a project of their own keeps everything.
    #[test]
    fn only_a_project_in_the_temporary_directory_is_forgotten() {
        let own = Path::new(env!("CARGO_MANIFEST_DIR"));
        let kept = crate::toolchain::reported_target_dir(own);
        forget_build_files(own);
        assert!(kept.is_none_or(|dir| dir.is_dir()));
        let dir = crate::ship::TempDirGuard::new("forgotten").unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), "").unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"forgotten\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n").unwrap();
        assert!(Command::new("cargo").args(["check", "--offline", "--quiet"]).current_dir(dir.path()).status().unwrap().success());
        let out = Command::new("cargo").args(["metadata", "--no-deps", "--offline", "--format-version", "1"]).current_dir(dir.path()).output().unwrap();
        let metadata: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        forget_build_files(dir.path());
        // Only one Cargo keeps them outside the project.
        let outside = metadata["build_directory"].as_str().map(PathBuf::from).filter(|it| !it.starts_with(dir.path().canonicalize().unwrap()));
        assert!(outside.is_none_or(|it| !it.exists()));
    }

    #[test]
    fn default_is_the_shared_versioned_cache() {
        assert_eq!(
            resolve(&[("HOME", "/home/u")], false),
            Path::new("/home/u/.scion/cache/target").join(concat!("v", env!("CARGO_PKG_VERSION")))
        );
    }

    #[test]
    fn wasm_guests_are_isolated_from_the_host_cache() {
        let host = resolve(&[("HOME", "/home/u")], false);
        let wasm = resolve(&[("HOME", "/home/u")], true);
        assert_eq!(wasm, Path::new("/home/u/.scion/cache/wasm-target"));
        assert!(!wasm.starts_with(&host) && !host.starts_with(&wasm));
    }

    #[test]
    fn local_target_opts_out_only_when_enabled() {
        let home = ("HOME", "/home/u");
        for is_wasm in [false, true] {
            assert_eq!(
                resolve(&[home, ("SCION_LOCAL_TARGET", "1")], is_wasm),
                Path::new("target")
            );
        }
        assert_eq!(
            resolve(&[home, ("SCION_LOCAL_TARGET", "0")], false),
            resolve(&[home], false)
        );
    }

    #[test]
    fn explicit_cargo_target_dir_wins_over_everything() {
        let vars = [
            ("HOME", "/home/u"),
            ("SCION_LOCAL_TARGET", "1"),
            ("CARGO_TARGET_DIR", "/elsewhere"),
        ];
        assert_eq!(resolve(&vars, false), Path::new("/elsewhere"));
        assert_eq!(resolve(&vars, true), Path::new("/elsewhere"));
        // Nothing expands `~` in a JSON or TOML env block, so a literal one must not create `./~`.
        assert_eq!(
            resolve(&[("HOME", "/home/u"), ("CARGO_TARGET_DIR", "~/t")], false),
            Path::new("/home/u/t")
        );
        assert_eq!(
            resolve(&[("HOME", "/home/u"), ("CARGO_TARGET_DIR", "")], false),
            resolve(&[("HOME", "/home/u")], false)
        );
    }

    #[test]
    fn sccache_never_overrides_a_configured_wrapper() {
        let sccache = Some(PathBuf::from("/bin/sccache"));
        let wrapper = |vars: &[(&str, &str)], config: &str| {
            resolve_rustc_wrapper(
                &|key| lookup(vars, key),
                &[config.to_string()],
                sccache.clone(),
            )
        };
        let on = (SCCACHE_OPT_IN, "1");
        assert_eq!(wrapper(&[on], ""), sccache);
        assert_eq!(wrapper(&[on], "[build]\n# rustc-wrapper = \"x\"\n"), sccache);
        assert_eq!(wrapper(&[on], "[build]\nrustc-wrapper = \"kache\"\n"), None);
        assert_eq!(wrapper(&[on], "build.rustc-wrapper = \"kache\"\n"), None);
        assert_eq!(wrapper(&[on, ("RUSTC_WRAPPER", "")], ""), None);
        assert_eq!(wrapper(&[on, ("CARGO_BUILD_RUSTC_WRAPPER", "x")], ""), None);
        assert_eq!(wrapper(&[on, ("CARGO_INCREMENTAL", "1")], ""), None);
        assert_eq!(wrapper(&[on, ("CARGO_INCREMENTAL", "0")], ""), sccache);
        // Absent sccache is simply not used.
        assert_eq!(resolve_rustc_wrapper(&|_| lookup(&[on], "x"), &[], None), None);
    }

    #[test]
    fn sccache_is_opt_in_not_merely_installed() {
        let sccache = Some(PathBuf::from("/bin/sccache"));
        let wrapper = |vars: &[(&str, &str)]| {
            resolve_rustc_wrapper(&|key| lookup(vars, key), &[], sccache.clone())
        };
        // Installed but not opted in: measured to cost more than it saves on this workload.
        assert_eq!(wrapper(&[]), None);
        assert_eq!(wrapper(&[(SCCACHE_OPT_IN, "0")]), None);
        assert_eq!(wrapper(&[(SCCACHE_OPT_IN, "")]), None);
        // Explicit opt-in, in either accepted spelling.
        assert_eq!(wrapper(&[(SCCACHE_OPT_IN, "1")]), sccache);
        assert_eq!(wrapper(&[(SCCACHE_OPT_IN, "true")]), sccache);
    }

    #[test]
    fn linker_detection_is_linux_only_and_prefers_mold() {
        let all = |tool: &str| Some(PathBuf::from(tool));
        assert_eq!(resolve_linker(false, all), None);
        assert_eq!(
            resolve_linker(true, all),
            Some(FastLinker::Mold("mold".into()))
        );
        assert_eq!(
            resolve_linker(true, |t| (t == "lld").then(|| t.into())),
            Some(FastLinker::Lld("lld".into()))
        );
        assert_eq!(resolve_linker(true, |_| None), None);
    }

    #[test]
    fn command_carries_the_policy_without_touching_rustflags() {
        let runner = ScionCargoRunner {
            kind: BuildKind::Cross,
            target_dir: "/cache".into(),
            rustc_wrapper: Some("/bin/sccache".into()),
            linker: Some(FastLinker::Mold("/bin/mold".into())),
            fork_layout: false,
        };
        let cmd = runner.command();
        // Cross builds must not run under `mold -run`.
        assert_eq!(cmd.get_program(), "cargo");
        let envs: Vec<_> = cmd.get_envs().map(|(k, _)| k.to_os_string()).collect();
        assert!(envs.contains(&OsString::from("CARGO_TARGET_DIR")));
        assert!(envs.contains(&OsString::from("RUSTC_WRAPPER")));
        // The wrapper is capped so it cannot outgrow the disk reserve, unless the user picked a
        // size themselves — in which case Scion must not override it.
        let capped = envs.contains(&OsString::from("SCCACHE_CACHE_SIZE"));
        assert_eq!(capped, std::env::var_os("SCCACHE_CACHE_SIZE").is_none());
        // RUSTFLAGS is never touched: changing it would invalidate every fingerprint.
        assert!(!envs.contains(&OsString::from("RUSTFLAGS")));

        let host = ScionCargoRunner {
            kind: BuildKind::Host,
            ..runner
        };
        assert_eq!(host.command().get_program(), "/bin/mold");
    }

    #[test]
    fn the_fork_builds_into_the_directory_cargo_reports() {
        // A member of a workspace builds into the workspace's `target/`, not its own.
        let member = Path::new("/ws/crates/app");
        assert_eq!(
            fork_target_dir(member, |_| Some("/ws/target".into())),
            Path::new("/ws/target")
        );
        assert_eq!(fork_target_dir(member, |_| None), Path::new("target"));

        let runner = ScionCargoRunner {
            kind: BuildKind::Cross,
            target_dir: "/ws/target".into(),
            rustc_wrapper: None,
            linker: None,
            fork_layout: true,
        };
        let env = |runner: &ScionCargoRunner, key: &str| {
            let cmd = runner.command();
            cmd.get_envs().find(|(k, _)| *k == key).and_then(|(_, v)| v.map(OsString::from))
        };
        // Setting it would only make the fork warn on every build.
        assert_eq!(env(&runner, "CARGO_TARGET_DIR"), None);
        if std::env::var_os("CARGO_BUILD_GC_ENABLED").is_none() {
            assert_eq!(env(&runner, "CARGO_BUILD_GC_ENABLED"), Some("false".into()));
        }
        // Upstream gets no fork-only settings.
        let upstream = ScionCargoRunner { fork_layout: false, ..runner };
        assert_eq!(env(&upstream, "CARGO_TARGET_DIR"), Some("/ws/target".into()));
        assert_eq!(env(&upstream, "CARGO_BUILD_GC_ENABLED"), None);
    }
}
