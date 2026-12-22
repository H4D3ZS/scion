//! `scion cache status|prune` and `scion clean` — disk accounting and LRU eviction for the
//! machine-wide `~/.scion` caches.
//!
//! The eviction granularity is one Cargo *unit* (one crate compiled one way): its fingerprint and
//! its artifacts are removed together, so Cargo rebuilds it cleanly if it is ever needed again.
//! Only unit artifacts, incremental data and old `scion ship` shells are evicted; finished binaries, plugins, the pinned
//! SDK and the debug keystore are left alone.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::build_cache::{BuildKind, FastLinker, ScionCargoRunner};
use crate::paths::scion_home;
use crate::shell_cache;
use crate::ship::format_bytes;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Default ceiling for `~/.scion/cache`, in GiB (override with `SCION_CACHE_MAX_GB`).
pub const DEFAULT_MAX_GB: f64 = 8.0;

/// Default age, in days, after which an unused unit is evicted.
pub const DEFAULT_MAX_AGE_DAYS: u64 = 7;

/// Units used within this long of the newest one belong to the most recent build and are kept.
const HOT_WINDOW: Duration = Duration::from_secs(60 * 60);

const USAGE: &str = "usage: scion cache status [--json]\n       \
                     scion cache prune [--days 7] [--max-gb 8] [--all] [--dry-run] [--json]";

/// Disk usage of one cache directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DirUsage {
    /// Directory name.
    pub name: String,
    /// Absolute path.
    pub path: String,
    /// Bytes on disk (`0` when absent).
    pub bytes: u64,
}

/// A project-local Cargo `target/` directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LocalTarget {
    /// Absolute path.
    pub path: String,
    /// Bytes on disk.
    pub bytes: u64,
    /// `true` when `scion` no longer builds into it, so `scion clean` can reclaim it.
    pub stale: bool,
}

/// Report printed by `scion cache status`.
#[derive(Clone, Debug, Serialize)]
pub struct CacheStatus {
    /// Artifact directory `scion` currently builds into.
    pub active_target_dir: String,
    /// Compiler cache `scion` adds to Cargo invocations, if any.
    pub rustc_wrapper: Option<String>,
    /// Fast linker detected on this host, if any.
    pub linker: Option<String>,
    /// Total bytes under `~/.scion/cache`.
    pub total_bytes: u64,
    /// Ceiling above which `scion ship` and `scion clean` start evicting (`None`: disabled).
    pub max_bytes: Option<u64>,
    /// Per-directory usage.
    pub dirs: Vec<DirUsage>,
    /// Local `target/` directories found under the current project.
    pub local_targets: Vec<LocalTarget>,
}

/// What [`prune_cache`] is allowed to evict.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PruneOptions {
    /// Evict units unused for this many days; `None` disables the age pass.
    pub max_age_days: Option<u64>,
    /// Evict least-recently-used units until the cache fits in this many bytes.
    pub max_bytes: Option<u64>,
    /// Evict every Cargo artifact, including the most recent build.
    pub all: bool,
    /// Report what would be evicted without deleting anything.
    pub dry_run: bool,
}

/// Outcome of a prune.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PruneReport {
    /// Cache size before pruning.
    pub before_bytes: u64,
    /// Cache size after pruning (an estimate in dry-run mode).
    pub after_bytes: u64,
    /// Units evicted (or that would be evicted in dry-run mode).
    pub evicted_units: usize,
    /// Units kept.
    pub retained_units: usize,
    /// Native shells of `scion ship --stage` evicted (or that would be evicted in dry-run mode).
    pub evicted_shells: usize,
    /// Build directories skipped because Cargo is using them.
    pub skipped_busy: Vec<String>,
    /// Paths that could not be deleted.
    pub errors: Vec<String>,
    /// Whether this was a dry run.
    pub dry_run: bool,
}

/// Measures `~/.scion` (at `scion_home`) and any local `target/` under `project_root`.
pub fn cache_status(scion_home: &Path, project_root: &Path) -> CacheStatus {
    let runner = ScionCargoRunner::detect(BuildKind::Host, project_root);
    let cache = scion_home.join("cache");

    // The documented directories come first, then any other Cargo target directory in the cache.
    let mut paths = vec![
        cache.join("target"),
        cache.join("wasm-target"),
        cache.join("plugins"),
        cache.join("ship"),
        scion_home.join("sdk"),
    ];
    for root in cargo_roots(&cache) {
        if !paths.contains(&root) {
            paths.push(root);
        }
    }

    let mut local_targets = Vec::new();
    find_local_targets(project_root, 3, runner.target_dir(), &mut local_targets);

    CacheStatus {
        active_target_dir: runner.target_dir().display().to_string(),
        rustc_wrapper: runner.rustc_wrapper().map(|p| p.display().to_string()),
        linker: runner.linker().map(|linker| match linker {
            FastLinker::Mold(p) | FastLinker::Lld(p) => p.display().to_string(),
        }),
        total_bytes: cache_usage(&cache),
        max_bytes: configured_max_bytes(),
        dirs: paths
            .iter()
            .map(|path| DirUsage {
                name: file_name(path).to_string(),
                path: path.display().to_string(),
                bytes: disk_usage(path),
            })
            .collect(),
        local_targets,
    }
}

