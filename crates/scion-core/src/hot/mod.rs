//! Hot reload: keyed state snapshots, in-place view reconciliation and the `scion dev` wire
//! protocol. Compiled only into debug builds or with the `devtools` feature, so release binaries
//! carry none of it.
//!
//! - State never survives as raw Wasm linear memory. Every signal a runtime creates is keyed by
//!   `(component, hook index)`, where the component is the nearest user-tagged ancestor (or
//!   `"app"`), and its value is captured as text through a [`HotCodec`] chosen from its type.
//!   [`crate::Runtime::hot_snapshot`] writes a versioned [`HotSnapshot`];
//!   [`crate::Runtime::hot_restore`] puts matching values back after a fresh build and reports a
//!   concise warning (falling back to the build-time value) when a hook's type changed, its value
//!   no longer decodes, or it was removed.
//! - Navigation and other non-signal state rides along as named extras
//!   ([`crate::Runtime::register_hot_extra`]); `scion-router` registers its tab stacks.
//! - [`ViewMirror`] tracks what the native mounter shows, so a reloaded guest's first frame is
//!   reconciled into the minimal ops that patch the existing views in place ([`reconcile`]).
//! - [`protocol`] is the binary message format `scion dev` sends to the on-device `DevTools`
//!   server (port 9339): `HotReloadWasm`, `HotRestartWasm`, `HotPatchAssets`, build errors.

mod codec;
mod mirror;
pub mod protocol;

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

pub use codec::{HotCodec, codec_for, register_codec};
#[cfg(feature = "serde")]
pub use codec::register_serde;
pub use mirror::{ReconcileStats, ViewMirror, reconcile};

use crate::id::{NodeId, SignalId};
use crate::lifecycle::{SnapshotError, StateSnapshot};

/// Format version written into every [`HotSnapshot`]; a snapshot from another version is ignored.
pub const HOT_SNAPSHOT_VERSION: u32 = 1;

/// Component key for signals created outside any user-tagged container.
pub const APP_COMPONENT: &str = "app";

const SEP: char = '\u{1f}';

/// Stable identity of a signal across rebuilds: the nearest user-tagged ancestor (or
/// [`APP_COMPONENT`]) and the order the signal was created in within it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HotKey {
    /// Component key.
    pub component: String,
    /// Creation order within the component.
    pub index: u32,
}

impl std::fmt::Display for HotKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}#{}", self.component, self.index)
    }
}

/// A captured signal value.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HotValue {
    /// `std::any::type_name` of the value when it was captured.
    pub type_name: String,
    /// Codec text.
    pub value: String,
}

/// Versioned state captured before a hot reload and restored into the fresh build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HotSnapshot {
    /// [`HOT_SNAPSHOT_VERSION`] of the writer.
    pub version: u32,
    /// Signal values by key.
    pub signals: BTreeMap<HotKey, HotValue>,
    /// Named extras (router stacks, ...).
    pub extras: BTreeMap<String, String>,
}

impl HotSnapshot {
    /// An empty snapshot of the current version.
    #[must_use]
    pub fn new() -> Self {
        Self { version: HOT_SNAPSHOT_VERSION, ..Self::default() }
    }

    /// Serializes into the checksummed [`StateSnapshot`] container.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = StateSnapshot::new();
        out.insert("v", self.version.to_string());
        for (key, value) in &self.signals {
            out.insert(format!("s{SEP}{}{SEP}{}", key.component, key.index), format!("{}{SEP}{}", value.type_name, value.value));
        }
        for (name, value) in &self.extras {
            out.insert(format!("x{SEP}{name}"), value.clone());
        }
        out.to_bytes()
    }

    /// Reads [`Self::to_bytes`] output.
    ///
    /// # Errors
    /// When the container is corrupt or the snapshot version differs.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let raw = StateSnapshot::from_bytes(bytes)?;
        let version: u32 = raw.get("v").and_then(|v| v.parse().ok()).unwrap_or(0);
        if version != HOT_SNAPSHOT_VERSION {
            return Err(SnapshotError::UnsupportedVersion(version));
        }
        let mut snapshot = Self::new();
        for (key, value) in raw.entries() {
            let mut parts = key.split(SEP);
            match (parts.next(), parts.next(), parts.next()) {
                (Some("s"), Some(component), Some(index)) => {
                    let (Ok(index), Some((type_name, value))) = (index.parse(), value.split_once(SEP)) else { continue };
                    snapshot.signals.insert(
                        HotKey { component: component.to_string(), index },
                        HotValue { type_name: type_name.to_string(), value: value.to_string() },
                    );
                }
                (Some("x"), Some(name), None) => {
                    snapshot.extras.insert(name.to_string(), value.to_string());
                }
                _ => {}
            }
        }
        Ok(snapshot)
    }
}

