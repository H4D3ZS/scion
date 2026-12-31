//! Built-in BLoC / Elm-style unidirectional state management (`Bloc`, `Store<B>`, `Effect<E>`,
//! `EffectContext<E>`, fine-grained `Selector<T>`, and `StoreObserver`).
//!
//! - `Store<B>` and `Selector<T>` are lightweight `Copy` handles backed by `Runtime`'s arena,
//!   requiring zero `Rc::clone` boilerplate inside UI callbacks.
//! - `Effect::delay` and `Effect::debounce` schedule directly on `Runtime`'s [`VirtualClock`]
//!   so tests and `scion mcp` execute asynchronous business flows deterministically in `0ms`.
//! - `store.select(...)` tracks slice equality (`PartialEq`) and marks **only** `NodeId`s
//!   subscribed to changed slices dirty.
//! - A store created while a [`keyed`](crate::UiContext::keyed) child is built, such as a routed
//!   screen, ends with it; an event that arrives after that is dropped.
//! - Debug transition history is strictly gated behind `#[cfg(debug_assertions)]` for zero
//!   overhead in `--release` binaries.

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;
#[cfg(debug_assertions)]
use std::collections::VecDeque;
use std::collections::{HashMap, HashSet, VecDeque as Queue};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};


use crate::clock::VirtualClock;
use crate::id::{Arena, SignalId, StoreId, TimerId, store_id_to_u64};
use crate::scope::{HookKind, line_of};
#[cfg(debug_assertions)]
use crate::secrets::mask_debug;
use crate::signal::{Signal, SignalStore, SignalStoreExt};

#[cfg(debug_assertions)]
const MAX_DEBUG_HISTORY: usize = 100;
const MAX_SYNC_EFFECT_STEPS: usize = 1024;

thread_local! {
    static ACTIVE_STORE_REGISTRY: RefCell<Option<Weak<RefCell<StoreRegistry>>>> = const { RefCell::new(None) };
}

/// Core BLoC / Elm-style state machine contract implemented by application business logic.
///
/// Mutates `Self::State` synchronously in response to `Self::Event` and returns an [`Effect`]
/// describing any follow-up events, delayed/debounced timers, or custom external side effects.
pub trait Bloc: 'static {
    /// Application state managed by this store.
    type State: 'static;
    /// Input event/action type dispatched into [`Self::reduce`].
    type Event: 'static;

    /// Pure state transition function returning follow-up [`Effect`]s.
    fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event>;
}

/// Declarative side-effect description returned by [`Bloc::reduce`].
pub struct Effect<E: 'static> {
    kind: EffectKind<E>,
}

/// Boxed one-shot custom effect closure (aliased to satisfy `clippy::type_complexity`).
type CustomEffect<E> = Box<dyn FnOnce(&mut EffectContext<E>)>;

/// Boxed background task closure receiving a [`TaskHandle<E>`] to feed events back onto the
/// UI thread (aliased to satisfy `clippy::type_complexity`).
type TaskClosure<E> = Box<dyn FnOnce(TaskHandle<E>) + Send>;

enum EffectKind<E: 'static> {
    None,
    Emit(E),
    Batch(Vec<Effect<E>>),
    Delay { ms: u64, event: E },
    Debounce { key: String, ms: u64, event: E },
    Custom(CustomEffect<E>),
    Task(TaskClosure<E>),
}

impl<E: 'static> Default for Effect<E> {
    #[inline]
    fn default() -> Self {
        Self::none()
    }
}

impl<E: 'static> Effect<E> {
    /// No follow-up effect.
    #[inline]
    pub fn none() -> Self {
        Self {
            kind: EffectKind::None,
        }
    }

    /// Emits an immediate synchronous follow-up event processed in FIFO order.
    #[inline]
    pub fn emit(event: E) -> Self {
        Self {
            kind: EffectKind::Emit(event),
        }
    }

    /// Combines multiple effects to execute in deterministic order.
    #[inline]
    pub fn batch(effects: Vec<Effect<E>>) -> Self {
        Self {
            kind: EffectKind::Batch(effects),
        }
    }

    /// Schedules `event` to be dispatched after `ms` milliseconds on [`VirtualClock`].
    ///
    /// Under tests and `scion mcp`, `advance_clock(ms)` fires this effect deterministically in `0ms`.
    #[inline]
    pub fn delay(ms: u64, event: E) -> Self {
        Self {
            kind: EffectKind::Delay { ms, event },
        }
    }

    /// Schedules (or resets) a keyed debounced `event` on [`VirtualClock`], coalescing rapid
    /// dispatches sharing the same `key` on this store.
    #[inline]
    pub fn debounce(key: impl Into<String>, ms: u64, event: E) -> Self {
        Self {
            kind: EffectKind::Debounce {
                key: key.into(),
                ms,
                event,
            },
        }
    }

    /// Clean escape hatch for external/async/network/platform side effects without coupling
    /// `scion-core` to any async runtime.
    ///
    /// Accepts either a plain closure (`|ctx| ...`) or a `Box<dyn FnOnce(&mut EffectContext<E>)>`.
    #[inline]
    pub fn custom(f: impl FnOnce(&mut EffectContext<E>) + 'static) -> Self {
        Self {
            kind: EffectKind::Custom(Box::new(f)),
        }
    }

    /// Spawns executor-agnostic background work that feeds typed events back into
    /// [`Bloc::reduce`] on the UI thread.
    ///
    /// The closure runs on whichever [`TaskSpawner`] the platform host registered via
    /// [`crate::Runtime::set_task_spawner`] (GCD / a thread pool / a web microtask); with no
    /// spawner set it runs inline for deterministic headless execution under `scion verify`,
    /// `scion mcp`, and tests. Call [`TaskHandle::dispatch`] from the background thread to
    /// enqueue an event onto the thread-safe inbox and wake the UI thread via the registered
    /// [`MainThreadWaker`]. `scion-core` pulls in zero async-runtime dependencies.
    #[inline]
    pub fn task(f: impl FnOnce(TaskHandle<E>) + Send + 'static) -> Self
    where
        E: Send,
    {
        Self {
            kind: EffectKind::Task(Box::new(f)),
        }
    }
}