/// Evicts Cargo artifacts under `cache` (normally `~/.scion/cache`) according to `opts`.
pub fn prune_cache(cache: &Path, opts: &PruneOptions) -> PruneReport {
    let mut report = prune(cache, &cargo_roots(cache), opts);
    prune_shells(cache, opts, &mut report);
    report
}

/// Evicts the native shells of `scion ship --stage`, except the newest per stage and platform.
fn prune_shells(cache: &Path, opts: &PruneOptions, report: &mut PruneReport) {
    let rows = shell_cache::shells_in(&cache.join("ship"));
    let max_age = opts.max_age_days.map(|days| Duration::from_secs(days.saturating_mul(86_400)));
    let excess = opts.max_bytes.map_or(0, |max| report.after_bytes.saturating_sub(max));
    for row in shell_cache::plan_prune(&rows, max_age, opts.all, excess) {
        if !opts.dry_run
            && let Err(err) = shell_cache::remove(&row)
        {
            report.errors.push(err);
            continue;
        }
        report.evicted_shells += 1;
        report.after_bytes = report.after_bytes.saturating_sub(row.bytes);
    }
}

/// Evicts units unused for `max_age_days` from one Cargo target directory (`scion gc`).
pub fn prune_target_dir(target_dir: &Path, max_age_days: u64, dry_run: bool) -> PruneReport {
    prune(
        target_dir,
        &[target_dir.to_path_buf()],
        &PruneOptions {
            max_age_days: Some(max_age_days),
            max_bytes: None,
            all: false,
            dry_run,
        },
    )
}

/// Records that the newest release build of `package` under `cache` is in use.
///
/// Cargo does not touch a build it finds fresh, so re-shipping an unchanged app would otherwise
/// leave its artifacts looking like the least recently used ones.
fn mark_release_used(cache: &Path, package: &str) {
    let dirs = cargo_roots(cache).into_iter().flat_map(|root| profile_dirs(&root));
    for dir in dirs.filter(|dir| file_name(dir) == "release") {
        let mut units = collect_units(&dir);
        units.retain(|unit| unit.package() == Some(package));
        let Some(newest) = units.iter().map(|u| u.last_used).max() else {
            continue;
        };
        let since = newest.checked_sub(HOT_WINDOW).unwrap_or(newest);
        for unit in units.iter().filter(|unit| unit.last_used >= since) {
            if let Some(unit_dir) = unit.paths.iter().find(|path| is_real_dir(path)) {
                let _ = fs::write(unit_dir.join(".scion-last-used"), "");
            }
        }
    }
}

fn prune(measured: &Path, roots: &[PathBuf], opts: &PruneOptions) -> PruneReport {
    let mut report = PruneReport {
        before_bytes: cache_usage(measured),
        dry_run: opts.dry_run,
        ..PruneReport::default()
    };
    report.after_bytes = report.before_bytes;
    let over_ceiling = opts.max_bytes.is_some_and(|max| report.before_bytes > max);
    if !(opts.all || opts.max_age_days.is_some() || over_ceiling) {
        return report;
    }

    // Locks are held until the end of the prune so no build can start on a half-evicted directory.
    let mut locks = Vec::new();
    let mut units = Vec::new();
    for dir in roots.iter().flat_map(|root| profile_dirs(root)) {
        match lock_profile_dir(&dir) {
            Some(held) => {
                locks.extend(held);
                if opts.all {
                    units.push(Unit::new(unlocked_children(&dir)));
                } else {
                    units.extend(collect_units(&dir));
                }
            }
            None => report.skipped_busy.push(dir.display().to_string()),
        }
    }
    propagate_last_use(&mut units);

    let evict = plan_eviction(&units, report.before_bytes, opts);
    report.evicted_units = evict.len();
    report.retained_units = units.len() - evict.len();
    let estimated: u64 = evict.iter().map(|&i| units[i].bytes).sum();
    report.after_bytes = report.before_bytes.saturating_sub(estimated);
    if opts.dry_run {
        return report;
    }

    for &i in &evict {
        for path in &units[i].paths {
            if let Err(err) = remove_path(path) {
                report.errors.push(format!("{}: {err}", path.display()));
            }
            // Cargo's `build/<package>/<hash>` layout leaves an empty package directory behind;
            // `remove_dir` refuses to touch a non-empty one.
            if let Some(parent) = path.parent().filter(|p| is_package_dir(p)) {
                let _ = fs::remove_dir(parent);
            }
        }
    }
    report.after_bytes = cache_usage(measured);
    report
}

/// Chooses which `units` to evict, given the current cache size.
fn plan_eviction(units: &[Unit], total_bytes: u64, opts: &PruneOptions) -> Vec<usize> {
    if opts.all {
        return (0..units.len()).collect();
    }
    let Some(newest) = units.iter().map(|u| u.last_used).max() else {
        return Vec::new();
    };
    let hot_since = newest.checked_sub(HOT_WINDOW).unwrap_or(newest);
    let mut cold: Vec<usize> = (0..units.len())
        .filter(|&i| units[i].last_used < hot_since)
        .collect();
    cold.sort_by_key(|&i| units[i].last_used);

    let expired_before = opts.max_age_days.and_then(|days| {
        SystemTime::now().checked_sub(Duration::from_secs(days.saturating_mul(86_400)))
    });
    let mut remaining = total_bytes;
    cold.retain(|&i| {
        let expired = expired_before.is_some_and(|cutoff| units[i].last_used < cutoff);
        let over_ceiling = opts.max_bytes.is_some_and(|max| remaining > max);
        let evict = expired || over_ceiling;
        if evict {
            remaining = remaining.saturating_sub(units[i].bytes);
        }
        evict
    });
    cold
}

