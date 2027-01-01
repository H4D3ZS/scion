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

use crate::id::{Arena, NodeId, NodeMap, SignalId};
use crate::account::Part;
use crate::restore::{Kept, SavedValue, Way, stands_for};
use crate::scope::{HookKind, Scope, line_of};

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
    /// The scope it was made in, by which line and what kind of hook, and which one of that line it is.
    made_in: Scope,
    line: u64,
    place: u64,
    kind: HookKind,
    made_at: &'static Location<'static>,
    /// How it is written down when the app leaves the screen, for one that comes back
    /// ([`UiContext::restores`](crate::UiContext::restores)).
    kept: Option<Kept>,
    /// Whether somebody else held it before this tree, and what this tree starts it from, in case it is taken back.
    given: Given,
    start: Option<Rc<dyn Any>>,
    /// It was written since it was made.
    is_written: bool,
    /// It was bound to a field that takes a secret, or the app keeps it elsewhere.
    is_never_written: bool,
    is_secret: bool,
    /// A component of the framework keeps it for itself ([`UiContext::component_state`](crate::UiContext::component_state)).
    is_component: bool,
}

/// Where the value of a signal is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Given {
    /// From the hook that made it, or from the user since.
    No,
    /// From the tree before.
    Handed,
    /// From another process.
    Saved,
}

impl SignalSlot {
    /// Whether there is something in it that would be missed: what a user put there, or the app wrote.
    fn is_touched(&self) -> bool {
        if self.kind != HookKind::State || self.is_component {
            return false;
        }
        match (&self.kept, &self.value) {
            (Some(kept), _) if kept.is_light => false,
            (Some(kept), Some(value)) if !self.is_never_written => kept.is_touched(&**value, self.is_written),
            _ => self.is_written,
        }
    }
}

/// A future on its way to the executor, with the scope it was started in.
pub(crate) type Spawned = (Option<Scope>, Pin<Box<dyn Future<Output = ()>>>);

