//! Copy reactive `Signal<T>` handles with automatic fine-grained `NodeId` dependency tracking.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::panic::Location;
use std::pin::Pin;
use std::rc::{Rc, Weak};

use slotmap::SlotMap;

use crate::id::{NodeId, NodeMap, SignalId};
use crate::account::Part;
use crate::restore::{Kept, SavedValue};
use crate::scope::{HookKind, Scope};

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
/// - A signal created inside a [`keyed`](crate::UiContext::keyed) child, such as a routed screen,
///   is disposed with it. A write that arrives after that is ignored.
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

    /// Reads the signal without registering a reactive dependency, or `None` once it is disposed.
    pub(crate) fn peek(self) -> Option<T>
    where
        T: Clone,
    {
        with_active_store(|store| {
            let is_live = store.borrow().slots.contains_key(self.id);
            is_live.then(|| store.get_untracked(self))
        })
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

    /// Replaces the signal's stored value and marks only subscribed [`NodeId`]s dirty. Does nothing
    /// once the signal is disposed: a late answer finds its screen closed.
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
    /// Shared so a reader can let go of the store while its closure runs.
    value: Option<Rc<dyn Any>>,
    subscribers: BTreeSet<NodeId>,
    /// The scope it was made in, and which hook of it that was.
    made_in: Scope,
    place: u64,
    made_at: &'static Location<'static>,
    /// How it is written down when the app leaves the screen, for one that comes back
    /// ([`UiContext::restores`](crate::UiContext::restores)).
    kept: Option<Kept>,
    /// What it held before it was given what was saved, in case that has to be taken back.
    started_as: Option<Rc<dyn Any>>,
    /// It was bound to a field that takes a secret, or the app keeps it elsewhere.
    is_never_written: bool,
}

/// A future on its way to the executor, with the scope it was started in.
pub(crate) type Spawned = (Option<Scope>, Pin<Box<dyn Future<Output = ()>>>);

/// Internal reactive signal arena and fine-grained dependency graph owned by [`crate::Runtime`].
#[derive(Default)]
pub(crate) struct SignalStore {
    slots: SlotMap<SignalId, SignalSlot>,
    node_subscriptions: NodeMap<BTreeSet<SignalId>>,
    dirty_nodes: BTreeSet<NodeId>,
    tracking_stack: Vec<NodeId>,
    /// Innermost last: signals and stores created now belong to the last one.
    scopes: Vec<Scope>,
    /// What is created outside every scope. It never ends; it only knows the hooks that ran.
    root: Scope,
    /// Counts the trees that were built over this state.
    tree: u32,
    /// What the app keeps for a person outside of all this, and how it is cleared.
    pub(crate) parts: Vec<Part>,
    /// The person signed out: nothing in here is written down or handed on any more.
    pub(crate) is_forgotten: bool,
    /// Started with [`spawn`], taken by the next flush.
    spawned: Vec<Spawned>,
    /// Set by [`dismiss_keyboard`], taken by the next flush.
    blur_requested: bool,
    /// Set by [`announce_screen`], taken by the next flush. The last one asked for wins: only one
    /// screen can be the one a reader starts at.
    screen_announced: Option<NodeId>,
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
    boxed: Option<Rc<dyn Any>>,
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

/// RAII guard that closes a [`Scope`] opened with [`enter_scope`].
pub(crate) struct ScopeGuard {
    store: Rc<RefCell<SignalStore>>,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        self.store.borrow_mut().scopes.pop();
    }
}

/// Opens `scope` on the active store until the guard drops.
pub(crate) fn enter_scope(scope: &Scope) -> ScopeGuard {
    with_active_store(|store| {
        store.borrow_mut().scopes.push(scope.clone());
        ScopeGuard { store: Rc::clone(store) }
    })
}

/// The innermost open scope of the active store.
pub(crate) fn active_scope() -> Option<Scope> {
    let store = ACTIVE_STORE.with(|cell| cell.borrow().as_ref().and_then(Weak::upgrade))?;
    store.borrow().scope()
}

/// The active store, for what has to find its way back to it when it is dropped.
pub(crate) fn active_store() -> Option<Weak<RefCell<SignalStore>>> {
    ACTIVE_STORE.with(|cell| cell.borrow().clone())
}