/// One evictable Cargo unit.
#[derive(Debug)]
struct Unit {
    /// Files and directories making up the unit.
    paths: Vec<PathBuf>,
    bytes: u64,
    /// When the unit was compiled, raised by [`propagate_last_use`].
    last_used: SystemTime,
    /// Fingerprints identifying this unit.
    fingerprints: Vec<u64>,
    /// Fingerprints of the units it was compiled against.
    deps: Vec<u64>,
}

impl Unit {
    fn new(paths: Vec<PathBuf>) -> Self {
        let mut unit = Self {
            bytes: 0,
            last_used: SystemTime::UNIX_EPOCH,
            fingerprints: Vec::new(),
            deps: Vec::new(),
            paths,
        };
        for path in &unit.paths {
            let mut newest = SystemTime::UNIX_EPOCH;
            walk(path, &mut |meta| {
                unit.bytes = unit.bytes.saturating_add(meta.len());
                if let Ok(modified) = meta.modified() {
                    newest = newest.max(modified);
                }
            });
            unit.last_used = unit.last_used.max(newest);
        }
        unit
    }

    /// Name of the package this unit belongs to.
    fn package(&self) -> Option<&str> {
        let path = self.paths.first()?;
        match file_name(path) {
            name if is_unit_hash(name) => path.parent().map(file_name),
            name => name.rsplit_once('-').map(|(package, _)| package),
        }
    }

    /// Reads Cargo's fingerprint JSON from `dir`. A format Cargo has since changed yields no
    /// dependency edges, which degrades eviction to plain compile-time LRU.
    fn read_fingerprints(&mut self, dir: &Path) {
        for path in children(dir) {
            if path.extension() != Some(OsStr::new("json")) {
                continue;
            }
            if let Some(hash) = fs::read_to_string(path.with_extension(""))
                .ok()
                .and_then(|hex| u64::from_str_radix(hex.trim(), 16).ok())
            {
                // Cargo hex-encodes the little-endian bytes.
                self.fingerprints.push(hash.swap_bytes());
            }
            let Some(json) = fs::read(&path)
                .ok()
                .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
            else {
                continue;
            };
            // Each entry is `[package id hash, name, public, fingerprint]`.
            let deps = json["deps"].as_array().into_iter().flatten();
            self.deps.extend(deps.filter_map(|dep| dep[3].as_u64()));
        }
    }
}

/// Marks every unit as last used when the newest unit compiled against it was built.
///
/// Cargo does not touch a dependency it reuses, so by mtime alone a dependency compiled a month
/// ago and linked into today's build would look stale.
fn propagate_last_use(units: &mut [Unit]) {
    let mut by_fingerprint: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, unit) in units.iter().enumerate() {
        for &fingerprint in &unit.fingerprints {
            by_fingerprint.entry(fingerprint).or_default().push(i);
        }
    }
    let mut newest_first: Vec<usize> = (0..units.len()).collect();
    newest_first.sort_by_key(|&i| std::cmp::Reverse(units[i].last_used));

    // Visiting newest first means the first visit to a unit already carries its final value.
    let mut visited = vec![false; units.len()];
    for root in newest_first {
        let used = units[root].last_used;
        let mut stack = vec![root];
        while let Some(i) = stack.pop() {
            if std::mem::replace(&mut visited[i], true) {
                continue;
            }
            units[i].last_used = units[i].last_used.max(used);
            let deps = units[i].deps.iter().filter_map(|d| by_fingerprint.get(d));
            stack.extend(deps.flatten());
        }
    }
}

/// Collects the units in a Cargo profile directory, in either on-disk layout:
/// `build/<package>/<hash>/` or `{.fingerprint,build,deps}/<package>-<hash>`.
fn collect_units(profile_dir: &Path) -> Vec<Unit> {
    let mut units = Vec::new();
    let mut by_hash: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();

    for area in [".fingerprint", "build", "deps"] {
        for path in children(&profile_dir.join(area)) {
            if let Some(hash) = trailing_hash(file_name(&path)) {
                by_hash.entry(hash.to_string()).or_default().push(path);
            } else if area == "build" {
                for unit_dir in children(&path) {
                    if is_unit_hash(file_name(&unit_dir)) {
                        let mut unit = Unit::new(vec![unit_dir.clone()]);
                        unit.read_fingerprints(&unit_dir.join("fingerprint"));
                        units.push(unit);
                    }
                }
            }
        }
    }
    for paths in by_hash.into_values() {
        let mut unit = Unit::new(paths);
        for dir in unit.paths.clone() {
            if dir.parent().is_some_and(|p| file_name(p) == ".fingerprint") {
                unit.read_fingerprints(&dir);
            }
        }
        units.push(unit);
    }
    for path in children(&profile_dir.join("incremental")) {
        units.push(Unit::new(vec![path]));
    }
    units
}