/// Internal reactive signal arena and fine-grained dependency graph owned by [`crate::Runtime`].
#[derive(Default)]
pub(crate) struct SignalStore {
    slots: Arena<SignalId, SignalSlot>,
    node_subscriptions: NodeMap<BTreeSet<SignalId>>,
    dirty_nodes: BTreeSet<NodeId>,
    tracking_stack: Vec<NodeId>,
    /// Innermost last: signals and stores created now belong to the last one.
    scopes: Vec<Scope>,
    /// What is created outside every scope. It never ends; it only knows the hooks that ran.
    root: Scope,
    /// Counts the trees that were built over this state.
    tree: u32,
    /// The signals that were bound to a control under a node, for a node that is marked private afterwards.
    bound_under: NodeMap<BTreeSet<SignalId>>,
    /// What the app keeps for a person outside of all this, and how it is cleared.
    pub(crate) parts: Vec<Part>,
    /// Values that were taken back, dropped once the store is free: one may hold what writes a signal when it goes.
    over: Vec<Rc<dyn Any>>,
    /// An effect runs for the first time.
    pub(crate) is_first_run: bool,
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

/// Whether there is an app on this thread.
pub(crate) fn is_active() -> bool {
    active_store().as_ref().and_then(Weak::upgrade).is_some()
}

/// Whether the person who used the app on this thread has signed out, and the next one is not there yet.
pub(crate) fn is_forgotten() -> bool {
    active_store().as_ref().and_then(Weak::upgrade).is_some_and(|store| store.borrow().is_forgotten)
}

/// Says out loud, in a debug build, why something that was left does not come back.
pub(crate) fn say(what: &str) {
    #[cfg(debug_assertions)]
    eprintln!("[scion] {what}");
    #[cfg(not(debug_assertions))]
    let _ = what;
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
        let scope = store.hook_scope();
        let line = line_of((kind, TypeId::of::<T>()), made_at);
        let kept = std::iter::from_fn(|| scope.kept_signal(line)).find(|id| store.slots.contains_key(*id));
        let (id, unused) = match kept {
            Some(id) if kind == HookKind::State => {
                let start: Rc<dyn Any> = Rc::new(value);
                if let Some(slot) = store.slots.get_mut(id) {
                    (slot.given, slot.start) = (Given::Handed, Some(start));
                }
                (id, None)
            }
            Some(id) => (id, Some(value)),
            None => {
                let slot = SignalSlot {
                    value: Some(Rc::new(value)),
                    subscribers: BTreeSet::new(),
                    made_in: scope.clone(),
                    line,
                    place: 0,
                    kind,
                    made_at,
                    kept: None,
                    given: Given::No,
                    start: None,
                    is_written: false,
                    is_never_written: false,
                    is_secret: false,
                    is_component: false,
                };
                (store.slots.insert(slot), None)
            }
        };
        let place = scope.made_signal(line, id);
        if let Some(slot) = store.slots.get_mut(id) {
            (slot.place, slot.made_at) = (place, made_at);
        }
        // A second row. The first may have been given what another row held in another process. Once is enough: from here on
        // `keep` gives nothing to a row of this line, and to ask again for each row would be to walk all rows for each.
        if scope.is_second(line) {
            let is_given = |row: &SignalId| store.slots.get(*row).is_some_and(|slot| slot.line == line && slot.given == Given::Saved);
            if let Some(first) = scope.hook_signals().into_iter().find(is_given) {
                store.does_not_fit(first, &scope, "makes several signals now");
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
        if store.came_back(signal.id) {
            return;
        }
        let Some(slot) = store.slots.get_mut(signal.id) else { return };
        slot.value = Some(Rc::new(value));
        slot.is_written = true;
        store.mark_subscribers_dirty(signal.id);
    }

    fn set_if_changed<T: PartialEq + 'static>(&self, signal: Signal<T>, value: T) -> bool {
        let mut store = self.borrow_mut();
        if store.came_back(signal.id) {
            return false;
        }
        let Some(slot) = store.slots.get_mut(signal.id) else { return false };
        if let Some(current) = slot.value.as_ref().and_then(|v| v.downcast_ref::<T>())
            && *current == value {
                return false;
            }
        slot.value = Some(Rc::new(value));
        slot.is_written = true;
        store.mark_subscribers_dirty(signal.id);
        true
    }

    fn update<T: 'static>(&self, signal: Signal<T>, f: impl FnOnce(&mut T)) {
        let boxed = {
            let mut store = self.borrow_mut();
            if store.came_back(signal.id) {
                return;
            }
            let Some(slot) = store.slots.get_mut(signal.id) else { return };
            slot.is_written = true;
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
        slot.is_written = true;
        self.mark_subscribers_dirty(id);
        true
    }
}

impl SignalStore {
    /// Has `signal` written down with its scope from now on, and gives it what was saved in its place, or has what it was
    /// handed from the tree before fit the control of this one. The first who asks in a tree says how it is written.
    ///
    /// The caller drops what comes back once the store is free.
    pub(crate) fn keep<T: 'static>(
        &mut self,
        signal: Signal<T>,
        save: impl Fn(&T) -> String + 'static,
        read: impl FnOnce(&str) -> Option<T>,
        way: Way,
    ) -> Vec<Rc<dyn Any>> {
        let tree = self.tree;
        let Some(slot) = self.slots.get_mut(signal.id).filter(|slot| !slot.is_never_written) else { return Vec::new() };
        if slot.kept.as_ref().is_some_and(|kept| kept.tree == tree) {
            return Vec::new();
        }
        let scope = slot.made_in.clone();
        let handed = (slot.given == Given::Handed).then(|| slot.start.clone()).flatten();
        // Made in this tree, or it is asked for again without having been made again: then it starts from what it holds.
        let starts_as = handed.clone().or_else(|| slot.value.clone());
        let Some(kept) = starts_as.as_deref().and_then(|start| start.downcast_ref::<T>()).map(|start| Kept::new(start, tree, save, way))
        else {
            return Vec::new();
        };
        let initial = kept.initial;
        if let Some(before) = slot.kept.replace(kept) {
            let (Some(start), Some(value)) = (handed, slot.value.clone()) else {
                // Asked for by a part that is built later. What it holds is right, and it started where it started.
                if let Some(kept) = &mut slot.kept {
                    kept.initial = before.initial;
                }
                return Vec::new();
            };
            if way == Way::OverSuggestion {
                // Nobody chose anything, so it is the suggestion of today.
                return if slot.is_written { Vec::new() } else { self.start_from(signal.id, start) };
            }
            let was = before.text(&*value);
            let Some(chosen) = was.filter(|_| before.is_touched(&*value, slot.is_written)) else {
                if before.initial != initial {
                    self.root_or_screen(&scope).note_moved();
                }
                return self.start_from(signal.id, start);
            };
            // What was chosen is what it starts from by now, such as a setting that was stored.
            if stands_for(&chosen) == initial {
                return self.start_from(signal.id, start);
            }
            if before.initial != initial {
                self.does_not_fit(signal.id, &scope, "starts from something else than before");
                return Vec::new();
            }
            return match read(&chosen) {
                Some(value) => self.give(signal.id, Rc::new(value)),
                None => {
                    self.does_not_fit(signal.id, &scope, "holds what is no choice any more");
                    Vec::new()
                }
            };
        }

        let Some(saved) = scope.take_saved_value(slot.place) else { return Vec::new() };
        let is_loop = scope.is_repeated(slot.line);
        let is_moved = way != Way::OverSuggestion && saved.initial != initial;
        let Some(text) = saved.text else {
            // Nobody touched it, and what else was typed may have been typed because of it.
            if is_moved {
                self.does_not_fit(signal.id, &scope, "starts from something else than when this screen was left");
            }
            return Vec::new();
        };
        if way != Way::OverSuggestion && stands_for(&text) == initial {
            return Vec::new();
        }
        if is_moved {
            self.does_not_fit(signal.id, &scope, "starts from something else than when this screen was left");
            return Vec::new();
        }
        let Some(value) = (!is_loop).then_some(text).and_then(|text| read(&text)) else {
            self.does_not_fit(signal.id, &scope, "cannot read what was left");
            return Vec::new();
        };
        (slot.given, slot.is_written) = (Given::Saved, true);
        slot.start.clone_from(&slot.value);
        self.give(signal.id, Rc::new(value))
    }