/// Runs `future` on the UI thread, from anywhere on it: a tap handler, an effect. It starts in the
/// next flush, and ends with the [`keyed`](crate::UiContext::keyed) child it was started in.
pub(crate) fn spawn(future: impl Future<Output = ()> + 'static) {
    with_active_store(|store| {
        let mut store = store.borrow_mut();
        let scope = store.scope();
        store.spawned.push((scope, Box::pin(future)));
    });
    // An effect runs in a flush that has already started its tasks, so ask for another one.
    crate::store::wake_main();
}

/// Puts the software keyboard away and takes the focus from whatever has it, from anywhere on the
/// UI thread: a tap handler, an effect. It happens in the flush that follows.
///
/// ```
/// use scion_core::{MutationOp, Runtime, dismiss_keyboard};
/// let mut rt = Runtime::new();
/// rt.build(|cx| {
///     let name = cx.use_state(String::new());
///     cx.text_input(name);
/// });
/// rt.flush_mutations();
/// dismiss_keyboard();
/// assert_eq!(rt.flush_mutations(), vec![MutationOp::SetFocus { id: None }]);
/// ```
pub fn dismiss_keyboard() {
    with_active_store(|store| store.borrow_mut().blur_requested = true);
}

/// Tells assistive technology that the screen changed and that reading starts again at `node`,
/// from anywhere on the UI thread. It happens in the flush that follows, and the last call in a
/// frame is the one that counts.
///
/// A screen host calls this when it pushes, presents, pops or dismisses, so a screen reader is
/// never left reading a screen that has gone.
pub fn announce_screen(node: NodeId) {
    with_active_store(|store| store.borrow_mut().screen_announced = Some(node));
}

/// Marks the active store as one that belongs to nobody any more, and answers with the parts that were named in it.
/// `None` when there is no runtime on this thread.
pub(crate) fn forget_active() -> Option<Vec<Part>> {
    let store = active_store().as_ref().and_then(Weak::upgrade)?;
    let mut store = store.borrow_mut();
    store.is_forgotten = true;
    Some(store.parts.clone())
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
    /// The signal the running hook made in the tree before this one, with `value` handed back, or a
    /// new one that holds it. The caller drops what comes back once the store is free.
    #[track_caller]
    fn hook<T: 'static>(&self, kind: HookKind, value: T) -> (Signal<T>, Option<T>);
    #[track_caller]
    fn create<T: 'static>(&self, value: T) -> Signal<T>;
    fn dispose<T: 'static>(&self, signal: Signal<T>) -> bool;
    /// Disposes the signals of `ids` that are still there and returns how many were. Their values
    /// are dropped after the store is free again, since one may hold something that writes a signal.
    fn dispose_ids(&self, ids: &[SignalId]) -> usize;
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
    #[track_caller]
    fn hook<T: 'static>(&self, kind: HookKind, value: T) -> (Signal<T>, Option<T>) {
        let made_at = Location::caller();
        let mut store = self.borrow_mut();
        let (scope, of) = (store.hook_scope(), TypeId::of::<T>());
        let kept = std::iter::from_fn(|| scope.kept_signal(kind, of)).find(|id| store.slots.contains_key(*id));
        let (id, unused) = match kept {
            Some(id) => (id, Some(value)),
            None => {
                let slot = SignalSlot {
                    value: Some(Rc::new(value)),
                    subscribers: BTreeSet::new(),
                    made_in: scope.clone(),
                    place: 0,
                    made_at,
                    kept: None,
                    started_as: None,
                    is_never_written: false,
                };
                (store.slots.insert(slot), None)
            }
        };
        let place = scope.made_signal(kind, of, id, made_at);
        if let Some(slot) = store.slots.get_mut(id) {
            (slot.place, slot.made_at) = (place, made_at);
        }
        // A second row. The first may have been given what another row held.
        if scope.is_repeated(place) {
            let is_given = |row: &SignalId| store.slots.get(*row).is_some_and(|slot| slot.place == place && slot.started_as.is_some());
            if let Some(first) = scope.hook_signals().into_iter().find(is_given) {
                store.does_not_fit(first, &scope);
            }
        }
        if let Some(scope) = store.scopes.last() {
            scope.own_signal(id);
        }
        (Signal::from_id(id), unused)
    }

    #[track_caller]
    fn create<T: 'static>(&self, value: T) -> Signal<T> {
        self.hook(HookKind::State, value).0
    }

    fn dispose<T: 'static>(&self, signal: Signal<T>) -> bool {
        self.dispose_ids(&[signal.id]) == 1
    }

    fn dispose_ids(&self, ids: &[SignalId]) -> usize {
        let removed: Vec<SignalSlot> = {
            let mut store = self.borrow_mut();
            ids.iter().filter_map(|id| store.remove_slot(*id)).collect()
        };
        removed.len()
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
        // Release the store before running `f`, which may read or write other signals.
        let value = {
            let store = self.borrow();
            let slot = store
                .slots
                .get(signal.id)
                .expect("attempted to read a disposed or unknown Signal");
            slot.value
                .clone()
                .expect("re-entrant read of a Signal currently being mutated in update()")
        };
        let typed = value
            .downcast_ref::<T>()
            .expect("Signal type mismatch in SignalStore");
        f(typed)
    }

    fn set<T: 'static>(&self, signal: Signal<T>, value: T) {
        let mut store = self.borrow_mut();
        let Some(slot) = store.slots.get_mut(signal.id) else { return };
        slot.value = Some(Rc::new(value));
        store.mark_subscribers_dirty(signal.id);
    }

    fn set_if_changed<T: PartialEq + 'static>(&self, signal: Signal<T>, value: T) -> bool {
        let mut store = self.borrow_mut();
        let Some(slot) = store.slots.get_mut(signal.id) else { return false };
        if let Some(current) = slot.value.as_ref().and_then(|v| v.downcast_ref::<T>())
            && *current == value {
                return false;
            }
        slot.value = Some(Rc::new(value));
        store.mark_subscribers_dirty(signal.id);
        true
    }

    fn update<T: 'static>(&self, signal: Signal<T>, f: impl FnOnce(&mut T)) {
        let boxed = {
            let mut store = self.borrow_mut();
            let Some(slot) = store.slots.get_mut(signal.id) else { return };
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
            .and_then(Rc::get_mut)
            .expect("update() on a Signal inside its own with(): read it with get() first")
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
        slot.value = Some(Rc::from(value));
        self.mark_subscribers_dirty(id);
        true
    }
}

