//! Generational 64-bit identifiers for UI nodes, reactive signals, timers, and event handlers.

use slotmap::{Key, KeyData};

slotmap::new_key_type! {
    /// 64-bit generational identifier for a [`crate::UiNode`] in the flat arena.
    ///
    /// Generational indices prevent use-after-free bugs across FFI boundaries
    /// (iOS `objc2` view registries, Android packed-array JNI, and `scion mcp`).
    pub struct NodeId;

    /// 64-bit generational identifier for a reactive signal stored in the runtime.
    pub struct SignalId;

    /// 64-bit generational identifier for a BLoC [`crate::Store`] registered in the runtime.
    pub struct StoreId;
}

/// Unique identifier for a scheduled timer on [`crate::VirtualClock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TimerId(pub u64);

/// Unique identifier for a registered native event callback.
pub type HandlerId = u64;

/// Converts a [`NodeId`] into a raw 64-bit FFI representation.
#[inline]
pub fn node_id_to_u64(id: NodeId) -> u64 {
    id.data().as_ffi()
}

/// Reconstructs a [`NodeId`] from its raw 64-bit FFI representation.
#[inline]
pub fn node_id_from_u64(raw: u64) -> NodeId {
    NodeId::from(KeyData::from_ffi(raw))
}

/// Splits a [`NodeId`] into `(high, low)` 32-bit signed integers for Android's
/// packed-array JNI opcode buffer.
#[inline]
pub fn node_id_to_i32_pair(id: NodeId) -> (i32, i32) {
    let raw = node_id_to_u64(id);
    let high = (raw >> 32) as u32 as i32;
    let low = (raw & 0xFFFF_FFFF) as u32 as i32;
    (high, low)
}

/// Reconstructs a [`NodeId`] from `(high, low)` 32-bit signed integers received over JNI.
#[inline]
pub fn node_id_from_i32_pair(high: i32, low: i32) -> NodeId {
    let raw = ((high as u32 as u64) << 32) | (low as u32 as u64);
    node_id_from_u64(raw)
}

/// Converts a [`SignalId`] into a raw 64-bit FFI representation.
#[inline]
pub fn signal_id_to_u64(id: SignalId) -> u64 {
    id.data().as_ffi()
}

/// Reconstructs a [`SignalId`] from its raw 64-bit FFI representation.
#[inline]
pub fn signal_id_from_u64(raw: u64) -> SignalId {
    SignalId::from(KeyData::from_ffi(raw))
}

/// Converts a [`StoreId`] into a raw 64-bit FFI representation.
#[inline]
pub fn store_id_to_u64(id: StoreId) -> u64 {
    id.data().as_ffi()
}

/// Reconstructs a [`StoreId`] from its raw 64-bit FFI representation.
#[inline]
pub fn store_id_from_u64(raw: u64) -> StoreId {
    StoreId::from(KeyData::from_ffi(raw))
}

/// A map keyed by [`NodeId`]. The keys are the arena's own indices, never chosen from outside, so
/// they need no protection against collisions; SipHash costs more than the rest of the lookup.
pub(crate) type NodeMap<V> =
    std::collections::HashMap<NodeId, V, std::hash::BuildHasherDefault<NodeHasher>>;

/// Hasher of [`NodeMap`].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NodeHasher(u64);

impl std::hash::Hasher for NodeHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }

    fn write_u64(&mut self, n: u64) {
        // A map takes its bucket from the low bits and its tag from the high ones, and only a
        // product's high bits depend on the whole key.
        let mixed = (self.0 ^ n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ (mixed >> 32);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}
