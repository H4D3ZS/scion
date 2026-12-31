//! Generational 64-bit identifiers for UI nodes, reactive signals, timers, and event handlers.

use std::sync::atomic::{AtomicU32, Ordering};

use slotmap::{Key, KeyData, SlotMap};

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

/// How many bits of an index say which [`Arena`] an id is from. The others leave four million things in one arena.
const STAMP_BITS: u32 = 10;
const INDEX_BITS: u32 = 32 - STAMP_BITS;

/// Values under ids that belong to this arena and to no other.
///
/// A `SlotMap` starts to count at the same number each time. An answer that comes after a sign-out still holds an id of
/// the person before, and it was the id of the same field in the app of the next one.
pub(crate) struct Arena<K: Key, V> {
    slots: SlotMap<K, V>,
    stamp: u32,
}

impl<K: Key, V> Default for Arena<K, V> {
    fn default() -> Self {
        static ARENAS: AtomicU32 = AtomicU32::new(0);
        // Never the one of a null id, whose index is all ones.
        let stamp = ARENAS.fetch_add(1, Ordering::Relaxed) % ((1 << STAMP_BITS) - 1);
        Self { slots: SlotMap::with_key(), stamp }
    }
}

impl<K: Key, V> Arena<K, V> {
    fn outside(&self, id: K) -> K {
        K::from(KeyData::from_ffi(id.data().as_ffi() | u64::from(self.stamp << INDEX_BITS)))
    }

    /// The id as the slots know it, or `None` for one of another arena.
    fn inside(&self, id: K) -> Option<K> {
        let raw = id.data().as_ffi();
        let mark = u64::from(self.stamp << INDEX_BITS);
        let bits = u64::from(u32::MAX << INDEX_BITS);
        (raw & bits == mark).then(|| K::from(KeyData::from_ffi(raw & !bits)))
    }

    pub(crate) fn insert(&mut self, value: V) -> K {
        let id = self.slots.insert(value);
        assert!(id.data().as_ffi() as u32 >> INDEX_BITS == 0, "more than four million signals or stores at once");
        self.outside(id)
    }

    pub(crate) fn get(&self, id: K) -> Option<&V> {
        self.slots.get(self.inside(id)?)
    }

    pub(crate) fn get_mut(&mut self, id: K) -> Option<&mut V> {
        let id = self.inside(id)?;
        self.slots.get_mut(id)
    }

    pub(crate) fn contains_key(&self, id: K) -> bool {
        self.get(id).is_some()
    }

    pub(crate) fn remove(&mut self, id: K) -> Option<V> {
        let id = self.inside(id)?;
        self.slots.remove(id)
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (K, &V)> {
        self.slots.iter().map(|(id, value)| (self.outside(id), value))
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.slots.values_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_good_in_its_own_arena_only() {
        let (mut mia, mut ben) = (Arena::<SignalId, &str>::default(), Arena::<SignalId, &str>::default());
        let of_mia = mia.insert("Mia");
        let of_ben = ben.insert("Ben");
        assert_ne!(of_mia, of_ben, "both are the first");
        assert_eq!((mia.get(of_mia), ben.get(of_ben)), (Some(&"Mia"), Some(&"Ben")));
        assert_eq!(ben.get(of_mia), None);
        assert_eq!(ben.get_mut(of_mia), None);
        assert_eq!(ben.remove(of_mia), None);
        assert!(!ben.contains_key(SignalId::null()));
        assert_eq!(mia.iter().map(|(id, _)| id).collect::<Vec<_>>(), [of_mia]);
        assert_eq!(signal_id_from_u64(signal_id_to_u64(of_mia)), of_mia);
        assert_eq!((mia.remove(of_mia), mia.get(of_mia), mia.len()), (Some("Mia"), None, 0));
    }
}