/// The `<hash>` in a `<name>-<hash>[.<ext>]` artifact name.
fn trailing_hash(name: &str) -> Option<&str> {
    let (_, hash) = name.split('.').next()?.rsplit_once('-')?;
    is_unit_hash(hash).then_some(hash)
}

fn is_unit_hash(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether `path` is the `build/<package>` directory of Cargo's per-package layout.
fn is_package_dir(path: &Path) -> bool {
    path.parent().is_some_and(|p| file_name(p) == "build") && trailing_hash(file_name(path)).is_none()
}

/// Takes every Cargo lock in `profile_dir`, or returns `None` if a build holds one.
fn lock_profile_dir(profile_dir: &Path) -> Option<Vec<File>> {
    let mut held = Vec::new();
    for path in children(profile_dir) {
        if !is_cargo_lock(&path) {
            continue;
        }
        let file = File::open(&path).ok()?;
        match file.try_lock() {
            Ok(()) => held.push(file),
            // Cargo itself builds unlocked on filesystems without lock support.
            Err(TryLockError::Error(err)) if err.kind() == std::io::ErrorKind::Unsupported => {}
            Err(_) => return None,
        }
    }
    Some(held)
}

/// Whether a Cargo build is currently holding a lock anywhere under `root`.
///
/// Used to mark a storage root as in-use so it is never reported as reclaimable. The lock is
/// released immediately: this only answers "is someone building here right now?". Filesystems
/// without lock support report `false`, matching how Cargo itself builds there.
pub(crate) fn build_is_active(root: &Path) -> bool {
    fn probe(dir: &Path, depth: usize) -> bool {
        if depth == 0 {
            return false;
        }
        for path in children(dir) {
            if is_cargo_lock(&path) {
                let Ok(file) = File::open(&path) else {
                    continue;
                };
                match file.try_lock() {
                    Ok(()) => drop(file),
                    Err(TryLockError::Error(err))
                        if err.kind() == std::io::ErrorKind::Unsupported => {}
                    Err(_) => return true,
                }
            } else if path.is_dir() && probe(&path, depth - 1) {
                return true;
            }
        }
        false
    }
    // Locks live at a target root or one profile below it; two levels covers both layouts.
    probe(root, 3)
}

/// Whether `path` is one of Cargo's build locks (`.cargo-lock`, `.cargo-build-lock`, …).
fn is_cargo_lock(path: &Path) -> bool {
    let name = file_name(path);
    name.starts_with(".cargo-") && name.ends_with("lock")
}

/// Entries of `profile_dir` except its locks. Unlinking a held lock would let a new build create
/// a fresh one and start while the directory is still being emptied.
fn unlocked_children(profile_dir: &Path) -> Vec<PathBuf> {
    let mut paths = children(profile_dir);
    paths.retain(|path| !is_cargo_lock(path));
    paths
}

/// Cargo target directories directly under `cache`.
pub(crate) fn cargo_roots(cache: &Path) -> Vec<PathBuf> {
    children(cache)
        .into_iter()
        .filter(|p| matches!(file_name(p), "target" | "wasm-target") || is_cargo_target(p))
        .collect()
}

/// Files Cargo writes at the root of a target directory. Either may be missing: the first when the
/// rustc info cache is disabled, the second when the directory existed before Cargo used it.
const TARGET_MARKERS: [&str; 2] = [".rustc_info.json", "CACHEDIR.TAG"];

fn is_cargo_target(dir: &Path) -> bool {
    let [rustc_info, cachedir_tag] = TARGET_MARKERS.map(|name| dir.join(name));
    rustc_info.is_file()
        || fs::read_to_string(cachedir_tag).is_ok_and(|tag| tag.contains("created by cargo"))
}

/// Finds Cargo profile directories (`debug`, `v0.1.0/<triple>/release`, …) under a target root.
fn profile_dirs(root: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        for path in children(dir) {
            if !is_real_dir(&path) {
                continue;
            }
            if children(&path)
                .iter()
                .any(|p| is_cargo_lock(p) || file_name(p) == ".fingerprint")
            {
                out.push(path);
            } else if depth > 0 {
                visit(&path, depth - 1, out);
            }
        }
    }
    let mut out = Vec::new();
    visit(root, 3, &mut out);
    out
}

fn find_local_targets(dir: &Path, depth: usize, active: &Path, out: &mut Vec<LocalTarget>) {
    for path in children(dir) {
        let name = file_name(&path);
        if !is_real_dir(&path) || name.starts_with('.') || name == "node_modules" {
            continue;
        }
        if name == "target" && is_cargo_target(&path) {
            let path = std::path::absolute(&path).unwrap_or(path);
            out.push(LocalTarget {
                bytes: disk_usage(&path),
                stale: path != active,
                path: path.display().to_string(),
            });
        } else if depth > 0 {
            find_local_targets(&path, depth - 1, active, out);
        }
    }
}

