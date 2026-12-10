//! Copy reactive `Signal<T>` handles with automatic fine-grained `NodeId` dependency tracking.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::rc::{Rc, Weak};

use slotmap::SlotMap;

use crate::id::{NodeId, SignalId};

thread_local! {
    static ACTIVE_STORE: RefCell<Option<Weak<RefCell<SignalStore>>>> = const { RefCell::new(None) };
}

/// A lightweight, `Copy` handle to a reactive value stored in [`crate::Runtime`].
///
/// `Signal<T>` is `Copy` even when `T` is not `Copy` (such as `Signal<String>` for `TextInput`),
/// allowing closures and event callbacks to capture signals without `Rc::clone` boilerplate.
///
/// - Calling [`Signal::get`] or [`Signal::with`] inside a reactive closure automatically
///   subscribes the currently evaluating [`NodeId`] to this signal.
/// - Calling [`Signal::set`] or [`Signal::update`] marks **only** the subscribed [`NodeId`]s dirty.
pub struct Signal<T: 'static> {
    id: SignalId,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Copy for Signal<T> {}

impl<T: 'static> Clone for Signal<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signal").field("id", &self.id).finish()
    }
}

impl<T: 'static> PartialEq for Signal<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T: 'static> Eq for Signal<T> {}

impl<T: 'static> Hash for Signal<T> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<T: 'static> Signal<T> {
    #[inline]
    pub(crate) fn from_id(id: SignalId) -> Self {
        Self {
            id,
            _marker: PhantomData,
        }
    }

    /// Returns the underlying generational [`SignalId`].
    #[inline]
    pub fn id(self) -> SignalId {
        self.id
    }

    /// Reads the signal by cloning its value and registers the currently evaluating
    /// reactive node (if any) as a subscriber.
    ///
    /// # Panics
    /// Panics if no [`crate::Runtime`] is active on the current thread or if this signal
    /// has been disposed.
    pub fn get(self) -> T
    where
        T: Clone,
    {
        with_active_store(|store| store.get(self))
    }

    /// Reads the signal without registering a reactive dependency.
    pub fn get_untracked(self) -> T
    where
        T: Clone,
    {
        with_active_store(|store| store.get_untracked(self))
    }

    /// Borrows the signal's value immutably and registers the currently evaluating
    /// reactive node (if any) as a subscriber.
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        with_active_store(|store| store.with(self, f))
    }

    /// Borrows the signal's value immutably without registering a reactive dependency.
    pub fn with_untracked<R>(self, f: impl FnOnce(&T) -> R) -> R {
        with_active_store(|store| store.with_untracked(self, f))
    }

    /// Replaces the signal's stored value and marks only subscribed [`NodeId`]s dirty.
    pub fn set(self, value: T) {
        with_active_store(|store| store.set(self, value));
    }

    /// Replaces the signal's stored value only if `value != current`.
    /// Returns `true` if the value changed and subscribers were marked dirty.
    pub fn set_if_changed(self, value: T) -> bool
    where
        T: PartialEq,
    {
        with_active_store(|store| store.set_if_changed(self, value))
    }

    /// Mutates the signal's stored value in place and marks only subscribed [`NodeId`]s dirty.
    pub fn update(self, f: impl FnOnce(&mut T)) {
        with_active_store(|store| store.update(self, f));
    }
}

struct SignalSlot {
    value: Option<Box<dyn Any>>,
    subscribers: BTreeSet<NodeId>,
}

/// Internal reactive signal arena and fine-grained dependency graph owned by [`crate::Runtime`].
#[derive(Default)]
pub(crate) struct SignalStore {
    slots: SlotMap<SignalId, SignalSlot>,
    node_subscriptions: HashMap<NodeId, BTreeSet<SignalId>>,
    dirty_nodes: BTreeSet<NodeId>,
    tracking_stack: Vec<NodeId>,
}

/// RAII guard that binds a [`SignalStore`] to the current thread and restores the previous
/// binding on drop.
pub(crate) struct StoreContextGuard {
    previous: Option<Weak<RefCell<SignalStore>>>,
}

impl Drop for StoreContextGuard {
    fn drop(&mut self) {
        ACTIVE_STORE.with(|cell| {
            *cell.borrow_mut() = self.previous.take();
        });
    }
}

/// RAII guard that restores a temporarily extracted signal value even if an `update` closure panics.
struct SlotRestoreGuard<'a> {
    store: &'a Rc<RefCell<SignalStore>>,
    id: SignalId,
    boxed: Option<Box<dyn Any>>,
    mark_dirty: bool,
}

