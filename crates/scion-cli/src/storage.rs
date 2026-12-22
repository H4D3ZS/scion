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
                     scion storage clean [--days 7] [--max-gb 8] [--all] [--dry-run] [--json]\n       \
                     scion storage budget [--max-gb N] [--min-free-gb N] [--reset] [--json]";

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
        // Never report a root that overlaps one already reported, in either direction: the shared
        // bytes would be counted twice and a `clean` reading the report could delete the same tree
        // twice. The enumeration above is non-overlapping by construction; this is the backstop.
        if entries.iter().any(|kept| {
            let kept = Path::new(&kept.path);
            is_within(&cand.path, kept) || is_within(kept, &cand.path)
        }) {
            continue;
        }
        let (logical, allocated) = measure(&cand.path);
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
        out.push(candidate(
            format!("cargo build-dir {}", file_name(&ws)),
            ws,
            "cargo-workspace-intermediates",
            Ownership::Shared,
            Reclaim::Reclaimable,
            "workspace intermediates (deps, incremental, build scripts) for one Cargo workspace",
        ));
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

/// Logical bytes (hard links counted once) and allocated blocks for `path`.
fn measure(path: &Path) -> (u64, Option<u64>) {
    let logical = disk_usage(path);
    (logical, allocated_bytes(path))
}

#[cfg(unix)]
fn allocated_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    let mut seen: HashSet<(u64, u64)> = HashSet::new();
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.is_dir() {
            stack.extend(children(&dir));
        } else if meta.is_file() && (meta.nlink() == 1 || seen.insert((meta.dev(), meta.ino()))) {
            total = total.saturating_add(meta.blocks().saturating_mul(512));
        }
    }
    Some(total)
}

#[cfg(not(unix))]
fn allocated_bytes(_path: &Path) -> Option<u64> {
    None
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
    let mut max_age_days = Some(cache::DEFAULT_MAX_AGE_DAYS);
    let mut max_bytes = load_budget();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" | "--dry-run" | "--all" => {}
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
    fn budget_defaults_are_sane() {
        let b = Budget::default();
        assert_eq!(b.max_gb, cache::DEFAULT_MAX_GB);
        assert_eq!(b.min_free_gb, DEFAULT_MIN_FREE_GB);
    }
}