/// What [`crate::Runtime::hot_restore`] put back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RehydrateReport {
    /// Signals restored to their pre-reload values.
    pub preserved: u32,
    /// Signals that kept their build-time value because their type changed or the saved value no
    /// longer decodes.
    pub defaulted: u32,
    /// Saved signals the new build has no hook for (removed hooks, unmounted content).
    pub unmatched: u32,
    /// Extras (router stacks, ...) restored.
    pub extras: u32,
    /// One concise line per problem.
    pub warnings: Vec<String>,
}

impl RehydrateReport {
    /// Serializes into the checksummed [`StateSnapshot`] container (guest to host).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = StateSnapshot::new();
        out.insert("p", self.preserved.to_string());
        out.insert("d", self.defaulted.to_string());
        out.insert("u", self.unmatched.to_string());
        out.insert("x", self.extras.to_string());
        for (i, w) in self.warnings.iter().enumerate() {
            out.insert(format!("w{i:04}"), w.clone());
        }
        out.to_bytes()
    }

    /// Reads [`Self::to_bytes`] output.
    ///
    /// # Errors
    /// When the container is corrupt.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let raw = StateSnapshot::from_bytes(bytes)?;
        let num = |k: &str| raw.get(k).and_then(|v| v.parse().ok()).unwrap_or(0);
        Ok(Self {
            preserved: num("p"),
            defaulted: num("d"),
            unmatched: num("u"),
            extras: num("x"),
            warnings: raw.entries().filter(|(k, _)| k.starts_with('w')).map(|(_, v)| v.to_string()).collect(),
        })
    }
}

/// Encodes a named extra for [`crate::Runtime::register_hot_extra`].
pub type ExtraEncode = Rc<dyn Fn() -> Option<String>>;
/// Restores a named extra into the fresh runtime; `Err` carries a concise warning.
pub type ExtraRestore = Rc<dyn Fn(&mut crate::Runtime, &str) -> Result<(), String>>;

/// A planned restore write: the signal, its decoded value, and its key for warnings.
pub(crate) type RestoreWrite = (SignalId, Box<dyn std::any::Any>, HotKey);

struct HotSlot {
    /// Container the signal was created under; its component key is resolved when a snapshot is
    /// taken or restored, because a container's tag is set after its children are built.
    scope: Option<NodeId>,
    signal: SignalId,
    type_name: &'static str,
    codec: Option<HotCodec>,
}

/// Per-runtime record of keyed signals and extras.
#[derive(Default)]
pub(crate) struct HotRegistry {
    slots: Vec<HotSlot>,
    extras: Vec<(String, ExtraEncode, ExtraRestore)>,
}

