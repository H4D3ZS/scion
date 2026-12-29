//! `scion storage inspect|clean|reclaim|duplicates|budget` — one honest accounting view over every directory a Scion
//! build touches, including the ones `scion cache status` cannot see.
//!
//! `scion cache status` only measures `~/.scion`, which on a real machine is a minority of the
//! footprint: the `huacnlee/cargo` fork keeps workspace intermediates in
//! `~/.cargo/targets/<workspace>-<hash>/` and cross-project dependency artifacts in
//! `~/.cargo/targets/shared-deps/`, neither of which lives under `~/.scion`. This module reports
//! every root, labels who owns it and whether it is safe to reclaim, and refuses to present
//! externally managed data (the Cargo registry, another project's artifacts) as Scion-owned.
//!
//! Eviction is **not** reimplemented here: `scion storage clean` delegates to
//! [`crate::cache`], so there is exactly one artifact manager. `scion storage reclaim`
//! removes whole directories whose workspace is gone, which no age or size limit can tell.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::build_lock::{self, hold_for_cleanup};
use crate::cache::{self, PruneOptions, children, file_name};
use crate::paths::{home_dir, scion_home};
use crate::ship::format_bytes;

mod duplicates;
pub mod guard;
pub(crate) mod reclaim;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Default floor for free disk, in GiB, below which `scion storage` reports a reserve breach.
pub const DEFAULT_MIN_FREE_GB: f64 = 10.0;

/// Default ceiling for the build directory of one workspace, in GiB.
pub const DEFAULT_BUILD_GB: f64 = 20.0;

/// How often a finished build looks for what earlier ones left, and how old that must be.
const CLEAN_INTERVAL: Duration = Duration::from_secs(60 * 60);

const USAGE: &str = "usage: scion storage [inspect] [--json]\n       \
                     scion storage clean [--days 7] [--max-gb 8] [--all] [--cargo] [--dry-run] [--json]\n       \
                     scion storage clean --build [--days 7] [--max-gb 20] [--dry-run] [--json]\n       \
                     scion storage reclaim [--apply] [--days 7] [--json]\n       \
                     scion storage duplicates [--min-mb 64] [--json]\n       \
                     scion storage budget [--max-gb N] [--build-gb N] [--min-free-gb N] [--reset] [--json]\n       \
                     scion storage preflight [--target <triple>] [--json]\n       \
                     scion storage guard [--need-gb N] [--min-free-gb N] [--batch] [--clean] [--log <file>] [--json] [-- <command>...]";

/// Who owns a storage root, which decides whether Scion may delete it at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ownership {
    /// Created and owned by Scion (`~/.scion`, a project `target/`).
    ScionManaged,
    /// Owned by Cargo or another toolchain and shared across every project on the machine.
    Shared,
    /// Owned by something else entirely (the Cargo registry, a JS/Flutter dependency tree).
    External,
}

/// Whether a root may be reclaimed right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reclaim {
    /// Safe to delete; regenerable by a rebuild or a dependency restore.
    Reclaimable,
    /// Deliberately retained: release evidence, pinned SDKs, debug symbols, signing material.
    Protected,
    /// A build is holding a lock here; deleting it would corrupt that build.
    Active,
}

/// One measured storage root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StorageEntry {
    /// Short label.
    pub name: String,
    /// Absolute path.
    pub path: String,
    /// What this root is, as a stable machine-readable slug.
    pub kind: String,
    /// Who owns it.
    pub ownership: Ownership,
    /// Whether it may be reclaimed.
    pub reclaim: Reclaim,
    /// Sum of file lengths, counting each hard-linked inode once.
    pub logical_bytes: u64,
    /// Blocks actually allocated on disk (`None` where the platform cannot report it).
    pub allocated_bytes: Option<u64>,
    /// Why it carries this ownership and reclaim classification.
    pub reason: String,
    /// Sub-paths reported as their own entries and therefore excluded from this one's sizes.
    pub excluded: Vec<String>,
}

/// Persisted storage budget.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Budget {
    /// Ceiling for Scion-managed caches, in GiB (`0` disables the ceiling).
    pub max_gb: f64,
    /// Ceiling for the build directory of one workspace, in GiB (`0` disables the ceiling).
    #[serde(default = "default_build_gb")]
    pub build_gb: f64,
    /// Free disk to keep available, in GiB.
    pub min_free_gb: f64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_gb: cache::DEFAULT_MAX_GB,
            build_gb: DEFAULT_BUILD_GB,
            min_free_gb: DEFAULT_MIN_FREE_GB,
        }
    }
}

fn default_build_gb() -> f64 {
    DEFAULT_BUILD_GB
}

/// Full `scion storage inspect` report.
#[derive(Clone, Debug, Serialize)]
pub struct StorageReport {
    /// Artifact directory Scion currently builds into.
    pub active_target_dir: String,
    /// Every measured root.
    pub entries: Vec<StorageEntry>,
    /// Logical bytes Scion owns.
    pub scion_managed_bytes: u64,
    /// Logical bytes owned by Cargo and shared across projects.
    pub shared_bytes: u64,
    /// Logical bytes owned by something outside Scion.
    pub external_bytes: u64,
    /// Logical bytes that may be reclaimed now.
    pub reclaimable_bytes: u64,
    /// Logical bytes deliberately retained.
    pub protected_bytes: u64,
    /// Free bytes on the volume holding `~`, or `None` when they could not be measured.
    pub free_bytes: Option<u64>,
    /// Active budget.
    pub budget: Budget,
    /// `true` when free disk is under the configured reserve.
    pub reserve_breached: bool,
    /// `true` when no destructive Cargo build GC can run here: it is disabled for this project, or
    /// the active Cargo is upstream and has none.
    pub build_gc_disabled: bool,
    /// Advisory notes; never fatal.
    pub warnings: Vec<String>,
}

/// Measures every storage root that a Scion build on this machine can touch.
pub fn inspect(project_root: &Path) -> StorageReport {
    let runner = crate::build_cache::ScionCargoRunner::detect(
        crate::build_cache::BuildKind::Host,
        project_root,
    );
    let budget = load_budget();
    let mut warnings = Vec::new();

    let mut entries: Vec<StorageEntry> = Vec::new();
    for cand in candidate_roots(project_root) {
        if !cand.path.exists() {
            continue;
        }
        // Never double-count overlapping roots. A child of an already-reported parent is skipped
        // unless that parent explicitly excluded it; a parent that contains an already-reported
        // child is kept only when it excludes that child, so its remainder is still accounted for
        // instead of silently vanishing from the report.
        let overlaps = entries.iter().any(|kept| {
            let kept_path = Path::new(&kept.path);
            let child_of_kept =
                is_within(&cand.path, kept_path) && cand.path != *kept_path;
            let parent_of_kept =
                is_within(kept_path, &cand.path) && cand.path != *kept_path;
            cand.path == *kept_path
                || (child_of_kept && !kept.excluded.iter().any(|ex| Path::new(ex) == cand.path))
                || (parent_of_kept && !cand.exclude.iter().any(|ex| is_within(kept_path, ex)))
        });
        if overlaps {
            continue;
        }
        let (logical, allocated) = measure(&cand.path, &cand.exclude);
        if logical == 0 {
            continue;
        }
        // The lock that guards an incremental cache lies beside it, in the profile directory.
        let locked = match cand.path.parent() {
            Some(profile) if cand.kind == "cargo-incremental-cache" => profile,
            _ => cand.path.as_path(),
        };
        let active = cache::build_is_active(locked);
        entries.push(StorageEntry {
            name: cand.name,
            path: cand.path.display().to_string(),
            kind: cand.kind.to_string(),
            ownership: cand.ownership,
            reclaim: if active { Reclaim::Active } else { cand.reclaim },
            logical_bytes: logical,
            allocated_bytes: allocated,
            reason: if active {
                "a Cargo build currently holds a lock in this directory".to_string()
            } else {
                cand.reason
            },
            excluded: cand.exclude.iter().map(|p| p.display().to_string()).collect(),
        });
    }
    // Biggest first: the point of the report is to show where the disk went.
    entries.sort_by_key(|e| std::cmp::Reverse(e.logical_bytes));

    let sum = |f: &dyn Fn(&StorageEntry) -> bool| -> u64 {
        entries.iter().filter(|e| f(e)).map(|e| e.logical_bytes).sum()
    };
    let free_bytes = free_disk_bytes(&home_dir());
    let reserve = (budget.min_free_gb * GIB) as u64;
    let breach = free_bytes.filter(|free| budget.min_free_gb > 0.0 && *free < reserve);
    if let Some(free) = breach {
        warnings.push(format!(
            "free disk {} is below the {:.1} GiB reserve; run `scion storage clean`",
            format_bytes(free),
            budget.min_free_gb
        ));
    }
    if free_bytes.is_none() {
        warnings.push(
            "free disk could not be measured with `df`; the reserve was not checked".to_string(),
        );
    }
    let build_gc_disabled =
        !crate::toolchain::active_cargo_is_fork() || build_gc_disabled(project_root);
    if !build_gc_disabled {
        warnings.push(
            "the Cargo build GC is not disabled for this project: an ordinary host build can \
             delete iOS, Android and wasm artifacts it never touched. Add `[build.gc] enabled = \
             false` to .cargo/config.toml"
                .to_string(),
        );
    }

    StorageReport {
        active_target_dir: runner.target_dir().display().to_string(),
        scion_managed_bytes: sum(&|e| e.ownership == Ownership::ScionManaged),
        shared_bytes: sum(&|e| e.ownership == Ownership::Shared),
        external_bytes: sum(&|e| e.ownership == Ownership::External),
        reclaimable_bytes: sum(&|e| e.reclaim == Reclaim::Reclaimable),
        protected_bytes: sum(&|e| e.reclaim == Reclaim::Protected),
        entries,
        free_bytes,
        budget,
        reserve_breached: breach.is_some(),
        build_gc_disabled,
        warnings,
    }
}

