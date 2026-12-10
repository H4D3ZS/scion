//! Application lifecycle events and the state snapshot persisted when the app is backgrounded.

use std::collections::BTreeMap;
use std::fmt;

/// Application lifecycle transition delivered by the platform host.
///
/// iOS maps `sceneDidBecomeActive` / `sceneWillResignActive` / `sceneDidEnterBackground` and the
/// memory-warning notification; Android maps `onResume` / `onPause` / `onStop` and `onTrimMemory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LifecycleEvent {
    /// Visible and receiving input.
    Foreground,
    /// Visible but not receiving input, such as under a system dialog.
    Inactive,
    /// No longer visible. The OS may terminate the process without another callback.
    Background,
    /// The OS asked the app to release memory.
    LowMemory,
}

impl LifecycleEvent {
    /// Number that stands for this event between Rust, Java and wasm guests.
    pub const fn code(self) -> u32 {
        match self {
            Self::Foreground => 0,
            Self::Inactive => 1,
            Self::Background => 2,
            Self::LowMemory => 3,
        }
    }

    /// The event that `code` stands for.
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Foreground),
            1 => Some(Self::Inactive),
            2 => Some(Self::Background),
            3 => Some(Self::LowMemory),
            _ => None,
        }
    }
}

const MAGIC: [u8; 4] = *b"SCSS";
const FORMAT_VERSION: u32 = 1;

/// Encoded state of every store registered with [`crate::Runtime::persist_store`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StateSnapshot {
    entries: BTreeMap<String, String>,
}

/// Why [`StateSnapshot::from_bytes`] rejected its input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    /// Not a snapshot.
    InvalidMagic,
    /// Written by an incompatible framework version.
    UnsupportedVersion(u32),
    /// Cut short, or followed by unexpected bytes.
    InvalidLength,
    /// Contents do not match the stored checksum.
    ChecksumMismatch,
    /// A key or value is not UTF-8.
    InvalidUtf8,
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => write!(f, "not a Scion state snapshot"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported state snapshot version {v}"),
            Self::InvalidLength => write!(f, "state snapshot has an invalid length"),
            Self::ChecksumMismatch => write!(f, "state snapshot is corrupt"),
            Self::InvalidUtf8 => write!(f, "state snapshot contains invalid UTF-8"),
        }
    }
}

impl std::error::Error for SnapshotError {}

impl StateSnapshot {
    /// Creates an empty snapshot.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores the encoded `state` under `key`.
    pub fn insert(&mut self, key: impl Into<String>, state: impl Into<String>) {
        self.entries.insert(key.into(), state.into());
    }

    /// Returns the encoded state stored under `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /// Every `(key, encoded state)` pair, in key order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Number of stored states.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when nothing is stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Serializes the snapshot with a trailing checksum.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for field in self.entries.iter().flat_map(|(key, value)| [key, value]) {
            out.extend_from_slice(&(field.len() as u32).to_le_bytes());
            out.extend_from_slice(field.as_bytes());
        }
        let checksum = fnv1a(&out);
        out.extend_from_slice(&checksum.to_le_bytes());
        out
    }

    /// Reads a snapshot written by [`Self::to_bytes`]. The bytes come from disk, so every length
    /// is checked before use.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let mut reader = Reader(bytes);
        if reader.take(MAGIC.len()).ok() != Some(MAGIC.as_slice()) {
            return Err(SnapshotError::InvalidMagic);
        }
        let version = reader.u32()?;
        if version != FORMAT_VERSION {
            return Err(SnapshotError::UnsupportedVersion(version));
        }
        let Some((body, checksum)) = bytes.split_last_chunk::<8>() else {
            return Err(SnapshotError::InvalidLength);
        };
        if fnv1a(body) != u64::from_le_bytes(*checksum) {
            return Err(SnapshotError::ChecksumMismatch);
        }

        let count = reader.u32()?;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let key = reader.string()?;
            let value = reader.string()?;
            entries.insert(key, value);
        }
        if reader.0.len() != checksum.len() {
            return Err(SnapshotError::InvalidLength);
        }
        Ok(Self { entries })
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], SnapshotError> {
        let (head, tail) = self
            .0
            .split_at_checked(len)
            .ok_or(SnapshotError::InvalidLength)?;
        self.0 = tail;
        Ok(head)
    }

    fn u32(&mut self) -> Result<u32, SnapshotError> {
        let (head, tail) = self
            .0
            .split_first_chunk::<4>()
            .ok_or(SnapshotError::InvalidLength)?;
        self.0 = tail;
        Ok(u32::from_le_bytes(*head))
    }

    fn string(&mut self) -> Result<String, SnapshotError> {
        let len = self.u32()? as usize;
        let raw = self.take(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| SnapshotError::InvalidUtf8)
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