impl Drop for SlotRestoreGuard<'_> {
    fn drop(&mut self) {
        let mut store = self.store.borrow_mut();
        if let Some(slot) = store.slots.get_mut(self.id) {
            slot.value = self.boxed.take();
        }
        if self.mark_dirty {
            store.mark_subscribers_dirty(self.id);
        }
    }
}

/// RAII guard that pops the reactive tracking stack on exit (including panics).
pub(crate) struct TrackingGuard {
    store: Rc<RefCell<SignalStore>>,
}

impl Drop for TrackingGuard {
    fn drop(&mut self) {
        self.store.borrow_mut().tracking_stack.pop();
    }
}

pub(crate) fn install_default_store(store: &Rc<RefCell<SignalStore>>) {
    ACTIVE_STORE.with(|cell| {
        *cell.borrow_mut() = Some(Rc::downgrade(store));
    });
}

pub(crate) fn enter_store(store: &Rc<RefCell<SignalStore>>) -> StoreContextGuard {
    let previous = ACTIVE_STORE.with(|cell| cell.borrow_mut().replace(Rc::downgrade(store)));
    StoreContextGuard { previous }
}

fn with_active_store<R>(f: impl FnOnce(&Rc<RefCell<SignalStore>>) -> R) -> R {
    let store = ACTIVE_STORE
        .with(|cell| cell.borrow().as_ref().and_then(Weak::upgrade))
        .expect("Signal accessed outside of a live scion_core::Runtime");
    f(&store)
}

pub(crate) trait SignalStoreExt {
    fn create<T: 'static>(&self, value: T) -> Signal<T>;
    fn dispose<T: 'static>(&self, signal: Signal<T>) -> bool;
    fn get<T: Clone + 'static>(&self, signal: Signal<T>) -> T;
    fn get_untracked<T: Clone + 'static>(&self, signal: Signal<T>) -> T;
    fn with<T: 'static, R>(&self, signal: Signal<T>, f: impl FnOnce(&T) -> R) -> R;
    fn with_untracked<T: 'static, R>(&self, signal: Signal<T>, f: impl FnOnce(&T) -> R) -> R;
    fn set<T: 'static>(&self, signal: Signal<T>, value: T);
    fn set_if_changed<T: PartialEq + 'static>(&self, signal: Signal<T>, value: T) -> bool;
    fn update<T: 'static>(&self, signal: Signal<T>, f: impl FnOnce(&mut T));
    fn push_tracking(&self, node: NodeId) -> TrackingGuard;
}

impl SignalStoreExt for Rc<RefCell<SignalStore>> {
    fn create<T: 'static>(&self, value: T) -> Signal<T> {
        let id = self.borrow_mut().slots.insert(SignalSlot {
            value: Some(Box::new(value)),
            subscribers: BTreeSet::new(),
        });
        Signal::from_id(id)
    }

    fn dispose<T: 'static>(&self, signal: Signal<T>) -> bool {
        let mut store = self.borrow_mut();
        if let Some(slot) = store.slots.remove(signal.id) {
            for node_id in slot.subscribers {
                if let Some(set) = store.node_subscriptions.get_mut(&node_id) {
                    set.remove(&signal.id);
                    if set.is_empty() {
                        store.node_subscriptions.remove(&node_id);
                    }
                }
            }
            true
        } else {
            false
        }
    }

    fn get<T: Clone + 'static>(&self, signal: Signal<T>) -> T {
        self.with(signal, Clone::clone)
    }

    fn get_untracked<T: Clone + 'static>(&self, signal: Signal<T>) -> T {
        self.with_untracked(signal, Clone::clone)
    }

    fn with<T: 'static, R>(&self, signal: Signal<T>, f: impl FnOnce(&T) -> R) -> R {
        self.borrow_mut().record_read(signal.id);
        self.with_untracked(signal, f)
    }

    fn with_untracked<T: 'static, R>(&self, signal: Signal<T>, f: impl FnOnce(&T) -> R) -> R {
        let store = self.borrow();
        let slot = store
            .slots
            .get(signal.id)
            .expect("attempted to read a disposed or unknown Signal");
        let any = slot
            .value
            .as_ref()
            .expect("re-entrant read of a Signal currently being mutated in update()");
        let typed = any
            .downcast_ref::<T>()
            .expect("Signal type mismatch in SignalStore");
        f(typed)
    }

    fn set<T: 'static>(&self, signal: Signal<T>, value: T) {
        let mut store = self.borrow_mut();
        let slot = store
            .slots
            .get_mut(signal.id)
            .expect("attempted to write a disposed or unknown Signal");
        slot.value = Some(Box::new(value));
        store.mark_subscribers_dirty(signal.id);
    }

    fn set_if_changed<T: PartialEq + 'static>(&self, signal: Signal<T>, value: T) -> bool {
        let mut store = self.borrow_mut();
        let slot = store
            .slots
            .get_mut(signal.id)
            .expect("attempted to write a disposed or unknown Signal");
        if let Some(current) = slot.value.as_ref().and_then(|v| v.downcast_ref::<T>())
            && *current == value {
                return false;
            }
        slot.value = Some(Box::new(value));
        store.mark_subscribers_dirty(signal.id);
        true
    }

    fn update<T: 'static>(&self, signal: Signal<T>, f: impl FnOnce(&mut T)) {
        let boxed = {
            let mut store = self.borrow_mut();
            let slot = store
                .slots
                .get_mut(signal.id)
                .expect("attempted to update a disposed or unknown Signal");
            slot.value
                .take()
                .expect("re-entrant update() on the same Signal")
        };

        let mut guard = SlotRestoreGuard {
            store: self,
            id: signal.id,
            boxed: Some(boxed),
            mark_dirty: false,
        };

        let typed = guard
            .boxed
            .as_mut()
            .expect("value present in guard")
            .downcast_mut::<T>()
            .expect("Signal type mismatch in SignalStore");
        f(typed);
        guard.mark_dirty = true;
    }

    fn push_tracking(&self, node: NodeId) -> TrackingGuard {
        self.borrow_mut().tracking_stack.push(node);
        TrackingGuard {
            store: Rc::clone(self),
        }
    }
}