/// A root to measure, before it is confirmed to exist.
struct Candidate {
    name: String,
    path: PathBuf,
    kind: &'static str,
    ownership: Ownership,
    reclaim: Reclaim,
    reason: String,
    /// Sub-paths reported as their own entries, so this one measures only the remainder. Without
    /// this a parent would either double-count its children or be dropped entirely.
    exclude: Vec<PathBuf>,
}

fn candidate(
    name: impl Into<String>,
    path: PathBuf,
    kind: &'static str,
    ownership: Ownership,
    reclaim: Reclaim,
    reason: impl Into<String>,
) -> Candidate {
    Candidate {
        name: name.into(),
        path,
        kind,
        ownership,
        reclaim,
        reason: reason.into(),
        exclude: Vec::new(),
    }
}

fn cargo_home() -> PathBuf {
    crate::build_cache::cargo_home(&|key| std::env::var_os(key))
}

/// Every directory a Scion build on this machine can write to, most specific first.
fn candidate_roots(project_root: &Path) -> Vec<Candidate> {
    let scion = scion_home();
    let cargo_home = cargo_home();
    let mut out = Vec::new();

    // --- The Cargo fork's own artifact store (invisible to `scion cache status`). ---
    let targets = cargo_home.join("targets");
    out.push(candidate(
        "cargo shared-deps",
        targets.join("shared-deps"),
        "cargo-shared-deps",
        Ownership::Shared,
        Reclaim::Reclaimable,
        "cross-project dependency artifacts built by the Cargo fork; rebuilt on demand",
    ));
    for ws in children(&targets) {
        if file_name(&ws) == "shared-deps" || !cache::is_real_dir(&ws) {
            continue;
        }
        let wsname = file_name(&ws).to_string();
        let ours = owns_workspace_root(project_root, &wsname);
        let ephemeral = !ours && is_ephemeral_sandbox(&wsname);
        // Incremental caches are reported separately from compiled units: they are the largest
        // and most freely reclaimable category (pure compiler cache, never an input to release
        // evidence), and lumping them in hides where the disk actually went.
        for inc in incremental_dirs(&ws) {
            let label = inc
                .strip_prefix(&targets)
                .map_or_else(|_| inc.display().to_string(), |r| r.display().to_string());
            let release = inc
                .parent()
                .is_some_and(|profile| file_name(profile) == "release");
            out.push(candidate(
                format!("incremental {label}"),
                inc,
                "cargo-incremental-cache",
                Ownership::Shared,
                if release {
                    Reclaim::Protected
                } else {
                    Reclaim::Reclaimable
                },
                if release {
                    "part of a release profile; release artifacts are retained"
                } else {
                    "incremental compilation cache; pure cache, rebuilt on the next edit"
                },
            ));
        }
        let incremental = incremental_dirs(&ws);
        for target in children(&ws) {
            if !cache::is_real_dir(&target) {
                continue;
            }
            // Measure the remainder only: this target's incremental caches are their own entries.
            let nested: Vec<PathBuf> =
                incremental.iter().filter(|i| i.starts_with(&target)).cloned().collect();
            let mut c = candidate(
                format!("cargo {wsname}/{}", file_name(&target)),
                target,
                if ephemeral {
                    "cargo-ephemeral-sandbox"
                } else {
                    "cargo-workspace-intermediates"
                },
                Ownership::Shared,
                // Ownership that cannot be attributed is never auto-evicted.
                if ours {
                    Reclaim::Reclaimable
                } else {
                    Reclaim::Protected
                },
                if ephemeral {
                    "named like a test workspace, but nothing in it records where it came from; kept"
                } else if ours {
                    "compiled units for this workspace; rebuilt on demand"
                } else {
                    "belongs to another Cargo workspace on this machine; ownership not established"
                },
            );
            c.exclude = nested;
            out.push(c);
        }
    }
    out.push(candidate(
        "cargo registry",
        cargo_home.join("registry"),
        "cargo-registry",
        Ownership::External,
        Reclaim::Protected,
        "downloaded crate sources shared by every Rust project; not Scion-owned, never auto-deleted",
    ));

    // --- Reported so that the total adds up; never deleted by Scion. ---
    for (name, path, kind) in kept_roots() {
        out.push(candidate(
            name,
            path,
            kind,
            Ownership::External,
            Reclaim::Protected,
            "not build output of Scion; never deleted",
        ));
    }

    // --- Scion's own caches. ---
    let cache = scion.join("cache");
    out.push(candidate(
        "scion sdk",
        scion.join("sdk"),
        "scion-sdk",
        Ownership::ScionManaged,
        Reclaim::Protected,
        "pinned prebuilt engine SDK; deleting it breaks reproducible `scion sdk verify`",
    ));
    out.push(candidate(
        "scion evidence",
        scion.join("evidence"),
        "scion-evidence",
        Ownership::ScionManaged,
        Reclaim::Protected,
        "archived release/benchmark evidence binaries",
    ));
    out.push(candidate(
        "scion backups",
        scion.join("backups"),
        "scion-backups",
        Ownership::ScionManaged,
        Reclaim::Protected,
        "configuration backups taken before destructive changes",
    ));
    for name in ["target", "verify", "wasm-target", "wasm-fixture", "plugins", "ship", "dev-guest", "android-runner"] {
        out.push(candidate(
            format!("scion cache/{name}"),
            cache.join(name),
            "scion-cache",
            Ownership::ScionManaged,
            Reclaim::Reclaimable,
            "Scion build cache; regenerated by the next build",
        ));
    }
    out.push(candidate(
        "scion ios-shell.app",
        cache.join("ios-shell.app"),
        "scion-cache",
        Ownership::ScionManaged,
        Reclaim::Reclaimable,
        "cached iOS app shell; re-extracted by the next `scion dev`",
    ));
    // Any other Cargo target root that appeared under the cache.
    for root in cache::cargo_roots(&cache) {
        out.push(candidate(
            format!("scion cache/{}", file_name(&root)),
            root,
            "scion-cache",
            Ownership::ScionManaged,
            Reclaim::Reclaimable,
            "Scion build cache; regenerated by the next build",
        ));
    }

    // --- This project, split so release evidence is never lumped in with scratch. ---
    //
    // Enumerated exhaustively one level at a time rather than as a single `target/` root: a
    // parent entry plus its children would count the same bytes twice, and a per-profile split is
    // what lets the `release/` binaries behind SCION016 be protected while scratch stays
    // reclaimable.
    let target = project_root.join("target");
    for child in children(&target) {
        if !child.is_dir() {
            continue;
        }
        let cname = file_name(&child).to_string();
        // A target triple directory is one that holds profile directories; a host profile
        // (`target/debug`) holds artifacts directly and is a leaf.
        let profiles: Vec<PathBuf> =
            children(&child).into_iter().filter(|p| p.is_dir() && is_profile_dir(p)).collect();
        if profiles.is_empty() {
            out.push(local_target_candidate(&format!("target/{cname}"), child, &cname));
        } else {
            for profile in profiles {
                let pname = file_name(&profile).to_string();
                out.push(local_target_candidate(
                    &format!("target/{cname}/{pname}"),
                    profile,
                    &pname,
                ));
            }
        }
    }

    // --- Sibling Scion worktrees and benchmark dependency trees. ---
    for sibling in sibling_worktrees(project_root) {
        out.push(candidate(
            format!("worktree {}", file_name(sibling.parent().unwrap_or(&sibling))),
            sibling,
            "sibling-worktree-target",
            Ownership::ScionManaged,
            Reclaim::Reclaimable,
            "another Scion checkout's build artifacts on this machine",
        ));
    }
    for dep in benchmark_dep_dirs(project_root) {
        out.push(candidate(
            format!("benchmark {}", file_name(&dep)),
            dep,
            "benchmark-dependencies",
            Ownership::External,
            Reclaim::Reclaimable,
            "regenerable competitor-benchmark dependency tree (npm/CocoaPods/Gradle/Flutter)",
        ));
    }

    out
}

