//! One saved document, and every way reading or writing it can go.
//!
//! [`KvStore`] already replaces its file in one step, so a write that dies half way leaves the last
//! good save. What it cannot know is what an app should do about a save it cannot read. That is
//! decided here, and the rule is: **what is on the disk is never written over until it has been read,
//! or a copy of it has been put beside it.**

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::disk::{self, Disk};
use super::{FILE, KvStore, StorageError};

/// How many copies of unreadable saves are kept. See [`thin_out`] for which.
const COPIES: usize = 3;

/// What was found on the disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loaded<T> {
    /// Nothing has ever been saved: a first launch.
    Missing,
    /// The document.
    Found(T),
    /// Something has been saved and this version cannot read it. It has not been harmed; the
    /// fault says where it is and whether anything may be saved now.
    Unusable(StorageFault),
}

/// What went wrong, in the terms of what the reader can do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageFault {
    /// The save was damaged, or was from another version. It was copied to `kept_at` first, and
    /// saving works.
    SetAside {
        /// Where the original is.
        kept_at: PathBuf,
        /// Why it could not be read.
        reason: String,
    },
    /// The save could not be opened, or could not be copied. It is where it was, and nothing is
    /// saved until the next launch, because saving would destroy it.
    Locked {
        /// What stood in the way.
        reason: String,
    },
    /// Something else has saved this document since it was read here: another window, or an extension of the app.
    /// Saving would undo that without a word, so nothing is saved until it is read again.
    ChangedElsewhere,
    /// The last change is in memory and not on the disk. The next save tries again.
    NotSaved {
        /// What the disk said.
        reason: String,
    },
    /// Everything was to be erased, and a copy of an unreadable save is still there.
    NotErased {
        /// What the disk said.
        reason: String,
    },
}

impl StorageFault {
    /// One line of headline.
    #[must_use]
    pub const fn title(&self) -> &'static str {
        match self {
            Self::SetAside { .. } => "Your saved data could not be read",
            Self::Locked { .. } => "Changes are not being saved",
            Self::ChangedElsewhere => "This was changed in another place",
            Self::NotSaved { .. } => "Your last change is not saved",
            Self::NotErased { .. } => "An old copy could not be deleted",
        }
    }
}

impl std::fmt::Display for StorageFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SetAside { kept_at, .. } => {
                let name = kept_at.file_name().unwrap_or_default().to_string_lossy();
                write!(f, "This is a fresh start. Nothing was deleted: the original is kept as {name}.")
            }
            Self::Locked { reason } => write!(
                f,
                "What was saved before is safe but could not be opened. Free some space, then close and reopen the app. ({reason})"
            ),
            Self::ChangedElsewhere => {
                write!(f, "Your last change is not saved. Close and reopen the app to go on from the newer one.")
            }
            Self::NotSaved { reason } => {
                write!(f, "Free some space on this device. The next change you make tries again. ({reason})")
            }
            Self::NotErased { reason } => {
                write!(f, "A copy of what was saved before is still on this device. Start over again to delete it. ({reason})")
            }
        }
    }
}

impl std::error::Error for StorageFault {}

/// What a write is allowed to do, which depends on how the read went.
enum Access {
    /// Replace the document.
    Open,
    /// The file itself is not readable as a whole, and has been copied: replace all of it.
    StartOver,
    /// Nothing: the only copy of something is in the way.
    Locked(StorageFault),
}