/// Removes `<project_root>/target`, keeping release artifacts in `target/ship`. Returns the bytes
/// reclaimed, or `0` when there is no local Cargo target directory.
pub fn clean_local_target(project_root: &Path) -> std::result::Result<u64, String> {
    let target = project_root.join("target");
    if !is_real_dir(&target) || !is_cargo_target(&target) {
        return Ok(0);
    }
    let mut locks = Vec::new();
    for dir in profile_dirs(&target) {
        locks.extend(
            lock_profile_dir(&dir)
                .ok_or_else(|| format!("{} is in use by a running build", dir.display()))?,
        );
    }
    let before = disk_usage(&target);
    let mut doomed: Vec<PathBuf> =
        profile_dirs(&target).iter().flat_map(|dir| unlocked_children(dir)).collect();
    doomed.extend(children(&target).into_iter().filter(|p| file_name(p) != "ship"));
    // Markers go last, so an interrupted clean is still recognized as a Cargo target.
    doomed.sort_by_key(|path| {
        path.parent() == Some(target.as_path()) && TARGET_MARKERS.contains(&file_name(path))
    });
    for path in doomed {
        remove_path(&path).map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
    }
    let _ = fs::remove_dir(&target);
    Ok(before.saturating_sub(disk_usage(&target)))
}

/// Starts a detached `scion cache prune --auto`, which evicts only if the cache is over its
/// ceiling. Never blocks or fails the calling command. `SCION_CACHE_MAX_GB=0` disables it.
///
/// `shipped` names a package whose release build was just used and must be kept.
pub fn spawn_background_eviction(shipped: Option<&str>) {
    if configured_max_bytes().is_none() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let _ = Command::new(exe)
        .args(["cache", "prune", "--auto"])
        .args(shipped.iter().flat_map(|package| ["--shipped", package]))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// The `SCION_CACHE_MAX_GB` ceiling: [`DEFAULT_MAX_GB`] when unset or invalid, `None` when `0`.
pub(crate) fn configured_max_bytes() -> Option<u64> {
    let raw = std::env::var("SCION_CACHE_MAX_GB").ok();
    max_bytes_from(raw.as_deref())
}

fn max_bytes_from(raw: Option<&str>) -> Option<u64> {
    let gb = raw.and_then(parse_gb).unwrap_or(DEFAULT_MAX_GB);
    (gb > 0.0).then(|| gb_to_bytes(gb))
}

fn parse_gb(raw: &str) -> Option<f64> {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|gb| gb.is_finite() && *gb >= 0.0)
}

fn gb_to_bytes(gb: f64) -> u64 {
    (gb * GIB) as u64
}

/// Parsed `scion cache prune` flags.
#[derive(Debug)]
struct PruneArgs {
    opts: PruneOptions,
    json: bool,
    shipped: Option<String>,
}

/// Parses `scion cache prune` flags. Unknown flags are errors: guessing past a typo such as
/// `--dryrun` would delete data.
fn parse_prune_args(
    args: &[String],
    default_max_bytes: Option<u64>,
) -> std::result::Result<PruneArgs, String> {
    let mut json = false;
    let mut shipped = None;
    let mut opts = PruneOptions {
        max_age_days: Some(DEFAULT_MAX_AGE_DAYS),
        max_bytes: default_max_bytes,
        all: false,
        dry_run: false,
    };
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--days" => {
                let days = iter.next().and_then(|v| v.parse().ok());
                opts.max_age_days = Some(days.ok_or("--days expects a whole number")?);
            }
            "--max-gb" => {
                let gb = iter.next().and_then(|v| parse_gb(v));
                opts.max_bytes = Some(gb_to_bytes(
                    gb.ok_or("--max-gb expects a non-negative number")?,
                ));
            }
            "--all" => opts.all = true,
            "--dry-run" => opts.dry_run = true,
            "--json" => json = true,
            // Internal (see `spawn_background_eviction`): enforce the ceiling and nothing else.
            "--auto" => opts.max_age_days = None,
            "--shipped" => shipped = iter.next().cloned(),
            other => return Err(format!("unknown argument '{other}'\n{USAGE}")),
        }
    }
    Ok(PruneArgs {
        opts,
        json,
        shipped,
    })
}

/// Runs `scion cache status|prune`.
pub fn run(args: &[String]) -> Result<()> {
    match args.split_first() {
        Some((action, rest)) if action == "status" => run_status(rest),
        Some((action, rest)) if action == "prune" => run_prune(rest),
        _ => Err(USAGE.into()),
    }
}

fn run_status(args: &[String]) -> Result<()> {
    if let Some(other) = args.iter().find(|a| *a != "--json") {
        return Err(format!("unknown argument '{other}'\n{USAGE}").into());
    }
    let status = cache_status(&scion_home(), &std::env::current_dir()?);
    if !args.is_empty() {
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }
    println!(
        "Scion cache: {} of {} (builds go to {})",
        human(status.total_bytes),
        status.max_bytes.map_or("unlimited".to_string(), human),
        status.active_target_dir
    );
    for dir in &status.dirs {
        println!("  {:>10}  {}", human(dir.bytes), dir.path);
    }
    for target in &status.local_targets {
        let note = if target.stale { " (stale; run `scion clean`)" } else { "" };
        println!("  {:>10}  {}{note}", human(target.bytes), target.path);
    }
    if let Some(wrapper) = &status.rustc_wrapper {
        println!("Compiler cache: {wrapper}");
    }
    if let Some(linker) = &status.linker {
        println!("Linker: {linker}");
    }
    if status.max_bytes.is_some_and(|max| status.total_bytes > max) {
        println!("Over the ceiling; run `scion cache prune`.");
    }
    Ok(())
}