/// Large directories a build machine has besides build output: models, virtual devices and compiler
/// caches.
fn kept_roots() -> Vec<(&'static str, PathBuf, &'static str)> {
    let home = home_dir();
    let from_env = |key: &str| std::env::var_os(key).map(PathBuf::from);
    let mut out = duplicates::model_dirs();
    let avds = from_env("ANDROID_AVD_HOME").unwrap_or_else(|| home.join(".android/avd"));
    out.push(("android virtual devices", avds, "virtual-devices"));
    let sdk = from_env("ANDROID_HOME")
        .or_else(|| from_env("ANDROID_SDK_ROOT"))
        .unwrap_or_else(|| home.join("Library/Android/sdk"));
    out.push(("android system images", sdk.join("system-images"), "virtual-devices"));
    for (name, key, dir) in [
        ("sccache", "SCCACHE_DIR", "Library/Caches/Mozilla.sccache"),
        ("ccache", "CCACHE_DIR", "Library/Caches/ccache"),
    ] {
        let path = from_env(key).unwrap_or_else(|| home.join(dir));
        out.push((name, path, "compiler-cache"));
    }
    out
}

/// Prefixes the test suite uses for throwaway Cargo workspaces inside the fork's store. A name is
/// no proof: a user's own project can be called `demo-app`, and Cargo records no origin to check.
const EPHEMERAL_SANDBOX_PREFIXES: [&str; 3] = ["demo-", "plugin-fixture-", "scion-fixture-"];

/// Whether `name` looks like a throwaway workspace root created by the test suite.
fn is_ephemeral_sandbox(name: &str) -> bool {
    EPHEMERAL_SANDBOX_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// Whether the fork's workspace root `name` belongs to the project at `project_root`.
///
/// The fork names roots `<workspace-dir>-<8 hex digits>`, after the main checkout for a linked
/// worktree, so attribution is by directory name. Anything that cannot be attributed is treated as
/// another project's and left alone.
fn owns_workspace_root(project_root: &Path, name: &str) -> bool {
    let Ok(abs) = fs::canonicalize(project_root) else {
        return false;
    };
    let main = crate::build_lock::main_checkout_of(&abs);
    [Some(abs), main].into_iter().flatten().any(|root| {
        name.strip_prefix(file_name(&root))
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|hash| hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
    })
}

/// Every `incremental/` directory under a Cargo target root.
fn incremental_dirs(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for target in children(root) {
        if !cache::is_real_dir(&target) {
            continue;
        }
        let direct = target.join("incremental");
        if cache::is_real_dir(&direct) {
            out.push(direct);
        }
        // Cross-compiled roots nest one level deeper: `<triple>/<profile>/incremental`.
        for profile in children(&target) {
            let nested = profile.join("incremental");
            if cache::is_real_dir(&profile) && cache::is_real_dir(&nested) {
                out.push(nested);
            }
        }
    }
    out
}

/// Whether `dir` is a Cargo profile directory (`debug`, `release`, `ios-deploy`, …).
fn is_profile_dir(dir: &Path) -> bool {
    let name = file_name(dir);
    matches!(name, "debug" | "release") || name.ends_with("-deploy")
}

/// One entry under this project's `target/`, protecting anything named `release`.
fn local_target_candidate(label: &str, path: PathBuf, leaf: &str) -> Candidate {
    match leaf {
        // Release binaries are the input to the SCION016 App Store 2.5.2 audit.
        "release" => candidate(
            label,
            path,
            "native-platform-artifacts",
            Ownership::ScionManaged,
            Reclaim::Protected,
            "release binaries audited by SCION016 (App Store 2.5.2); retained as evidence",
        ),
        "doc" | "package" => candidate(
            label,
            path,
            "generated-docs",
            Ownership::ScionManaged,
            Reclaim::Reclaimable,
            "generated output; rebuilt by `cargo doc` / `cargo package`",
        ),
        _ => candidate(
            label,
            path,
            "native-platform-artifacts",
            Ownership::ScionManaged,
            Reclaim::Reclaimable,
            "development build artifacts; rebuilt on demand",
        ),
    }
}

/// `target/` directories of other Scion checkouts that sit beside this one.
fn sibling_worktrees(project_root: &Path) -> Vec<PathBuf> {
    let Some(parent) = project_root.parent() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for sibling in children(parent) {
        if !sibling.is_dir() || sibling == project_root {
            continue;
        }
        // A Scion checkout is identified by its workspace manifest, not by its directory name.
        if !sibling.join("crates").join("scion-core").is_dir() {
            continue;
        }
        let target = sibling.join("target");
        if target.is_dir() {
            out.push(target);
        }
    }
    out
}

/// Regenerable dependency trees under `benchmarks/`.
fn benchmark_dep_dirs(project_root: &Path) -> Vec<PathBuf> {
    const NAMES: [&str; 5] = ["node_modules", "Pods", "build", ".dart_tool", ".gradle"];
    let mut out = Vec::new();
    let root = project_root.join("benchmarks");
    let mut stack = vec![root];
    let mut depth = 0;
    while let Some(dir) = stack.pop() {
        if depth > 4000 {
            break;
        }
        depth += 1;
        for child in children(&dir) {
            if !child.is_dir() {
                continue;
            }
            if NAMES.contains(&file_name(&child)) {
                out.push(child);
            } else {
                stack.push(child);
            }
        }
    }
    out
}

/// `true` when `needle` is `haystack` or sits inside it.
fn is_within(needle: &Path, haystack: &Path) -> bool {
    needle == haystack || needle.starts_with(haystack)
}

/// Logical bytes and allocated blocks for `path`, skipping any subtree in `exclude`.
fn measure(path: &Path, exclude: &[PathBuf]) -> (u64, Option<u64>) {
    let usage = usage(path, exclude, &mut |_| {});
    (usage.logical, usage.allocated)
}

/// What a directory occupies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Usage {
    /// Sum of file lengths.
    logical: u64,
    /// Blocks on disk, where the platform can tell.
    allocated: Option<u64>,
    /// The part of `allocated` that has no hard link from outside, so that deleting frees it.
    freed: Option<u64>,
}

