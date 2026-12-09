//! The content-addressed native shell cache, `~/.scion/cache/ship/<stage>/<platform>/<fingerprint>/`.
//!
//! Each entry holds one signed `.ipa`, `.apk` or `.aab`, the project it was built from, and a
//! `shell.json` that is written last, so an interrupted build never counts as a hit.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::cache::{children, disk_usage, file_name, is_real_dir, remove_path};
use crate::plugin::sha256_file;
use crate::release::BuildStage;
use crate::ship::ShipPlatform;

const RECORD: &str = "shell.json";

/// An entry with no record is a build in progress for this long, and leftovers after that.
const ABANDONED_AFTER: Duration = Duration::from_secs(6 * 60 * 60);

/// A shell shipped this recently is not evicted just to save space: it is small next to the Cargo
/// artifacts that fill the cache, and slow to rebuild.
const RECENT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// What an entry's artifact contains, as stored in `shell.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellRecord {
    /// Native fingerprint the shell was built from.
    pub fingerprint: String,
    /// Cargo package.
    pub package: String,
    /// File name of the signed artifact in the entry.
    pub artifact: String,
    /// SHA-256 of the artifact.
    pub artifact_sha256: String,
    /// Marketing version it was built with.
    pub version: String,
    /// Build number it was built with.
    pub build_number: u32,
    /// SHA-256 of the `app.wasm` inside, if any.
    pub wasm_sha256: Option<String>,
}

/// A usable cache entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedShell {
    /// Directory of the entry.
    pub dir: PathBuf,
    /// Its record.
    pub record: ShellRecord,
}

impl CachedShell {
    /// Path of the signed artifact.
    pub fn artifact(&self) -> PathBuf {
        self.dir.join(&self.record.artifact)
    }

    /// Records that the shell was just shipped, so a prune keeps it.
    pub fn touch(&self) {
        if let Ok(record) = fs::File::options().append(true).open(self.dir.join(RECORD)) {
            let _ = record.set_modified(SystemTime::now());
        }
    }
}

/// One row of `scion ship --status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShellStatus {
    /// Release stage (`post-dev` or `production`).
    pub stage: String,
    /// Platform (`ios` or `android`).
    pub platform: String,
    /// Native fingerprint.
    pub fingerprint: String,
    /// Cargo package, or `None` for an unfinished build.
    pub package: Option<String>,
    /// Version and build number, such as `1.2.0 (7)`.
    pub version: Option<String>,
    /// Bytes on disk.
    pub bytes: u64,
    /// Seconds since it was last shipped.
    pub age_secs: u64,
    /// Directory of the entry.
    pub path: PathBuf,
}

/// The cache root inside `scion_home` (normally `~/.scion`).
pub fn ship_cache_dir(scion_home: &Path) -> PathBuf {
    scion_home.join("cache").join("ship")
}

/// Directory of one cache entry, which may not exist.
pub fn entry_dir(
    scion_home: &Path,
    stage: BuildStage,
    platform: ShipPlatform,
    fingerprint: &str,
) -> PathBuf {
    ship_cache_dir(scion_home)
        .join(stage.as_str())
        .join(platform.as_str())
        .join(fingerprint)
}

/// Loads the entry in `dir`, or says why it cannot be used for `fingerprint`.
pub fn lookup(dir: &Path, fingerprint: &str) -> Result<CachedShell, String> {
    let raw = fs::read(dir.join(RECORD))
        .map_err(|_| "no native shell is cached for this fingerprint".to_string())?;
    let record: ShellRecord = serde_json::from_slice(&raw)
        .map_err(|e| format!("the cached shell's record is unreadable: {e}"))?;
    if record.fingerprint != fingerprint {
        return Err("the cached shell has a different fingerprint".to_string());
    }
    // The name comes from a file; keep it inside the entry.
    if Path::new(&record.artifact).file_name() != Some(record.artifact.as_ref()) {
        return Err("the cached shell's record names no artifact".to_string());
    }
    let shell = CachedShell {
        dir: dir.to_path_buf(),
        record,
    };
    match sha256_file(&shell.artifact()) {
        Ok(digest) if digest == shell.record.artifact_sha256 => Ok(shell),
        Ok(_) => Err("the cached shell was modified".to_string()),
        Err(_) => Err("the cached shell is missing its artifact".to_string()),
    }
}