impl SignalStore {
    /// Has `signal` written down with its scope from now on, and gives it what was saved in its place. What it holds
    /// now is what it starts from; a signal that was handed to a tree built again started earlier. The first who asks
    /// in a tree says how it is written.
    ///
    /// The caller drops what comes back once the store is free.
    pub(crate) fn keep<T: 'static>(
        &mut self,
        signal: Signal<T>,
        save: impl Fn(&T) -> String + 'static,
        read: impl FnOnce(&str) -> Option<T>,
        is_light: bool,
    ) -> Option<Rc<dyn Any>> {
        let tree = self.tree;
        let slot = self.slots.get_mut(signal.id).filter(|slot| !slot.is_never_written)?;
        if let Some(kept) = &mut slot.kept {
            if kept.tree != tree {
                kept.asked_again(tree, save);
            }
            return None;
        }
        let mut kept = Kept::new(slot.value.as_deref()?.downcast_ref::<T>()?, tree, save);
        kept.is_light = is_light;
        let scope = slot.made_in.clone();
        let saved = scope.take_saved_value(slot.place);
        let (is_loop, restored) = (scope.is_repeated(slot.place), saved.map(|saved| kept.restored(saved)));
        slot.kept = Some(kept);
        let value = restored?.filter(|_| !is_loop).and_then(|text| read(&text));
        let Some(value) = value else {
            self.does_not_fit(signal.id, &scope);
            return None;
        };
        let old = slot.value.replace(Rc::new(value));
        slot.started_as.clone_from(&old);
        self.mark_subscribers_dirty(signal.id);
        old
    }

    /// What was saved for `id` belongs to something else, or cannot be read.
    fn does_not_fit(&mut self, id: SignalId, scope: &Scope) {
        let Some(slot) = self.slots.get_mut(id) else { return };
        // What is around screens is no form: each of its values stands for itself.
        if scope.is_around_screens() || slot.kept.as_ref().is_some_and(|kept| kept.is_light) {
            if let Some(start) = slot.started_as.take() {
                slot.value = Some(start);
                self.mark_subscribers_dirty(id);
            }
            return;
        }
        #[cfg(debug_assertions)]
        eprintln!("[scion] {} starts from something else than when this screen was left, or cannot read it: the screen starts afresh", slot.made_at);
        self.refuse(scope);
    }

    /// Something saved does not fit in `scope`. A child is built once more; what is outside of every child cannot be,
    /// so everything takes back what it was given.
    fn refuse(&mut self, scope: &Scope) {
        scope.refuse(&self.root);
        if self.root.is_refused() {
            let given: Vec<SignalId> =
                self.slots.iter().filter(|(_, slot)| slot.started_as.is_some()).map(|(id, _)| id).collect();
            for id in given {
                if let Some(slot) = self.slots.get_mut(id) {
                    slot.value = slot.started_as.take();
                    self.mark_subscribers_dirty(id);
                }
            }
            self.root.start_afresh();
        }
    }

    /// Whether what is outside of every child is being built.
    pub(crate) fn set_building(&self, is_building: bool) {
        self.root.set_building(is_building);
    }

    /// Never writes `id` down, whatever it is bound to later.
    pub(crate) fn never_write(&mut self, id: SignalId) {
        if let Some(slot) = self.slots.get_mut(id) {
            slot.is_never_written = true;
        }
    }

    /// What there is to write down of `id`, and its place in its scope.
    pub(crate) fn saved_value(&self, id: SignalId) -> Option<(u64, SavedValue)> {
        let slot = self.slots.get(id).filter(|slot| !slot.is_never_written)?;
        Some((slot.place, slot.kept.as_ref()?.saved(slot.value.as_deref()?)?))
    }

    /// Whether nobody would miss `id`.
    pub(crate) fn is_light(&self, id: SignalId) -> bool {
        self.slots.get(id).and_then(|slot| slot.kept.as_ref()).is_some_and(|kept| kept.is_light)
    }

    /// The line of the app that made `id`.
    pub(crate) fn made_at(&self, id: SignalId) -> Option<&'static Location<'static>> {
        self.slots.get(id).map(|slot| slot.made_at)
    }

    /// The innermost open scope.
    pub(crate) fn scope(&self) -> Option<Scope> {
        self.scopes.last().cloned()
    }

    /// The innermost open scope, or the one of everything outside of them.
    pub(crate) fn hook_scope(&self) -> Scope {
        self.scopes.last().unwrap_or(&self.root).clone()
    }

    /// Forgets the nodes of a tree that is built again, and offers its hooks what they made. The new
    /// nodes get the ids of the old ones, so nothing may stay subscribed under them.
    pub(crate) fn begin_again(&mut self) {
        self.tree += 1;
        self.node_subscriptions.clear();
        self.dirty_nodes.clear();
        self.screen_announced = None;
        for slot in self.slots.values_mut() {
            slot.subscribers.clear();
        }
        self.root.begin_again();
    }

    /// The scope outside every other.
    pub(crate) fn root_scope(&self) -> Scope {
        self.root.clone()
    }

    /// What [`spawn`] started since the last time this was asked.
    pub(crate) fn take_spawned(&mut self) -> Vec<Spawned> {
        std::mem::take(&mut self.spawned)
    }

    /// Whether [`dismiss_keyboard`] was called since the last time this was asked.
    pub(crate) fn take_blur_request(&mut self) -> bool {
        std::mem::take(&mut self.blur_requested)
    }

    /// The node [`announce_screen`] last named since the last time this was asked.
    pub(crate) fn take_screen_announcement(&mut self) -> Option<NodeId> {
        self.screen_announced.take()
    }

    fn remove_slot(&mut self, id: SignalId) -> Option<SignalSlot> {
        let slot = self.slots.remove(id)?;
        for node_id in &slot.subscribers {
            if let Some(set) = self.node_subscriptions.get_mut(node_id) {
                set.remove(&id);
                if set.is_empty() {
                    self.node_subscriptions.remove(node_id);
                }
            }
        }
        Some(slot)
    }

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