/// Measures `path` without following links and shows `visit` each file.
///
/// All figures come from one walk with one inode set, so a hard-linked file counts once in each.
/// `exclude` holds sub-paths reported as their own entries.
fn usage(path: &Path, exclude: &[PathBuf], visit: &mut dyn FnMut(&Path)) -> Usage {
    let mut usage = Usage::default();
    let mut stack = vec![path.to_path_buf()];
    #[cfg(unix)]
    let mut linked: std::collections::HashMap<(u64, u64), (u64, u64)> = Default::default();
    #[cfg(unix)]
    let (mut allocated, mut freed) = (0u64, 0u64);
    while let Some(entry) = stack.pop() {
        if exclude.contains(&entry) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&entry) else {
            continue;
        };
        if meta.is_dir() {
            stack.extend(children(&entry));
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        visit(&entry);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let bytes = meta.blocks().saturating_mul(512);
            if meta.nlink() > 1 {
                let (missing, _) = linked
                    .entry((meta.dev(), meta.ino()))
                    .and_modify(|(missing, _)| *missing = missing.saturating_sub(1))
                    .or_insert((meta.nlink(), bytes));
                if *missing != meta.nlink() {
                    continue;
                }
            } else {
                freed = freed.saturating_add(bytes);
            }
            allocated = allocated.saturating_add(bytes);
        }
        usage.logical = usage.logical.saturating_add(meta.len());
    }
    #[cfg(unix)]
    {
        // The first link was inserted without being counted down.
        let inside = linked.values().filter(|(missing, _)| *missing == 1);
        usage.allocated = Some(allocated);
        usage.freed = Some(freed + inside.map(|(_, bytes)| bytes).sum::<u64>());
    }
    usage
}

/// A file with a number of bytes, read at every look: the free disk is at most that. It lets a test
/// reach the limits without filling a disk, and can never make a full disk look empty.
const SIMULATED_FREE_ENV: &str = "SCION_STORAGE_SIMULATED_FREE";

/// Free bytes on the volume holding `path`, via `df`, or `None` when it cannot say.
fn free_disk_bytes(path: &Path) -> Option<u64> {
    let free = measured_free_bytes(path)?;
    let Some(file) = std::env::var_os(SIMULATED_FREE_ENV) else {
        return Some(free);
    };
    let limit = fs::read_to_string(file).ok()?.trim().parse::<u64>().ok()?;
    Some(free.min(limit))
}

fn measured_free_bytes(path: &Path) -> Option<u64> {
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(path)
        .output()
        .ok()?;
    parse_df(&String::from_utf8_lossy(&out.stdout))
}

/// The available bytes in `df -Pk` output. They stand before the capacity (`42%`), counted from
/// there because the name of the file system can contain spaces.
fn parse_df(text: &str) -> Option<u64> {
    let fields: Vec<&str> = text.lines().nth(1)?.split_whitespace().collect();
    fields.windows(2).find_map(|pair| {
        pair[1].strip_suffix('%')?.parse::<u64>().ok()?;
        pair[0].parse::<u64>().ok()?.checked_mul(1024)
    })
}

/// `true` when the build GC is off for this project. Cargo's precedence decides: the environment,
/// then the closest config file that says anything about it, up to the user's.
pub fn build_gc_disabled(project_root: &Path) -> bool {
    gc_disabled(
        std::env::var("CARGO_BUILD_GC_ENABLED").ok().as_deref(),
        crate::build_cache::cargo_configs(project_root, &|key| std::env::var_os(key))
            .iter()
            .map(|(_, text)| text.as_str()),
    )
}

fn gc_disabled<'a>(env: Option<&str>, configs: impl Iterator<Item = &'a str>) -> bool {
    let from_env = env.and_then(|value| value.parse::<bool>().ok());
    from_env.or_else(|| configs.filter_map(gc_enabled_in_config).next()) == Some(false)
}

/// What `text` sets `build.gc.enabled` to, either in a table or as a dotted key.
fn gc_enabled_in_config(text: &str) -> Option<bool> {
    let mut in_gc_table = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_gc_table = header.trim() == "build.gc";
            continue;
        }
        let flat = line.replace(' ', "");
        let value = flat
            .strip_prefix("build.gc.enabled=")
            .or_else(|| flat.strip_prefix("enabled=").filter(|_| in_gc_table));
        if let Some(value) = value {
            return value.parse().ok();
        }
    }
    None
}

/// What is known about one target triple's artifacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArtifactState {
    /// Artifacts are present.
    Present,
    /// A build is holding a lock here.
    Active,
    /// Never observed with artifacts, so absence proves nothing.
    NeverBuilt,
    /// Removed by `scion clean` on purpose.
    IntentionallyCleaned,
    /// Observed with artifacts before, now empty, with the destructive GC active: an eviction.
    EvictedByGc,
    /// Observed with artifacts before and now empty, cause unknown.
    MissingUnknown,
}

/// One triple's recorded artifact history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetRecord {
    /// Logical bytes the last time artifacts were seen.
    pub last_seen_bytes: u64,
    /// Unix seconds of that observation.
    pub last_seen_secs: u64,
    /// `built` when last seen with artifacts, `cleaned` when Scion removed them deliberately.
    pub outcome: String,
}

/// Durable per-target artifact history, keyed `<project dir>/<triple>`.
///
/// Without this, an empty `target/<triple>` is ambiguous: a target that was never built looks
/// exactly like one whose artifacts were swept. Recording observations lets the eviction
/// diagnostic claim an eviction only when there is evidence of one.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ArtifactHistory {
    /// Records by `<project dir>/<triple>`.
    pub targets: std::collections::BTreeMap<String, TargetRecord>,
}

fn history_path() -> PathBuf {
    scion_home().join("artifact-history.json")
}