/// Copies `artifact` into the entry in `dir` and makes it usable. `record` supplies everything but
/// the artifact's name and digest.
pub fn store(dir: &Path, artifact: &Path, mut record: ShellRecord) -> Result<CachedShell, String> {
    let extension = artifact.extension().unwrap_or_default().to_string_lossy();
    record.artifact = format!("{}.{extension}", record.package);
    record.artifact_sha256 = sha256_file(artifact)?;
    let fail = |e: std::io::Error| format!("failed to cache {}: {e}", artifact.display());
    fs::create_dir_all(dir).map_err(fail)?;
    fs::copy(artifact, dir.join(&record.artifact)).map_err(fail)?;
    let json = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
    let partial = dir.join("shell.json.partial");
    fs::write(&partial, json).map_err(fail)?;
    fs::rename(&partial, dir.join(RECORD)).map_err(fail)?;
    Ok(CachedShell {
        dir: dir.to_path_buf(),
        record,
    })
}

/// Empties the entry in `dir`, its record first, so it cannot be used half-built.
pub fn reset(dir: &Path) -> Result<(), String> {
    let _ = fs::remove_file(dir.join(RECORD));
    if dir.exists() {
        fs::remove_dir_all(dir).map_err(|e| format!("failed to clear {}: {e}", dir.display()))?;
    }
    fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))
}

/// Lists every entry under `scion_home`, newest first within each stage and platform.
pub fn ship_status(scion_home: &Path) -> Vec<ShellStatus> {
    shells_in(&ship_cache_dir(scion_home))
}

/// Like [`ship_status`], given the cache root.
pub(crate) fn shells_in(root: &Path) -> Vec<ShellStatus> {
    let mut rows = Vec::new();
    for stage in subdirs(root) {
        for platform in subdirs(&stage) {
            for dir in subdirs(&platform) {
                let record = fs::read(dir.join(RECORD))
                    .ok()
                    .and_then(|raw| serde_json::from_slice::<ShellRecord>(&raw).ok());
                rows.push(ShellStatus {
                    stage: file_name(&stage).to_string(),
                    platform: file_name(&platform).to_string(),
                    fingerprint: file_name(&dir).to_string(),
                    version: record
                        .as_ref()
                        .map(|r| format!("{} ({})", r.version, r.build_number)),
                    package: record.map(|r| r.package),
                    bytes: disk_usage(&dir),
                    age_secs: age(&dir).as_secs(),
                    path: dir,
                });
            }
        }
    }
    rows.sort_by(|a, b| {
        (&a.stage, &a.platform, a.age_secs, &a.fingerprint)
            .cmp(&(&b.stage, &b.platform, b.age_secs, &b.fingerprint))
    });
    rows
}

/// Which entries a prune should remove, oldest first.
///
/// Goes by `max_age`, and then by size, until `excess_bytes` are freed or only recently shipped
/// shells are left. The newest finished shell of each stage and platform always stays, even under `all`.
pub fn plan_prune(
    rows: &[ShellStatus],
    max_age: Option<Duration>,
    all: bool,
    excess_bytes: u64,
) -> Vec<ShellStatus> {
    let is_newest = |row: &ShellStatus| {
        row.package.is_some()
            && !rows.iter().any(|other| {
                other.package.is_some()
                    && (&other.stage, &other.platform) == (&row.stage, &row.platform)
                    && (other.age_secs, &other.fingerprint) < (row.age_secs, &row.fingerprint)
            })
    };
    let mut candidates: Vec<&ShellStatus> = rows
        .iter()
        .filter(|row| !is_newest(row))
        .filter(|row| row.package.is_some() || row.age_secs > ABANDONED_AFTER.as_secs())
        .collect();
    candidates.sort_by_key(|row| std::cmp::Reverse(row.age_secs));

    let mut freed = 0u64;
    candidates
        .into_iter()
        .filter(|row| {
            let old = max_age.is_some_and(|max| row.age_secs > max.as_secs());
            let in_the_way = freed < excess_bytes && row.age_secs > RECENT.as_secs();
            let evict = all || old || in_the_way;
            freed += if evict { row.bytes } else { 0 };
            evict
        })
        .cloned()
        .collect()
}

/// Deletes one entry.
pub fn remove(row: &ShellStatus) -> Result<(), String> {
    let _ = fs::remove_file(row.path.join(RECORD));
    remove_path(&row.path).map_err(|e| format!("{}: {e}", row.path.display()))
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs = children(dir);
    dirs.retain(|path| is_real_dir(path));
    dirs
}

/// Time since an entry was last shipped, or since an unfinished build last wrote to it.
fn age(dir: &Path) -> Duration {
    fs::metadata(dir.join(RECORD))
        .or_else(|_| fs::metadata(dir))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .unwrap_or_default()
}
