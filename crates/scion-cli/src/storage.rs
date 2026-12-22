//! `scion storage inspect|clean|budget` — one honest accounting view over every directory a Scion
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
//! [`crate::cache::prune_cache`], so there is exactly one artifact manager.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cache::{self, PruneOptions, children, disk_usage, file_name};
use crate::paths::{home_dir, scion_home};
use crate::ship::format_bytes;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Default floor for free disk, in GiB, below which `scion storage` reports a reserve breach.
pub const DEFAULT_MIN_FREE_GB: f64 = 10.0;

const USAGE: &str = "usage: scion storage [inspect] [--json]\n       \
                     scion storage clean [--days 7] [--max-gb 8] [--all] [--cargo] [--dry-run] [--json]\n       \
                     scion storage budget [--max-gb N] [--min-free-gb N] [--reset] [--json]\n       \
                     scion storage preflight [--target <triple>] [--json]";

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
    /// Free disk to keep available, in GiB.
    pub min_free_gb: f64,
}

impl Default for Budget {
    fn default() -> Self {
        Self { max_gb: cache::DEFAULT_MAX_GB, min_free_gb: DEFAULT_MIN_FREE_GB }
    }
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
    /// Free bytes on the volume holding `~`.
    pub free_bytes: u64,
    /// Active budget.
    pub budget: Budget,
    /// `true` when free disk is under the configured reserve.
    pub reserve_breached: bool,
    /// `true` when the destructive Cargo build GC is disabled for this project.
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
        let active = cache::build_is_active(&cand.path);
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
    let reserve_breached = budget.min_free_gb > 0.0 && free_bytes < reserve;
    if reserve_breached {
        warnings.push(format!(
            "free disk {} is below the {:.1} GiB reserve; run `scion storage clean`",
            format_bytes(free_bytes),
            budget.min_free_gb
        ));
    }
    let build_gc_disabled = build_gc_disabled(project_root);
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
        reserve_breached,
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

/// Every directory a Scion build on this machine can write to, most specific first.
fn candidate_roots(project_root: &Path) -> Vec<Candidate> {
    let home = home_dir();
    let scion = scion_home();
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".cargo"));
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
        if file_name(&ws) == "shared-deps" || !ws.is_dir() {
            continue;
        }
        let wsname = file_name(&ws).to_string();
        let ours = owns_workspace_root(project_root, &wsname);
        let ephemeral = is_ephemeral_sandbox(&wsname);
        // Incremental caches are reported separately from compiled units: they are the largest
        // and most freely reclaimable category (pure compiler cache, never an input to release
        // evidence), and lumping them in hides where the disk actually went.
        for inc in incremental_dirs(&ws) {
            let label = inc
                .strip_prefix(&targets)
                .map_or_else(|_| inc.display().to_string(), |r| r.display().to_string());
            out.push(candidate(
                format!("incremental {label}"),
                inc,
                "cargo-incremental-cache",
                Ownership::Shared,
                Reclaim::Reclaimable,
                "incremental compilation cache; pure cache, rebuilt on the next edit",
            ));
        }
        let incremental = incremental_dirs(&ws);
        for target in children(&ws) {
            if !target.is_dir() {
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
                if ephemeral || ours { Reclaim::Reclaimable } else { Reclaim::Protected },
                if ephemeral {
                    "throwaway workspace created by the test suite; regenerated on demand"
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
    for name in ["target", "wasm-target", "wasm-fixture", "plugins", "ship", "dev-guest"] {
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

/// Prefixes the test suite uses for throwaway Cargo workspaces inside the fork's store.
const EPHEMERAL_SANDBOX_PREFIXES: [&str; 3] = ["demo-", "plugin-fixture-", "scion-fixture-"];

/// Whether `name` is a throwaway workspace root created by the test suite.
fn is_ephemeral_sandbox(name: &str) -> bool {
    EPHEMERAL_SANDBOX_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// Whether the fork's workspace root `name` belongs to the project at `project_root`.
///
/// The fork names roots `<workspace-dir>-<hash>`, so attribution is by directory name. Anything
/// that cannot be attributed is treated as another project's and left alone.
fn owns_workspace_root(project_root: &Path, name: &str) -> bool {
    let Ok(abs) = fs::canonicalize(project_root) else {
        return false;
    };
    let Some(dir) = abs.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name.strip_prefix(dir).is_some_and(|rest| rest.starts_with('-'))
}

/// Every `incremental/` directory under a Cargo target root.
fn incremental_dirs(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for target in children(root) {
        if !target.is_dir() {
            continue;
        }
        let direct = target.join("incremental");
        if direct.is_dir() {
            out.push(direct);
        }
        // Cross-compiled roots nest one level deeper: `<triple>/<profile>/incremental`.
        for profile in children(&target) {
            let nested = profile.join("incremental");
            if profile.is_dir() && nested.is_dir() {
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
///
/// Both figures come from one walk sharing a single inode set, so a hard-linked file is counted
/// once in each total. `exclude` holds sub-paths reported as their own entries.
fn measure(path: &Path, exclude: &[PathBuf]) -> (u64, Option<u64>) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mut seen: HashSet<(u64, u64)> = HashSet::new();
        let (mut logical, mut allocated) = (0u64, 0u64);
        let mut stack = vec![path.to_path_buf()];
        while let Some(entry) = stack.pop() {
            if exclude.contains(&entry) {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&entry) else {
                continue;
            };
            if meta.is_dir() {
                stack.extend(children(&entry));
            } else if meta.is_file()
                && (meta.nlink() == 1 || seen.insert((meta.dev(), meta.ino())))
            {
                logical = logical.saturating_add(meta.len());
                allocated = allocated.saturating_add(meta.blocks().saturating_mul(512));
            }
        }
        (logical, Some(allocated))
    }
    #[cfg(not(unix))]
    {
        let _ = exclude;
        (disk_usage(path), None)
    }
}

/// Free bytes on the volume holding `path`, via `df -k`.
fn free_disk_bytes(path: &Path) -> u64 {
    let Ok(out) = std::process::Command::new("df").arg("-k").arg(path).output() else {
        return 0;
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .nth(1)
        .and_then(|line| line.split_whitespace().nth(3))
        .and_then(|kb| kb.parse::<u64>().ok())
        .map_or(0, |kb| kb.saturating_mul(1024))
}

/// `true` when `[build.gc] enabled = false` is set for this project or for the user.
pub fn build_gc_disabled(project_root: &Path) -> bool {
    let configs = [
        project_root.join(".cargo").join("config.toml"),
        project_root.join(".cargo").join("config"),
        home_dir().join(".cargo").join("config.toml"),
        home_dir().join(".cargo").join("config"),
    ];
    configs.iter().any(|path| {
        fs::read_to_string(path).is_ok_and(|text| gc_disabled_in_config(&text))
    })
}

/// `true` when `text` disables the build GC, either as a table or as a dotted key.
fn gc_disabled_in_config(text: &str) -> bool {
    let mut in_gc_table = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_gc_table = header.trim() == "build.gc";
            continue;
        }
        let flat = line.replace(' ', "");
        if flat == "build.gc.enabled=false" {
            return true;
        }
        if in_gc_table && flat == "enabled=false" {
            return true;
        }
    }
    false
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
    /// Removed by `scion storage clean` on purpose.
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

/// Entry point for `scion storage ...`.
pub fn run(args: &[String]) -> Result<()> {
    let (sub, rest) = match args.split_first() {
        None => ("inspect", &[] as &[String]),
        Some((first, _)) if first.starts_with("--") => ("inspect", args),
        Some((first, rest)) => (first.as_str(), rest),
    };
    match sub {
        "inspect" | "status" => run_inspect(rest),
        "clean" => run_clean(rest),
        "budget" => run_budget(rest),
        "preflight" => run_preflight(rest),
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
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
        format_bytes(report.free_bytes),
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
    let mut max_age_days = Some(cache::DEFAULT_MAX_AGE_DAYS);
    let mut max_bytes = load_budget();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" | "--dry-run" | "--all" | "--cargo" => {}
            "--days" => {
                let v = it.next().ok_or("--days needs a value")?;
                max_age_days = Some(v.parse::<u64>().map_err(|_| "--days needs a number")?);
            }
            "--max-gb" => {
                let v = it.next().ok_or("--max-gb needs a value")?;
                max_bytes.max_gb = v.parse::<f64>().map_err(|_| "--max-gb needs a number")?;
            }
            other => return Err(format!("unexpected argument `{other}`\n{USAGE}").into()),
        }
    }
    let opts = PruneOptions {
        max_age_days,
        max_bytes: (max_bytes.max_gb > 0.0).then_some((max_bytes.max_gb * GIB) as u64),
        all,
        dry_run,
    };
    let report = cache::prune_cache(&scion_home().join("cache"), &opts);
    if cargo {
        let freed = reclaim_cargo_artifacts(Path::new("."), dry_run);
        if json {
            println!("{}", serde_json::to_string_pretty(&freed)?);
        } else {
            println!(
                "{} {} cargo artifact root(s), {}",
                if dry_run { "would reclaim" } else { "reclaimed" },
                freed.len(),
                format_bytes(freed.iter().map(|r| r.bytes).sum())
            );
            for item in &freed {
                println!("  {}  {} — {}", format_bytes(item.bytes), item.path, item.reason);
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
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
        for err in &report.errors {
            println!("  error: {err}");
        }
    }
    Ok(())
}

/// One Cargo-owned artifact root that `scion storage clean --cargo` may reclaim.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReclaimedRoot {
    /// Absolute path.
    pub path: String,
    /// Logical bytes freed (or that would be freed in dry-run mode).
    pub bytes: u64,
    /// Why this root was eligible.
    pub reason: String,
}

/// `true` when `path` sits inside one of `roots` other than itself. Removing that outer root
/// already removes `path`, so counting it separately would overstate what a clean frees.
fn nested_in_another_root(path: &Path, roots: &[PathBuf]) -> bool {
    roots
        .iter()
        .any(|root| root.as_path() != path && is_within(path, root))
}

/// Reclaims Cargo fork artifacts that are safe to rebuild: incremental caches and the test
/// suite's throwaway workspaces.
///
/// Deliberately conservative — it never touches `shared-deps` (live cross-project dependency
/// artifacts), the registry, release profiles, or a workspace root whose ownership cannot be
/// attributed, and it skips any root a build currently holds a lock in.
pub fn reclaim_cargo_artifacts(project_root: &Path, dry_run: bool) -> Vec<ReclaimedRoot> {
    let mut eligible: Vec<Candidate> = candidate_roots(project_root)
        .into_iter()
        .filter(|cand| {
            matches!(cand.kind, "cargo-incremental-cache" | "cargo-ephemeral-sandbox")
                && cand.reclaim == Reclaim::Reclaimable
                && cand.path.exists()
                && !cache::build_is_active(&cand.path)
        })
        .collect();
    // Removing a root removes everything under it, so a nested candidate must not be reported
    // or measured a second time: that would overstate what the clean actually frees.
    let roots: Vec<PathBuf> = eligible.iter().map(|cand| cand.path.clone()).collect();
    eligible.retain(|cand| !nested_in_another_root(&cand.path, &roots));

    let mut out = Vec::new();
    for cand in eligible {
        let bytes = disk_usage(&cand.path);
        if bytes == 0 {
            continue;
        }
        if !dry_run && fs::remove_dir_all(&cand.path).is_err() {
            continue;
        }
        out.push(ReclaimedRoot {
            path: cand.path.display().to_string(),
            bytes,
            reason: cand.reason,
        });
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.bytes));
    out
}

/// Estimate of whether the next build fits inside the free-disk reserve.
#[derive(Clone, Debug, Serialize)]
pub struct Preflight {
    /// Free bytes right now.
    pub free_bytes: u64,
    /// Bytes the configured reserve requires to stay free.
    pub reserve_bytes: u64,
    /// Estimated additional bytes this build will write.
    pub estimated_bytes: u64,
    /// Free bytes expected to remain after the build.
    pub projected_free_bytes: u64,
    /// `true` when the build is projected to breach the reserve.
    pub violates_reserve: bool,
    /// How `estimated_bytes` was derived.
    pub basis: String,
    /// Bytes that `scion storage clean --cargo` could reclaim first.
    pub reclaimable_bytes: u64,
}

/// Estimates the storage a build into `target` will need, from what that target already occupies.
pub fn preflight(project_root: &Path, target: Option<&str>) -> Preflight {
    let budget = load_budget();
    let free_bytes = free_disk_bytes(&home_dir());
    let reserve_bytes = (budget.min_free_gb * GIB) as u64;

    // Estimate from the measured footprint of this workspace's existing artifacts for the same
    // target: a rebuild writes roughly what the last one did. With no history, fall back to the
    // largest target footprint seen, which over- rather than under-estimates.
    let roots = candidate_roots(project_root);
    let mut same_target = 0u64;
    let mut largest = 0u64;
    for cand in &roots {
        if !cand.kind.starts_with("cargo-") || !cand.path.exists() {
            continue;
        }
        let bytes = disk_usage(&cand.path);
        largest = largest.max(bytes);
        if let Some(t) = target
            && cand.path.to_string_lossy().contains(t)
        {
            same_target = same_target.saturating_add(bytes);
        }
    }
    let (estimated_bytes, basis) = if same_target > 0 {
        (same_target, format!("measured footprint of existing {} artifacts", target.unwrap_or("")))
    } else if largest > 0 {
        (largest, "largest existing per-target artifact footprint (no history for this target)".to_string())
    } else {
        // A cold machine: the reference workspace measured ~6 GiB of intermediates.
        (6 * 1024 * 1024 * 1024, "cold-cache default for a full workspace build".to_string())
    };

    let projected_free_bytes = free_bytes.saturating_sub(estimated_bytes);
    Preflight {
        free_bytes,
        reserve_bytes,
        estimated_bytes,
        projected_free_bytes,
        violates_reserve: budget.min_free_gb > 0.0 && projected_free_bytes < reserve_bytes,
        basis,
        reclaimable_bytes: roots
            .iter()
            .filter(|c| {
                matches!(c.kind, "cargo-incremental-cache" | "cargo-ephemeral-sandbox")
                    && c.reclaim == Reclaim::Reclaimable
            })
            .map(|c| disk_usage(&c.path))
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
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("Build storage preflight");
    println!("  free now        {}", format_bytes(report.free_bytes));
    println!("  estimated build {}  ({})", format_bytes(report.estimated_bytes), report.basis);
    println!("  projected free  {}", format_bytes(report.projected_free_bytes));
    println!("  reserve         {}", format_bytes(report.reserve_bytes));
    if report.violates_reserve {
        println!(
            "  VIOLATES RESERVE — `scion storage clean --cargo` can reclaim {} first",
            format_bytes(report.reclaimable_bytes)
        );
    } else {
        println!("  OK — build fits inside the reserve");
    }
    Ok(())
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
        println!(
            "storage budget: max {} , min free {:.1} GiB  ({})",
            if budget.max_gb > 0.0 {
                format!("{:.1} GiB", budget.max_gb)
            } else {
                "disabled".to_string()
            },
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

    #[test]
    fn gc_disabled_detected_as_table_and_dotted_key() {
        assert!(gc_disabled_in_config("[build.gc]\nenabled = false\n"));
        assert!(gc_disabled_in_config("build.gc.enabled = false\n"));
        assert!(gc_disabled_in_config("[build.gc]\n# note\nenabled=false\n"));
    }

    #[test]
    fn gc_enabled_or_absent_is_not_mistaken_for_disabled() {
        assert!(!gc_disabled_in_config(""));
        assert!(!gc_disabled_in_config("[build]\njobs = 4\n"));
        assert!(!gc_disabled_in_config("[build.gc]\nenabled = true\n"));
        // `enabled = false` under a different table must not count.
        assert!(!gc_disabled_in_config("[build.other]\nenabled = false\n"));
        // Commented-out settings must not count.
        assert!(!gc_disabled_in_config("# [build.gc]\n# enabled = false\n"));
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
    fn a_reclaim_root_inside_another_is_not_counted_twice() {
        let parent = PathBuf::from("/c/targets/demo-abc/debug");
        let child = parent.join("incremental");
        let other = PathBuf::from("/c/targets/scion-1/debug/incremental");
        let roots = vec![parent.clone(), child.clone(), other.clone()];

        // The parent is removed wholesale, so its incremental child must drop out of the report.
        assert!(nested_in_another_root(&child, &roots));
        assert!(!nested_in_another_root(&parent, &roots));
        // An unrelated incremental cache is still reclaimed on its own.
        assert!(!nested_in_another_root(&other, &roots));
        // A path is never considered nested inside itself.
        assert!(!nested_in_another_root(&parent, std::slice::from_ref(&parent)));
    }

    #[test]
    fn budget_defaults_are_sane() {
        let b = Budget::default();
        assert_eq!(b.max_gb, cache::DEFAULT_MAX_GB);
        assert_eq!(b.min_free_gb, DEFAULT_MIN_FREE_GB);
    }
}