/// Reads the recorded artifact history (empty when absent or unreadable).
pub fn load_history() -> ArtifactHistory {
    fs::read_to_string(history_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_history(history: &ArtifactHistory) {
    let path = history_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string_pretty(history) {
        let _ = fs::write(path, text);
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// History key for one target triple of `project_root`.
pub fn history_key(project_root: &Path, triple: &str) -> String {
    let dir = fs::canonicalize(project_root)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "unknown".to_string());
    format!("{dir}/{triple}")
}

/// Records which target triples currently hold artifacts, so a later absence is attributable.
///
/// Only ever upgrades knowledge: a triple seen with artifacts is recorded as `built`; a triple
/// that is empty is left as-is, because this function cannot tell why it is empty.
pub fn record_observations(project_root: &Path, observed: &[(String, u64)]) {
    if observed.is_empty() {
        return;
    }
    let mut history = load_history();
    let secs = now_secs();
    for (triple, bytes) in observed {
        if *bytes == 0 {
            continue;
        }
        history.targets.insert(
            history_key(project_root, triple),
            TargetRecord {
                last_seen_bytes: *bytes,
                last_seen_secs: secs,
                outcome: "built".to_string(),
            },
        );
    }
    save_history(&history);
}

/// Marks `triples` as deliberately cleaned so the eviction diagnostic does not blame the GC.
pub fn record_cleaned(project_root: &Path, triples: &[String]) {
    if triples.is_empty() {
        return;
    }
    let mut history = load_history();
    let secs = now_secs();
    for triple in triples {
        let key = history_key(project_root, triple);
        let bytes = history.targets.get(&key).map_or(0, |r| r.last_seen_bytes);
        history.targets.insert(
            key,
            TargetRecord {
                last_seen_bytes: bytes,
                last_seen_secs: secs,
                outcome: "cleaned".to_string(),
            },
        );
    }
    save_history(&history);
}

/// Classifies one triple's current artifact state against its recorded history.
pub fn classify_target(
    project_root: &Path,
    triple: &str,
    has_artifacts: bool,
    is_active: bool,
    gc_active: bool,
    history: &ArtifactHistory,
) -> ArtifactState {
    if is_active {
        return ArtifactState::Active;
    }
    if has_artifacts {
        return ArtifactState::Present;
    }
    match history.targets.get(&history_key(project_root, triple)) {
        // No record at all: absence is not evidence of eviction. This is what keeps an
        // never-built target (an iOS simulator we deliberately do not build on this host) from
        // being reported as a sweep.
        None => ArtifactState::NeverBuilt,
        Some(rec) if rec.outcome == "cleaned" => ArtifactState::IntentionallyCleaned,
        Some(_) if gc_active => ArtifactState::EvictedByGc,
        Some(_) => ArtifactState::MissingUnknown,
    }
}

/// Where the storage budget is persisted.
fn budget_path() -> PathBuf {
    scion_home().join("storage.json")
}

/// Reads the persisted budget, falling back to defaults and to `SCION_CACHE_MAX_GB`.
pub fn load_budget() -> Budget {
    let mut budget = fs::read_to_string(budget_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Budget>(&text).ok())
        .unwrap_or_default();
    // An explicit environment override still wins, so existing workflows keep working.
    if let Some(bytes) = cache::configured_max_bytes() {
        if std::env::var_os("SCION_CACHE_MAX_GB").is_some() {
            budget.max_gb = bytes as f64 / GIB;
        }
    } else if std::env::var_os("SCION_CACHE_MAX_GB").is_some() {
        budget.max_gb = 0.0;
    }
    budget
}

/// Persists `budget`.
fn save_budget(budget: &Budget) -> Result<()> {
    let path = budget_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, serde_json::to_string_pretty(budget)?)?;
    Ok(())
}

/// Whether `args` ask for the usage, for the command or for one of its subcommands. What follows `--`
/// belongs to the command `guard` starts.
fn asks_for_help(args: &[String]) -> bool {
    args.first().is_some_and(|arg| arg == "help")
        || args.iter().take_while(|arg| *arg != "--").any(|arg| arg == "-h" || arg == "--help")
}

/// Entry point for `scion storage ...`.
pub fn run(args: &[String]) -> Result<()> {
    if asks_for_help(args) {
        println!("{USAGE}");
        return Ok(());
    }
    let (sub, rest) = match args.split_first() {
        None => ("inspect", &[] as &[String]),
        Some((first, _)) if first.starts_with("--") => ("inspect", args),
        Some((first, rest)) => (first.as_str(), rest),
    };
    match sub {
        "inspect" | "status" => run_inspect(rest),
        "clean" => run_clean(rest),
        "reclaim" => reclaim::run(rest),
        "duplicates" => duplicates::run(rest),
        "budget" => run_budget(rest),
        "preflight" => run_preflight(rest),
        other => Err(format!("unknown subcommand `{other}`\n{USAGE}").into()),
    }
}

fn run_inspect(args: &[String]) -> Result<()> {
    let json = args.iter().any(|a| a == "--json");
    for arg in args {
        if arg != "--json" {
            return Err(format!("unexpected argument `{arg}`\n{USAGE}").into());
        }
    }
    let report = inspect(Path::new("."));
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("Scion storage (builds into {})", report.active_target_dir);
    println!();
    println!("{:<34} {:>10} {:>10}  {:<14} STATE", "ROOT", "LOGICAL", "ON-DISK", "OWNER");
    for e in &report.entries {
        println!(
            "{:<34} {:>10} {:>10}  {:<14} {}",
            truncate(&e.name, 34),
            format_bytes(e.logical_bytes),
            e.allocated_bytes.map_or_else(|| "-".to_string(), format_bytes),
            match e.ownership {
                Ownership::ScionManaged => "scion",
                Ownership::Shared => "cargo (shared)",
                Ownership::External => "external",
            },
            match e.reclaim {
                Reclaim::Reclaimable => "reclaimable",
                Reclaim::Protected => "protected",
                Reclaim::Active => "ACTIVE BUILD",
            }
        );
    }
    println!();
    println!(
        "  scion-managed {}   cargo-shared {}   external {}",
        format_bytes(report.scion_managed_bytes),
        format_bytes(report.shared_bytes),
        format_bytes(report.external_bytes)
    );
    println!(
        "  reclaimable   {}   protected    {}",
        format_bytes(report.reclaimable_bytes),
        format_bytes(report.protected_bytes)
    );
    println!(
        "  free disk     {}   reserve {:.1} GiB   budget {}",
        report
            .free_bytes
            .map_or_else(|| "unknown".to_string(), format_bytes),
        report.budget.min_free_gb,
        if report.budget.max_gb > 0.0 {
            format!("{:.1} GiB", report.budget.max_gb)
        } else {
            "disabled".to_string()
        }
    );
    println!(
        "  build GC      {}",
        if report.build_gc_disabled { "disabled (artifacts safe)" } else { "ENABLED (destructive)" }
    );
    for warning in &report.warnings {
        println!("  warning: {warning}");
    }
    Ok(())
}

/// Delegates to the one artifact manager in `cache.rs`; does not evict anything itself.
fn run_clean(args: &[String]) -> Result<()> {
    let json = args.iter().any(|a| a == "--json");
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let all = args.iter().any(|a| a == "--all");
    let cargo = args.iter().any(|a| a == "--cargo");
    let build = args.iter().any(|a| a == "--build");
    if build && (all || cargo) {
        return Err(format!("--build does not go with --all or --cargo\n{USAGE}").into());
    }
    let mut max_age_days = Some(cache::DEFAULT_MAX_AGE_DAYS);
    let budget = load_budget();
    let mut max_gb = if build { budget.build_gb } else { budget.max_gb };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" | "--dry-run" | "--all" | "--cargo" | "--build" => {}
            "--days" => {
                let v = it.next().ok_or("--days needs a value")?;
                max_age_days = Some(v.parse::<u64>().map_err(|_| "--days needs a number")?);
            }
            "--max-gb" => {
                let v = it.next().ok_or("--max-gb needs a value")?;
                max_gb = v.parse::<f64>().map_err(|_| "--max-gb needs a number")?;
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    let opts = PruneOptions {
        max_age_days,
        max_bytes: ceiling(max_gb),
        all,
        dry_run,
    };
    if build {
        return clean_build_dir(&opts, json);
    }
    let _lock = if dry_run { None } else { Some(hold_for_cleanup("scion storage clean")?) };
    let report = cache::prune_cache(&scion_home().join("cache"), &opts);
    let cargo = cargo.then(|| reclaim_cargo_artifacts(Path::new("."), dry_run));
    if json {
        let mut document = serde_json::to_value(&report)?;
        if let Some(cargo) = &cargo {
            document["cargo"] = serde_json::to_value(cargo)?;
        }
        println!("{document:#}");
    } else {
        if let Some(cargo) = &cargo {
            println!(
                "{} {} cargo artifact root(s), {}",
                if dry_run {
                    "would reclaim"
                } else {
                    "reclaimed"
                },
                cargo.reclaimed.len(),
                format_bytes(cargo.reclaimed.iter().map(|r| r.bytes).sum())
            );
            for item in &cargo.reclaimed {
                println!(
                    "  {}  {} — {}",
                    format_bytes(item.bytes),
                    item.path,
                    item.reason
                );
            }
            for kept in &cargo.kept {
                println!("  kept: {kept}");
            }
        }
        println!(
            "{} {} unit(s), {} shell(s): {} -> {}",
            if dry_run { "would evict" } else { "evicted" },
            report.evicted_units,
            report.evicted_shells,
            format_bytes(report.before_bytes),
            format_bytes(report.after_bytes)
        );
        for busy in &report.skipped_busy {
            println!("  kept (active build): {busy}");
        }
    }
    let failed: Vec<String> = report
        .errors
        .into_iter()
        .chain(cargo.into_iter().flat_map(|cargo| cargo.errors))
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("could not remove:\n  {}", failed.join("\n  ")).into())
    }
}

fn ceiling(gb: f64) -> Option<u64> {
    (gb > 0.0).then_some((gb * GIB) as u64)
}

/// Runs `scion storage clean --build` for the project in the current directory.
fn clean_build_dir(opts: &PruneOptions, json: bool) -> Result<()> {
    let here = Path::new(".");
    let build_dir = build_lock::build_dir_of(here)?;
    let _lock = if opts.dry_run {
        None
    } else {
        Some(build_lock::hold(here, None, "scion storage clean --build")?)
    };
    let report = cache::prune_build_dir(&build_dir, Duration::ZERO, opts);
    if !opts.dry_run {
        mark_cleaned(&build_dir);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "{} {} unit(s), {} of them from earlier versions of the sources: {} -> {}",
            if opts.dry_run { "would evict" } else { "evicted" },
            report.evicted_units,
            report.superseded_units,
            format_bytes(report.before_bytes),
            format_bytes(report.after_bytes)
        );
        for busy in &report.skipped_busy {
            println!("  kept (active build): {busy}");
        }
    }
    if report.errors.is_empty() {
        Ok(())
    } else {
        Err(format!("could not remove:\n  {}", report.errors.join("\n  ")).into())
    }
}