#[cfg(any(debug_assertions, feature = "devtools"))]
impl SignalStore {
    /// The type-erased value of `id` (hot-reload snapshots), `None` when disposed or mid-`update`.
    pub(crate) fn value_any(&self, id: SignalId) -> Option<&dyn Any> {
        self.slots.get(id)?.value.as_deref()
    }

    /// Replaces the value of `id` with `value` when both hold the same type, marking its
    /// subscribers dirty (hot-reload rehydration). Returns whether it was replaced.
    pub(crate) fn replace_any(&mut self, id: SignalId, value: Box<dyn Any>) -> bool {
        let Some(slot) = self.slots.get_mut(id) else { return false };
        let same_type = slot.value.as_deref().is_some_and(|current| current.type_id() == (*value).type_id());
        if !same_type {
            return false;
        }
        slot.value = Some(value);
        self.mark_subscribers_dirty(id);
        true
    }
}

impl SignalStore {
    /// Signals the reactive closure of `node` read on its last evaluation.
    pub(crate) fn node_signals(&self, node: NodeId) -> Vec<SignalId> {
        self.node_subscriptions.get(&node).map(|set| set.iter().copied().collect()).unwrap_or_default()
    }

    fn record_read(&mut self, signal_id: SignalId) {
        let Some(&subscriber) = self.tracking_stack.last() else {
            return;
        };
        if let Some(slot) = self.slots.get_mut(signal_id) {
            slot.subscribers.insert(subscriber);
            self.node_subscriptions
                .entry(subscriber)
                .or_default()
                .insert(signal_id);
        }
    }

    fn mark_subscribers_dirty(&mut self, signal_id: SignalId) {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        crate::devtools::frame::note_signal_write(signal_id);
        if let Some(slot) = self.slots.get(signal_id) {
            for &node_id in &slot.subscribers {
                self.dirty_nodes.insert(node_id);
            }
        }
    }

    pub(crate) fn clear_node_subscriptions(&mut self, node_id: NodeId) {
        if let Some(signals) = self.node_subscriptions.remove(&node_id) {
            for signal_id in signals {
                if let Some(slot) = self.slots.get_mut(signal_id) {
                    slot.subscribers.remove(&node_id);
                }
            }
        }
    }

    pub(crate) fn remove_node(&mut self, node_id: NodeId) {
        self.clear_node_subscriptions(node_id);
        self.dirty_nodes.remove(&node_id);
    }

    pub(crate) fn mark_node_dirty(&mut self, node_id: NodeId) {
        self.dirty_nodes.insert(node_id);
    }

    pub(crate) fn dirty_nodes(&self) -> &BTreeSet<NodeId> {
        &self.dirty_nodes
    }

    pub(crate) fn take_dirty_nodes(&mut self) -> BTreeSet<NodeId> {
        std::mem::take(&mut self.dirty_nodes)
    }

    pub(crate) fn subscribers_of(&self, signal_id: SignalId) -> Vec<NodeId> {
        self.slots
            .get(signal_id)
            .map(|slot| slot.subscribers.iter().copied().collect())
            .unwrap_or_default()
    }

    pub(crate) fn signal_count(&self) -> usize {
        self.slots.len()
    }
}
