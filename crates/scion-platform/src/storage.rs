//! Batteries-included persistent storage: a typed key-value store (`storage::kv()`), one document
//! that is never lost without a word ([`SaveFile`]), changes that wait for a server ([`sync`]) and an
//! optional versioned WAL SQLite helper (`storage::open_db`, behind the `sqlite` feature).
//!
//! The key-value store serializes values as JSON into a single atomically-rewritten map file under
//! the app data directory. It is 100% Safe Rust and host-testable via [`kv_at`]. In a browser the page
//! keeps the file ([`disk`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use scion_core::{SnapshotError, StateSnapshot};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub mod disk;
mod save_file;
pub mod sync;

use disk::Disk;
pub use save_file::{Loaded, SaveFile, StorageFault};

/// The file of a [`KvStore`], with all of its keys.
const FILE: &str = "scion-kv.json";

/// Errors returned by the storage helpers.
#[derive(Debug)]
pub enum StorageError {
    /// Filesystem I/O error.
    Io(std::io::Error),
    /// JSON (de)serialization error.
    Serde(serde_json::Error),
    /// A saved state snapshot is corrupt or from an incompatible version.
    Snapshot(SnapshotError),
    /// SQLite error (only with the `sqlite` feature).
    #[cfg(feature = "sqlite")]
    Sqlite(rusqlite::Error),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageError::Io(e) => write!(f, "storage io error: {e}"),
            StorageError::Serde(e) => write!(f, "storage serde error: {e}"),
            StorageError::Snapshot(e) => write!(f, "storage snapshot error: {e}"),
            #[cfg(feature = "sqlite")]
            StorageError::Sqlite(e) => write!(f, "storage sqlite error: {e}"),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<std::io::Error> for StorageError {
    fn from(e: std::io::Error) -> Self {
        StorageError::Io(e)
    }
}

impl From<SnapshotError> for StorageError {
    fn from(e: SnapshotError) -> Self {
        StorageError::Snapshot(e)
    }
}

impl From<serde_json::Error> for StorageError {
    fn from(e: serde_json::Error) -> Self {
        StorageError::Serde(e)
    }
}

/// Returns the default app data directory: `$SCION_APP_DATA_DIR`, which the Android runner sets, else
/// `Library/Application Support` in an iOS app's container, else `~/.scion/app-data`.
fn default_app_data_dir() -> PathBuf {
    // A name for the host, which keeps the files of each app apart.
    if cfg!(target_family = "wasm") {
        return PathBuf::from("data");
    }
    if let Some(dir) = std::env::var_os("SCION_APP_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(target_os = "ios") {
        // The container itself is read-only.
        return home.join("Library/Application Support/scion");
    }
    home.join(".scion").join("app-data")
}

/// Typed key-value store serializing values as JSON into a single atomically-rewritten map file.
///
/// A write waits for the disk, which takes some milliseconds: write when something was changed, not while
/// it is being dragged.
pub struct KvStore {
    root: PathBuf,
    disk: Arc<dyn Disk>,
}

impl KvStore {
    /// A store under `root` on a disk of your own, for a test or another host.
    pub fn on(disk: Arc<dyn Disk>, root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), disk }
    }

    fn map_path(&self) -> PathBuf {
        self.root.join(FILE)
    }

    fn load(&self) -> Result<HashMap<String, serde_json::Value>, StorageError> {
        match self.disk.read(&self.map_path()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
            Err(e) => Err(StorageError::Io(e)),
        }
    }

    fn save(&self, map: &HashMap<String, serde_json::Value>) -> Result<(), StorageError> {
        Ok(self.disk.replace(&self.map_path(), &serde_json::to_vec(map)?)?)
    }

    /// Stores `value` under `key`, serialized as JSON.
    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<(), StorageError> {
        let mut map = self.load()?;
        map.insert(key.to_string(), serde_json::to_value(value)?);
        self.save(&map)
    }

    /// Reads and deserializes the value stored under `key`, if present.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, StorageError> {
        let map = self.load()?;
        match map.get(key) {
            Some(value) => Ok(Some(serde_json::from_value(value.clone())?)),
            None => Ok(None),
        }
    }

    /// Removes `key` if present.
    pub fn remove(&self, key: &str) -> Result<(), StorageError> {
        let mut map = self.load()?;
        if map.remove(key).is_some() {
            self.save(&map)?;
        }
        Ok(())
    }

    /// Saves the app state captured when it was backgrounded, replacing any earlier snapshot.
    pub fn save_snapshot(&self, snapshot: &StateSnapshot) -> Result<(), StorageError> {
        Ok(self.disk.replace(&self.snapshot_path(), &snapshot.to_bytes())?)
    }

    /// Reads the snapshot saved by [`Self::save_snapshot`], or `None` when there is none.
    pub fn load_snapshot(&self) -> Result<Option<StateSnapshot>, StorageError> {
        match self.disk.read(&self.snapshot_path()) {
            Ok(bytes) => Ok(Some(StateSnapshot::from_bytes(&bytes)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(StorageError::Io(e)),
        }
    }

    fn snapshot_path(&self) -> PathBuf {
        self.root.join("scion-state.snapshot")
    }

    /// Returns `true` when `key` is present.
    pub fn contains(&self, key: &str) -> bool {
        self.load().map(|m| m.contains_key(key)).unwrap_or(false)
    }
}

/// Returns the app-wide typed key-value store rooted at the default app data directory.
pub fn kv() -> KvStore {
    kv_at(default_app_data_dir())
}

/// Returns a key-value store rooted at an explicit directory (for tests and scoped stores).
pub fn kv_at(root: impl Into<PathBuf>) -> KvStore {
    KvStore::on(disk::installed(), root)
}

/// Opens (creating if needed) a versioned WAL SQLite database `name` under the app data directory,
/// applying any `migrations` not yet applied (tracked via `PRAGMA user_version`).
///
/// Each entry in `migrations` is a SQL batch; migration `i` runs exactly once, bumping
/// `user_version` to `i + 1`.
#[cfg(feature = "sqlite")]
pub fn open_db(name: &str, migrations: &[&str]) -> Result<rusqlite::Connection, StorageError> {
    let dir = default_app_data_dir();
    std::fs::create_dir_all(&dir)?;
    let conn = rusqlite::Connection::open(dir.join(format!("{name}.db")))
        .map_err(StorageError::Sqlite)?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(StorageError::Sqlite)?;
    let current: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(StorageError::Sqlite)?;
    for (index, migration) in migrations.iter().enumerate() {
        if (index as i64) < current {
            continue;
        }
        conn.execute_batch(migration).map_err(StorageError::Sqlite)?;
        conn.pragma_update(None, "user_version", (index as i64) + 1)
            .map_err(StorageError::Sqlite)?;
    }
    Ok(conn)
}

/// Resolves a path under the default app data directory (exposed for diagnostics/tests).
pub fn app_data_path(relative: impl AsRef<Path>) -> PathBuf {
    default_app_data_dir().join(relative)
}