/// Remembers when a build directory was cleaned, as the age of an empty file.
fn cleaned_mark(build_dir: &Path) -> PathBuf {
    scion_home().join("build-cleaned").join(build_dir.to_string_lossy().replace(['/', '\\', ':'], "%"))
}

fn mark_cleaned(build_dir: &Path) -> bool {
    let mark = cleaned_mark(build_dir);
    mark.parent().is_some_and(|dir| fs::create_dir_all(dir).and_then(|()| fs::write(&mark, "")).is_ok())
}

/// Removes what earlier builds left in `build_dir`, at most once an hour. The caller holds its lock.
/// Nothing from the last hour goes, so what was just built stays.
pub(crate) fn clean_after_build(build_dir: &Path, quiet: bool) {
    let recent = fs::metadata(cleaned_mark(build_dir))
        .and_then(|meta| meta.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|age| age < CLEAN_INTERVAL));
    if recent || !build_dir.is_dir() {
        return;
    }
    let budget = load_budget();
    if budget.build_gb <= 0.0 || build_lock::outer_cargo_uses(build_dir) || !mark_cleaned(build_dir) {
        return;
    }
    let opts = PruneOptions {
        max_age_days: None,
        max_bytes: ceiling(budget.build_gb),
        all: false,
        dry_run: false,
    };
    let report = cache::prune_build_dir(build_dir, CLEAN_INTERVAL, &opts);
    if report.evicted_units > 0 && !quiet {
        eprintln!(
            "scion: removed {} old build unit(s), {} ({} left)",
            report.evicted_units,
            format_bytes(report.before_bytes.saturating_sub(report.after_bytes)),
            format_bytes(report.after_bytes)
        );
    }
}

/// One Cargo-owned artifact root that `scion storage clean --cargo` may reclaim.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReclaimedRoot {
    /// Absolute path.
    pub path: String,
    /// Bytes freed (or that would be freed in dry-run mode).
    pub bytes: u64,
    /// Why this root was eligible.
    pub reason: String,
}

/// Outcome of `scion storage clean --cargo`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CargoReclaim {
    /// Roots removed, or that would be removed in dry-run mode.
    pub reclaimed: Vec<ReclaimedRoot>,
    /// Roots kept because a build uses them, or because nothing shows that none does.
    pub kept: Vec<String>,
    /// Roots that could not be removed.
    pub errors: Vec<String>,
}

/// Reclaims the Cargo fork's incremental caches, which any build can regenerate.
///
/// Deliberately conservative — it never touches `shared-deps` (live cross-project dependency
/// artifacts), the registry, release profiles, or the compiled units of any workspace. Each cache
/// is measured and removed under its profile's own Cargo lock, which a `cargo` that does not know
/// Scion's lock takes too.
pub fn reclaim_cargo_artifacts(project_root: &Path, dry_run: bool) -> CargoReclaim {
    let mut out = CargoReclaim::default();
    for cand in candidate_roots(project_root) {
        if cand.kind != "cargo-incremental-cache" || cand.reclaim != Reclaim::Reclaimable {
            continue;
        }
        let path = cand.path.display().to_string();
        let locks = match cand.path.parent().and_then(cache::lock_profile_dir) {
            None => {
                out.kept.push(format!("{path} (in use by a running build)"));
                continue;
            }
            Some(locks) if locks.is_empty() => {
                out.kept
                    .push(format!("{path} (no Cargo lock to hold while removing it)"));
                continue;
            }
            Some(locks) => locks,
        };
        // A dry run only asks, so it keeps no build waiting while it measures.
        let locks = (!dry_run).then_some(locks);
        // Units share object files with it, and those stay.
        let held = usage(&cand.path, &[], &mut |_| {});
        let bytes = held.freed.unwrap_or(held.logical);
        if held.logical == 0 {
            continue;
        }
        let removed = if dry_run {
            Ok(())
        } else {
            fs::remove_dir_all(&cand.path)
        };
        drop(locks);
        match removed {
            Ok(()) => out.reclaimed.push(ReclaimedRoot {
                path,
                bytes,
                reason: cand.reason,
            }),
            Err(err) => out.errors.push(format!("{path}: {err}")),
        }
    }
    out.reclaimed.sort_by_key(|r| std::cmp::Reverse(r.bytes));
    out
}

/// Estimate of whether the next build fits inside the free-disk reserve.
#[derive(Clone, Debug, Serialize)]
pub struct Preflight {
    /// Free bytes right now, or `None` when they could not be measured.
    pub free_bytes: Option<u64>,
    /// Bytes the configured reserve requires to stay free.
    pub reserve_bytes: u64,
    /// Estimated additional bytes this build will write.
    pub estimated_bytes: u64,
    /// Free bytes expected to remain after the build, when the free bytes are known.
    pub projected_free_bytes: Option<u64>,
    /// `true` when the build is projected to breach the reserve, or when nobody can tell.
    pub violates_reserve: bool,
    /// How `estimated_bytes` was derived.
    pub basis: String,
    /// Bytes that `scion storage clean --cargo` could reclaim first.
    pub reclaimable_bytes: u64,
}

/// Every directory this project's builds write to: the fork's roots for it, its own `target/` and
/// the directory Scion builds into.
fn own_target_roots(project_root: &Path) -> Vec<PathBuf> {
    let runner = crate::build_cache::ScionCargoRunner::detect(
        crate::build_cache::BuildKind::Host,
        project_root,
    );
    let mut roots = children(&cargo_home().join("targets"));
    roots.retain(|root| owns_workspace_root(project_root, file_name(root)));
    roots.extend([
        project_root.join("target"),
        runner.target_dir().to_path_buf(),
    ]);
    let mut roots: Vec<PathBuf> = roots
        .into_iter()
        .filter_map(|root| fs::canonicalize(root).ok())
        .collect();
    roots.sort();
    roots.dedup();
    roots
}