/// One document of an app, kept so that no save is lost without a word.
///
/// Use it for what a person would miss: a ledger, a journal, a trip. [`kv`](super::kv) is enough for a
/// setting, which can be asked for again. Both keep their keys in the same file.
///
/// ```no_run
/// use scion_platform::storage::{Loaded, SaveFile, app_data_path};
///
/// let file = SaveFile::new(app_data_path(""), "notes", "notes.version", 1);
/// let notes: Vec<String> = match file.load() {
///     Loaded::Found(notes) => notes,
///     Loaded::Missing => vec!["Welcome".into()],
///     // Kept, not deleted. Say so, and start empty instead of with the welcome.
///     Loaded::Unusable(fault) => {
///         eprintln!("{}: {fault}", fault.title());
///         Vec::new()
///     }
/// };
/// if let Err(fault) = file.save(&notes) {
///     eprintln!("{}: {fault}", fault.title());
/// }
/// ```
pub struct SaveFile {
    disk: Arc<dyn Disk>,
    dir: PathBuf,
    kv: KvStore,
    key: &'static str,
    version_key: &'static str,
    version: u32,
    upgrade: Option<fn(u32, Value) -> Option<Value>>,
    access: RefCell<Access>,
    /// Stands for the document as this handle saw it last. `None` before it has read or written one.
    seen: Cell<Option<u64>>,
}