/// Platform host hook that schedules [`crate::Runtime::drain_inbox`] to run on the UI thread,
/// draining background-task events with zero polling timers.
///
/// Implemented by each platform: GCD main-queue `dispatch_async_f` on iOS, a
/// `Handler(Looper.getMainLooper()).post(...)` JNI callback on Android, and a
/// microtask / `requestAnimationFrame` callback on Web. Headless hosts (`scion verify`,
/// `scion mcp`, tests) drain deterministically instead of waking.
pub trait MainThreadWaker: Send + Sync + 'static {
    /// Requests that the UI thread drain the async event inbox as soon as possible.
    fn wake(&self);
}

/// Type-erased, `Send` message executed on the UI thread to deliver one background event.
type InboxMessage = Box<dyn FnOnce() + Send>;

/// Thread-safe inbox of pending UI-thread dispatch messages produced by background tasks.
pub(crate) type AsyncInbox = Arc<Mutex<Vec<InboxMessage>>>;

/// Background-task spawner injected by a platform host (GCD global queue, Android executor,
/// `std::thread`, or a web microtask adapter).
pub type TaskSpawner = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

/// Thread-safe async coordination hub (inbox + waker + spawner) owned by [`StoreRegistry`].
pub(crate) struct AsyncHub {
    pub(crate) inbox: AsyncInbox,
    pub(crate) waker: Option<Arc<dyn MainThreadWaker>>,
    pub(crate) spawner: Option<TaskSpawner>,
}

impl Default for AsyncHub {
    fn default() -> Self {
        Self {
            inbox: Arc::new(Mutex::new(Vec::new())),
            waker: None,
            spawner: None,
        }
    }
}

/// Type-erased UI-thread event sink shared with background tasks (aliased for
/// `clippy::type_complexity`).
type EventSink = Arc<dyn Fn(Box<dyn Any + Send>) + Send + Sync>;

/// `Send + Sync` handle passed into an [`Effect::task`] closure for dispatching typed events
/// back into the originating [`Store`] from any background thread.
///
/// Events are transported type-erased as `Box<dyn Any + Send>` across the thread boundary and
/// downcast back to the concrete event type on the UI thread, so the thread-local store registry
/// is only ever touched on the UI thread.
pub struct TaskHandle<E: 'static> {
    sink: EventSink,
    _marker: PhantomData<fn() -> E>,
}

impl<E: 'static> Clone for TaskHandle<E> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            sink: Arc::clone(&self.sink),
            _marker: PhantomData,
        }
    }
}

impl<E: 'static> fmt::Debug for TaskHandle<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskHandle")
            .field("event", &type_name::<E>())
            .finish()
    }
}

impl<E: Send + 'static> TaskHandle<E> {
    /// Enqueues `event` onto the thread-safe inbox and wakes the UI thread so it is reduced
    /// into the originating store on the next drain.
    #[inline]
    pub fn dispatch(&self, event: E) {
        (self.sink)(Box::new(event));
    }
}

/// Cloneable event dispatcher handle obtained from [`EffectContext::dispatcher`] for deferred
/// or external callbacks that dispatch events back into a [`Store`] upon completion.
pub struct EffectDispatcher<E: 'static> {
    dispatch_fn: Rc<dyn Fn(E)>,
}

impl<E: 'static> Clone for EffectDispatcher<E> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            dispatch_fn: Rc::clone(&self.dispatch_fn),
        }
    }
}

impl<E: 'static> EffectDispatcher<E> {
    /// Creates an [`EffectDispatcher<E>`] backed by an arbitrary callback function.
    ///
    /// Useful for host mocks, tests, and platform bridges such as `PushToken` or `DeepLinks`.
    #[inline]
    pub fn from_fn(f: impl Fn(E) + 'static) -> Self {
        Self {
            dispatch_fn: Rc::new(f),
        }
    }

    /// Dispatches `event` back into the originating [`Store`].
    #[inline]
    pub fn dispatch(&self, event: E) {
        (self.dispatch_fn)(event);
    }
}

/// Builds a type-erased UI-thread [`EventSink`] delivering `B::Event`s enqueued from a
/// background thread into `store` via the thread-local registry on the next inbox drain.
///
/// Events cross the thread boundary type-erased as `Box<dyn Any + Send>` and are downcast back
/// to `B::Event` on the UI thread, so `B::Event` need not itself be `Send` here — only at the
/// [`Effect::task`] / [`TaskHandle::dispatch`] call sites.
fn make_event_sink<B: Bloc>(
    inbox: AsyncInbox,
    waker: Option<Arc<dyn MainThreadWaker>>,
    store: Store<B>,
) -> EventSink {
    Arc::new(move |boxed_any: Box<dyn Any + Send>| {
        if let Ok(mut queue) = inbox.lock() {
            queue.push(Box::new(move || {
                if let Ok(event) = boxed_any.downcast::<B::Event>() {
                    store.dispatch(*event);
                }
            }));
        }
        if let Some(w) = &waker {
            w.wake();
        }
    })
}

