//! Batteries-included persistent storage: a typed key-value store (`storage::kv()`), one document
//! that is never lost without a word ([`SaveFile`]), changes that wait for a server ([`sync`]) and an
//! optional versioned WAL SQLite helper (`storage::open_db`, behind the `sqlite` feature).
//!
//! The key-value store serializes values as JSON into a single atomically-rewritten map file under
//! the app data directory. It is 100% Safe Rust and host-testable via [`kv_at`]. In a browser the page
//! keeps the file ([`disk`]).

#[cfg(any(feature = "sqlite", feature = "sdk-sqlite"))]
use std::collections::BTreeSet;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub mod disk;
#[doc(hidden)]
pub mod person;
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
    /// SQLite error (only with the `sqlite` feature).
    #[cfg(feature = "sqlite")]
    Sqlite(rusqlite::Error),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageError::Io(e) => write!(f, "storage io error: {e}"),
            StorageError::Serde(e) => write!(f, "storage serde error: {e}"),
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

    /// Everything that reads this file and writes it again does it under this lock: two threads that did it side by side
    /// would each write what they had read, and the one that is done first would be gone though it was told that it is
    /// saved.
    fn lock(&self) -> Arc<Mutex<()>> {
        static FILES: Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
        let path = self.map_path();
        let path = std::path::absolute(&path).unwrap_or(path);
        let mut files = FILES.lock().unwrap_or_else(PoisonError::into_inner);
        // Only the ones somebody holds.
        files.retain(|_, lock| Arc::strong_count(lock) > 1);
        Arc::clone(files.entry(path).or_default())
    }

    fn save(&self, map: &HashMap<String, serde_json::Value>) -> Result<(), StorageError> {
        Ok(self.disk.replace(&self.map_path(), &serde_json::to_vec(map)?)?)
    }

    /// Stores `value` under `key`, serialized as JSON.
    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<(), StorageError> {
        // The value first: what serializes it may use this store.
        let value = serde_json::to_value(value)?;
        let file = self.lock();
        let _turn = file.lock().unwrap_or_else(PoisonError::into_inner);
        let mut map = self.load()?;
        map.insert(key.to_string(), value);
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
        let file = self.lock();
        let _turn = file.lock().unwrap_or_else(PoisonError::into_inner);
        let mut map = self.load()?;
        if map.remove(key).is_some() {
            self.save(&map)?;
        }
        Ok(())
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
/// Each entry in `migrations` is a SQL batch without a transaction of its own; migration `i` runs exactly once,
/// bumping `user_version` to `i + 1` in the same transaction. A database of a later version of the app is refused.
#[cfg(feature = "sqlite")]
pub fn open_db(name: &str, migrations: &[&str]) -> Result<rusqlite::Connection, StorageError> {
    let dir = default_app_data_dir();
    std::fs::create_dir_all(&dir)?;
    let conn = rusqlite::Connection::open(dir.join(format!("{name}.db")))
        .map_err(StorageError::Sqlite)?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(StorageError::Sqlite)?;
    migrate(&conn, migrations).map_err(StorageError::Sqlite)?;
    Ok(conn)
}

/// A row that points to nothing: its table, its number, and the table and the key it points with.
#[cfg(any(feature = "sqlite", feature = "sdk-sqlite"))]
type PointsToNothing = (String, Option<i64>, String, i64);

/// Brings `conn` to version `migrations.len()`, each step whole or not at all: a process can end between a step and
/// the note that it was made, and `ALTER TABLE` cannot be made twice.
///
/// Foreign keys are not enforced while a step runs, as SQLite says to do when a table is made anew: dropping the old one
/// would delete every row that points to it. They cannot be switched inside of a transaction, so a step that says
/// `PRAGMA foreign_keys=OFF` itself changes nothing. A step that leaves rows pointing to nothing fails.
#[cfg(any(feature = "sqlite", feature = "sdk-sqlite"))]
pub(crate) fn migrate(conn: &rusqlite::Connection, migrations: &[&str]) -> rusqlite::Result<()> {
    let refuse = |why: String| Err(rusqlite::Error::ToSqlConversionFailure(why.into()));
    let number_of = |pragma: &str| conn.query_row(pragma, [], |row| row.get::<_, i64>(0));
    let found = number_of("PRAGMA user_version")?;
    let made = usize::try_from(found).unwrap_or_default();
    if made > migrations.len() {
        return refuse(format!("the database is of version {found}, and this app knows {}", migrations.len()));
    }
    if made == migrations.len() {
        return Ok(());
    }
    let enforced = number_of("PRAGMA foreign_keys")? != 0;
    conn.pragma_update(None, "foreign_keys", false)?;
    let lost = || -> rusqlite::Result<BTreeSet<PointsToNothing>> {
        let mut check = conn.prepare("PRAGMA foreign_key_check")?;
        let rows = check.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
        rows.collect()
    };
    let is_there = |table: &str| {
        conn.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |row| row.get::<_, i64>(0))
            .map(|tables| tables > 0)
    };
    let steps = || {
        for (number, migration) in (found.max(0) + 1..).zip(migrations.iter().skip(made)) {
            let step = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            // Another process, such as an extension of the app, may have come first.
            if number_of("PRAGMA user_version")? < number {
                let before = lost()?;
                step.execute_batch(migration)?;
                let new = lost()?.difference(&before).count();
                // One that was wrong before and is in a table with another name now is no new one.
                let mut renamed = 0;
                for (table, ..) in &before {
                    renamed += usize::from(!is_there(table)?);
                }
                if new > renamed {
                    return refuse(format!("step {number} leaves {new} rows that point to nothing"));
                }
                step.pragma_update(None, "user_version", number)?;
            }
            step.commit()?;
        }
        Ok(())
    };
    let outcome = steps();
    // Whatever came of it, the app goes on with the keys as they were.
    conn.pragma_update(None, "foreign_keys", enforced)?;
    outcome
}

/// Resolves a path under the default app data directory (exposed for diagnostics/tests).
pub fn app_data_path(relative: impl AsRef<Path>) -> PathBuf {
    default_app_data_dir().join(relative)
}