impl SaveFile {
    /// The document under `key` in `dir`, whose shape is numbered `version` under `version_key`.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>, key: &'static str, version_key: &'static str, version: u32) -> Self {
        Self::on(disk::installed(), dir, key, version_key, version)
    }

    /// [`Self::new`] on a disk of your own, for a test or another host.
    #[must_use]
    pub fn on(
        disk: Arc<dyn Disk>,
        dir: impl Into<PathBuf>,
        key: &'static str,
        version_key: &'static str,
        version: u32,
    ) -> Self {
        let dir = dir.into();
        Self {
            kv: KvStore::on(Arc::clone(&disk), dir.clone()),
            disk,
            dir,
            key,
            version_key,
            version,
            upgrade: None,
            access: RefCell::new(Access::Open),
            seen: Cell::new(None),
        }
    }

    /// Says how a document of an earlier version of the app becomes one of this version, a version at a time:
    /// `step` gets the number of the version and the document as it was, and answers with the document as the next
    /// version has it. Without this, and where it answers `None`, an earlier document is set aside. One of a later
    /// version always is.
    ///
    /// The disk has the earlier one until the next [`Self::save`], which replaces it in one write. A field that is
    /// new needs no version: give it `#[serde(default)]`.
    ///
    /// ```no_run
    /// use scion_platform::storage::{SaveFile, app_data_path};
    /// use serde_json::json;
    ///
    /// let file = SaveFile::new(app_data_path(""), "trips", "trips.version", 3).upgrade(|from, mut saved| {
    ///     match from {
    ///         // 1 had one name; 2 has a list of travellers.
    ///         1 => {
    ///             let trip = saved.as_object_mut()?; // `saved["name"] = ..` panics on another shape, at every start
    ///             let traveller = trip.remove("traveller")?;
    ///             trip.insert("travellers".into(), json!([traveller]));
    ///         }
    ///         // 2 counted money in units; 3 counts in hundredths.
    ///         2 => {
    ///             let budget = saved.get("budget")?.as_i64()? * 100;
    ///             saved.as_object_mut()?.insert("budget".into(), json!(budget));
    ///         }
    ///         _ => return None,
    ///     }
    ///     Some(saved)
    /// });
    /// # let _ = file;
    /// ```
    #[must_use]
    pub fn upgrade(mut self, step: fn(u32, Value) -> Option<Value>) -> Self {
        self.upgrade = Some(step);
        self
    }

    /// Reads the document. One that cannot be read is copied beside itself before this returns.
    pub fn load<T: DeserializeOwned>(&self) -> Loaded<T> {
        // A setting that is written on another thread meanwhile is not copied half.
        let file = self.kv.lock();
        let _turn = file.lock().unwrap_or_else(PoisonError::into_inner);
        // Read once, so that what is judged, what is given back and what a save is compared with are the same.
        let mut map = match self.kv.load() {
            Ok(map) => map,
            Err(StorageError::Serde(e)) => return self.set_aside(&e.to_string(), Access::StartOver),
            Err(e) => return self.lock(&e.to_string()),
        };
        self.seen.set(Some(fingerprint(map.get(self.key))));
        let Some(document) = map.remove(self.key) else { return Loaded::Missing };
        // Before 2026-12-31 the document was written before its version. A save that died in between has only the
        // first, and is judged by whether it can be read.
        let found = match map.remove(self.version_key).map_or(Ok(self.version), serde_json::from_value) {
            Ok(found) => found,
            Err(e) => return self.set_aside(&e.to_string(), Access::Open),
        };
        let written_by = || format!("it was written by version {found} of the format");
        let document = if found == self.version {
            document
        } else {
            match self.upgraded(found, document) {
                Some(document) => document,
                None => return self.set_aside(&written_by(), Access::Open),
            }
        };
        match serde_json::from_value(document) {
            Ok(document) => Loaded::Found(document),
            Err(e) if found == self.version => self.set_aside(&e.to_string(), Access::Open),
            Err(e) => self.set_aside(&format!("{}: {e}", written_by()), Access::Open),
        }
    }

    /// Writes the document, or says why it is not written.
    ///
    /// # Errors
    ///
    /// [`StorageFault::NotSaved`] when the disk refused, [`StorageFault::Locked`] when writing would destroy a save
    /// nobody has read, and [`StorageFault::ChangedElsewhere`] when another handle saved since this one read, or when this
    /// one has never read what is there. The disk holds what it held before. Read again, and save then.
    pub fn save<T: Serialize>(&self, document: &T) -> Result<(), StorageFault> {
        let start_over = match &*self.access.borrow() {
            Access::Locked(fault) => return Err(fault.clone()),
            Access::StartOver => true,
            Access::Open => false,
        };
        let not_saved = |e: StorageError| StorageFault::NotSaved { reason: e.to_string() };
        // First, and outside of the lock: what serializes it may read a setting.
        let document = serde_json::to_value(document).map_err(|e| not_saved(e.into()))?;
        let file = self.kv.lock();
        let _turn = file.lock().unwrap_or_else(PoisonError::into_inner);
        if start_over {
            let written = fingerprint(Some(&document));
            self.replace_file(document).map_err(not_saved)?;
            self.seen.set(Some(written));
        } else if !self.replace_document(document).map_err(not_saved)? {
            return Err(StorageFault::ChangedElsewhere);
        }
        self.access.replace(Access::Open);
        Ok(())
    }

    /// The document of version `from`, brought to this one step by step. `None` when it is from later, and when there is
    /// no way from there.
    fn upgraded(&self, from: u32, mut document: Value) -> Option<Value> {
        let step = self.upgrade.filter(|_| from < self.version)?;
        for version in from..self.version {
            document = step(version, document)?;
        }
        Some(document)
    }

    /// The document and its version in one write: a process that ended between two would leave a new document that
    /// says it is an old one, and the next start would upgrade it once more. `false`, with nothing written, when the
    /// document is no longer the one this handle saw.
    fn replace_document(&self, document: Value) -> Result<bool, StorageError> {
        let mut map = self.kv.load()?;
        // One that nobody has read is not the one this handle saw either.
        let nothing = fingerprint(None);
        if self.seen.get().unwrap_or(nothing) != fingerprint(map.get(self.key)) {
            return Ok(false);
        }
        let written = fingerprint(Some(&document));
        map.insert(self.key.to_owned(), document);
        map.insert(self.version_key.to_owned(), serde_json::to_value(self.version)?);
        self.kv.save(&map)?;
        self.seen.set(Some(written));
        Ok(true)
    }

    /// Replaces a file `scion::storage` will not touch because it cannot read it. The new one is
    /// finished in a directory of its own and moved over in one step, so there is never a moment
    /// with nothing there, which the next launch would take for a first one.
    fn replace_file(&self, document: Value) -> Result<(), StorageError> {
        let staging = self.dir.join(format!("{FILE}.fresh"));
        // One write with both, so that what an earlier attempt left there is replaced as well.
        let map = HashMap::from([
            (self.key.to_owned(), document),
            (self.version_key.to_owned(), serde_json::to_value(self.version)?),
        ]);
        KvStore::on(Arc::clone(&self.disk), staging.clone()).save(&map)?;
        self.disk.rename(&staging.join(FILE), &self.dir.join(FILE))?;
        let _ = self.disk.remove(&staging);
        Ok(())
    }

    /// Deletes the copies of saves that could not be read, for someone who erases everything. Call it once
    /// what replaces them is saved.
    ///
    /// # Errors
    ///
    /// [`StorageFault::NotErased`] if one is still there.
    pub fn erase_copies(&self) -> Result<(), StorageFault> {
        copies(&*self.disk, &self.dir)
            .and_then(|copies| copies.iter().try_for_each(|(_, copy)| self.disk.remove(copy)))
            .map_err(|e| StorageFault::NotErased { reason: e.to_string() })
    }

    fn set_aside<T>(&self, reason: &str, then: Access) -> Loaded<T> {
        match keep_a_copy(&*self.disk, &self.dir) {
            Ok(kept_at) => {
                self.access.replace(then);
                Loaded::Unusable(StorageFault::SetAside { kept_at, reason: reason.to_string() })
            }
            Err(e) => self.lock(&format!("{reason}; it could not be copied: {e}")),
        }
    }

    fn lock<T>(&self, reason: &str) -> Loaded<T> {
        let fault = StorageFault::Locked { reason: reason.to_string() };
        self.access.replace(Access::Locked(fault.clone()));
        Loaded::Unusable(fault)
    }
}

