//! What a device remembers about patches: the versions it has seen and the latest time.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::OtaError;
use crate::crypto::{PatchManifest, sha256_hex};
use crate::disk::write_atomic;

/// Stored twice, each time as JSON on one line and the SHA-256 of that line on the next.
///
/// The digest finds damage, which could otherwise read as a lower version. It is no defence against
/// someone who can write the app's private storage.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct State {
    /// Counts the saves, to tell which copy is newer.
    revision: u64,
    /// The highest version accepted on each channel from each signing key, by key id. Kept apart so
    /// that revoking a key takes back what it did, and a staging build does not block production.
    pub highest: BTreeMap<String, BTreeMap<String, Seen>>,
    /// SHA-256 of each patch that failed to start.
    pub bad: BTreeSet<String>,
    /// The highest version of the native app.
    pub native_version: Option<String>,
    /// The latest time the clock has shown, in Unix seconds.
    pub latest_time: u64,
}

/// A patch that passed every check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Seen {
    pub version: String,
    pub sha256: String,
}

impl State {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("ota_state.lock")
    }

    fn paths(dir: &Path) -> [PathBuf; 2] {
        [Self::path(dir), dir.join("ota_state_copy.lock")]
    }

    /// Reads the state of a device. No file is a fresh install. If no copy is intact that is an
    /// error, because the versions it held keep older patches out.
    pub fn load(dir: &Path) -> Result<Self, OtaError> {
        let copies = Self::paths(dir).map(|path| Self::read(&path));
        let newest = copies.iter().flatten().flatten().max_by_key(|state| state.revision);
        if let Some(state) = newest {
            return Ok(state.clone());
        }
        copies.into_iter().collect::<Result<Vec<_>, _>>().map(|_| Self::default())
    }

    fn read(path: &Path) -> Result<Option<Self>, OtaError> {
        let raw = match fs::read(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(OtaError::Io(format!("failed reading {}: {e}", path.display()))),
        };
        std::str::from_utf8(&raw)
            .ok()
            .and_then(|raw| raw.strip_suffix('\n')?.split_once('\n'))
            .filter(|(json, digest)| sha256_hex(json.as_bytes()) == *digest)
            .and_then(|(json, _)| serde_json::from_str(json).ok())
            .map(Some)
            .ok_or_else(|| OtaError::Io(format!("{} is damaged", path.display())))
    }

    pub fn save(&mut self, dir: &Path) -> Result<(), OtaError> {
        self.revision += 1;
        let json = serde_json::to_string(self)
            .map_err(|e| OtaError::Io(format!("failed serializing the OTA state: {e}")))?;
        let digest = sha256_hex(json.as_bytes());
        let contents = format!("{json}\n{digest}\n");
        Self::paths(dir).iter().try_for_each(|path| write_atomic(path, contents.as_bytes()))
    }

    /// Remembers `manifest`, which was checked against this state, as the highest of its channel
    /// and key.
    pub fn record(mut self, dir: &Path, manifest: &PatchManifest) -> Result<(), OtaError> {
        let seen = Seen {
            version: manifest.version.clone(),
            sha256: manifest.sha256.clone(),
        };
        let channel = self.highest.entry(manifest.channel.clone()).or_default();
        if channel.get(&manifest.key_id) == Some(&seen) {
            return Ok(());
        }
        channel.insert(manifest.key_id.clone(), seen);
        self.save(dir)
    }
}
