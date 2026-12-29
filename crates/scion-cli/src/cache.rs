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
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::build_cache::{BuildKind, FastLinker, ScionCargoRunner};
use crate::build_lock::{FileLock, TOKEN_ENV, hold_for_cleanup, hold_for_cleanup_within};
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

/// How long an unattended prune waits for running builds.
const AUTO_PRUNE_WAIT: Duration = Duration::from_secs(60);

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
    /// How many of them an earlier version of the sources left behind.
    pub superseded_units: usize,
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
    let dirs = cargo_roots(cache).iter().flat_map(|root| profile_dirs(root)).collect();
    let mut report = prune(cache, dirs, opts, None);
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
        profile_dirs(target_dir),
        &PruneOptions {
            max_age_days: Some(max_age_days),
            max_bytes: None,
            all: false,
            dry_run,
        },
        None,
    )
}

/// Evicts from the build directory of one workspace, except its release profiles: first the units
/// that an earlier version of the sources left, if they are older than `superseded_after`, then
/// what `opts` says.
pub(crate) fn prune_build_dir(
    build_dir: &Path,
    superseded_after: Duration,
    opts: &PruneOptions,
) -> PruneReport {
    let mut dirs = profile_dirs(build_dir);
    dirs.retain(|dir| file_name(dir) != "release");
    prune(build_dir, dirs, opts, Some(superseded_after))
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

fn prune(
    measured: &Path,
    profiles: Vec<PathBuf>,
    opts: &PruneOptions,
    superseded_after: Option<Duration>,
) -> PruneReport {
    let mut left = Contents::of(measured);
    let mut report = PruneReport {
        before_bytes: left.bytes,
        after_bytes: left.bytes,
        dry_run: opts.dry_run,
        ..PruneReport::default()
    };
    let over_ceiling = opts.max_bytes.is_some_and(|max| report.before_bytes > max);
    if !(opts.all || opts.max_age_days.is_some() || over_ceiling || superseded_after.is_some()) {
        return report;
    }

    // Locks are held until the end of the prune so no build can start on a half-evicted directory.
    let mut locks = Vec::new();
    let mut units = Vec::new();
    for dir in profiles {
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
    let mut evict = Vec::new();
    if let Some(cutoff) = superseded_after.and_then(|age| SystemTime::now().checked_sub(age)) {
        let mut old = superseded(&units);
        old.retain(|&i| units[i].last_used <= cutoff);
        old.sort_unstable_by_key(|&i| std::cmp::Reverse(i));
        evict.extend(old.into_iter().map(|i| units.swap_remove(i)));
        report.superseded_units = evict.len();
    }

    for unit in &evict {
        left.remove(unit);
    }
    let mut plan = plan_eviction(&units, &mut left, opts);
    plan.sort_unstable_by_key(|&i| std::cmp::Reverse(i));
    evict.extend(plan.into_iter().map(|i| units.swap_remove(i)));
    report.evicted_units = evict.len();
    report.retained_units = units.len();
    report.after_bytes = left.bytes;
    if opts.dry_run || evict.is_empty() {
        return report;
    }

    for unit in &evict {
        for path in &unit.paths {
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

/// Chooses which `units` to evict, and takes them out of `left`.
fn plan_eviction(units: &[Unit], left: &mut Contents, opts: &PruneOptions) -> Vec<usize> {
    if opts.all {
        for unit in units {
            left.remove(unit);
        }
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
    cold.retain(|&i| {
        let expired = expired_before.is_some_and(|cutoff| units[i].last_used < cutoff);
        let over_ceiling = opts.max_bytes.is_some_and(|max| left.bytes > max);
        let evict = expired || over_ceiling;
        if evict {
            left.remove(&units[i]);
        }
        evict
    });
    cold
}

/// The units that a newer one replaces: compiled the same way from another version of the source.
///
/// The Cargo fork names a unit after the contents of its sources, so every edit leaves the previous
/// one behind, with everything built on it. Going back to that version later compiles it again.
fn superseded(units: &[Unit]) -> Vec<usize> {
    let mut by_hash = HashMap::new();
    for unit in units {
        by_hash.extend(unit.prints.iter().map(|print| (print.hash, (unit, print))));
    }
    let mut shapes = HashMap::new();
    let mut alike: HashMap<(&Path, Vec<u64>), Vec<usize>> = HashMap::new();
    for (i, unit) in units.iter().enumerate() {
        let Some(package) = unit.paths.first().and_then(|dir| dir.parent()) else {
            continue;
        };
        let mut shape: Vec<u64> =
            unit.prints.iter().map(|print| shape(print.hash, &by_hash, &mut shapes)).collect();
        shape.sort_unstable();
        if !shape.is_empty() {
            alike.entry((package, shape)).or_default().push(i);
        }
    }
    let mut old = Vec::new();
    for group in alike.into_values() {
        let newest = group.iter().map(|&i| units[i].last_used).max();
        old.extend(group.into_iter().filter(|&i| Some(units[i].last_used) < newest));
    }
    old
}

/// A hash of how a unit was compiled that leaves out the contents of its sources and of the units
/// it depends on. One that is not in `by_hash` stands for itself, which keeps what depends on it.
fn shape(
    hash: u64,
    by_hash: &HashMap<u64, (&Unit, &Print)>,
    shapes: &mut HashMap<u64, u64>,
) -> u64 {
    if let Some(&known) = shapes.get(&hash) {
        return known;
    }
    let Some((unit, print)) = by_hash.get(&hash) else {
        return hash;
    };
    let mut json = print.json.clone();
    for dep in json["deps"].as_array_mut().into_iter().flatten() {
        if let Some(fingerprint) = dep[3].as_u64() {
            dep[3] = shape(fingerprint, by_hash, shapes).into();
        }
    }
    for input in json["local"].as_array_mut().into_iter().flatten() {
        // `{"<kind>": <what it saw>}`. A variable is a setting, not a source.
        if input.get("RerunIfEnvChanged").is_none() {
            *input = input.as_object().and_then(|kind| kind.keys().next().cloned()).into();
        }
    }
    let mut hasher = DefaultHasher::new();
    (&unit.checkout, &print.role, json.to_string()).hash(&mut hasher);
    let shape = hasher.finish();
    shapes.insert(hash, shape);
    shape
}

/// What Cargo recorded about one thing a unit compiles.
#[derive(Debug)]
struct Print {
    hash: u64,
    /// Such as `lib-app` or `test-lib-app`.
    role: String,
    json: serde_json::Value,
}

/// One evictable Cargo unit.
#[derive(Debug)]
struct Unit {
    /// Files and directories making up the unit.
    paths: Vec<PathBuf>,
    /// Bytes of its files, except those in `links`.
    bytes: u64,
    /// Its files that have other names too, with their sizes. Units and incremental data share
    /// the object files that an edit did not change.
    links: Vec<(FileId, u64)>,
    /// When the unit was compiled, raised by [`propagate_last_use`].
    last_used: SystemTime,
    /// Fingerprints identifying this unit.
    fingerprints: Vec<u64>,
    /// Fingerprints of the units it was compiled against.
    deps: Vec<u64>,
    /// What [`superseded`] compares. Empty in Cargo's older layout, which reuses a unit's name.
    prints: Vec<Print>,
    /// The checkout that built it, where worktrees share a build directory.
    checkout: String,
}

impl Unit {
    fn new(paths: Vec<PathBuf>) -> Self {
        let mut unit = Self {
            bytes: 0,
            links: Vec::new(),
            last_used: SystemTime::UNIX_EPOCH,
            fingerprints: Vec::new(),
            deps: Vec::new(),
            prints: Vec::new(),
            checkout: String::new(),
            paths,
        };
        for path in &unit.paths {
            let mut newest = SystemTime::UNIX_EPOCH;
            walk(path, &mut |meta| {
                match hard_link(meta) {
                    Some(file) => unit.links.push((file, meta.len())),
                    None => unit.bytes = unit.bytes.saturating_add(meta.len()),
                }
                if let Ok(modified) = meta.modified() {
                    newest = newest.max(modified);
                }
            });
            unit.last_used = unit.last_used.max(newest);
        }
        unit
    }

    fn size(&self) -> u64 {
        self.links.iter().fold(self.bytes, |sum, (_, len)| sum.saturating_add(*len))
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
            // Cargo hex-encodes the little-endian bytes.
            let hash = fs::read_to_string(path.with_extension(""))
                .ok()
                .and_then(|hex| u64::from_str_radix(hex.trim(), 16).ok())
                .map(u64::swap_bytes);
            self.fingerprints.extend(hash);
            let Some(json) = fs::read(&path)
                .ok()
                .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
            else {
                continue;
            };
            // Each entry is `[package id hash, name, public, fingerprint]`.
            let deps = json["deps"].as_array().into_iter().flatten();
            self.deps.extend(deps.filter_map(|dep| dep[3].as_u64()));
            if let Some(hash) = hash.filter(|_| file_name(dir) == "fingerprint") {
                self.prints.push(Print { hash, role: file_name(&path).to_string(), json });
            }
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
                        unit.checkout =
                            fs::read_to_string(unit_dir.join(".cargo-checkout")).unwrap_or_default();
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

/// Bytes that one build into `profile_dir` writes: the largest unit of each crate and role (such as
/// a library or its tests), without the ones that earlier builds left beside it.
pub(crate) fn one_build_bytes(profile_dir: &Path) -> u64 {
    let mut units = collect_units(profile_dir);
    propagate_last_use(&mut units);
    let old: HashSet<usize> = superseded(&units).into_iter().collect();
    let current = units.into_iter().enumerate().filter(|(i, _)| !old.contains(i));
    let mut largest: BTreeMap<Vec<String>, Unit> = BTreeMap::new();
    for (_, unit) in current {
        let area = unit
            .paths
            .first()
            .and_then(|path| path.parent())
            .map(file_name);
        let mut role = vec![
            (area == Some("incremental")).to_string(),
            unit.package().unwrap_or_default().to_string(),
        ];
        // Cargo names a unit's fingerprint after its role: `lib-app.json`, `test-lib-app.json`.
        let fingerprints = unit
            .paths
            .iter()
            .flat_map(|path| [path.clone(), path.join("fingerprint")]);
        role.extend(
            fingerprints
                .flat_map(|dir| children(&dir))
                .filter(|path| path.extension() == Some(OsStr::new("json")))
                .map(|path| file_name(&path).to_string()),
        );
        if largest.get(&role).is_none_or(|known| known.size() < unit.size()) {
            largest.insert(role, unit);
        }
    }
    // The finished artifacts may be copies.
    let finished = Unit::new(children(profile_dir).into_iter().filter(|p| p.is_file()).collect());
    let mut written = Contents::default();
    for unit in largest.values().chain([&finished]) {
        written.add_file(None, unit.bytes);
        for &(file, len) in &unit.links {
            written.add_file(Some(file), len);
        }
    }
    written.bytes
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

/// Takes every Cargo lock in `profile_dir`, or returns `None` if a build holds one. The list is
/// empty when there is no lock to take.
pub(crate) fn lock_profile_dir(profile_dir: &Path) -> Option<Vec<FileLock>> {
    let mut held = Vec::new();
    for path in children(profile_dir) {
        if !is_cargo_lock(&path) {
            continue;
        }
        let file = File::open(&path).ok()?;
        match FileLock::try_exclusive(file) {
            Ok(lock) => held.push(lock),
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
                match FileLock::try_exclusive(file) {
                    Ok(lock) => drop(lock),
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

pub(crate) fn is_cargo_target(dir: &Path) -> bool {
    let [rustc_info, cachedir_tag] = TARGET_MARKERS.map(|name| dir.join(name));
    rustc_info.is_file()
        || fs::read_to_string(cachedir_tag).is_ok_and(|tag| tag.contains("created by cargo"))
}

/// Whether Cargo has built into `dir` as a profile directory.
fn is_used_profile(dir: &Path) -> bool {
    children(dir)
        .iter()
        .any(|path| is_cargo_lock(path) || file_name(path) == ".fingerprint")
}

/// Whether `dir` is a profile directory or, as that of a target triple, holds one.
pub(crate) fn holds_profile(dir: &Path) -> bool {
    is_used_profile(dir) || children(dir).iter().any(|path| is_real_dir(path) && is_used_profile(path))
}

/// Finds Cargo profile directories (`debug`, `v0.1.0/<triple>/release`, …) under a target root.
pub(crate) fn profile_dirs(root: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        for path in children(dir) {
            if !is_real_dir(&path) {
                continue;
            }
            if is_used_profile(&path) {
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
        // It outlives this process, so it must not count as part of this process's build.
        .env_remove(TOKEN_ENV)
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
        format_bytes(status.total_bytes),
        status.max_bytes.map_or("unlimited".to_string(), format_bytes),
        status.active_target_dir
    );
    for dir in &status.dirs {
        println!("  {:>10}  {}", format_bytes(dir.bytes), dir.path);
    }
    for target in &status.local_targets {
        let note = if target.stale { " (stale; run `scion clean`)" } else { "" };
        println!("  {:>10}  {}{note}", format_bytes(target.bytes), target.path);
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
    let _lock = match (args.opts.dry_run, args.opts.max_age_days) {
        (true, _) => None,
        // `--auto` runs unattended and will run again after the next build.
        (_, None) => match hold_for_cleanup_within("scion cache prune --auto", AUTO_PRUNE_WAIT) {
            Ok(lock) => Some(lock),
            Err(_) => return Ok(()),
        },
        _ => Some(hold_for_cleanup("scion cache prune")?),
    };
    let report = prune_cache(&cache, &args.opts);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "scion cache prune: {}{} -> {} ({} units and {} native shells evicted, {} units kept)",
            if report.dry_run { "[dry run] " } else { "" },
            format_bytes(report.before_bytes),
            format_bytes(report.after_bytes),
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
    let lock = hold_for_cleanup("scion clean")?;
    let mut triples: Vec<String> = children(&root.join("target"))
        .iter()
        .map(|dir| file_name(dir).to_string())
        .collect();
    // Target triples, by the rule `scion doctor` finds them by.
    triples.retain(|name| name.matches('-').count() >= 2 && !name.ends_with("-deploy"));
    let reclaimed = clean_local_target(&root)?;
    if reclaimed > 0 {
        crate::storage::record_cleaned(&root, &triples);
    }
    drop(lock);
    println!("scion clean: reclaimed {} from {}", format_bytes(reclaimed), root.join("target").display());
    spawn_background_eviction(None);
    Ok(())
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
    let mut contents = Contents::default();
    contents.add(path);
    contents.bytes
}

/// Bytes used by the entries of `cache`, following any that are symlinked to another disk.
fn cache_usage(cache: &Path) -> u64 {
    Contents::of(cache).bytes
}

/// What directories hold. A file with several names counts once, until the last of them goes.
#[derive(Default)]
struct Contents {
    bytes: u64,
    /// How many names of each file that has several are left here.
    names: HashMap<FileId, u64>,
}

impl Contents {
    /// The entries of `dir`, following any that are symlinked to another disk.
    fn of(dir: &Path) -> Self {
        let mut contents = Self::default();
        for path in children(dir) {
            contents.add(&path);
        }
        contents
    }

    fn add(&mut self, path: &Path) {
        let Ok(path) = fs::canonicalize(path) else {
            return;
        };
        walk(&path, &mut |meta| self.add_file(hard_link(meta), meta.len()));
    }

    fn add_file(&mut self, linked: Option<FileId>, len: u64) {
        if let Some(file) = linked {
            let names = self.names.entry(file).or_default();
            *names += 1;
            if *names > 1 {
                return;
            }
        }
        self.bytes = self.bytes.saturating_add(len);
    }

    fn remove(&mut self, unit: &Unit) {
        self.bytes = self.bytes.saturating_sub(unit.bytes);
        for (file, len) in &unit.links {
            if let Some(names) = self.names.get_mut(file) {
                *names = names.saturating_sub(1);
                if *names == 0 {
                    self.names.remove(file);
                    self.bytes = self.bytes.saturating_sub(*len);
                }
            }
        }
    }
}

/// The device and number of a file.
type FileId = (u64, u64);

/// Which file `meta` describes, if it has more than one name.
#[cfg(unix)]
fn hard_link(meta: &fs::Metadata) -> Option<FileId> {
    use std::os::unix::fs::MetadataExt;
    (meta.nlink() > 1).then(|| (meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn hard_link(_meta: &fs::Metadata) -> Option<FileId> {
    None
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

    /// A library compiled from the source text `source` with `features` against `deps`, in the
    /// layout of the Cargo fork. Returns its directory and its fingerprint.
    fn compiled(
        t: &Temp,
        profile: &str,
        pkg: &str,
        [source, features]: [&str; 2],
        deps: &[u64],
        age: Duration,
    ) -> (PathBuf, u64) {
        let mut hasher = DefaultHasher::new();
        (profile, pkg, source, features, deps).hash(&mut hasher);
        let id = hasher.finish();
        let dir = t.unit(profile, pkg, id, &[], age);
        let deps: Vec<_> = deps.iter().map(|fp| serde_json::json!([7, "dep", false, fp])).collect();
        let json = serde_json::json!({
            "features": features,
            "deps": deps,
            "local": [{ "Precalculated": source }],
        });
        let print = format!("{profile}/build/{pkg}/{id:016x}/fingerprint/lib-{pkg}.json");
        t.write(&print, json.to_string().as_bytes(), age);
        (dir, id)
    }

    fn prune_superseded(t: &Temp, after: Duration) -> PruneReport {
        prune_build_dir(&t.0.join("root"), after, &opts())
    }

    #[test]
    fn an_edit_leaves_only_the_newest_version_and_what_was_built_on_it() {
        let t = Temp::new();
        let debug = "root/debug";
        let mut old = Vec::new();
        for (source, age) in [("one", 4), ("two", 3)] {
            let (lib, id) = compiled(&t, debug, "lib", [source, ""], &[], DAY * age);
            // Its own source never changed, but it was compiled again after each edit.
            let (app, _) = compiled(&t, debug, "app", ["main", ""], &[id], DAY * age);
            old.extend([lib, app]);
        }
        let (lib, id) = compiled(&t, debug, "lib", ["three", ""], &[], DAY * 2);
        let (app, _) = compiled(&t, debug, "app", ["main", ""], &[id], DAY * 2);

        assert_eq!(prune_superseded(&t, DAY * 5).evicted_units, 0, "younger than asked");
        let oldest = prune_superseded(&t, DAY * 7 / 2);
        assert_eq!(oldest.evicted_units, 2, "the oldest version: {oldest:?}");
        let report = prune_superseded(&t, Duration::ZERO);

        assert_eq!((report.superseded_units, report.evicted_units), (2, 2), "{report:?}");
        assert!(old.iter().all(|dir| !dir.exists()));
        assert!(lib.exists() && app.exists());
    }

    #[test]
    fn an_old_unit_the_last_build_used_again_is_not_superseded() {
        let t = Temp::new();
        let (restored, id) = compiled(&t, "root/debug", "lib", ["first", ""], &[], DAY * 9);
        let (tried, _) = compiled(&t, "root/debug", "lib", ["second", ""], &[], DAY * 5);
        compiled(&t, "root/debug", "app", ["main", ""], &[id], DAY);

        assert_eq!(prune_superseded(&t, Duration::ZERO).evicted_units, 1);
        assert!(restored.exists() && !tried.exists());
    }

    #[test]
    fn units_compiled_another_way_do_not_replace_each_other() {
        let t = Temp::new();
        let mut kept = vec![
            compiled(&t, "root/debug", "lib", ["old", "std"], &[], DAY * 9).0,
            compiled(&t, "root/debug", "lib", ["new", ""], &[], DAY).0,
            // For another platform, of another package, and on a dependency nothing is known of.
            compiled(&t, "root/wasm32/debug", "lib", ["old", ""], &[], DAY * 9).0,
            compiled(&t, "root/debug", "lib2", ["old", ""], &[], DAY * 9).0,
            compiled(&t, "root/debug", "app", ["main", ""], &[1], DAY * 9).0,
            compiled(&t, "root/debug", "app", ["main", ""], &[2], DAY).0,
        ];
        // Of another worktree.
        let (elsewhere, _) = compiled(&t, "root/debug", "lib", ["other", ""], &[], DAY * 9);
        fs::write(elsewhere.join(".cargo-checkout"), "worktree").unwrap();
        kept.push(elsewhere);

        assert_eq!(prune_superseded(&t, Duration::ZERO).evicted_units, 0);
        assert!(kept.iter().all(|dir| dir.exists()));
    }

    #[test]
    fn release_builds_running_builds_and_finished_programs_are_left_alone() {
        let t = Temp::new();
        for profile in ["root/release", "root/ios/release", "root/debug"] {
            compiled(&t, profile, "lib", ["old", ""], &[], DAY * 9);
            compiled(&t, profile, "lib", ["new", ""], &[], DAY);
        }
        let program = t.file("root/debug/app", 10, DAY * 9);
        let lock = File::open(t.0.join("root/debug/.cargo-lock")).unwrap();
        lock.try_lock().unwrap();
        let busy = prune_superseded(&t, Duration::ZERO);
        assert_eq!((busy.evicted_units, busy.skipped_busy.len()), (0, 1));
        lock.unlock().unwrap();

        let everything = PruneOptions { max_age_days: Some(0), max_bytes: Some(0), ..opts() };
        let report = prune_build_dir(&t.0.join("root"), Duration::ZERO, &everything);
        assert_eq!((report.superseded_units, report.evicted_units), (1, 1), "{report:?}");
        assert!(program.exists());
        for profile in ["root/release", "root/ios/release"] {
            assert_eq!(children(&t.0.join(profile).join("build/lib")).len(), 2);
        }
    }

    /// Three versions of a library, oldest first, that share an object file with their incremental
    /// data. The older two share another, which that data no longer has.
    #[cfg(unix)]
    fn edited_twice(t: &Temp) -> [PathBuf; 3] {
        let units = [("one", 4), ("two", 3), ("three", 2)]
            .map(|(source, age)| compiled(t, "root/debug", "lib", [source, ""], &[], DAY * age).0);
        // A link keeps the time of the file.
        let same = t.file("root/debug/incremental/lib-1abc/s-1/same.o", 50_000, DAY * 4);
        for unit in &units {
            fs::hard_link(&same, unit.join("out/same.o")).unwrap();
        }
        let before = t.file(&format!("{}/out/before.o", units[0].display()), 7_000, DAY * 4);
        fs::hard_link(before, units[1].join("out/before.o")).unwrap();
        units
    }

    #[cfg(unix)]
    #[test]
    fn a_dry_run_foresees_what_is_left_when_units_share_files() {
        let t = Temp::new();
        let units = edited_twice(&t);
        let root = t.0.join("root");

        let foreseen = prune_build_dir(&root, Duration::ZERO, &PruneOptions { dry_run: true, ..opts() });
        assert!(units.iter().all(|unit| unit.exists()));
        let done = prune_superseded(&t, Duration::ZERO);

        assert_eq!(done.evicted_units, 2, "{done:?}");
        assert_eq!((foreseen.before_bytes, foreseen.after_bytes), (done.before_bytes, done.after_bytes));
        let gone = done.before_bytes - done.after_bytes;
        assert!((9_000..10_000).contains(&gone), "two libraries and the file only they had: {gone}");
    }

    #[cfg(unix)]
    #[test]
    fn a_ceiling_is_not_met_by_files_that_stay_under_another_name() {
        let t = Temp::new();
        let units = edited_twice(&t);
        let root = t.0.join("root");
        let max = cache_usage(&root) - 5_000;

        // The oldest is a tenth of that without what it shares, and six times as much with it.
        let report = prune(&root, profile_dirs(&root), &PruneOptions { max_bytes: Some(max), ..opts() }, None);

        assert_eq!(units.map(|unit| unit.exists()), [false, false, true]);
        assert!(report.after_bytes <= max, "{report:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_build_writes_a_shared_file_once_and_nothing_for_earlier_versions() {
        let t = Temp::new();
        let [_, _, newest] = edited_twice(&t);
        let object = 50_000;
        let unit = disk_usage(&newest) - object;
        assert_eq!(one_build_bytes(&t.0.join("root/debug")), unit + object);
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

    /// The tests of this binary start processes while others prune, and `scion mcp` does both too.
    #[test]
    fn a_directory_is_free_once_released_though_a_child_is_still_starting() {
        let t = Temp::new();
        t.unit("target/debug", "a", 1, &[], DAY);
        let profile = t.0.join("target/debug");
        let held = lock_profile_dir(&profile).unwrap();
        assert!(lock_profile_dir(&profile).is_none() && build_is_active(&t.0));

        let children: Vec<File> = held.iter().map(FileLock::inherited).collect();
        assert_eq!(children.len(), 1, "the lock Cargo takes");
        drop(held);

        assert!(!build_is_active(&t.0));
        assert!(lock_profile_dir(&profile).is_some());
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