fn run_prune(args: &[String]) -> Result<()> {
    let cache = scion_home().join("cache");
    let args = parse_prune_args(args, configured_max_bytes())?;
    if let Some(package) = &args.shipped {
        mark_release_used(&cache, package);
    }
    let report = prune_cache(&cache, &args.opts);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "scion cache prune: {}{} -> {} ({} units and {} native shells evicted, {} units kept)",
            if report.dry_run { "[dry run] " } else { "" },
            human(report.before_bytes),
            human(report.after_bytes),
            report.evicted_units,
            report.evicted_shells,
            report.retained_units
        );
        for dir in &report.skipped_busy {
            println!("  skipped {dir} (build in progress)");
        }
    }
    if report.errors.is_empty() {
        Ok(())
    } else {
        Err(format!("could not remove:\n  {}", report.errors.join("\n  ")).into())
    }
}

/// Runs `scion clean [path]`.
pub fn run_clean(args: &[String]) -> Result<()> {
    let root = match args {
        [] => std::env::current_dir()?,
        [path] if !path.starts_with('-') => PathBuf::from(path),
        _ => return Err("usage: scion clean [path]".into()),
    };
    let reclaimed = clean_local_target(&root)?;
    println!("scion clean: reclaimed {} from {}", human(reclaimed), root.join("target").display());
    spawn_background_eviction(None);
    Ok(())
}

pub(crate) fn human(bytes: u64) -> String {
    if bytes as f64 >= GIB {
        format!("{:.2} GB", bytes as f64 / GIB)
    } else {
        format_bytes(bytes)
    }
}