/// Builds a standalone [`TaskHandle`] bound to `store_id`, for platform bridges (push tokens,
/// deep links, sensors) that dispatch events into a store from an arbitrary background thread.
pub(crate) fn make_task_handle<B: Bloc>(
    registry: &Rc<RefCell<StoreRegistry>>,
    store_id: StoreId,
) -> TaskHandle<B::Event> {
    let (inbox, waker) = {
        let reg = registry.borrow();
        (Arc::clone(&reg.async_hub.inbox), reg.async_hub.waker.clone())
    };
    TaskHandle {
        sink: make_event_sink::<B>(inbox, waker, Store::<B>::from_id(store_id)),
        _marker: PhantomData,
    }
}

/// Builds an [`EffectDispatcher`] bound to `store_id` on `registry`.
pub(crate) fn make_store_dispatcher<B: Bloc>(
    registry: &Rc<RefCell<StoreRegistry>>,
    store_id: StoreId,
) -> EffectDispatcher<B::Event> {
    let weak_reg = Rc::downgrade(registry);
    EffectDispatcher {
        dispatch_fn: Rc::new(move |ev: B::Event| {
            if let Some(reg) = weak_reg.upgrade() {
                dispatch_on_registry::<B>(&reg, store_id, ev);
            }
        }),
    }
}

/// Execution context passed into [`Effect::custom`] closures.
pub struct EffectContext<E: 'static> {
    sync_queue: Queue<E>,
    dispatcher: EffectDispatcher<E>,
    clock_hub: Rc<RefCell<ClockHub>>,
}

impl<E: 'static> EffectContext<E> {
    /// Dispatches a follow-up `event` into the store.
    #[inline]
    pub fn dispatch(&mut self, event: E) {
        self.sync_queue.push_back(event);
    }

    /// Returns a cloneable [`EffectDispatcher<E>`] that can dispatch events asynchronously
    /// after the custom effect closure returns.
    #[inline]
    pub fn dispatcher(&self) -> EffectDispatcher<E> {
        self.dispatcher.clone()
    }

    /// Returns the current [`VirtualClock`] timestamp in milliseconds.
    #[inline]
    pub fn now_ms(&self) -> u64 {
        self.clock_hub.borrow().clock.now_ms()
    }
}

/// Optional store interceptor hook (analogous to Flutter's `BlocObserver`) for logging,
/// analytics, or persistence middleware.
pub trait StoreObserver: 'static {
    /// Called immediately before [`Bloc::reduce`] executes for an incoming event.
    fn on_event(&mut self, store_id: StoreId, store_name: &str, event: &dyn Any) {
        let _ = (store_id, store_name, event);
    }

    /// Called immediately after [`Bloc::reduce`] and selector diffing complete.
    fn on_transition(
        &mut self,
        store_id: StoreId,
        store_name: &str,
        state: &dyn Any,
        changed_selectors: usize,
    ) {
        let _ = (store_id, store_name, state, changed_selectors);
    }
}

/// Lightweight, `Copy` handle to a BLoC [`Store`] managed by [`crate::Runtime`].
///
/// Closures and native event callbacks can capture `Store<B>` directly (`move || store.dispatch(...)`)
/// with zero `Rc::clone` boilerplate.
pub struct Store<B: Bloc> {
    id: StoreId,
    _marker: PhantomData<fn() -> B>,
}

impl<B: Bloc> Copy for Store<B> {}

impl<B: Bloc> Clone for Store<B> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<B: Bloc> fmt::Debug for Store<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("id", &self.id)
            .field("bloc", &type_name::<B>())
            .finish()
    }
}

impl<B: Bloc> PartialEq for Store<B> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<B: Bloc> Eq for Store<B> {}

impl<B: Bloc> Hash for Store<B> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl<B: Bloc> Store<B> {
    #[inline]
    pub(crate) fn from_id(id: StoreId) -> Self {
        Self {
            id,
            _marker: PhantomData,
        }
    }

    /// Returns the underlying generational [`StoreId`].
    #[inline]
    pub fn id(self) -> StoreId {
        self.id
    }

    /// Dispatches `event` into `B::reduce`, updates only changed [`Selector`] slices,
    /// notifies registered [`StoreObserver`]s, and executes returned [`Effect`]s.
    pub fn dispatch(self, event: B::Event) {
        with_active_store_registry(|registry| dispatch_on_registry::<B>(registry, self.id, event));
    }

    /// Borrows the current full `B::State` immutably.
    pub fn with_state<R>(self, f: impl FnOnce(&B::State) -> R) -> R {
        with_active_store_registry(|registry| with_state_on_registry::<B, R>(registry, self.id, f))
    }

    /// Dispatches `event`, then runs `callback` only if `predicate` holds against the resulting
    /// state — a clean post-mutation hook for navigation and side effects (e.g.
    /// `store.then_if(Auth::SignIn(creds), |s| s.is_authenticated, move || router.replace(Home))`
    /// navigates only once the reducer actually authenticated).
    ///
    /// The mutation always runs; `callback` is skipped when `predicate` is `false`.
    pub fn then_if(
        self,
        event: B::Event,
        predicate: impl FnOnce(&B::State) -> bool,
        callback: impl FnOnce(),
    ) {
        self.dispatch(event);
        if self.with_state(predicate) {
            callback();
        }
    }

