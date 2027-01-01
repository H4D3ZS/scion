//! Application lifecycle events, why the app was opened, and the state snapshot persisted when the
//! app is backgrounded.

use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};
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

/// Why the app was opened, or opened again while it was running.
///
/// It is not a [`LifecycleEvent`]: those carry nothing and a repeat of one is dropped, while an
/// opening carries where the user wants to go, and the second tap on the same link counts too.
///
/// Read [`crate::Runtime::launch_reason`] while the app is built, and register
/// [`crate::Runtime::on_launch`] for what opens it later. The link of a [`Self::Link`] or a
/// [`Self::Notification`] also goes to the router by itself, through the same gate as any deep link.
/// Everything in here comes from outside the app: treat it as input, not as an instruction. `{:?}` has no address and no
/// payload, which are the user's: this ends up in logs.
#[derive(Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LaunchReason {
    /// The user opened it from the launcher, or the system did not say why.
    #[default]
    User,
    /// A deep link or universal link.
    Link {
        /// The whole URL.
        url: String,
    },
    /// The user tapped a notification.
    Notification {
        /// The identifier it was posted with.
        id: String,
        /// The button that was tapped, or `None` for the notification itself.
        action: Option<String>,
        /// The `link` of its payload: where it leads.
        link: Option<String>,
        /// The payload as a JSON object.
        payload_json: String,
    },
    /// The system started the process to run a task of [`crate::background`], with no screen.
    BackgroundTask {
        /// The identifier the task was registered with.
        identifier: String,
    },
    /// The system brought a screen back that it had taken away to free memory.
    Restored,
}

impl std::fmt::Debug for LaunchReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hidden = |text: &str| format!("[{} bytes]", text.len());
        match self {
            Self::User => f.write_str("User"),
            Self::Restored => f.write_str("Restored"),
            Self::Link { url } => write!(f, "Link {{ url: {} }}", hidden(url)),
            Self::Notification { id, action, link, payload_json } => write!(
                f,
                "Notification {{ id: {id:?}, action: {action:?}, link: {}, payload_json: {} }}",
                link.as_deref().map_or_else(|| "None".to_owned(), hidden),
                hidden(payload_json)
            ),
            Self::BackgroundTask { identifier } => write!(f, "BackgroundTask {{ identifier: {identifier:?} }}"),
        }
    }
}

impl LaunchReason {
    /// The link the router is given, when there is one.
    #[must_use]
    pub fn link(&self) -> Option<&str> {
        match self {
            Self::Link { url } => Some(url.as_str()),
            Self::Notification { link, .. } => link.as_deref(),
            _ => None,
        }
        .filter(|link| !link.is_empty())
    }
}

/// Openings on their way from the platform to the runtime. A tap can arrive before there is a
/// runtime to tell, and the platform can report one tap twice (iOS hands it to the notification
/// delegate and to the scene), so a host leaves each here and takes them out once it can deliver.
#[derive(Debug, Default)]
pub struct Arrivals {
    waiting: VecDeque<LaunchReason>,
    claimed: VecDeque<String>,
    held: bool,
}

impl Arrivals {
    /// How many openings wait, and how many claims are remembered, before the oldest goes.
    pub const KEPT: usize = 16;

    /// Nothing has arrived.
    #[must_use]
    pub const fn new() -> Self {
        Self { waiting: VecDeque::new(), claimed: VecDeque::new(), held: false }
    }

    /// Leaves `reason` for the runtime. `claim` names this one tap where the platform has a name
    /// for it; a second arrival with the same claim is dropped and answers `false`.
    pub fn arrive(&mut self, reason: LaunchReason, claim: Option<&str>) -> bool {
        if let Some(claim) = claim {
            if self.claimed.iter().any(|seen| seen == claim) {
                return false;
            }
            keep(&mut self.claimed, claim.to_owned());
        }
        keep(&mut self.waiting, reason);
        true
    }

    /// The opening that waits longest: what the tree about to be built was opened for.
    #[must_use]
    pub fn first(&self) -> Option<&LaunchReason> {
        self.waiting.front()
    }

    /// While `held`, [`Self::take`] gives nothing: what waits is for a runtime that is still to be
    /// built, and the one it replaces must not have it.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// Takes every waiting opening, oldest first.
    pub fn take(&mut self) -> Vec<LaunchReason> {
        if self.held {
            return Vec::new();
        }
        self.waiting.drain(..).collect()
    }
}

fn keep<T>(queue: &mut VecDeque<T>, item: T) {
    if queue.len() == Arrivals::KEPT {
        queue.pop_front();
    }
    queue.push_back(item);
}

thread_local! {
    static REBUILD: Cell<bool> = const { Cell::new(false) };
}

/// Asks the platform host to run the app's root builder again on the next frame, in an empty runtime: a live
/// preset switch, a locale change, or a "reset demo" button. State the app wants to keep lives outside the
/// runtime.
pub fn request_rebuild() {
    REBUILD.with(|r| r.set(true));
}

/// Takes (and clears) a pending rebuild request. Called by platform hosts once per frame.
#[must_use]
pub fn take_rebuild_request() -> bool {
    REBUILD.with(|r| r.replace(false))
}

/// Whether a rebuild waits for the next frame. A platform host keeps asking for frames while it does.
#[must_use]
pub fn rebuild_requested() -> bool {
    REBUILD.with(Cell::get)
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