    /// Whether `id` holds what a user had put there and got back, while an effect runs that is as new as its screen.
    fn came_back(&self, id: SignalId) -> bool {
        self.is_first_run
            && self.slots.get(id).is_some_and(|slot| {
                let is_new = slot.made_in.is_building() || self.root.is_building();
                is_new && slot.given != Given::No && slot.kept.is_some() && slot.is_touched()
            })
    }

    /// Has `id` hold what it starts from, as in a tree that was handed nothing. Nobody else holds it then: the builder may go
    /// on and [`update`](Signal::update) it, which takes an only owner.
    fn start_from(&mut self, id: SignalId, start: Rc<dyn Any>) -> Vec<Rc<dyn Any>> {
        if let Some(slot) = self.slots.get_mut(id) {
            (slot.given, slot.start, slot.is_written) = (Given::No, None, false);
        }
        self.give(id, start)
    }

    /// Puts `value` into `id`. The caller drops what was there.
    fn give(&mut self, id: SignalId, value: Rc<dyn Any>) -> Vec<Rc<dyn Any>> {
        let old = self.slots.get_mut(id).and_then(|slot| slot.value.replace(value));
        self.mark_subscribers_dirty(id);
        old.into_iter().collect()
    }

    /// Refuses `signal` if it was given something that `is_right` does not allow: a control knows its range, and the one
    /// who made the signal does not.
    pub(crate) fn allow<T: 'static>(&mut self, signal: Signal<T>, is_right: impl FnOnce(&T) -> bool) {
        let Some(slot) = self.slots.get(signal.id).filter(|slot| slot.given != Given::No) else { return };
        let is_wrong = slot.value.as_deref().and_then(|value| value.downcast_ref::<T>()).is_some_and(|value| !is_right(value));
        if is_wrong {
            let scope = slot.made_in.clone();
            self.does_not_fit(signal.id, &scope, "holds what its control does not allow any more");
        }
    }

    /// What was given to `id` belongs to something else, or cannot be read.
    fn does_not_fit(&mut self, id: SignalId, scope: &Scope, why: &str) {
        let Some(slot) = self.slots.get_mut(id) else { return };
        // What is around screens is no form: each of its values stands for itself.
        if scope.is_around_screens() || slot.kept.as_ref().is_some_and(|kept| kept.is_light) {
            self.take_back(id);
            return;
        }
        say(&format!("{} {why}: the screen starts afresh", slot.made_at));
        self.refuse(scope);
    }

    /// Has `id` start as if it had never been given anything.
    fn take_back(&mut self, id: SignalId) {
        if let Some(slot) = self.slots.get_mut(id).filter(|slot| slot.given != Given::No)
            && let Some(start) = slot.start.take()
        {
            let old = slot.value.replace(start);
            (slot.given, slot.is_written) = (Given::No, false);
            self.over.extend(old);
            self.mark_subscribers_dirty(id);
        }
    }

    /// Something does not fit in `scope`. A child is built once more; what is outside of every child cannot be, so
    /// everything takes back what it was given.
    fn refuse(&mut self, scope: &Scope) {
        self.root_or_screen(scope).set_refused();
        if self.root.is_refused() {
            self.take_all_back();
            self.root.start_afresh();
        }
    }

    /// Has every signal start as if it had never been given anything. What is built after the root was refused was still
    /// given what waited for it, so this is done once more at the end.
    pub(crate) fn take_all_back(&mut self) {
        let given: Vec<SignalId> = self.slots.iter().filter(|(_, slot)| slot.given != Given::No).map(|(id, _)| id).collect();
        given.into_iter().for_each(|id| self.take_back(id));
    }

    /// The part around `scope` that comes back whole or not at all.
    fn root_or_screen(&self, scope: &Scope) -> Scope {
        scope.whole(&self.root)
    }

    /// Whether somebody would miss something of `scope`, or of what is in it.
    pub(crate) fn is_touched(&self, scope: &Scope) -> bool {
        let is_touched = |id: &SignalId| self.slots.get(*id).is_some_and(SignalSlot::is_touched);
        scope.hook_signals().iter().any(is_touched)
            || scope.waits_for_something()
            || scope.all_children().iter().any(|(_, _, child)| self.is_touched(child))
    }

    /// The builder of `scope` has run. What was left there and found no place refuses the screen: a field that is gone, a
    /// line that makes another number of rows, a list that does. Nobody can say to whom it would belong now.
    pub(crate) fn settle(&mut self, scope: &Scope) {
        let is_around = scope.is_around_screens();
        let mut why = None;
        for line in scope.changed_lines() {
            let mut missed = line.signals.iter().filter_map(|id| self.slots.get(*id)).filter(|slot| slot.is_touched());
            let at = missed.next().map(|slot| slot.made_at.to_string());
            // A store has no start to compare with, so one that would go to somebody else is refused. One that is gone is gone.
            let is_moved_store = line.is_store && line.now > 0;
            if is_around || at.is_none() && !is_moved_store {
                line.signals.into_iter().for_each(|id| self.take_back(id));
                continue;
            }
            let at = at.unwrap_or_else(|| "a line".to_owned());
            why = Some(format!("{at} made {} before and makes {} now", line.was, line.now));
        }
        if !is_around && scope.children_of_changed_lists().iter().any(|child| self.is_touched(child)) {
            why = Some("a line makes another number of lists than before, and something was typed in one".to_owned());
        }
        if !is_around && let Some(what) = scope.homeless() {
            why = Some(what);
        }
        if scope.take_moved() && self.is_touched(scope) {
            why = Some("something it started from has changed, and there is something in it".to_owned());
        }
        if let Some(why) = why {
            say(&format!("{why}: the screen starts afresh"));
            self.refuse(scope);
        }
    }

    /// What the tree before gave to the signals of `scope`, once it is certain that it stays. The caller drops it.
    #[must_use]
    pub(crate) fn settled(&mut self, scope: Option<&Scope>) -> Vec<Rc<dyn Any>> {
        let tree = self.tree;
        let mut over = std::mem::take(&mut self.over);
        // A control that is built later compares with the start.
        let is_over = |slot: &&mut SignalSlot| slot.kept.as_ref().is_none_or(|kept| kept.tree == tree);
        match scope {
            None => over.extend(self.slots.values_mut().filter(is_over).filter_map(|slot| slot.start.take())),
            Some(scope) => {
                for id in scope.hook_signals() {
                    over.extend(self.slots.get_mut(id).filter(is_over).and_then(|slot| slot.start.take()));
                }
            }
        }
        over
    }

    /// Remembers that a control under `node` is bound to `id`.
    pub(crate) fn bound(&mut self, node: NodeId, id: SignalId) {
        self.bound_under.entry(node).or_default().insert(id);
    }

    /// Makes what the controls under `node` are bound to a secret.
    pub(crate) fn hide_under(&mut self, node: NodeId) {
        for id in self.bound_under.get(&node).cloned().unwrap_or_default() {
            self.hide(id);
        }
    }

    /// Makes `id` a secret, for life.
    pub(crate) fn hide(&mut self, id: SignalId) {
        self.never_write(id);
        if let Some(slot) = self.slots.get_mut(id) {
            slot.is_secret = true;
        }
    }

    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub(crate) fn is_secret(&self, id: SignalId) -> bool {
        self.slots.get(id).is_some_and(|slot| slot.is_secret)
    }

    /// Whether what is outside of every child is being built.
    pub(crate) fn set_building(&self, is_building: bool) {
        self.root.set_building(is_building);
    }

    /// Whether the first flush of this tree is still to come.
    pub(crate) fn is_building_all(&self) -> bool {
        self.root.is_building()
    }

    /// Never writes `id` down, whatever it is bound to later.
    pub(crate) fn of_component(&mut self, id: SignalId) {
        if let Some(slot) = self.slots.get_mut(id) {
            slot.is_component = true;
        }
    }

    pub(crate) fn never_write(&mut self, id: SignalId) {
        if let Some(slot) = self.slots.get_mut(id) {
            slot.is_never_written = true;
        }
    }

    /// What there is to write down of `id`: its line, its place, and what it holds or that nobody has touched it.
    pub(crate) fn saved_value(&self, id: SignalId) -> Option<(u64, u64, SavedValue)> {
        let slot = self.slots.get(id).filter(|slot| !slot.is_never_written)?;
        Some((slot.line, slot.place, slot.kept.as_ref()?.saved(slot.value.as_deref()?, slot.is_written)?))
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
        self.bound_under.clear();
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
        self.bound_under.remove(&node_id);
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