    /// Clones and returns the current full `B::State`.
    pub fn state(self) -> B::State
    where
        B::State: Clone,
    {
        self.with_state(Clone::clone)
    }

    /// Creates a fine-grained, `Copy` [`Selector<T>`] projecting a slice of `B::State`.
    ///
    /// When `store.dispatch(event)` runs, this selector is re-evaluated and compared via
    /// `PartialEq`; only `NodeId`s subscribed to selectors whose projected value actually changed
    /// are marked dirty.
    pub fn select<T: PartialEq + Clone + 'static>(
        self,
        selector: impl Fn(&B::State) -> T + 'static,
    ) -> Selector<T> {
        with_active_store_registry(|registry| {
            select_on_registry::<B, T>(registry, self.id, selector)
        })
    }
}

/// Lightweight, `Copy` handle to a fine-grained derived slice of a [`Store`]'s state.
///
/// Reading via [`Selector::get`] or [`Selector::with`] inside a reactive UI closure subscribes
/// the active [`crate::NodeId`] solely to this slice.
pub struct Selector<T: 'static> {
    signal: Signal<T>,
}

impl<T: 'static> Copy for Selector<T> {}

impl<T: 'static> Clone for Selector<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> fmt::Debug for Selector<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Selector")
            .field("signal", &self.signal)
            .finish()
    }
}

impl<T: 'static> PartialEq for Selector<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.signal == other.signal
    }
}

impl<T: 'static> Eq for Selector<T> {}

impl<T: 'static> Hash for Selector<T> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.signal.hash(state);
    }
}

impl<T: 'static> Selector<T> {
    #[inline]
    pub(crate) fn from_signal(signal: Signal<T>) -> Self {
        Self { signal }
    }

    /// Returns the underlying [`SignalId`] used for dependency tracking.
    #[inline]
    pub fn id(self) -> SignalId {
        self.signal.id()
    }

    /// Reads the selected slice by cloning it and subscribing the active reactive node.
    #[inline]
    pub fn get(self) -> T
    where
        T: Clone,
    {
        self.signal.get()
    }

    /// Reads the selected slice without registering a reactive dependency.
    #[inline]
    pub fn get_untracked(self) -> T
    where
        T: Clone,
    {
        self.signal.get_untracked()
    }

    /// Borrows the selected slice immutably and subscribes the active reactive node.
    #[inline]
    pub fn with<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.signal.with(f)
    }

    /// Borrows the selected slice immutably without registering a reactive dependency.
    #[inline]
    pub fn with_untracked<R>(self, f: impl FnOnce(&T) -> R) -> R {
        self.signal.with_untracked(f)
    }
}

/// Debug snapshot of one registered [`Store`] exposed to `scion mcp` (`get_stores`).
#[cfg(debug_assertions)]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StoreDebugSnapshot {
    /// Generational `u64` store identifier.
    pub store_id: u64,
    /// Rust type name of the [`Bloc`] implementation.
    pub store_name: String,
    /// Number of active fine-grained [`Selector`] subscriptions on this store.
    pub selector_count: usize,
    /// `Debug`-formatted representation of the current state, without the values that are named after a
    /// secret or look like one.
    pub state_debug: String,
}

/// Single debug state transition recorded in the bounded action history ring buffer.
#[cfg(debug_assertions)]
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StoreTransitionRecord {
    /// [`VirtualClock`] timestamp in milliseconds when the transition ran.
    pub timestamp_ms: u64,
    /// Generational `u64` store identifier.
    pub store_id: u64,
    /// Rust type name of the [`Bloc`] implementation.
    pub store_name: String,
    /// `Debug`-formatted representation of the dispatched event, masked like [`Self::state_debug`].
    pub event_debug: String,
    /// `Debug`-formatted representation of the resulting state, masked like
    /// [`StoreDebugSnapshot::state_debug`].
    pub state_debug: String,
}

/// Shared clock + timer callback hub allowing `Runtime::advance_clock` and `Effect::delay`/
/// `Effect::debounce` to schedule deterministic timers without borrow conflicts.
#[derive(Default)]
pub(crate) struct ClockHub {
    pub(crate) clock: VirtualClock,
    pub(crate) callbacks: HashMap<TimerId, Box<dyn FnMut()>>,
    /// Per-frame callbacks, given the presentation time of the frame they run for; returning
    /// `false` ends the loop.
    pub(crate) frame_callbacks: HashMap<TimerId, Box<dyn FnMut(u64) -> bool>>,
}

impl ClockHub {
    /// Takes out everything that repeats. The builder of the next tree starts it again, and a second
    /// one next to it would never end.
    #[must_use]
    pub(crate) fn take_repeating(&mut self) -> Vec<Box<dyn Any>> {
        let mut dropped: Vec<Box<dyn Any>> = Vec::new();
        for id in self.clock.repeating() {
            self.clock.cancel_timer(id);
            dropped.extend(self.callbacks.remove(&id).map(|callback| Box::new(callback) as Box<dyn Any>));
            dropped.extend(self.frame_callbacks.remove(&id).map(|callback| Box::new(callback) as Box<dyn Any>));
        }
        dropped
    }
}