/// Directory entries of `dir`, or nothing if it cannot be read.
pub(crate) fn children(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

pub(crate) fn file_name(path: &Path) -> &str {
    path.file_name().and_then(OsStr::to_str).unwrap_or("")
}

/// Whether `path` is a directory and not a symlink to one.
pub(crate) fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

pub(crate) fn remove_path(path: &Path) -> std::io::Result<()> {
    if is_real_dir(path) {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Visits every regular file under `path` without following symlinks.
fn walk(path: &Path, visit: &mut dyn FnMut(&fs::Metadata)) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() {
        for child in children(path) {
            walk(&child, visit);
        }
    } else if meta.is_file() {
        visit(&meta);
    }
}

/// Bytes used under `path`, counting hard-linked files (Cargo's uplifted artifacts) once.
pub(crate) fn disk_usage(path: &Path) -> u64 {
    let mut seen = HashSet::new();
    let mut total = 0u64;
    if let Ok(path) = fs::canonicalize(path) {
        walk(&path, &mut |meta| {
            if first_link(meta, &mut seen) {
                total = total.saturating_add(meta.len());
            }
        });
    }
    total
}

/// Bytes used by the entries of `cache`, following any that are symlinked to another disk.
fn cache_usage(cache: &Path) -> u64 {
    children(cache).iter().map(|path| disk_usage(path)).sum()
}

#[cfg(unix)]
fn first_link(meta: &fs::Metadata, seen: &mut HashSet<(u64, u64)>) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() == 1 || seen.insert((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn first_link(_meta: &fs::Metadata, _seen: &mut HashSet<(u64, u64)>) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    const DAY: Duration = Duration::from_secs(86_400);

    /// A throwaway directory removed on drop.
    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("scion_cache_{}_{id}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// Writes a `size`-byte file last modified `age` ago.
        fn file(&self, rel: &str, size: usize, age: Duration) -> PathBuf {
            self.write(rel, &vec![0; size], age)
        }

        fn write(&self, rel: &str, body: &[u8], age: Duration) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, body).unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - age).unwrap();
            path
        }

        /// A unit in Cargo's `build/<package>/<hash>` layout. Returns its directory.
        fn unit(&self, profile: &str, pkg: &str, id: u64, deps: &[u64], age: Duration) -> PathBuf {
            let dir = format!("{profile}/build/{pkg}/{id:016x}");
            let deps: Vec<_> = deps
                .iter()
                .map(|fp| serde_json::json!([0, "dep", false, fp]))
                .collect();
            let json = serde_json::json!({ "deps": deps }).to_string();
            let hex = format!("{:016x}", id.swap_bytes());
            self.file(&format!("{profile}/.cargo-lock"), 0, age);
            self.write(&format!("{dir}/fingerprint/lib-{pkg}.json"), json.as_bytes(), age);
            self.write(&format!("{dir}/fingerprint/lib-{pkg}"), hex.as_bytes(), age);
            self.file(&format!("{dir}/out/lib{pkg}.rlib"), 1000, age);
            self.0.join(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn opts() -> PruneOptions {
        PruneOptions {
            max_age_days: None,
            max_bytes: None,
            all: false,
            dry_run: false,
        }
    }

    #[test]
    fn ceiling_evicts_least_recently_used_first_and_stops_once_under() {
        let t = Temp::new();
        let oldest = t.unit("target/v0/debug", "a", 1, &[], DAY * 3);
        let older = t.unit("target/v0/debug", "b", 2, &[], DAY * 2);
        let active = t.unit("target/v0/debug", "c", 3, &[], Duration::ZERO);
        let before = cache_usage(&t.0);

        let max = before - 500;
        let report = prune_cache(&t.0, &PruneOptions { max_bytes: Some(max), ..opts() });

        assert!(!oldest.exists() && older.exists() && active.exists());
        assert_eq!((report.evicted_units, report.retained_units), (1, 2));
        assert!(report.after_bytes <= max, "{report:?}");
        assert!(!t.0.join("target/v0/debug/build/a").exists(), "empty package dir kept");
    }

    #[test]
    fn most_recent_build_survives_an_unreachable_ceiling() {
        let t = Temp::new();
        // `dep` was compiled a month ago but today's `app` links it.
        let dep = t.unit("target/v0/debug", "dep", 1, &[], DAY * 30);
        let app = t.unit("target/v0/debug", "app", 2, &[1], Duration::ZERO);
        let unused = t.unit("target/v0/debug", "unused", 3, &[], DAY * 30);

        let report = prune_cache(
            &t.0,
            &PruneOptions { max_age_days: Some(7), max_bytes: Some(0), ..opts() },
        );

        assert!(dep.exists() && app.exists() && !unused.exists());
        assert_eq!(report.evicted_units, 1);
    }

    #[test]
    fn dependencies_are_tracked_across_host_and_target_directories() {
        let t = Temp::new();
        let host_macro = t.unit("target/v0/debug", "derive", 1, &[], DAY * 30);
        t.unit("target/v0/aarch64-apple-ios/debug", "app", 2, &[1], Duration::ZERO);
        prune_cache(&t.0, &PruneOptions { max_age_days: Some(7), ..opts() });
        assert!(host_macro.exists());
    }

    #[test]
    fn re_shipping_a_fresh_build_keeps_it() {
        let t = Temp::new();
        let dep = t.unit("target/v0/ios/release", "dep", 1, &[], DAY * 3);
        let app = t.unit("target/v0/ios/release", "app", 2, &[1], DAY * 2);
        let app_old = t.unit("target/v0/ios/release", "app", 3, &[], DAY * 3);
        let app_debug = t.unit("target/v0/debug", "app", 4, &[], DAY * 2);
        t.unit("target/v0/debug", "other", 5, &[], Duration::ZERO);

        mark_release_used(&t.0, "app");
        prune_cache(&t.0, &PruneOptions { max_bytes: Some(0), ..opts() });

        assert!(app.exists() && dep.exists());
        assert!(!app_old.exists() && !app_debug.exists());
    }

    #[test]
    fn age_pass_respects_days() {
        let t = Temp::new();
        let stale = t.unit("target/v0/debug", "a", 1, &[], DAY * 8);
        let fresh = t.unit("target/v0/debug", "b", 2, &[], DAY * 6);
        t.unit("target/v0/debug", "c", 3, &[], Duration::ZERO);
        prune_cache(&t.0, &PruneOptions { max_age_days: Some(7), ..opts() });
        assert!(!stale.exists() && fresh.exists());
    }

    #[test]
    fn classic_cargo_layout_is_evicted_as_whole_units() {
        let t = Temp::new();
        let (old, new) = ("00000000000000aa", "00000000000000bb");
        for (hash, age) in [(old, DAY * 30), (new, Duration::ZERO)] {
            t.file(&format!("target/debug/.fingerprint/foo-{hash}/lib-foo"), 16, age);
            t.file(&format!("target/debug/deps/libfoo-{hash}.rlib"), 500, age);
            t.file(&format!("target/debug/deps/foo-{hash}.d"), 10, age);
            t.file(&format!("target/debug/build/foo-{hash}/out/x"), 10, age);
        }
        let uplifted = t.file("target/debug/app", 10, DAY * 30);

        let report = prune_cache(&t.0, &PruneOptions { max_age_days: Some(7), ..opts() });

        let mut left = 0;
        for path in [".fingerprint", "deps", "build"].map(|d| t.0.join("target/debug").join(d)) {
            for child in children(&path) {
                assert!(file_name(&child).contains(new), "left {child:?}");
                left += 1;
            }
        }
        assert_eq!((report.evicted_units, left), (1, 4));
        assert!(uplifted.exists());
    }

    #[test]
    fn a_running_build_is_never_pruned() {
        let t = Temp::new();
        let busy = t.unit("target/v0/debug", "a", 1, &[], DAY * 30);
        let idle = t.unit("target/v0/release", "b", 2, &[], DAY * 30);
        t.unit("target/v0/release", "c", 3, &[], Duration::ZERO);
        let lock = File::open(t.0.join("target/v0/debug/.cargo-lock")).unwrap();
        lock.lock().unwrap();

        let report = prune_cache(&t.0, &PruneOptions { max_age_days: Some(7), ..opts() });
        assert!(busy.exists() && !idle.exists());
        assert_eq!(report.skipped_busy.len(), 1);

        prune_cache(&t.0, &PruneOptions { all: true, ..opts() });
        assert!(busy.exists());
    }

    #[test]
    fn all_empties_cargo_artifacts_but_keeps_keystore_and_plugins() {
        let t = Temp::new();
        t.unit("target/v0/debug", "a", 1, &[], Duration::ZERO);
        t.unit("wasm-target/wasm32-unknown-unknown/release", "b", 2, &[], Duration::ZERO);
        t.file("target/v0/debug/app", 10, Duration::ZERO);
        let keystore = t.file("debug.keystore", 5, DAY * 99);
        let plugin = t.file("plugins/p-1.0/lib.a", 7, DAY * 99);

        let report = prune_cache(&t.0, &PruneOptions { all: true, ..opts() });

        assert!(keystore.exists() && plugin.exists());
        // A build waiting on the lock must not find it unlinked.
        assert_eq!(children(&t.0.join("target/v0/debug")), [t.0.join("target/v0/debug/.cargo-lock")]);
        assert_eq!(report.after_bytes, 12, "{report:?}");
    }

    #[test]
    fn dry_run_and_an_unexceeded_ceiling_delete_nothing() {
        let t = Temp::new();
        let unit = t.unit("target/v0/debug", "a", 1, &[], DAY * 30);
        t.unit("target/v0/debug", "b", 2, &[], Duration::ZERO);
        let before = cache_usage(&t.0);

        let dry = prune_cache(
            &t.0,
            &PruneOptions { max_age_days: Some(7), dry_run: true, ..opts() },
        );
        assert_eq!(dry.evicted_units, 1);
        assert!(dry.after_bytes < before);

        // What `--auto` runs: the age pass is off and the cache fits.
        let auto = prune_cache(&t.0, &PruneOptions { max_bytes: Some(before), ..opts() });
        assert_eq!((auto.evicted_units, auto.after_bytes), (0, before));
        assert!(unit.exists());
    }

    #[test]
    fn status_reports_every_cache_and_flags_stale_local_targets() {
        let t = Temp::new();
        t.file("home/cache/target/v0/debug/x", 100, Duration::ZERO);
        t.file("home/cache/wasm-target/x", 20, Duration::ZERO);
        t.file("home/cache/plugins/x", 3, Duration::ZERO);
        t.file("home/cache/ship/post-dev/ios/abc/x", 4, Duration::ZERO);
        t.file("home/sdk/0.1.0/x", 7, Duration::ZERO);
        t.file("project/app/target/.rustc_info.json", 50, Duration::ZERO);
        t.file("project/other/target/not-cargo", 50, Duration::ZERO);

        let status = cache_status(&t.0.join("home"), &t.0.join("project"));

        let dirs: Vec<_> = status.dirs.iter().map(|d| (d.name.as_str(), d.bytes)).collect();
        assert_eq!(
            dirs,
            [("target", 100), ("wasm-target", 20), ("plugins", 3), ("ship", 4), ("sdk", 7)]
        );
        assert_eq!(status.total_bytes, 127);
        assert_eq!(status.local_targets.len(), 1, "{:?}", status.local_targets);
        assert_eq!(status.local_targets[0].bytes, 50);
        assert!(status.local_targets[0].stale);
    }

    #[test]
    fn clean_removes_local_target_but_keeps_shipped_artifacts() {
        let t = Temp::new();
        t.file("target/.rustc_info.json", 1, Duration::ZERO);
        t.unit("target/debug", "a", 1, &[], Duration::ZERO);
        let ipa = t.file("target/ship/App.ipa", 9, Duration::ZERO);
        assert!(clean_local_target(&t.0).unwrap() > 1000);
        assert!(ipa.exists() && !t.0.join("target/debug").exists());

        // Cargo skips `.rustc_info.json` when its rustc info cache is disabled.
        let tagged = Temp::new();
        tagged.write("target/CACHEDIR.TAG", b"# This file is a cache directory tag created by cargo.", Duration::ZERO);
        tagged.unit("target/debug", "a", 1, &[], Duration::ZERO);
        assert!(clean_local_target(&tagged.0).unwrap() > 1000);
        assert!(!tagged.0.join("target").exists());

        // A directory that merely happens to be called `target` is not ours to delete.
        let other = Temp::new();
        let data = other.file("target/data.csv", 5, Duration::ZERO);
        assert_eq!(clean_local_target(&other.0), Ok(0));
        assert!(data.exists());
    }

    #[test]
    fn prune_flags_parse_strictly() {
        let parse = |line: &str| {
            let args: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            parse_prune_args(&args, max_bytes_from(None))
        };
        let defaults = parse("").unwrap().opts;
        assert_eq!(defaults.max_age_days, Some(7));
        assert_eq!(defaults.max_bytes, Some(8 << 30));
        let args = parse("--days 3 --max-gb 0.5 --all --dry-run --json").unwrap();
        let custom = args.opts;
        assert_eq!(custom.max_age_days, Some(3));
        assert_eq!(custom.max_bytes, Some(1 << 29));
        assert!(custom.all && custom.dry_run && args.json);
        let auto = parse("--auto --shipped app").unwrap();
        assert_eq!(auto.opts.max_age_days, None);
        assert_eq!(auto.opts.max_bytes, Some(8 << 30));
        assert_eq!(auto.shipped.as_deref(), Some("app"));
        for bad in ["--dryrun", "--days", "--days x", "--max-gb -1", "--max-gb NaN"] {
            assert!(parse(bad).is_err(), "{bad} accepted");
        }
        assert_eq!(max_bytes_from(Some("0")), None);
        assert_eq!(max_bytes_from(Some("junk")), Some(8 << 30));
    }
}