/// Estimates what a build into `target` (the host without one) writes from what the target
/// directories in `roots` hold: one build of the profile that needs the most. Everything else there
/// was left by earlier builds. With no history for `target`, falls back to the largest build seen.
fn estimate_build(roots: &[PathBuf], target: Option<&str>) -> (u64, String) {
    // By target, empty for the host, and profile. A build is spread over the roots.
    let mut builds: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut add = |target: &str, profile: &Path| {
        let bytes = builds
            .entry((target.to_string(), file_name(profile).to_string()))
            .or_default();
        *bytes = bytes.saturating_add(cache::one_build_bytes(profile));
    };
    for dir in roots
        .iter()
        .flat_map(|root| children(root))
        .filter(|dir| cache::is_real_dir(dir))
    {
        if is_profile_dir(&dir) {
            add("", &dir);
            continue;
        }
        for profile in children(&dir)
            .iter()
            .filter(|dir| cache::is_real_dir(dir) && is_profile_dir(dir))
        {
            add(file_name(&dir), profile);
        }
    }
    let wanted = target.unwrap_or_default();
    let same_target = builds
        .iter()
        .filter(|((name, _), _)| name == wanted)
        .map(|(_, &bytes)| bytes)
        .max();
    let largest = builds.values().copied().max();
    if let Some(bytes) = same_target.filter(|&bytes| bytes > 0) {
        (
            bytes,
            format!(
                "one full build of the existing {} artifacts",
                target.unwrap_or("host")
            ),
        )
    } else if let Some(bytes) = largest.filter(|&bytes| bytes > 0) {
        (
            bytes,
            "largest existing build of any target (no history for this target)".to_string(),
        )
    } else {
        // A cold machine: the reference workspace measured ~6 GiB of intermediates.
        (
            6 * 1024 * 1024 * 1024,
            "cold-cache default for a full workspace build".to_string(),
        )
    }
}

/// Estimates the storage a build into `target` will need, from what that target already occupies.
pub fn preflight(project_root: &Path, target: Option<&str>) -> Preflight {
    let budget = load_budget();
    let free_bytes = free_disk_bytes(&home_dir());
    let reserve_bytes = (budget.min_free_gb * GIB) as u64;
    let (estimated_bytes, basis) = estimate_build(&own_target_roots(project_root), target);
    let projected_free_bytes = free_bytes.map(|free| free.saturating_sub(estimated_bytes));
    Preflight {
        free_bytes,
        reserve_bytes,
        estimated_bytes,
        projected_free_bytes,
        violates_reserve: budget.min_free_gb > 0.0
            && projected_free_bytes.is_none_or(|free| free < reserve_bytes),
        basis,
        reclaimable_bytes: reclaim_cargo_artifacts(project_root, true)
            .reclaimed
            .iter()
            .map(|root| root.bytes)
            .sum(),
    }
}

fn run_preflight(args: &[String]) -> Result<()> {
    let json = args.iter().any(|a| a == "--json");
    let mut target = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => {}
            "--target" => target = it.next().map(String::as_str),
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    let report = preflight(Path::new("."), target);
    // A script stops on the exit code, not on the text.
    let verdict = if report.violates_reserve {
        Err("the next build may not leave the free-disk reserve".into())
    } else {
        Ok(())
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return verdict;
    }
    println!("Build storage preflight");
    let shown = |bytes: Option<u64>| bytes.map_or_else(|| "unknown".to_string(), format_bytes);
    println!("  free now        {}", shown(report.free_bytes));
    println!(
        "  estimated build {}  ({})",
        format_bytes(report.estimated_bytes),
        report.basis
    );
    println!("  projected free  {}", shown(report.projected_free_bytes));
    println!("  reserve         {}", format_bytes(report.reserve_bytes));
    if report.free_bytes.is_none() {
        println!(
            "  UNKNOWN — free disk could not be measured with `df`; the reserve cannot be checked"
        );
    } else if report.violates_reserve {
        println!(
            "  VIOLATES RESERVE — `scion storage clean --cargo` can reclaim {} first",
            format_bytes(report.reclaimable_bytes)
        );
    } else {
        println!("  OK — build fits inside the reserve");
    }
    verdict
}

fn run_budget(args: &[String]) -> Result<()> {
    let json = args.iter().any(|a| a == "--json");
    let mut budget = load_budget();
    let mut changed = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => {}
            "--reset" => {
                budget = Budget::default();
                changed = true;
            }
            "--max-gb" => {
                let v = it.next().ok_or("--max-gb needs a value")?;
                budget.max_gb = v.parse::<f64>().map_err(|_| "--max-gb needs a number")?;
                changed = true;
            }
            "--build-gb" => {
                let v = it.next().ok_or("--build-gb needs a value")?;
                budget.build_gb = v.parse::<f64>().map_err(|_| "--build-gb needs a number")?;
                changed = true;
            }
            "--min-free-gb" => {
                let v = it.next().ok_or("--min-free-gb needs a value")?;
                budget.min_free_gb = v.parse::<f64>().map_err(|_| "--min-free-gb needs a number")?;
                changed = true;
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    if changed {
        save_budget(&budget)?;
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&budget)?);
    } else {
        let shown = |gb: f64| {
            if gb > 0.0 { format!("{gb:.1} GiB") } else { "disabled".to_string() }
        };
        println!(
            "storage budget: max {}, one build directory {}, min free {:.1} GiB  ({})",
            shown(budget.max_gb),
            shown(budget.build_gb),
            budget.min_free_gb,
            budget_path().display()
        );
    }
    Ok(())
}