type SelectorUpdater = Box<dyn Fn(&dyn Any, &Rc<RefCell<SignalStore>>) -> bool>;
#[cfg(debug_assertions)]
type AnyFormatter = Box<dyn Fn(&dyn Any) -> String>;

struct StoreEntry {
    name: &'static str,
    state: Option<Box<dyn Any>>,
    /// Each selected slice: the signal that holds it and what brings it up to date.
    selectors: Vec<(SignalId, SelectorUpdater)>,
    #[cfg(debug_assertions)]
    state_formatter: Option<AnyFormatter>,
    #[cfg(debug_assertions)]
    event_formatter: Option<AnyFormatter>,
}

/// Type-erased BLoC store arena owned by [`crate::Runtime`].
pub(crate) struct StoreRegistry {
    slots: Arena<StoreId, StoreEntry>,
    /// The stores of each type, in the order they were created.
    by_type: HashMap<TypeId, Vec<StoreId>>,
    observers: Vec<Box<dyn StoreObserver>>,
    signals: Rc<RefCell<SignalStore>>,
    clock_hub: Rc<RefCell<ClockHub>>,
    async_hub: AsyncHub,
    #[cfg(debug_assertions)]
    history: VecDeque<StoreTransitionRecord>,
}

impl StoreRegistry {
    pub(crate) fn new(
        signals: Rc<RefCell<SignalStore>>,
        clock_hub: Rc<RefCell<ClockHub>>,
    ) -> Self {
        Self {
            slots: Arena::default(),
            by_type: HashMap::new(),
            observers: Vec::new(),
            signals,
            clock_hub,
            async_hub: AsyncHub::default(),
            #[cfg(debug_assertions)]
            history: VecDeque::with_capacity(MAX_DEBUG_HISTORY),
        }
    }

    /// Registers the platform [`MainThreadWaker`] used to flush background-task events.
    pub(crate) fn set_waker(&mut self, waker: Arc<dyn MainThreadWaker>) {
        self.async_hub.waker = Some(waker);
    }

    /// Registers the platform background-task [`TaskSpawner`]; `None` restores inline execution.
    pub(crate) fn set_task_spawner(&mut self, spawner: Option<TaskSpawner>) {
        self.async_hub.spawner = spawner;
    }

    /// Returns a clone of the shared thread-safe inbox handle.
    pub(crate) fn inbox(&self) -> AsyncInbox {
        Arc::clone(&self.async_hub.inbox)
    }

    /// Returns a clone of the registered [`MainThreadWaker`], if any.
    pub(crate) fn waker(&self) -> Option<Arc<dyn MainThreadWaker>> {
        self.async_hub.waker.clone()
    }

    /// Returns the number of background-task messages currently queued in the inbox.
    pub(crate) fn pending_inbox_len(&self) -> usize {
        self.async_hub
            .inbox
            .lock()
            .map(|q| q.len())
            .unwrap_or(0)
    }

    /// The store that the running hook made in the tree before this one.
    fn kept_store<B: Bloc>(&mut self, line: u64) -> Option<Store<B>> {
        let scope = self.signals.borrow().hook_scope();
        let id = std::iter::from_fn(|| scope.kept_store(line)).find(|id| self.slots.contains_key(*id))?;
        self.note_created::<B>(id, line);
        Some(Store::from_id(id))
    }

    #[track_caller]
    pub(crate) fn create_store<B: Bloc>(&mut self, initial_state: B::State) -> Store<B> {
        let line = line_of(TypeId::of::<B>(), std::panic::Location::caller());
        if let Some(kept) = self.kept_store::<B>(line) {
            return kept;
        }
        let id = self.slots.insert(StoreEntry {
            name: type_name::<B>(),
            state: Some(Box::new(initial_state)),
            selectors: Vec::new(),
            #[cfg(debug_assertions)]
            state_formatter: None,
            #[cfg(debug_assertions)]
            event_formatter: None,
        });
        self.note_created::<B>(id, line);
        Store::from_id(id)
    }

    /// Makes `id` the store [`Self::try_use_store`] finds, and gives it to the open scope.
    fn note_created<B: Bloc>(&mut self, id: StoreId, line: u64) {
        let of_type = self.by_type.entry(TypeId::of::<B>()).or_default();
        of_type.retain(|other| *other != id);
        of_type.push(id);
        let signals = self.signals.borrow();
        signals.hook_scope().made_store(line, id);
        if let Some(scope) = signals.scope() {
            scope.own_store(id);
        }
    }

    /// Takes out the stores and the selectors of `signals` that a closed screen owned. A store of
    /// the same type that was there before is the one `use_store` finds again. The caller drops the
    /// result once the registry is free: a state may hold something that dispatches.
    #[must_use]
    pub(crate) fn dispose(&mut self, stores: &[StoreId], signals: &[SignalId]) -> Vec<Box<dyn Any>> {
        let mut dropped: Vec<Box<dyn Any>> = Vec::new();
        for entry in stores.iter().filter_map(|id| self.slots.remove(*id)) {
            dropped.extend(entry.state);
            dropped.push(Box::new(entry.selectors));
        }
        if !dropped.is_empty() {
            for created in self.by_type.values_mut() {
                created.retain(|id| self.slots.contains_key(*id));
            }
        }
        if !signals.is_empty() {
            let gone: HashSet<SignalId> = signals.iter().copied().collect();
            for entry in self.slots.values_mut() {
                let (over, live) = std::mem::take(&mut entry.selectors).into_iter().partition::<Vec<_>, _>(|(id, _)| gone.contains(id));
                entry.selectors = live;
                if !over.is_empty() {
                    dropped.push(Box::new(over));
                }
            }
        }
        dropped
    }