/// Stands for a document, or for none.
fn fingerprint(document: Option<&Value>) -> u64 {
    let mut hasher = DefaultHasher::new();
    document.map(Value::to_string).hash(&mut hasher);
    hasher.finish()
}

/// Copies the save in `dir` to a sibling named for the moment, never over an earlier copy.
fn keep_a_copy(disk: &dyn Disk, dir: &Path) -> io::Result<PathBuf> {
    let bytes = disk.read(&dir.join(FILE))?;
    let earlier = copies(disk, dir)?;
    // While the disk is full nothing replaces the original, and every launch comes here with it again.
    let same = |copy: &PathBuf| disk.read(copy).is_ok_and(|held| held == bytes);
    if let Some((_, copy)) = earlier.iter().find(|(_, copy)| same(copy)) {
        return Ok(copy.clone());
    }
    // Always after the copies there are, also when the clock was set back: they are kept by their order.
    let after = earlier.last().map_or(0, |(made, _)| made + 1);
    let mut attempt = after.max(now_ms());
    loop {
        let copy = dir.join(format!("{FILE}.{attempt}.corrupt"));
        // The original is about to be replaced, so the copy has to be on the disk first.
        match disk.create(&copy, &bytes) {
            Ok(()) => {
                thin_out(disk, dir);
                return Ok(copy);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => attempt += 1,
            Err(e) => return Err(e),
        }
    }
}

/// 0 in a browser, where asking the time is a panic. The copies are then numbered.
fn now_ms() -> u128 {
    if cfg!(target_family = "wasm") {
        return 0;
    }
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// The copies in `dir` and when they were made, oldest first.
fn copies(disk: &dyn Disk, dir: &Path) -> io::Result<Vec<(u128, PathBuf)>> {
    let made = |name: &str| {
        name.strip_prefix(FILE)?.strip_prefix('.')?.strip_suffix(".corrupt")?.parse::<u64>().ok().map(u128::from)
    };
    let mut found: Vec<_> =
        disk.list(dir)?.iter().filter_map(|name| Some((made(name)?, dir.join(name)))).collect();
    found.sort();
    Ok(found)
}

/// Leaves [`COPIES`] copies in `dir`: the first and the latest. When saves keep going bad, the first
/// copy is the one with what was there before the trouble began.
fn thin_out(disk: &dyn Disk, dir: &Path) {
    let copies = copies(disk, dir).unwrap_or_default();
    let extra = copies.len().saturating_sub(COPIES);
    for (_, copy) in copies.iter().skip(1).take(extra) {
        let _ = disk.remove(copy);
    }
}