impl HotRegistry {
    pub(crate) fn track<T: 'static>(&mut self, scope: Option<NodeId>, signal: SignalId) {
        self.slots.push(HotSlot { scope, signal, type_name: std::any::type_name::<T>(), codec: codec_for::<T>() });
    }

    /// Drops the slots of `signals`, which are disposed.
    pub(crate) fn forget(&mut self, signals: &[SignalId]) {
        // For every row that is kept there is nothing to forget, and a long list has many.
        if signals.is_empty() {
            return;
        }
        self.slots.retain(|slot| !signals.contains(&slot.signal));
    }

    pub(crate) fn register_extra(&mut self, name: String, encode: ExtraEncode, restore: ExtraRestore) {
        self.extras.retain(|(n, _, _)| *n != name);
        self.extras.push((name, encode, restore));
    }

    /// Each live slot with its key: the component `component_of` resolves for its scope (`None`
    /// skips a slot whose container is gone) and its creation order within that component.
    fn keyed(&self, component_of: &dyn Fn(Option<NodeId>) -> Option<String>) -> Vec<(&HotSlot, HotKey)> {
        let mut counters: HashMap<String, u32> = HashMap::new();
        let mut out = Vec::with_capacity(self.slots.len());
        for slot in &self.slots {
            let Some(component) = component_of(slot.scope) else { continue };
            let counter = counters.entry(component.clone()).or_insert(0);
            out.push((slot, HotKey { component, index: *counter }));
            *counter += 1;
        }
        out
    }

    pub(crate) fn snapshot(
        &self,
        component_of: &dyn Fn(Option<NodeId>) -> Option<String>,
        value_of: impl Fn(SignalId, &HotCodec) -> Option<String>,
    ) -> HotSnapshot {
        let mut snapshot = HotSnapshot::new();
        for (slot, key) in self.keyed(component_of) {
            let Some(codec) = slot.codec.as_ref() else { continue };
            if let Some(value) = value_of(slot.signal, codec) {
                snapshot.signals.insert(key, HotValue { type_name: slot.type_name.to_string(), value });
            }
        }
        for (name, encode, _) in &self.extras {
            if let Some(value) = encode() {
                snapshot.extras.insert(name.clone(), value);
            }
        }
        snapshot
    }

    /// The values to put back, in creation order, plus the report so far.
    pub(crate) fn plan_restore(
        &self,
        snapshot: &HotSnapshot,
        component_of: &dyn Fn(Option<NodeId>) -> Option<String>,
    ) -> (Vec<RestoreWrite>, RehydrateReport) {
        let mut report = RehydrateReport::default();
        let mut writes = Vec::new();
        let mut matched = 0usize;
        for (slot, key) in self.keyed(component_of) {
            let Some(saved) = snapshot.signals.get(&key) else { continue };
            matched += 1;
            if saved.type_name != slot.type_name {
                report.defaulted += 1;
                report.warnings.push(format!(
                    "{key}: type changed {} -> {}; using its initial value",
                    short_type(&saved.type_name), short_type(slot.type_name)
                ));
                continue;
            }
            match slot.codec.as_ref().and_then(|c| c.decode(&saved.value)) {
                Some(value) => writes.push((slot.signal, value, key)),
                None => {
                    report.defaulted += 1;
                    report.warnings.push(format!(
                        "{key}: saved {} no longer decodes (renamed field?); using its initial value",
                        short_type(slot.type_name)
                    ));
                }
            }
        }
        report.unmatched = u32::try_from(snapshot.signals.len().saturating_sub(matched)).unwrap_or(u32::MAX);
        if report.unmatched > 0 {
            report.warnings.push(format!(
                "{} saved state slot(s) have no hook in this build (removed hooks or unmounted content)",
                report.unmatched
            ));
        }
        (writes, report)
    }

    pub(crate) fn extras(&self) -> Vec<(String, ExtraRestore)> {
        self.extras.iter().map(|(n, _, r)| (n.clone(), Rc::clone(r))).collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }
}

/// `alloc::string::String` -> `String`, `core::option::Option<i32>` -> `Option<i32>`.
fn short_type(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut segment = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == ':' {
            segment.push(ch);
        } else {
            out.push_str(segment.rsplit("::").next().unwrap_or(""));
            segment.clear();
            out.push(ch);
        }
    }
    out.push_str(segment.rsplit("::").next().unwrap_or(""));
    out
}

thread_local! {
    static TOKENS: std::cell::RefCell<BTreeMap<String, String>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

/// Replaces the live design-token overrides (`scion dev` `HotPatchAssets`). Theme constructors in
/// `scion-ui` apply them, so the next rebuild picks them up.
pub fn set_token_overrides(tokens: impl IntoIterator<Item = (String, String)>) {
    TOKENS.with(|t| *t.borrow_mut() = tokens.into_iter().collect());
}

/// The live override for design token `name`, if any.
#[must_use]
pub fn token_override(name: &str) -> Option<String> {
    TOKENS.with(|t| t.borrow().get(name).cloned())
}

/// Every live design-token override.
#[must_use]
pub fn token_overrides() -> Vec<(String, String)> {
    TOKENS.with(|t| t.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_round_trips_through_bytes() {
        let mut snap = HotSnapshot::new();
        snap.signals.insert(HotKey { component: "app".into(), index: 0 }, HotValue { type_name: "i32".into(), value: "7".into() });
        snap.signals.insert(HotKey { component: "cart".into(), index: 3 }, HotValue { type_name: "alloc::string::String".into(), value: "a\u{1f}b".into() });
        snap.extras.insert("router".into(), "x".into());
        assert_eq!(HotSnapshot::from_bytes(&snap.to_bytes()).unwrap(), snap);
    }

    #[test]
    fn other_snapshot_versions_are_rejected() {
        let mut raw = StateSnapshot::new();
        raw.insert("v", "99");
        assert_eq!(HotSnapshot::from_bytes(&raw.to_bytes()), Err(SnapshotError::UnsupportedVersion(99)));
    }

    #[test]
    fn report_round_trips_through_bytes() {
        let report = RehydrateReport { preserved: 4, defaulted: 1, unmatched: 2, extras: 1, warnings: vec!["a".into(), "b".into()] };
        assert_eq!(RehydrateReport::from_bytes(&report.to_bytes()).unwrap(), report);
    }

    #[test]
    fn type_names_are_shortened() {
        assert_eq!(short_type("core::option::Option<alloc::string::String>"), "Option<String>");
        assert_eq!(short_type("i32"), "i32");
    }
}