    #[track_caller]
    pub(crate) fn create_debug_store<B>(&mut self, initial_state: B::State) -> Store<B>
    where
        B: Bloc,
        B::State: fmt::Debug,
        B::Event: fmt::Debug,
    {
        let line = line_of(TypeId::of::<B>(), std::panic::Location::caller());
        if let Some(kept) = self.kept_store::<B>(line) {
            return kept;
        }
        let id = self.slots.insert(StoreEntry {
            name: type_name::<B>(),
            state: Some(Box::new(initial_state)),
            selectors: Vec::new(),
            #[cfg(debug_assertions)]
            state_formatter: Some(Box::new(|any| {
                any.downcast_ref::<B::State>()
                    .map(|s| format!("{s:?}"))
                    .unwrap_or_else(|| "<unavailable>".to_string())
            })),
            #[cfg(debug_assertions)]
            event_formatter: Some(Box::new(|any| {
                any.downcast_ref::<B::Event>()
                    .map(|e| format!("{e:?}"))
                    .unwrap_or_else(|| "<unavailable>".to_string())
            })),
        });
        self.note_created::<B>(id, line);
        Store::from_id(id)
    }

    pub(crate) fn try_use_store<B: Bloc>(&self) -> Option<Store<B>> {
        let id = *self.by_type.get(&TypeId::of::<B>())?.last()?;
        self.slots.contains_key(id).then(|| Store::from_id(id))
    }

    pub(crate) fn add_observer(&mut self, observer: impl StoreObserver) {
        self.observers.push(Box::new(observer));
    }

    /// Takes the observers out, for a builder that adds them again.
    #[must_use]
    pub(crate) fn take_observers(&mut self) -> Vec<Box<dyn StoreObserver>> {
        std::mem::take(&mut self.observers)
    }

    #[inline]
    pub(crate) fn store_count(&self) -> usize {
        self.slots.len()
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_snapshots(&self) -> Vec<StoreDebugSnapshot> {
        self.slots
            .iter()
            .map(|(id, entry)| {
                let state_debug = match (&entry.state, &entry.state_formatter) {
                    (Some(state), Some(fmt_fn)) => mask_debug(&fmt_fn(state.as_ref())),
                    (Some(_), None) => format!("<{}>", entry.name),
                    (None, _) => "<reducing>".to_string(),
                };
                StoreDebugSnapshot {
                    store_id: store_id_to_u64(id),
                    store_name: entry.name.to_string(),
                    selector_count: entry.selectors.len(),
                    state_debug,
                }
            })
            .collect()
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_history(&self) -> Vec<StoreTransitionRecord> {
        // Masked when someone asks and not at each event, which has to stay cheap.
        let masked = |record: &StoreTransitionRecord| StoreTransitionRecord {
            event_debug: mask_debug(&record.event_debug),
            state_debug: mask_debug(&record.state_debug),
            ..record.clone()
        };
        self.history.iter().map(masked).collect()
    }

    #[cfg(debug_assertions)]
    fn push_history(&mut self, record: StoreTransitionRecord) {
        if self.history.len() >= MAX_DEBUG_HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(record);
    }
}

/// RAII guard restoring the previously bound thread-local [`StoreRegistry`].
pub(crate) struct StoreRegistryGuard {
    previous: Option<Weak<RefCell<StoreRegistry>>>,
}

impl Drop for StoreRegistryGuard {
    fn drop(&mut self) {
        ACTIVE_STORE_REGISTRY.with(|cell| {
            *cell.borrow_mut() = self.previous.take();
        });
    }
}

pub(crate) fn install_default_store_registry(registry: &Rc<RefCell<StoreRegistry>>) {
    ACTIVE_STORE_REGISTRY.with(|cell| {
        *cell.borrow_mut() = Some(Rc::downgrade(registry));
    });
}

pub(crate) fn enter_store_registry(registry: &Rc<RefCell<StoreRegistry>>) -> StoreRegistryGuard {
    let previous =
        ACTIVE_STORE_REGISTRY.with(|cell| cell.borrow_mut().replace(Rc::downgrade(registry)));
    StoreRegistryGuard { previous }
}

fn with_active_store_registry<R>(f: impl FnOnce(&Rc<RefCell<StoreRegistry>>) -> R) -> R {
    let registry = ACTIVE_STORE_REGISTRY
        .with(|cell| cell.borrow().as_ref().and_then(Weak::upgrade))
        .expect("Store accessed outside of a live scion_core::Runtime");
    f(&registry)
}

/// The clock of the active runtime.
pub(crate) fn active_clock_hub() -> Rc<RefCell<ClockHub>> {
    with_active_store_registry(|registry| Rc::clone(&registry.borrow().clock_hub))
}

/// Asks the host for a flush, if there is a host.
pub(crate) fn wake_main() {
    let waker = with_active_store_registry(|registry| registry.borrow().waker());
    if let Some(waker) = waker {
        waker.wake();
    }
}

/// RAII guard guaranteeing extracted store state is put back even if `Bloc::reduce` panics.
struct StoreStateRestoreGuard<'a> {
    registry: &'a Rc<RefCell<StoreRegistry>>,
    id: StoreId,
    boxed: Option<Box<dyn Any>>,
}

impl Drop for StoreStateRestoreGuard<'_> {
    fn drop(&mut self) {
        if let Some(boxed) = self.boxed.take() {
            let mut reg = self.registry.borrow_mut();
            if let Some(entry) = reg.slots.get_mut(self.id) {
                entry.state = Some(boxed);
            }
        }
    }
}