fn truncate(s: &str, width: usize) -> String {
    if s.chars().count() <= width {
        return s.to_string();
    }
    s.chars().take(width.saturating_sub(1)).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::disk_usage;

    #[test]
    fn gc_disabled_detected_as_table_and_dotted_key() {
        assert_eq!(gc_enabled_in_config("[build.gc]\nenabled = false\n"), Some(false));
        assert_eq!(gc_enabled_in_config("build.gc.enabled = false\n"), Some(false));
        assert_eq!(gc_enabled_in_config("[build.gc]\n# note\nenabled=false\n"), Some(false));
    }

    #[test]
    fn gc_enabled_or_absent_is_not_mistaken_for_disabled() {
        assert_ne!(gc_enabled_in_config(""), Some(false));
        assert_ne!(gc_enabled_in_config("[build]\njobs = 4\n"), Some(false));
        assert_ne!(gc_enabled_in_config("[build.gc]\nenabled = true\n"), Some(false));
        // `enabled = false` under a different table must not count.
        assert_ne!(gc_enabled_in_config("[build.other]\nenabled = false\n"), Some(false));
        // Commented-out settings must not count.
        assert_ne!(gc_enabled_in_config("# [build.gc]\n# enabled = false\n"), Some(false));
    }

    #[test]
    fn the_closest_gc_setting_wins_and_the_environment_beats_all() {
        let (on, off) = ("[build.gc]\nenabled = true\n", "[build.gc]\nenabled = false\n");
        // A guard in a parent directory or in the user's config protects the project...
        assert!(gc_disabled(None, ["", off].into_iter()));
        // ...unless something closer turns the GC back on.
        assert!(!gc_disabled(None, [on, off].into_iter()));
        assert!(!gc_disabled(Some("true"), [off].into_iter()));
        assert!(gc_disabled(Some("false"), [on].into_iter()));
        assert!(!gc_disabled(None, std::iter::empty()));
    }

    #[test]
    fn nested_roots_are_not_double_counted() {
        assert!(is_within(Path::new("/a/b/c"), Path::new("/a/b")));
        assert!(is_within(Path::new("/a/b"), Path::new("/a/b")));
        assert!(!is_within(Path::new("/a/bb"), Path::new("/a/b/c")));
        assert!(!is_within(Path::new("/a"), Path::new("/a/b")));
    }

    #[test]
    fn registry_is_external_and_protected() {
        let roots = candidate_roots(Path::new("/tmp/does-not-exist"));
        let reg = roots.iter().find(|c| c.kind == "cargo-registry").expect("registry candidate");
        assert_eq!(reg.ownership, Ownership::External);
        assert_eq!(reg.reclaim, Reclaim::Protected);
    }

    #[test]
    fn release_profiles_are_protected_and_debug_is_not() {
        let dir = std::env::temp_dir().join(format!("scion_storage_{}", std::process::id()));
        let triple = dir.join("target").join("aarch64-apple-ios");
        fs::create_dir_all(triple.join("release")).expect("mkdir release");
        fs::create_dir_all(triple.join("debug")).expect("mkdir debug");
        let roots = candidate_roots(&dir);
        let release = roots
            .iter()
            .find(|c| c.path.ends_with("aarch64-apple-ios/release"))
            .expect("release candidate");
        let debug = roots
            .iter()
            .find(|c| c.path.ends_with("aarch64-apple-ios/debug"))
            .expect("debug candidate");
        assert_eq!(release.reclaim, Reclaim::Protected);
        assert_eq!(debug.reclaim, Reclaim::Reclaimable);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn workspace_ownership_is_attributed_by_directory_name() {
        let dir = std::env::temp_dir().join(format!("scion_own_{}", std::process::id()));
        fs::create_dir_all(&dir).expect("mkdir");
        let name = dir.file_name().and_then(|n| n.to_str()).expect("name").to_string();
        assert!(owns_workspace_root(&dir, &format!("{name}-9a7cab63")));
        // A different workspace, or a name that merely starts with ours, is not ours.
        assert!(!owns_workspace_root(&dir, "somethingelse-9a7cab63"));
        assert!(!owns_workspace_root(&dir, &format!("{name}extra-9a7cab63")));
        assert!(!owns_workspace_root(
            &dir,
            &format!("{name}-extra-9a7cab63")
        ));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ephemeral_sandboxes_are_recognised() {
        assert!(is_ephemeral_sandbox("demo-c92895c9"));
        assert!(is_ephemeral_sandbox("plugin-fixture-0e88eda6-ff3ebe46"));
        assert!(!is_ephemeral_sandbox("scion-9a7cab63"));
        assert!(!is_ephemeral_sandbox("shared-deps"));
    }

    #[test]
    fn incremental_dirs_found_at_host_and_cross_depths() {
        let root = std::env::temp_dir().join(format!("scion_inc_{}", std::process::id()));
        fs::remove_dir_all(&root).ok();
        fs::create_dir_all(root.join("debug").join("incremental")).expect("host");
        fs::create_dir_all(root.join("aarch64-apple-ios").join("debug").join("incremental"))
            .expect("cross");
        fs::create_dir_all(root.join("debug").join("deps")).expect("deps");
        let found = incremental_dirs(&root);
        assert_eq!(found.len(), 2, "both layouts: {found:?}");
        assert!(found.iter().all(|p| file_name(p) == "incremental"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn excluding_a_child_keeps_the_parent_remainder() {
        let root = std::env::temp_dir().join(format!("scion_excl_{}", std::process::id()));
        fs::remove_dir_all(&root).ok();
        let inc = root.join("incremental");
        fs::create_dir_all(&inc).expect("mkdir inc");
        fs::write(root.join("unit.rlib"), vec![0u8; 2048]).expect("parent file");
        fs::write(inc.join("cache.bin"), vec![0u8; 4096]).expect("child file");

        let (all, _) = measure(&root, &[]);
        let (remainder, _) = measure(&root, std::slice::from_ref(&inc));
        let (child, _) = measure(&inc, &[]);
        assert_eq!(all, 6144);
        assert_eq!(child, 4096);
        // The parent's own bytes survive exclusion rather than vanishing from the report.
        assert_eq!(remainder, 2048);
        assert_eq!(remainder + child, all, "no bytes lost and none double-counted");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn free_space_is_read_past_a_file_system_name_with_spaces() {
        let head = "Filesystem 1024-blocks Used Available Capacity Mounted on\n";
        let df = |line: &str| parse_df(&format!("{head}{line}\n"));
        assert_eq!(
            df("/dev/disk3s5 239362496 190000000 40000000 83% /System/Volumes/Data"),
            Some(40_000_000 * 1024)
        );
        assert_eq!(
            df("map auto_home 100 0 7 0% /System/Volumes/Data/home"),
            Some(7 * 1024)
        );
        // Unknown is not the same as full.
        assert_eq!(parse_df(""), None);
        assert_eq!(parse_df(head), None);
    }

    #[test]
    fn a_build_is_estimated_from_its_own_target_alone() {
        let base = std::env::temp_dir().join(format!("scion_estimate_{}", std::process::id()));
        fs::remove_dir_all(&base).ok();
        let file = |rel: &str, size: usize| {
            let path = base.join(rel);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, vec![0u8; size]).expect("write");
        };
        file(
            "fork/aarch64-apple-ios/debug/deps/liba-0123456789abcdef.rlib",
            1000,
        );
        file("fork/aarch64-apple-ios/debug/incremental/a-1abc/s-1/b", 200);
        file(
            "fork/aarch64-apple-ios/release/deps/liba-0123456789abcdef.rlib",
            1100,
        );
        file(
            "fork/aarch64-apple-ios-sim/debug/deps/libc-0123456789abcdef.rlib",
            40_000,
        );
        file("target/aarch64-apple-ios/debug/app", 30);
        let roots = [base.join("fork"), base.join("target")];
        // The simulator is another target, and an incremental cache is part of its profile.
        assert_eq!(estimate_build(&roots, Some("aarch64-apple-ios")).0, 1230);
        assert_eq!(
            estimate_build(&roots, Some("wasm32-unknown-unknown")).0,
            40_000
        );
        assert_eq!(estimate_build(&[], None).0, 6 * 1024 * 1024 * 1024);
        fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn what_earlier_builds_left_is_not_part_of_the_next_build() {
        let base = std::env::temp_dir().join(format!("scion_estimate_old_{}", std::process::id()));
        fs::remove_dir_all(&base).ok();
        let file = |rel: &str, size: usize| {
            let path = base.join(rel);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, vec![0u8; size]).expect("write");
        };
        // Three builds in the fork's layout and in upstream's, each of a library and its tests.
        for (i, size) in [(1, 1000), (2, 3000), (3, 2000)] {
            for (role, unit) in [
                ("lib-a", format!("{i:016x}")),
                ("test-lib-a", format!("{:016x}", i + 8)),
            ] {
                file(&format!("debug/build/a/{unit}/fingerprint/{role}.json"), 0);
                file(&format!("debug/build/a/{unit}/out/a-{unit}.{i}.o"), size);
                file(&format!("x/debug/.fingerprint/a-{unit}/{role}.json"), 0);
                file(&format!("x/debug/deps/a-{unit}.{i}.o"), size);
            }
            file(&format!("debug/incremental/a-{i}abc/s-1/{i}.o"), size / 10);
        }
        // Not a profile, so no build writes it.
        file("tmp/fixture/big", 90_000);
        let roots = std::slice::from_ref(&base);
        assert_eq!(estimate_build(roots, None).0, 6300);
        assert_eq!(estimate_build(roots, Some("x")).0, 6000);
        fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn a_reclaim_root_inside_another_is_not_counted_twice() {
        let root = std::env::temp_dir().join(format!("scion_nested_{}", std::process::id()));
        fs::remove_dir_all(&root).ok();
        for (dir, size) in [
            ("debug/incremental/a-1abc/s-1", 100),
            ("aarch64-apple-ios/debug/incremental/a-1abc/s-1", 200),
            ("debug/deps", 4000),
        ] {
            fs::create_dir_all(root.join(dir)).expect("mkdir");
            fs::write(root.join(dir).join("file"), vec![0u8; size]).expect("write");
        }
        // Each of these is measured and removed on its own, so none may hold another.
        let roots = incremental_dirs(&root);
        for (i, inner) in roots.iter().enumerate() {
            for (j, outer) in roots.iter().enumerate() {
                assert!(
                    i == j || !is_within(inner, outer),
                    "{inner:?} is inside {outer:?}"
                );
            }
        }
        assert_eq!(roots.iter().map(|root| disk_usage(root)).sum::<u64>(), 300);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn budget_defaults_are_sane() {
        let b = Budget::default();
        assert_eq!(b.max_gb, cache::DEFAULT_MAX_GB);
        assert_eq!(b.min_free_gb, DEFAULT_MIN_FREE_GB);
    }

    #[test]
    fn a_budget_saved_before_build_gb_keeps_its_values() {
        let saved: Budget = serde_json::from_str(r#"{"max_gb":3.0,"min_free_gb":15.0}"#).expect("parse");
        assert_eq!((saved.max_gb, saved.build_gb, saved.min_free_gb), (3.0, DEFAULT_BUILD_GB, 15.0));
    }
}