pub(crate) fn with_state_on_registry<B: Bloc, R>(
    registry: &Rc<RefCell<StoreRegistry>>,
    id: StoreId,
    f: impl FnOnce(&B::State) -> R,
) -> R {
    let reg = registry.borrow();
    let entry = reg
        .slots
        .get(id)
        .expect("attempted to read a disposed or unknown Store");
    let any = entry
        .state
        .as_ref()
        .expect("re-entrant read of Store currently inside Bloc::reduce");
    let typed = any
        .downcast_ref::<B::State>()
        .expect("Store state type mismatch");
    f(typed)
}

/// Replaces a store's state outside `Bloc::reduce` and refreshes its selectors.
/// Returns `false` when the store is gone or is mid-reduce.
pub(crate) fn replace_state_on_registry<B: Bloc>(
    registry: &Rc<RefCell<StoreRegistry>>,
    id: StoreId,
    state: B::State,
) -> bool {
    let mut reg = registry.borrow_mut();
    let Some(slot) = reg.slots.get_mut(id).and_then(|entry| entry.state.as_mut()) else {
        return false;
    };
    *slot = Box::new(state);
    drop(reg);

    let reg = registry.borrow();
    if let Some(entry) = reg.slots.get(id)
        && let Some(state) = entry.state.as_ref()
    {
        for (_, updater) in &entry.selectors {
            updater(state.as_ref(), &reg.signals);
        }
    }
    true
}

pub(crate) fn select_on_registry<B: Bloc, T: PartialEq + Clone + 'static>(
    registry: &Rc<RefCell<StoreRegistry>>,
    id: StoreId,
    selector: impl Fn(&B::State) -> T + 'static,
) -> Selector<T> {
    let (signals, initial_slice) = {
        let reg = registry.borrow();
        let entry = reg
            .slots
            .get(id)
            .expect("attempted to select from a disposed or unknown Store");
        let state = entry
            .state
            .as_ref()
            .and_then(|s| s.downcast_ref::<B::State>())
            .expect("Store state unavailable or type mismatch");
        (Rc::clone(&reg.signals), selector(state))
    };

    let (signal, unused) = signals.hook(HookKind::Slice, initial_slice);
    if let Some(slice) = unused {
        signals.set_if_changed(signal, slice);
        for entry in registry.borrow_mut().slots.values_mut() {
            entry.selectors.retain(|(id, _)| *id != signal.id());
        }
    }
    let updater: SelectorUpdater = Box::new(move |any_state, signal_store| {
        if let Some(state) = any_state.downcast_ref::<B::State>() {
            let next = selector(state);
            signal_store.set_if_changed(signal, next)
        } else {
            false
        }
    });

    registry
        .borrow_mut()
        .slots
        .get_mut(id)
        .expect("Store missing during selector registration")
        .selectors
        .push((signal.id(), updater));

    Selector::from_signal(signal)
}

pub(crate) fn dispatch_on_registry<B: Bloc>(
    registry: &Rc<RefCell<StoreRegistry>>,
    id: StoreId,
    initial_event: B::Event,
) {
    let mut pending_events = Queue::new();
    pending_events.push_back(initial_event);

    let mut steps = 0usize;
    while let Some(event) = pending_events.pop_front() {
        steps += 1;
        assert!(
            steps <= MAX_SYNC_EFFECT_STEPS,
            "exceeded {MAX_SYNC_EFFECT_STEPS} chained synchronous Store effects (possible infinite Effect::emit loop)"
        );

        // A late event (a delay, a background task) finds the screen that owned the store closed.
        let Some(store_name) = registry.borrow().slots.get(id).map(|entry| entry.name) else {
            return;
        };

        #[cfg(debug_assertions)]
        let event_debug = {
            let reg = registry.borrow();
            reg.slots
                .get(id)
                .and_then(|entry| entry.event_formatter.as_ref())
                .map(|fmt_fn| fmt_fn(&event))
                .unwrap_or_else(|| format!("<{}::Event>", store_name))
        };

        // 1. Notify StoreObservers before reduction (outside registry borrow).
        let mut observers = std::mem::take(&mut registry.borrow_mut().observers);
        for obs in &mut observers {
            obs.on_event(id, store_name, &event);
        }
        registry.borrow_mut().observers.splice(0..0, observers);

        // 2. Extract state temporarily so `Bloc::reduce` runs with zero active RefCell borrows.
        let boxed_state = {
            let mut reg = registry.borrow_mut();
            let entry = reg
                .slots
                .get_mut(id)
                .expect("Store missing during dispatch");
            entry
                .state
                .take()
                .expect("re-entrant dispatch() on the same Store inside Bloc::reduce")
        };

        let mut restore_guard = StoreStateRestoreGuard {
            registry,
            id,
            boxed: Some(boxed_state),
        };
        let effect = {
            let typed_state = restore_guard
                .boxed
                .as_mut()
                .expect("state present in guard")
                .downcast_mut::<B::State>()
                .expect("Store state type mismatch");
            B::reduce(typed_state, event)
        };
        // Restore state back into the slot immediately after `reduce`.
        drop(restore_guard);

        // 3. Re-evaluate only registered selectors on this StoreId via `set_if_changed`.
        let (signals, clock_hub, changed_selectors) = {
            let reg = registry.borrow();
            let signals = Rc::clone(&reg.signals);
            let clock_hub = Rc::clone(&reg.clock_hub);
            let entry = reg.slots.get(id).expect("Store missing after reduce");
            let state_ref = entry
                .state
                .as_ref()
                .expect("Store state restored after reduce")
                .as_ref();
            let mut changed = 0usize;
            for (_, updater) in &entry.selectors {
                if updater(state_ref, &signals) {
                    changed += 1;
                }
            }
            (signals, clock_hub, changed)
        };
        let _ = signals;

        // 4. Record bounded debug action history (`#[cfg(debug_assertions)]` only).
        #[cfg(debug_assertions)]
        {
            let now_ms = clock_hub.borrow().clock.now_ms();
            let mut reg = registry.borrow_mut();
            let state_debug = reg
                .slots
                .get(id)
                .map(|entry| match (&entry.state, &entry.state_formatter) {
                    (Some(s), Some(fmt_fn)) => fmt_fn(s.as_ref()),
                    _ => format!("<{}::State>", store_name),
                })
                .unwrap_or_default();
            reg.push_history(StoreTransitionRecord {
                timestamp_ms: now_ms,
                store_id: store_id_to_u64(id),
                store_name: store_name.to_string(),
                event_debug,
                state_debug,
            });
        }

        // 5. Notify StoreObservers after transition + selector diffing.
        let mut observers = std::mem::take(&mut registry.borrow_mut().observers);
        if !observers.is_empty() {
            let reg = registry.borrow();
            let state_ref = reg
                .slots
                .get(id)
                .and_then(|e| e.state.as_ref())
                .expect("Store state present for observer");
            for obs in &mut observers {
                obs.on_transition(id, store_name, state_ref.as_ref(), changed_selectors);
            }
            drop(reg);
            registry.borrow_mut().observers.splice(0..0, observers);
        }

        // 6. Execute returned Effect<B::Event> (enqueueing sync follow-ups in FIFO order).
        execute_effect::<B>(registry, &clock_hub, id, effect, &mut pending_events);
    }
}

fn execute_effect<B: Bloc>(
    registry: &Rc<RefCell<StoreRegistry>>,
    clock_hub: &Rc<RefCell<ClockHub>>,
    id: StoreId,
    effect: Effect<B::Event>,
    pending_events: &mut Queue<B::Event>,
) {
    match effect.kind {
        EffectKind::None => {}
        EffectKind::Emit(next_event) => {
            pending_events.push_back(next_event);
        }
        EffectKind::Batch(effects) => {
            for sub in effects {
                execute_effect::<B>(registry, clock_hub, id, sub, pending_events);
            }
        }
        EffectKind::Delay { ms, event } => {
            let weak_reg = Rc::downgrade(registry);
            let mut event_slot = Some(event);
            let mut hub = clock_hub.borrow_mut();
            let timer_id = hub.clock.schedule_after(ms);
            hub.callbacks.insert(
                timer_id,
                Box::new(move || {
                    if let (Some(reg), Some(ev)) = (weak_reg.upgrade(), event_slot.take()) {
                        dispatch_on_registry::<B>(&reg, id, ev);
                    }
                }),
            );
        }
        EffectKind::Debounce { key, ms, event } => {
            let weak_reg = Rc::downgrade(registry);
            let mut event_slot = Some(event);
            let scoped_key = format!("store:{}:{key}", store_id_to_u64(id));
            let mut hub = clock_hub.borrow_mut();
            let timer_id = hub.clock.schedule_debounce(scoped_key, ms);
            hub.callbacks.insert(
                timer_id,
                Box::new(move || {
                    if let (Some(reg), Some(ev)) = (weak_reg.upgrade(), event_slot.take()) {
                        dispatch_on_registry::<B>(&reg, id, ev);
                    }
                }),
            );
        }
        EffectKind::Custom(handler) => {
            let weak_reg = Rc::downgrade(registry);
            let dispatcher = EffectDispatcher {
                dispatch_fn: Rc::new(move |ev: B::Event| {
                    if let Some(reg) = weak_reg.upgrade() {
                        dispatch_on_registry::<B>(&reg, id, ev);
                    }
                }),
            };
            let mut ctx = EffectContext {
                sync_queue: Queue::new(),
                dispatcher,
                clock_hub: Rc::clone(clock_hub),
            };
            handler(&mut ctx);
            pending_events.extend(ctx.sync_queue);
        }
        EffectKind::Task(task_fn) => {
            // Snapshot the thread-safe inbox + waker + spawner without holding the registry
            // borrow across the (possibly reentrant) spawn.
            let (inbox, waker, spawner) = {
                let reg = registry.borrow();
                (
                    Arc::clone(&reg.async_hub.inbox),
                    reg.async_hub.waker.clone(),
                    reg.async_hub.spawner.clone(),
                )
            };
            let store = Store::<B>::from_id(id);
            let handle = TaskHandle {
                sink: make_event_sink::<B>(inbox, waker, store),
                _marker: PhantomData,
            };
            match spawner {
                Some(spawn) => spawn(Box::new(move || task_fn(handle))),
                None => task_fn(handle),
            }
        }
    }
}
