//! Flat `SlotMap<NodeId, UiNode>` runtime, concrete `NodeBuilder<'_>`, event dispatch,
//! native view escape hatch hooks, and minimal-delta `MutationOp` emission.

use std::any::Any;
use std::cell::{Ref, RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use slotmap::SlotMap;

use crate::clock::VirtualClock;
use crate::embed::{GestureOwnership, NativeViewSlot, NavigationEvent, PlatformViewState, WebViewConfig, intersect};
use crate::focus::FocusManager;
use crate::id::{HandlerId, NodeId, SignalId, TimerId};
use crate::lifecycle::{LifecycleEvent, StateSnapshot};
use crate::media::{ImageFetcher, ImageLoader};
use crate::media::Rgba;
use crate::mutation::{
    A11yRole, ContentMode, EventKind, EventPayload, FontAsset, HapticStyle, ImageSource,
    IntoFontWeight, MutationOp, PanEvent, ProgressValue, ReturnKeyType, SpringSpec, SwipeDirection,
    TransitionSpec, WidgetKind,
};
use crate::node::Transform;
use crate::perf::DirtyKind;
use crate::node::{
    Align, BackgroundStyle, ContainerKind, Dimension, Frame, Justify, KeyboardBehavior,
    LayoutStyle, NodePatch, ResponsiveCondition, ResponsiveRule, ResponsiveStyle, ScrollAxis, Size,
    ResolvedTextStyle, UiNode, VisibilityStyle,
};
use crate::semantics::SemanticsNode;
use crate::signal::{Signal, SignalStore, SignalStoreExt, enter_store, install_default_store};
#[cfg(debug_assertions)]
use crate::store::{StoreDebugSnapshot, StoreTransitionRecord};
use crate::store::{
    Bloc, ClockHub, EffectDispatcher, MainThreadWaker, Store, StoreObserver, StoreRegistry,
    TaskHandle, TaskSpawner, enter_store_registry, install_default_store_registry,
    replace_state_on_registry, with_state_on_registry,
};
use crate::viewport::{FluidValue, Insets, Orientation, SizeClass, SizeTier, ThemeStyle, Viewport};

type ReactiveUpdater = Box<dyn Fn(&mut NodePatch<'_>)>;
type EventCallback = Box<dyn Fn(EventPayload)>;
type OnAppearHook = Box<dyn Fn()>;
type NativeViewHook = Box<dyn Fn(&mut dyn Any)>;
type LifecycleHandler = Box<dyn Fn(LifecycleEvent)>;
type SnapshotSink = Box<dyn Fn(StateSnapshot)>;
type DisposeHook = Box<dyn FnOnce()>;
type LazyItemBuilder = Box<dyn Fn(&mut UiContext<'_>, usize) -> NodeId>;

/// A store whose state survives process death through a [`StateSnapshot`].
struct PersistedStore {
    key: String,
    encode: Box<dyn Fn() -> String>,
    restore: Box<dyn Fn(&str) -> bool>,
}

/// Snapshot of the last state flushed to the native platform view for a mounted [`NodeId`].
#[derive(Clone, Debug, PartialEq)]
struct MountedSnapshot {
    text: Option<String>,
    image: Option<(ImageSource, ContentMode)>,
    a11y_label: Option<String>,
    a11y_role: A11yRole,
    a11y_hint: Option<String>,
    a11y_disabled: bool,
    test_id: Option<String>,
    web_view: Option<WebViewConfig>,
    platform_params: String,
    lazy_template: Option<(u32, usize)>,
    text_style: ResolvedTextStyle,
    background: BackgroundStyle,
    visibility: VisibilityStyle,
    frame: Option<Frame>,
    content_size: Option<Size>,
    event_handlers: BTreeMap<EventKind, HandlerId>,
    refreshing: bool,
    return_key_type: Option<ReturnKeyType>,
    transform: Option<Transform>,
    progress: Option<ProgressValue>,
}

/// Core Project Scion UI runtime owning the flat `SlotMap<NodeId, UiNode>` arena,
/// reactive [`Signal`] store, [`Viewport`] state, seekable [`VirtualClock`], and
/// frame-diffing [`MutationOp`] emitter.
pub struct Runtime {
    nodes: SlotMap<NodeId, UiNode>,
    root: Option<NodeId>,
    signals: Rc<RefCell<SignalStore>>,
    stores: Rc<RefCell<StoreRegistry>>,
    viewport: Viewport,
    theme_style: ThemeStyle,
    clock_hub: Rc<RefCell<ClockHub>>,
    reactive_updaters: HashMap<NodeId, ReactiveUpdater>,
    event_handlers: HashMap<HandlerId, EventCallback>,
    native_view_hooks: HashMap<NodeId, Vec<NativeViewHook>>,
    lazy_item_builders: HashMap<NodeId, LazyItemBuilder>,
    mounted: HashMap<NodeId, MountedSnapshot>,
    /// Set by [`Runtime::adopt_mounted_from`]: the next flush diffs every visible node.
    full_diff_pending: bool,
    /// Hidden subtrees whose diff is deferred until they are shown.
    deferred_diff: std::collections::HashSet<NodeId>,
    /// `async` tasks run on the UI thread (`cx.spawn`).
    executor: crate::exec::Executor,
    /// Off-screen subtrees restyled a few per frame after an adopted rebuild.
    offscreen_restyle: std::collections::VecDeque<NodeId>,
    pending_structural_ops: Vec<MutationOp>,
    next_handler_id: HandlerId,
    layout_dirty: bool,
    focus: FocusManager,
    image_loader: Option<ImageLoader>,
    on_appear_hooks: HashMap<NodeId, OnAppearHook>,
    dispose_hooks: HashMap<NodeId, Vec<DisposeHook>>,
    lifecycle_state: Option<LifecycleEvent>,
    lifecycle_handlers: Vec<LifecycleHandler>,
    persisted_stores: Vec<PersistedStore>,
    snapshot_sink: Option<SnapshotSink>,
    /// Keyed signals and extras captured across hot reloads (`scion dev`).
    #[cfg(any(debug_assertions, feature = "devtools"))]
    hot: RefCell<crate::hot::HotRegistry>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

impl Runtime {
    /// Creates a new [`Runtime`] with default [`Viewport`] and [`VirtualClock`] at `0ms`,
    /// binding its signal and store registries as the active thread-local context.
    pub fn new() -> Self {
        Self::with_viewport(Viewport::default())
    }

    /// Creates a new [`Runtime`] configured with a specific initial [`Viewport`].
    pub fn with_viewport(viewport: Viewport) -> Self {
        let signals = Rc::new(RefCell::new(SignalStore::default()));
        let clock_hub = Rc::new(RefCell::new(ClockHub::default()));
        let stores = Rc::new(RefCell::new(StoreRegistry::new(
            Rc::clone(&signals),
            Rc::clone(&clock_hub),
        )));
        install_default_store(&signals);
        install_default_store_registry(&stores);
        Self {
            nodes: SlotMap::with_key(),
            root: None,
            signals,
            stores,
            viewport,
            theme_style: ThemeStyle::Unified,
            clock_hub,
            reactive_updaters: HashMap::new(),
            event_handlers: HashMap::new(),
            native_view_hooks: HashMap::new(),
            lazy_item_builders: HashMap::new(),
            mounted: HashMap::new(),
            full_diff_pending: false,
            deferred_diff: std::collections::HashSet::new(),
            offscreen_restyle: std::collections::VecDeque::new(),
            executor: crate::exec::Executor::default(),
            pending_structural_ops: Vec::new(),
            next_handler_id: 0,
            layout_dirty: true,
            focus: FocusManager::new(),
            image_loader: None,
            on_appear_hooks: HashMap::new(),
            dispose_hooks: HashMap::new(),
            lifecycle_state: None,
            lifecycle_handlers: Vec::new(),
            persisted_stores: Vec::new(),
            snapshot_sink: None,
            #[cfg(any(debug_assertions, feature = "devtools"))]
            hot: RefCell::new(crate::hot::HotRegistry::default()),
        }
    }

    /// Runs `f` with this runtime's signal and store registries bound as the active thread-local
    /// context, restoring any previously active runtime on exit.
    pub fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        f()
    }

    /// Creates and registers a new BLoC [`Store<B>`] inside this runtime, making it accessible
    /// via [`Self::use_store`] / [`UiContext::use_store`] with zero provider tree nesting.
    pub fn create_store<B: Bloc>(&self, initial_state: B::State) -> Store<B> {
        self.stores.borrow_mut().create_store::<B>(initial_state)
    }

    /// Creates and registers a new BLoC [`Store<B>`] with debug inspection enabled
    /// (recording `Debug`-formatted events and state snapshots under `#[cfg(debug_assertions)]`
    /// for `scion mcp` `get_stores`).
    pub fn create_debug_store<B>(&self, initial_state: B::State) -> Store<B>
    where
        B: Bloc,
        B::State: fmt::Debug,
        B::Event: fmt::Debug,
    {
        self.stores
            .borrow_mut()
            .create_debug_store::<B>(initial_state)
    }

    /// Looks up the singleton [`Store<B>`] registered in this runtime by `TypeId`.
    ///
    /// # Panics
    /// Panics if no [`Store<B>`] has been created via [`Self::create_store`] or
    /// [`Self::create_debug_store`].
    pub fn use_store<B: Bloc>(&self) -> Store<B> {
        self.try_use_store::<B>().unwrap_or_else(|| {
            panic!(
                "Store<{}> not found in Runtime; register it with create_store::<{}>()",
                std::any::type_name::<B>(),
                std::any::type_name::<B>()
            )
        })
    }

    /// Looks up the singleton [`Store<B>`] registered in this runtime by `TypeId`, returning
    /// `None` if not yet registered.
    pub fn try_use_store<B: Bloc>(&self) -> Option<Store<B>> {
        self.stores.borrow().try_use_store::<B>()
    }

    /// Registers a [`StoreObserver`] middleware hook notified on every store event and transition.
    pub fn add_store_observer(&self, observer: impl StoreObserver) {
        self.stores.borrow_mut().add_observer(observer);
    }

    /// Returns a cloneable [`EffectDispatcher`] bound to `store`, suitable for feeding external
    /// platform events (`PushToken`, `DeepLinks`, webhooks, sensors) directly into a BLoC store.
    pub fn store_dispatcher<B: Bloc>(&self, store: Store<B>) -> EffectDispatcher<B::Event> {
        crate::store::make_store_dispatcher::<B>(&self.stores, store.id())
    }

    /// Turns application lifecycle events into events on `store`. `map` returns `None` for the ones
    /// the store ignores.
    pub fn on_lifecycle<B: Bloc>(
        &mut self,
        store: Store<B>,
        map: impl Fn(LifecycleEvent) -> Option<B::Event> + 'static,
    ) {
        self.lifecycle_handlers.push(Box::new(move |event| {
            if let Some(event) = map(event) {
                store.dispatch(event);
            }
        }));
    }

    /// The last foreground, inactive or background event received, or `None` before the first.
    #[inline]
    pub fn lifecycle_state(&self) -> Option<LifecycleEvent> {
        self.lifecycle_state
    }

    /// Delivers an application lifecycle event from the platform host to every
    /// [`Self::on_lifecycle`] store, then hands a fresh [`StateSnapshot`] to the
    /// [`Self::set_snapshot_sink`] callback when the app is backgrounded.
    ///
    /// Returns `false` without delivering anything when the app is already in that state, because
    /// hosts can report the same transition twice. Memory warnings are always delivered.
    pub fn dispatch_lifecycle(&mut self, event: LifecycleEvent) -> bool {
        if event == LifecycleEvent::LowMemory {
            if let Some(loader) = self.image_loader.as_mut() {
                loader.clear_cache();
            }
        } else if self.lifecycle_state.replace(event) == Some(event) {
            return false;
        }
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        for handler in &self.lifecycle_handlers {
            handler(event);
        }
        if event == LifecycleEvent::Background
            && let Some(sink) = &self.snapshot_sink
        {
            sink(self.snapshot_state());
        }
        true
    }

    /// Includes `store` in [`Self::snapshot_state`] under `key`. `decode` returns `None` for state
    /// it cannot read, such as state saved by an older version of the app.
    ///
    /// Snapshots are written to disk unencrypted. Keep tokens and passwords in `SecureStorage`.
    pub fn persist_store<B: Bloc>(
        &mut self,
        key: impl Into<String>,
        store: Store<B>,
        encode: impl Fn(&B::State) -> String + 'static,
        decode: impl Fn(&str) -> Option<B::State> + 'static,
    ) {
        let key = key.into();
        self.persisted_stores.retain(|entry| entry.key != key);
        let save_registry = Rc::clone(&self.stores);
        let load_registry = Rc::clone(&self.stores);
        self.persisted_stores.push(PersistedStore {
            key,
            encode: Box::new(move || {
                with_state_on_registry::<B, _>(&save_registry, store.id(), &encode)
            }),
            restore: Box::new(move |raw| {
                decode(raw).is_some_and(|state| {
                    replace_state_on_registry::<B>(&load_registry, store.id(), state)
                })
            }),
        });
    }

    /// Encodes the state of every [`Self::persist_store`] store.
    pub fn snapshot_state(&self) -> StateSnapshot {
        let mut snapshot = StateSnapshot::new();
        for entry in &self.persisted_stores {
            snapshot.insert(entry.key.clone(), (entry.encode)());
        }
        snapshot
    }

    /// Restores every [`Self::persist_store`] store that `snapshot` covers and whose state still
    /// decodes, updating the nodes that read it. Returns the number restored.
    pub fn restore_state(&mut self, snapshot: &StateSnapshot) -> usize {
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        self.persisted_stores
            .iter()
            .filter(|entry| {
                snapshot
                    .get(&entry.key)
                    .is_some_and(|raw| (entry.restore)(raw))
            })
            .count()
    }

    /// Sets the callback that saves the [`StateSnapshot`] taken each time the app is backgrounded.
    pub fn set_snapshot_sink(&mut self, sink: impl Fn(StateSnapshot) + 'static) {
        self.snapshot_sink = Some(Box::new(sink));
    }

    /// Where the native view mounted at `id` sits on screen, or `None` when `id` is not a laid-out
    /// [`WidgetKind::PlatformView`].
    pub fn platform_view_state(&self, id: NodeId) -> Option<PlatformViewState> {
        let node = self.nodes.get(id)?;
        let slot = node.platform_slot.clone()?;
        let bounds = node.frame?;

        let mut clip = bounds;
        let mut hidden = false;
        let mut scrolls = false;
        let mut cursor = Some(node);
        while let Some(current) = cursor {
            hidden |= current.resolved_visibility(&self.viewport).hidden;
            scrolls |= matches!(current.kind, WidgetKind::ScrollView | WidgetKind::LazyList);
            if current.kind == WidgetKind::Screen
                && !scrolls
                && let Some(frame) = current.frame
            {
                clip = intersect(clip, frame);
            }
            cursor = current.parent.and_then(|parent| self.nodes.get(parent));
        }
        Some(PlatformViewState {
            slot,
            bounds,
            clip,
            visible: !hidden && clip.width > 0.0 && clip.height > 0.0,
        })
    }

    /// Moves native input focus to `node`, emitting [`MutationOp::SetFocus`].
    pub fn focus(&mut self, node: NodeId) {
        let focused = self.focus.focus(node);
        self.pending_structural_ops
            .push(MutationOp::SetFocus { id: focused });
    }

    /// Clears native input focus (dismissing the keyboard), emitting [`MutationOp::SetFocus`].
    pub fn blur(&mut self) {
        self.focus.blur();
        self.pending_structural_ops
            .push(MutationOp::SetFocus { id: None });
    }

    /// Advances focus to the next registered input in traversal order (wrapping), emitting
    /// [`MutationOp::SetFocus`]. Returns the newly focused node.
    pub fn focus_next(&mut self) -> Option<NodeId> {
        let focused = self.focus.focus_next();
        self.pending_structural_ops
            .push(MutationOp::SetFocus { id: focused });
        focused
    }

    /// Returns the currently focused node, if any.
    #[inline]
    pub fn focused_node(&self) -> Option<NodeId> {
        self.focus.focused()
    }

    /// Returns a mutable reference to the [`FocusManager`] for advanced traversal control.
    #[inline]
    pub fn focus_manager_mut(&mut self) -> &mut FocusManager {
        &mut self.focus
    }

    /// Installs the injectable [`ImageFetcher`] and builds the backing [`ImageLoader`], wiring in
    /// any already-registered [`MainThreadWaker`] so completed fetches flush onto the UI thread.
    pub fn set_image_fetcher(&mut self, fetcher: Arc<dyn ImageFetcher>) {
        let mut loader = ImageLoader::new(fetcher);
        if let Some(waker) = self.stores.borrow().waker() {
            loader.set_waker(waker);
        }
        self.image_loader = Some(loader);
    }

    /// Requests an async load of `url` for the image `node`, returning the resulting load state
    /// (`Ready` immediately on a cache hit). Requires an [`ImageFetcher`] via
    /// [`Self::set_image_fetcher`]; otherwise returns [`crate::ImageLoadState::Idle`].
    pub fn request_image(&mut self, node: NodeId, url: &str) -> crate::media::ImageLoadState {
        match self.image_loader.as_mut() {
            Some(loader) => loader.request(node, url),
            None => crate::media::ImageLoadState::Idle,
        }
    }

    /// Applies completed image fetches: decoded bytes replace each node's source (marking layout
    /// dirty for the next flush), and failures fall back to the node's fallback asset when set.
    /// Returns the number of nodes updated. Platform wakers and `scion verify` call this on the
    /// UI thread after a fetch completes.
    pub fn poll_images(&mut self) -> usize {
        let Some(mut loader) = self.image_loader.take() else {
            return 0;
        };
        let mut updated = 0usize;
        for (node_id, result) in loader.poll_ready() {
            if let Some(node) = self.nodes.get_mut(node_id) {
                let mode = node.image.as_ref().map(|(_, m)| *m).unwrap_or_default();
                match result {
                    Ok(bytes) => {
                        node.image = Some((ImageSource::Bytes((*bytes).clone()), mode));
                        updated += 1;
                    }
                    Err(_) => {
                        if let Some(fallback) = node.fallback_asset.clone() {
                            node.image = Some((ImageSource::Asset(fallback), mode));
                            updated += 1;
                        }
                    }
                }
                self.layout_dirty = true;
            }
        }
        self.image_loader = Some(loader);
        updated
    }

    /// Returns the current [`crate::ImageLoadState`] tracked for an image `node`.
    pub fn image_load_state(&self, node: NodeId) -> crate::media::ImageLoadState {
        self.image_loader
            .as_ref()
            .map(|l| l.state_of(node))
            .unwrap_or(crate::media::ImageLoadState::Idle)
    }

    /// GPU compositor fast path: applies a [`Transform`] to `node`'s backing layer and emits
    /// [`MutationOp::SetTransform`] **without** marking layout dirty or running `taffy`
    /// ([`DirtyKind::PaintOnly`]). Returns the dirty classification.
    ///
    /// Maps directly to `CALayer` (`CATransform3D` + `opacity`) on iOS and hardware `RenderNode`
    /// properties on Android — zero `layoutSubviews` / `requestLayout()`.
    pub fn set_transform(&mut self, node: NodeId, transform: Transform) -> DirtyKind {
        if let Some(n) = self.nodes.get_mut(node) {
            n.transform = Some(transform);
            self.pending_structural_ops.push(MutationOp::SetTransform {
                id: node,
                translate_x: transform.translate_x,
                translate_y: transform.translate_y,
                scale_x: transform.scale_x,
                scale_y: transform.scale_y,
                rotation_rad: transform.rotation_rad,
                opacity: transform.opacity,
            });
            // Deliberately does NOT set `layout_dirty`: this is a paint-only compositor update.
        }
        DirtyKind::PaintOnly
    }

    /// Updates a [`WidgetKind::ProgressBar`] value, emitting [`MutationOp::SetProgress`].
    pub fn set_progress(&mut self, node: NodeId, value: ProgressValue) {
        if let Some(n) = self.nodes.get_mut(node) {
            n.progress = Some(value);
            self.pending_structural_ops
                .push(MutationOp::SetProgress { id: node, value });
        }
    }

    /// Triggers native haptic feedback, emitting [`MutationOp::PerformHaptic`].
    pub fn perform_haptic(&mut self, style: HapticStyle) {
        self.pending_structural_ops
            .push(MutationOp::PerformHaptic { style });
    }

    /// Registers a bundled custom [`FontAsset`], emitting [`MutationOp::RegisterFont`] on the next
    /// flush so every platform resolves `.font_family(...)` to identical glyph metrics.
    pub fn register_font(&mut self, font: FontAsset) {
        self.pending_structural_ops.push(MutationOp::RegisterFont {
            family: font.family,
            weight: font.weight,
            bytes: font.bytes,
        });
    }

    /// Registers the platform [`MainThreadWaker`] that schedules [`Self::drain_inbox`] on the UI
    /// thread whenever a background task dispatches an event, enabling zero-polling async flushes.
    pub fn set_waker(&self, waker: Arc<dyn MainThreadWaker>) {
        self.stores.borrow_mut().set_waker(waker);
    }

    /// Registers the platform background-task [`TaskSpawner`] used by [`Effect::task`]
    /// (GCD global queue, Android executor, `std::thread`, or a web microtask adapter).
    ///
    /// With no spawner registered, tasks run inline for deterministic headless execution under
    /// `scion verify`, `scion mcp`, and tests.
    pub fn set_task_spawner(&self, spawner: TaskSpawner) {
        self.stores.borrow_mut().set_task_spawner(Some(spawner));
    }

    /// Clears any registered background-task spawner, restoring inline task execution.
    pub fn clear_task_spawner(&self) {
        self.stores.borrow_mut().set_task_spawner(None);
    }

    /// Returns a `Send + Sync` [`TaskHandle`] bound to `store` for dispatching events into it
    /// from an arbitrary background thread (platform bridges, sensors, native callbacks).
    pub fn async_task_handle<B: Bloc>(&self, store: Store<B>) -> TaskHandle<B::Event> {
        crate::store::make_task_handle::<B>(&self.stores, store.id())
    }

    /// Returns the number of background-task events currently queued in the thread-safe inbox
    /// awaiting the next [`Self::drain_inbox`].
    #[inline]
    pub fn pending_tasks(&self) -> usize {
        self.stores.borrow().pending_inbox_len()
    }

    /// Drains every queued background-task event, reducing each into its originating store on the
    /// UI thread. Returns the number of events processed.
    ///
    /// Platform wakers call this from the main thread; headless hosts (`scion verify`,
    /// `scion mcp`, tests) call it deterministically after advancing work.
    pub fn drain_inbox(&mut self) -> usize {
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        let inbox = self.stores.borrow().inbox();
        let mut processed = 0usize;
        loop {
            let batch: Vec<_> = match inbox.lock() {
                Ok(mut queue) => queue.drain(..).collect(),
                Err(_) => break,
            };
            if batch.is_empty() {
                break;
            }
            for message in batch {
                message();
                processed += 1;
            }
        }
        processed
    }

    /// Returns the number of registered BLoC stores in this runtime.
    #[inline]
    pub fn store_count(&self) -> usize {
        self.stores.borrow().store_count()
    }

    /// Returns debug snapshots of all registered [`Store`]s (stripped from `--release` builds).
    #[cfg(debug_assertions)]
    pub fn store_snapshots(&self) -> Vec<StoreDebugSnapshot> {
        self.stores.borrow().debug_snapshots()
    }

    /// Returns the bounded ring buffer of recent store transitions (last 100 events; stripped from
    /// `--release` builds).
    #[cfg(debug_assertions)]
    pub fn store_history(&self) -> Vec<StoreTransitionRecord> {
        self.stores.borrow().debug_history()
    }

    /// Allocates a new `Copy` [`Signal<T>`] stored inside this runtime.
    pub fn create_signal<T: 'static>(&self, initial: T) -> Signal<T> {
        self.create_keyed_signal(None, initial)
    }

    /// Creates a signal keyed for hot reload under the nearest user-tagged ancestor of `scope`.
    #[cfg_attr(not(any(debug_assertions, feature = "devtools")), allow(unused_variables))]
    fn create_keyed_signal<T: 'static>(&self, scope: Option<NodeId>, initial: T) -> Signal<T> {
        let signal = self.signals.create(initial);
        #[cfg(any(debug_assertions, feature = "devtools"))]
        self.hot.borrow_mut().track::<T>(scope, signal.id());
        signal
    }

    /// The hot-reload component key for signals created under `scope`: the nearest ancestor with
    /// a user tag (framework tags start with `scion:`), or [`crate::hot::APP_COMPONENT`]. `None`
    /// when `scope` was removed (its signals belong to unmounted content).
    #[cfg(any(debug_assertions, feature = "devtools"))]
    fn hot_component(&self, scope: Option<NodeId>) -> Option<String> {
        let mut cur = scope;
        while let Some(id) = cur {
            let node = self.nodes.get(id)?;
            if let Some(tag) = node.tag.as_deref().filter(|t| !t.starts_with("scion:")) {
                return Some(tag.to_string());
            }
            cur = node.parent;
        }
        Some(crate::hot::APP_COMPONENT.to_string())
    }

    /// Captures every keyed signal value (through its [`crate::hot::HotCodec`]) and registered
    /// extra, for [`Self::hot_restore`] in a fresh build.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn hot_snapshot(&self) -> crate::hot::HotSnapshot {
        let signals = self.signals.borrow();
        self.hot.borrow().snapshot(&|scope| self.hot_component(scope), |id, codec| codec.encode(signals.value_any(id)?))
    }

    /// Puts the values of `snapshot` back into this freshly built runtime's matching signals and
    /// extras, marking their readers dirty so the next flush renders them. A hook whose type
    /// changed, whose saved value no longer decodes, or that is new keeps its build-time value;
    /// every such case is reported as one concise warning.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn hot_restore(&mut self, snapshot: &crate::hot::HotSnapshot) -> crate::hot::RehydrateReport {
        let (writes, mut report) = self.hot.borrow().plan_restore(snapshot, &|scope| self.hot_component(scope));
        {
            let mut signals = self.signals.borrow_mut();
            for (id, value, key) in writes {
                if signals.replace_any(id, value) {
                    report.preserved += 1;
                } else {
                    report.defaulted += 1;
                    report.warnings.push(format!("{key}: could not be restored; using its initial value"));
                }
            }
        }
        let extras = self.hot.borrow().extras();
        for (name, restore) in extras {
            let Some(raw) = snapshot.extras.get(&name) else { continue };
            let _sig_guard = enter_store(&self.signals);
            let _store_guard = enter_store_registry(&self.stores);
            match restore(self, raw) {
                Ok(()) => report.extras += 1,
                Err(warning) => report.warnings.push(format!("{name}: {warning}")),
            }
        }
        report
    }

    /// Adds state that is not a signal (a router's stacks) to [`Self::hot_snapshot`] under `name`.
    /// `restore` runs in the fresh runtime after its build; returning `Err` reports a warning.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn register_hot_extra(
        &self,
        name: impl Into<String>,
        encode: impl Fn() -> Option<String> + 'static,
        restore: impl Fn(&mut Runtime, &str) -> Result<(), String> + 'static,
    ) {
        self.hot.borrow_mut().register_extra(name.into(), Rc::new(encode), Rc::new(restore));
    }

    /// Signals keyed for hot reload so far.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    #[must_use]
    pub fn hot_signal_count(&self) -> usize {
        self.hot.borrow().len()
    }

    /// Stops everything that could fire after this runtime is replaced by a hot reload or restart:
    /// cancels every spawned task (dropping in-flight `scion::net` requests with them) and every
    /// timer and frame loop. Returns how many tasks were cancelled.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn hot_teardown(&mut self) -> usize {
        let cancelled = self.executor.cancel_all();
        let timers: Vec<TimerId> = {
            let hub = self.clock_hub.borrow();
            hub.callbacks.keys().chain(hub.frame_callbacks.keys()).copied().collect()
        };
        for id in timers {
            self.cancel_timer(id);
        }
        FRAME_LOOPS.with(|l| l.borrow_mut().clear());
        cancelled
    }

    /// Disposes a [`Signal<T>`], clearing all subscriptions pointing to it.
    pub fn dispose_signal<T: 'static>(&self, signal: Signal<T>) -> bool {
        self.signals.dispose(signal)
    }

    /// Reads a [`Signal<T>`] directly from this runtime (with dependency tracking if inside
    /// a reactive closure).
    pub fn get_signal<T: Clone + 'static>(&self, signal: Signal<T>) -> T {
        self.signals.get(signal)
    }

    /// Replaces a [`Signal<T>`]'s value directly on this runtime, marking only subscribed
    /// [`NodeId`]s dirty.
    pub fn set_signal<T: 'static>(&self, signal: Signal<T>, value: T) {
        self.signals.set(signal, value);
    }

    /// Mutates a [`Signal<T>`] in place directly on this runtime, marking only subscribed
    /// [`NodeId`]s dirty.
    pub fn update_signal<T: 'static>(&self, signal: Signal<T>, f: impl FnOnce(&mut T)) {
        let _guard = enter_store(&self.signals);
        self.signals.update(signal, f);
    }

    /// Returns the number of live signals allocated in this runtime.
    #[inline]
    pub fn signal_count(&self) -> usize {
        self.signals.borrow().signal_count()
    }

    /// Returns the signals `node`'s reactive closure read on its last evaluation.
    pub fn node_signals(&self, node: NodeId) -> Vec<SignalId> {
        self.signals.borrow().node_signals(node)
    }

    /// Returns every [`NodeId`] currently subscribed to `signal_id`.
    pub fn signal_subscribers(&self, signal_id: SignalId) -> Vec<NodeId> {
        self.signals.borrow().subscribers_of(signal_id)
    }

    /// Returns a deterministic snapshot of all [`NodeId`]s currently marked dirty.
    pub fn dirty_nodes(&self) -> BTreeSet<NodeId> {
        self.signals.borrow().dirty_nodes().clone()
    }

    /// Returns `true` if `node_id` is currently marked dirty.
    pub fn is_node_dirty(&self, node_id: NodeId) -> bool {
        self.signals.borrow().dirty_nodes().contains(&node_id)
    }

    /// Returns the current [`Viewport`] state.
    #[inline]
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Updates the [`Viewport`] state (e.g., on OS rotation, keyboard frame change,
    /// Dynamic Type change, or dark mode switch), marks layout dirty, and marks all
    /// viewport-responsive nodes (`FluidValue`, `AdaptiveStack`, `ResponsiveRule`) dirty.
    pub fn set_viewport(&mut self, viewport: Viewport) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.layout_dirty = true;
            let mut store = self.signals.borrow_mut();
            for (id, node) in self.nodes.iter() {
                if node.is_viewport_responsive() {
                    store.mark_node_dirty(id);
                }
            }
        }
    }

    /// Returns the active [`ThemeStyle`] (`Unified` by default, or `PlatformNative`).
    #[inline]
    pub fn theme_style(&self) -> ThemeStyle {
        self.theme_style
    }

    /// Updates the cross-OS [`ThemeStyle`] (`Unified` vs `PlatformNative`) and marks layout dirty.
    pub fn set_theme_style(&mut self, theme_style: ThemeStyle) {
        if self.theme_style != theme_style {
            self.theme_style = theme_style;
            self.layout_dirty = true;
        }
    }

    /// Returns a shared reference guard to the seekable [`VirtualClock`].
    #[inline]
    pub fn clock(&self) -> Ref<'_, VirtualClock> {
        Ref::map(self.clock_hub.borrow(), |hub| &hub.clock)
    }

    /// Returns a mutable reference guard to the seekable [`VirtualClock`].
    #[inline]
    pub fn clock_mut(&mut self) -> RefMut<'_, VirtualClock> {
        RefMut::map(self.clock_hub.borrow_mut(), |hub| &mut hub.clock)
    }

    /// Schedules a one-shot callback on the [`VirtualClock`] that runs after `delay_ms`.
    pub fn schedule_after(&mut self, delay_ms: u64, callback: impl FnMut() + 'static) -> TimerId {
        let mut hub = self.clock_hub.borrow_mut();
        let id = hub.clock.schedule_after(delay_ms);
        hub.callbacks.insert(id, Box::new(callback));
        id
    }

    /// Schedules a repeating interval callback on the [`VirtualClock`].
    pub fn schedule_interval(
        &mut self,
        interval_ms: u64,
        callback: impl FnMut() + 'static,
    ) -> TimerId {
        let mut hub = self.clock_hub.borrow_mut();
        let id = hub.clock.schedule_interval(interval_ms);
        hub.callbacks.insert(id, Box::new(callback));
        id
    }

    /// Runs `callback` once per presented frame with that frame's time on the virtual clock
    /// (ms), at whatever rate the display runs: 60, 120, 165 or 240Hz, and adaptive rates that
    /// change frame to frame. Drive animation from the time it receives, never from a fixed step.
    /// Cancel with [`Self::cancel_timer`].
    ///
    /// ```
    /// use std::{cell::Cell, rc::Rc};
    /// let mut rt = scion_core::Runtime::new();
    /// let frames = Rc::new(Cell::new(Vec::new()));
    /// let seen = frames.clone();
    /// rt.schedule_frame(move |now_ms| seen.set([seen.take(), vec![now_ms]].concat()));
    /// rt.advance_clock(7); // a 144Hz frame
    /// rt.advance_clock(4); // a 240Hz frame
    /// assert_eq!(frames.take(), vec![7, 11]);
    /// ```
    pub fn schedule_frame(&mut self, mut callback: impl FnMut(u64) + 'static) -> TimerId {
        self.schedule_frame_loop(move |now| {
            callback(now);
            true
        })
    }

    /// Like [`Self::schedule_frame`], ending the loop when `callback` returns `false`, so the
    /// display can idle again (LTPO panels drop to their floor once no loop is running).
    pub fn schedule_frame_loop(&mut self, callback: impl FnMut(u64) -> bool + 'static) -> TimerId {
        let mut hub = self.clock_hub.borrow_mut();
        let id = hub.clock.schedule_frame();
        hub.frame_callbacks.insert(id, Box::new(callback));
        id
    }

    /// Spawns `future` on the UI thread, owned by no view (cancel with [`Self::cancel_task`]).
    /// It first runs on the next flush, then whenever its waker fires.
    pub fn spawn_local(&mut self, future: impl std::future::Future<Output = ()> + 'static) -> crate::TaskId {
        self.executor.spawn(None, Box::pin(future))
    }

    /// Cancels (drops) a spawned task; returns whether it was still running.
    pub fn cancel_task(&mut self, id: crate::TaskId) -> bool {
        self.executor.cancel(id)
    }

    /// Spawned tasks that have not finished.
    #[must_use]
    pub fn live_tasks(&self) -> usize {
        self.executor.live()
    }

    fn install_requested_frame_loops(&mut self) {
        let loops = FRAME_LOOPS.with(|l| std::mem::take(&mut *l.borrow_mut()));
        for callback in loops {
            self.schedule_frame_loop(callback);
        }
    }

    /// Schedules (or resets) a debounced callback keyed by `key`.
    pub fn schedule_debounce(
        &mut self,
        key: impl Into<String>,
        delay_ms: u64,
        callback: impl FnMut() + 'static,
    ) -> TimerId {
        let mut hub = self.clock_hub.borrow_mut();
        let id = hub.clock.schedule_debounce(key, delay_ms);
        hub.callbacks.insert(id, Box::new(callback));
        id
    }

    /// Cancels a scheduled timer and drops its associated callback.
    pub fn cancel_timer(&mut self, id: TimerId) -> bool {
        let mut hub = self.clock_hub.borrow_mut();
        hub.callbacks.remove(&id);
        hub.frame_callbacks.remove(&id);
        hub.clock.cancel_timer(id)
    }

    /// Fast-forwards the [`VirtualClock`] by `ms` milliseconds in 0ms wall-clock time,
    /// executing all fired timer callbacks (including `Effect::delay` and `Effect::debounce`
    /// store effects) inside this runtime's reactive context and returning the fired [`TimerId`]s
    /// in deterministic chronological order.
    pub fn advance_clock(&mut self, ms: u64) -> Vec<TimerId> {
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        let target_ms = self.clock_hub.borrow().clock.now_ms().saturating_add(ms);
        let mut fired = Vec::new();

        loop {
            let next = self.clock_hub.borrow_mut().clock.pop_next_due(target_ms);
            let Some((id, is_repeating)) = next else {
                break;
            };
            fired.push(id);
            let frame_cb = self.clock_hub.borrow_mut().frame_callbacks.remove(&id);
            if let Some(mut cb) = frame_cb {
                let more = cb(target_ms);
                let mut hub = self.clock_hub.borrow_mut();
                if !more {
                    hub.clock.cancel_timer(id);
                } else if hub.clock.has_timer(id) {
                    hub.frame_callbacks.insert(id, cb);
                }
                continue;
            }
            let cb_opt = self.clock_hub.borrow_mut().callbacks.remove(&id);
            if let Some(mut cb) = cb_opt {
                cb();
                if is_repeating && self.clock_hub.borrow().clock.has_timer(id) {
                    self.clock_hub.borrow_mut().callbacks.insert(id, cb);
                }
            }
        }

        self.clock_hub.borrow_mut().clock.set_now_ms(target_ms);
        fired
    }

    /// Returns the root [`NodeId`], if one has been created.
    #[inline]
    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    /// Sets the root [`NodeId`].
    pub fn set_root(&mut self, root: NodeId) {
        if self.nodes.contains_key(root) {
            self.root = Some(root);
            self.layout_dirty = true;
        }
    }

    /// Returns the total number of live [`UiNode`]s in the flat `SlotMap` arena.
    #[inline]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Looks up a live [`UiNode`] by its generational [`NodeId`].
    ///
    /// Stale keys from previously destroyed nodes safely return `None`.
    #[inline]
    pub fn get_node(&self, id: NodeId) -> Option<&UiNode> {
        self.nodes.get(id)
    }

    /// Returns an iterator over all `(NodeId, &UiNode)` entries in the arena.
    #[inline]
    pub fn nodes(&self) -> impl Iterator<Item = (NodeId, &UiNode)> {
        self.nodes.iter()
    }

    /// Returns `true` if layout needs to be recomputed by `scion-layout`.
    #[inline]
    pub fn is_layout_dirty(&self) -> bool {
        self.layout_dirty
    }

    /// Clears the layout dirty flag after `scion-layout` completes a pass.
    #[inline]
    pub fn clear_layout_dirty(&mut self) {
        self.layout_dirty = false;
    }

    /// Queues a native navigation or list-recycling [`MutationOp`] (such as `PushRoute`,
    /// `PopRoute`, `PresentSheet`, `DismissSheet`, or `UpdateListItem`) into the next frame diff.
    pub fn push_mutation_op(&mut self, op: MutationOp) {
        self.pending_structural_ops.push(op);
    }

    /// Emits a [`MutationOp::UpdateListItem`] recycling hint for a pooled `LazyList` slot.
    pub fn update_list_item(&mut self, list_id: NodeId, slot_index: usize, item_index: usize) {
        if let Some(node) = self.nodes.get(list_id)
            && node.kind == WidgetKind::LazyList {
                let template_id = node.lazy_template_id.unwrap_or(0);
                self.pending_structural_ops.push(MutationOp::UpdateListItem {
                    id: list_id,
                    template_id,
                    slot_index,
                    item_index,
                });
            }
    }

    /// Builds UI nodes inside a scoped [`UiContext`] with this runtime active on the thread.
    pub fn build<R>(&mut self, f: impl FnOnce(&mut UiContext<'_>) -> R) -> R {
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        let mut cx = UiContext {
            runtime: self,
            current_parent: None,
        };
        f(&mut cx)
    }

    /// Materializes a virtualized [`WidgetKind::LazyList`] item at `index` using its registered
    /// builder callback, returning `None` if `list_id` is not a valid `LazyList` or `index` is out of bounds.
    pub fn build_lazy_item(&mut self, list_id: NodeId, index: usize) -> Option<NodeId> {
        let item_count = self.nodes.get(list_id)?.lazy_item_count?;
        if index >= item_count {
            return None;
        }
        let builder = self.lazy_item_builders.remove(&list_id)?;
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        let child_id = {
            let mut cx = UiContext {
                runtime: self,
                current_parent: Some(list_id),
            };
            builder(&mut cx, index)
        };
        self.lazy_item_builders.insert(list_id, builder);
        Some(child_id)
    }

    /// Applies a DPI-snapped [`Frame`] computed by `scion-layout` to `id` and marks `id` dirty
    /// for frame-diff emission if the frame changed.
    pub fn set_frame(&mut self, id: NodeId, frame: Frame) -> bool {
        let Some(node) = self.nodes.get_mut(id) else {
            return false;
        };
        if node.frame != Some(frame) {
            node.frame = Some(frame);
            self.signals.borrow_mut().mark_node_dirty(id);
            true
        } else {
            false
        }
    }

    /// Applies a scrollable content [`Size`] computed by `scion-layout` to `id` and marks `id`
    /// dirty for frame-diff emission if changed.
    pub fn set_content_size(&mut self, id: NodeId, size: Size) -> bool {
        let Some(node) = self.nodes.get_mut(id) else {
            return false;
        };
        if node.content_size != Some(size) {
            node.content_size = Some(size);
            self.signals.borrow_mut().mark_node_dirty(id);
            true
        } else {
            false
        }
    }

    /// Synchronizes a DPI-snapped [`Frame`] computed and already emitted by `scion-layout`
    /// into the arena (and mounted snapshot if already mounted) without scheduling a duplicate
    /// `MutationOp::SetFrame` on the next [`Self::flush_mutations`] pass.
    pub fn sync_layout_frame(&mut self, id: NodeId, frame: Frame) -> bool {
        let Some(node) = self.nodes.get_mut(id) else {
            return false;
        };
        let changed = node.frame != Some(frame);
        node.frame = Some(frame);
        if let Some(snapshot) = self.mounted.get_mut(&id) {
            snapshot.frame = Some(frame);
        }
        changed
    }

    /// Synchronizes a scrollable content [`Size`] computed and already emitted by `scion-layout`
    /// into the arena (and mounted snapshot if already mounted) without scheduling a duplicate
    /// `MutationOp::SetContentSize` on the next [`Self::flush_mutations`] pass.
    pub fn sync_layout_content_size(&mut self, id: NodeId, size: Size) -> bool {
        let Some(node) = self.nodes.get_mut(id) else {
            return false;
        };
        let changed = node.content_size != Some(size);
        node.content_size = Some(size);
        if let Some(snapshot) = self.mounted.get_mut(&id) {
            snapshot.content_size = Some(size);
        }
        changed
    }

    /// Removes `id` and its entire subtree from the flat arena, cleans up all signal
    /// subscriptions, event handlers, and native hooks, and queues `DetachChild` / `DestroyView` ops.
    pub fn remove_node(&mut self, id: NodeId) -> bool {
        let Some(node) = self.nodes.get(id) else {
            return false;
        };
        let parent = node.parent;
        let was_mounted = self.mounted.contains_key(&id);

        if let Some(parent_id) = parent {
            if let Some(parent_node) = self.nodes.get_mut(parent_id) {
                parent_node.children.retain(|&c| c != id);
            }
            if was_mounted && self.mounted.contains_key(&parent_id) {
                self.pending_structural_ops.push(MutationOp::DetachChild {
                    parent: parent_id,
                    child: id,
                });
            }
        }

        if self.root == Some(id) {
            self.root = None;
        }

        self.remove_subtree_recursive(id);
        self.layout_dirty = true;
        true
    }

    fn remove_subtree_recursive(&mut self, id: NodeId) {
        self.executor.cancel_owned_by(id);
        let children = self
            .nodes
            .get(id)
            .map(|n| n.children.clone())
            .unwrap_or_default();

        for child in children {
            self.remove_subtree_recursive(child);
        }

        let was_overlay = if let Some(removed) = self.nodes.remove(id) {
            for handler_id in removed.event_handlers.values() {
                self.event_handlers.remove(handler_id);
            }
            removed.is_overlay
        } else {
            false
        };

        self.signals.borrow_mut().remove_node(id);
        self.reactive_updaters.remove(&id);
        self.native_view_hooks.remove(&id);
        self.lazy_item_builders.remove(&id);
        self.focus.remove(id);
        for hook in self.dispose_hooks.remove(&id).unwrap_or_default() {
            self.enter(hook);
        }
        if let Some(loader) = self.image_loader.as_mut() {
            loader.unmount(id);
        }

        if self.mounted.remove(&id).is_some() {
            if was_overlay {
                self.pending_structural_ops
                    .push(MutationOp::DismissOverlay { id });
            }
            self.pending_structural_ops
                .push(MutationOp::DestroyView { id });
        }
    }

    /// Dispatches a native OS event (e.g., iOS `UIButton` tap or Android `EditText` change)
    /// into its registered Rust callback inside this runtime's reactive context.
    ///
    /// Returns `true` if `handler_id` was found and invoked.
    pub fn dispatch_event(&mut self, handler_id: HandlerId, payload: EventPayload) -> bool {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        crate::devtools::frame::note_event(&payload);
        let Some(callback) = self.event_handlers.remove(&handler_id) else {
            return false;
        };
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        callback(payload);
        self.event_handlers.insert(handler_id, callback);
        true
    }

    /// Invokes all `.with_native_view(|view| ...)` post-mount escape hatch callbacks registered
    /// on `id`, passing the platform's opaque view handle (`&mut UIView` on iOS, `&mut JObject`
    /// on Android). Returns the number of hooks invoked.
    pub fn invoke_native_view_hooks(&self, id: NodeId, native_view: &mut dyn Any) -> usize {
        let Some(hooks) = self.native_view_hooks.get(&id) else {
            return 0;
        };
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        for hook in hooks {
            hook(native_view);
        }
        hooks.len()
    }

    /// Returns `true` if `id` has any `.with_native_view(...)` post-mount hooks registered.
    pub fn has_native_view_hooks(&self, id: NodeId) -> bool {
        self.native_view_hooks
            .get(&id)
            .is_some_and(|hooks| !hooks.is_empty())
    }

    /// Evaluates dirty reactive nodes and produces the minimal flat `Vec<MutationOp>` delta
    /// required to synchronize native OS views with Rust state.
    pub fn flush_mutations(&mut self) -> Vec<MutationOp> {
        self.install_requested_frame_loops();
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        // Woken `async` tasks run first, so what they write lands in this flush.
        let main = self.stores.borrow().waker();
        self.executor.poll_ready(main);
        let mut ops = std::mem::take(&mut self.pending_structural_ops);

        // 1. Mount any newly created nodes in top-down tree order (parents before children).
        let mount_order = self.collect_unmounted_in_tree_order();
        for id in mount_order {
            self.emit_mount_ops(id, &mut ops);
        }

        // 1b. After an adopted rebuild, diff every visible node against what is mounted; hidden
        // subtrees (inactive tabs, closed sheets) wait until they are shown.
        let switch_frame = std::mem::take(&mut self.full_diff_pending);
        if switch_frame && let Some(root) = self.root {
            self.diff_subtree(root, &mut ops);
        }
        // 1c. Then a bounded slice of the off-screen backlog per frame, so a theme switch never
        // restyles (and re-rasterizes) a whole long page in one frame.
        let mut budget = if switch_frame { 0 } else { RESTYLE_NODES_PER_FRAME };
        while budget > 0 {
            let Some(next) = self.offscreen_restyle.pop_front() else { break };
            budget = budget.saturating_sub(self.restyle_now(next, &mut ops));
        }

        // 2. Re-evaluate only dirty nodes and emit minimal property deltas.
        // Loop with a small safety cap in case a reactive updater writes a derived signal.
        for _ in 0..64 {
            let dirty = self.signals.borrow_mut().take_dirty_nodes();
            if dirty.is_empty() {
                break;
            }
            for id in dirty {
                if !self.nodes.contains_key(id) {
                    continue;
                }
                self.re_evaluate_reactive_node(id);
                self.emit_diff_ops(id, &mut ops);
                if !self.deferred_diff.is_empty()
                    && self.nodes.get(id).is_some_and(|n| !n.visibility.hidden)
                    && self.deferred_diff.remove(&id)
                {
                    self.diff_subtree(id, &mut ops);
                }
            }
        }

        ops
    }

    fn collect_unmounted_in_tree_order(&self) -> Vec<NodeId> {
        let mut visited = BTreeSet::new();
        let mut order = Vec::new();

        if let Some(root) = self.root {
            self.visit_unmounted_subtree(root, &mut visited, &mut order);
        }

        // Also mount any detached roots created outside `self.root` in deterministic NodeId order.
        let remaining_roots: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|(id, node)| node.parent.is_none() && !visited.contains(id))
            .map(|(id, _)| id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        for id in remaining_roots {
            self.visit_unmounted_subtree(id, &mut visited, &mut order);
        }

        order
    }

    fn visit_unmounted_subtree(
        &self,
        id: NodeId,
        visited: &mut BTreeSet<NodeId>,
        order: &mut Vec<NodeId>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if !self.mounted.contains_key(&id) {
            order.push(id);
        }
        for &child in &node.children {
            self.visit_unmounted_subtree(child, visited, order);
        }
    }

    fn emit_mount_ops(&mut self, id: NodeId, ops: &mut Vec<MutationOp>) {
        let Some(node) = self.nodes.get(id).cloned() else {
            return;
        };

        ops.push(MutationOp::CreateView {
            id,
            kind: node.kind,
        });

        if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList)
            && node.layout.scroll_axis != ScrollAxis::Vertical
        {
            ops.push(MutationOp::SetScrollAxis {
                id,
                axis: node.layout.scroll_axis,
            });
        }

        if let Some(parent_id) = node.parent
            && let Some(parent_node) = self.nodes.get(parent_id) {
                let index = parent_node
                    .children
                    .iter()
                    .position(|&c| c == id)
                    .unwrap_or(0);
                ops.push(MutationOp::AttachChild {
                    parent: parent_id,
                    child: id,
                    index,
                });
            }

        if let Some(ref text) = node.text {
            ops.push(MutationOp::SetText {
                id,
                text: text.clone(),
            });
        }

        if let Some((ref source, content_mode)) = node.image {
            ops.push(MutationOp::SetImage {
                id,
                source: source.clone(),
                content_mode,
            });
        }

        if let Some(color) = node.placeholder_color {
            ops.push(MutationOp::SetImagePlaceholder {
                id,
                color_rgba: color.to_u32(),
            });
        }

        if let Some(ref config) = node.web_view {
            ops.push(MutationOp::LoadWebView {
                id,
                config: config.clone(),
            });
        }

        if let Some(ref slot) = node.platform_slot {
            ops.push(MutationOp::BindPlatformView {
                id,
                slot: slot.clone(),
                params: node.platform_params.clone(),
                gestures: node.platform_gestures,
            });
        }

        if matches!(node.kind, WidgetKind::TextInput | WidgetKind::RichTextInput) {
            self.focus.register(id);
            if let Some(kind) = node.return_key_type {
                ops.push(MutationOp::SetReturnKeyType { id, kind });
            }
        }

        if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) && node.refreshing {
            ops.push(MutationOp::SetRefreshing {
                id,
                refreshing: true,
            });
        }

        if node.is_overlay {
            ops.push(MutationOp::PresentOverlay {
                id,
                dismiss_on_backdrop: node.overlay_dismiss_on_backdrop,
            });
        }

        if node.kind == WidgetKind::ProgressBar
            && let Some(value) = node.progress
        {
            ops.push(MutationOp::SetProgress { id, value });
        }

        if let Some(transform) = node.transform {
            ops.push(MutationOp::SetTransform {
                id,
                translate_x: transform.translate_x,
                translate_y: transform.translate_y,
                scale_x: transform.scale_x,
                scale_y: transform.scale_y,
                rotation_rad: transform.rotation_rad,
                opacity: transform.opacity,
            });
        }

        if node.a11y_label.is_some()
            || node.a11y_role != A11yRole::None
            || node.a11y_hint.is_some()
            || node.a11y_disabled
            || node.test_id.is_some()
        {
            ops.push(MutationOp::SetAccessibility {
                id,
                label: node.a11y_label.clone(),
                role: node.a11y_role,
                hint: node.a11y_hint.clone(),
                disabled: node.a11y_disabled,
                test_id: node.test_id.clone(),
            });
        }

        let lazy_template = if node.kind == WidgetKind::LazyList {
            node.lazy_item_count
                .map(|count| (node.lazy_template_id.unwrap_or(0), count))
        } else {
            None
        };
        if let Some((template_id, item_count)) = lazy_template {
            ops.push(MutationOp::BindListTemplate {
                id,
                template_id,
                item_count,
            });
        }

        let resolved_text_style = node.resolved_text_style(&self.viewport);
        if node.is_text_bearing() || resolved_text_style != ResolvedTextStyle::default() {
            ops.push(MutationOp::SetTextStyle {
                id,
                font_size: resolved_text_style.font_size,
                weight: resolved_text_style.weight,
                color_rgba: resolved_text_style.color_rgba,
                font_family: resolved_text_style.font_family.clone(),
            });
        }

        if node.background != BackgroundStyle::default() {
            ops.push(MutationOp::SetBackground {
                id,
                color_rgba: node.background.color_rgba,
                corner_radius: node.background.corner_radius,
                border_width: node.background.border_width,
                border_rgba: node.background.border_rgba,
            });
        }

        let resolved_visibility = node.resolved_visibility(&self.viewport);
        if resolved_visibility != VisibilityStyle::default() {
            ops.push(MutationOp::SetVisibility {
                id,
                hidden: resolved_visibility.hidden,
                opacity: resolved_visibility.opacity,
                transition: node.transition,
            });
        }

        if let Some(frame) = node.frame {
            ops.push(MutationOp::SetFrame {
                id,
                x: frame.x,
                y: frame.y,
                width: frame.width,
                height: frame.height,
                transition: node.transition,
            });
        }

        if let Some(size) = node.content_size {
            ops.push(MutationOp::SetContentSize {
                id,
                width: size.width,
                height: size.height,
            });
        }

        for (&event, &handler_id) in &node.event_handlers {
            ops.push(MutationOp::BindEvent {
                id,
                event,
                handler_id,
            });
        }

        self.mounted.insert(
            id,
            MountedSnapshot {
                text: node.text,
                image: node.image,
                a11y_label: node.a11y_label,
                a11y_role: node.a11y_role,
                a11y_hint: node.a11y_hint,
                a11y_disabled: node.a11y_disabled,
                test_id: node.test_id,
                web_view: node.web_view,
                platform_params: node.platform_params,
                lazy_template,
                text_style: resolved_text_style,
                background: node.background,
                visibility: resolved_visibility,
                frame: node.frame,
                content_size: node.content_size,
                event_handlers: node.event_handlers,
                refreshing: node.refreshing,
                return_key_type: node.return_key_type,
                transform: node.transform,
                progress: node.progress,
            },
        );

        if let Some(hook) = self.on_appear_hooks.remove(&id) {
            hook();
        }
    }

    fn re_evaluate_reactive_node(&mut self, id: NodeId) {
        let Some(updater) = self.reactive_updaters.remove(&id) else {
            return;
        };

        self.signals.borrow_mut().clear_node_subscriptions(id);
        let layout_changed = {
            let _tracking = self.signals.push_tracking(id);
            if let Some(node) = self.nodes.get_mut(id) {
                let mut patch = NodePatch::new(node);
                updater(&mut patch);
                patch.layout_changed()
            } else {
                false
            }
        };

        if layout_changed {
            self.layout_dirty = true;
        }
        self.reactive_updaters.insert(id, updater);
    }

    /// Diffs `id` and its visible descendants against their mounted snapshots, deferring hidden
    /// subtrees to when they are shown.
    fn diff_subtree(&mut self, id: NodeId, ops: &mut Vec<MutationOp>) {
        let height = self.viewport.height;
        let mut stack = vec![id];
        while let Some(next) = stack.pop() {
            let Some(node) = self.nodes.get(next) else { continue };
            // Entirely below or above the first screen: restyle over the next frames.
            if next != id && node.frame.is_some_and(|f| f.y >= height || f.y + f.height <= 0.0) {
                self.offscreen_restyle.push_back(next);
                continue;
            }
            self.emit_diff_ops(next, ops);
            let Some(node) = self.nodes.get(next) else { continue };
            if next != id && node.visibility.hidden {
                // Its own visibility was diffed above; the content waits.
                self.deferred_diff.insert(next);
                continue;
            }
            stack.extend(node.children.iter().rev().copied());
        }
    }

    /// Diffs one off-screen subtree now (hidden parts stay deferred); returns nodes visited.
    fn restyle_now(&mut self, id: NodeId, ops: &mut Vec<MutationOp>) -> usize {
        let mut visited = 0;
        let mut stack = vec![id];
        while let Some(next) = stack.pop() {
            visited += 1;
            self.emit_diff_ops(next, ops);
            let Some(node) = self.nodes.get(next) else { continue };
            if node.visibility.hidden {
                self.deferred_diff.insert(next);
                continue;
            }
            stack.extend(node.children.iter().rev().copied());
        }
        visited
    }

    /// Off-screen subtrees still waiting to be restyled after a reconciled rebuild. Mounters keep
    /// the display ticking while this is non-zero.
    #[must_use]
    pub fn pending_restyles(&self) -> usize {
        self.offscreen_restyle.len()
    }

    /// Reconciles a rebuild: when this freshly built runtime has the same tree as `old` (same
    /// `NodeId`s, kinds, tags, parents, children and event bindings, which a rebuild that builds
    /// the same screen in the same order produces), it takes over `old`'s native views instead
    /// of destroying and recreating them. The next flush then emits only the properties that
    /// changed (colors, borders, text styles: a theme switch), and `taffy` is skipped entirely
    /// when no geometry changed. Returns `false`, changing nothing, when the trees differ; the
    /// caller then tears down and remounts as before.
    pub fn adopt_mounted_from(&mut self, old: &Runtime) -> bool {
        if self.nodes.len() != old.nodes.len() || self.root != old.root {
            return false;
        }
        let mut geometry_same = true;
        for (id, n) in &self.nodes {
            let Some(o) = old.nodes.get(id) else { return false };
            if !old.mounted.contains_key(&id)
                || n.kind != o.kind
                || n.tag != o.tag
                || n.parent != o.parent
                || n.children != o.children
                || n.event_handlers != o.event_handlers
                || n.is_overlay != o.is_overlay
                || n.web_view != o.web_view
                || n.platform_slot != o.platform_slot
                || n.layout.scroll_axis != o.layout.scroll_axis
            {
                return false;
            }
            let strip = |t: &ResolvedTextStyle| ResolvedTextStyle { color_rgba: 0, ..t.clone() };
            geometry_same &= n.layout == o.layout
                && n.text == o.text
                && n.image == o.image
                && n.responsive_rules == o.responsive_rules
                && n.visibility.hidden == o.visibility.hidden
                && strip(&n.text_style) == strip(&o.text_style)
                && n.background.border_width == o.background.border_width;
        }
        self.mounted = old.mounted.clone();
        let frames: Vec<(NodeId, Option<Frame>, Option<Size>)> =
            old.nodes.iter().map(|(id, o)| (id, o.frame, o.content_size)).collect();
        for (id, frame, content) in frames {
            if let Some(n) = self.nodes.get_mut(id) {
                n.frame = frame;
                n.content_size = content;
            }
        }
        self.layout_dirty = !geometry_same;
        self.full_diff_pending = true;
        true
    }

    fn emit_diff_ops(&mut self, id: NodeId, ops: &mut Vec<MutationOp>) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let Some(snapshot) = self.mounted.get_mut(&id) else {
            return;
        };

        if node.text != snapshot.text {
            if let Some(ref text) = node.text {
                ops.push(MutationOp::SetText {
                    id,
                    text: text.clone(),
                });
            }
            snapshot.text = node.text.clone();
        }

        if node.image != snapshot.image {
            if let Some((ref source, content_mode)) = node.image {
                ops.push(MutationOp::SetImage {
                    id,
                    source: source.clone(),
                    content_mode,
                });
            }
            snapshot.image = node.image.clone();
        }

        if node.a11y_label != snapshot.a11y_label
            || node.a11y_role != snapshot.a11y_role
            || node.a11y_hint != snapshot.a11y_hint
            || node.a11y_disabled != snapshot.a11y_disabled
            || node.test_id != snapshot.test_id
        {
            ops.push(MutationOp::SetAccessibility {
                id,
                label: node.a11y_label.clone(),
                role: node.a11y_role,
                hint: node.a11y_hint.clone(),
                disabled: node.a11y_disabled,
                test_id: node.test_id.clone(),
            });
            snapshot.test_id = node.test_id.clone();
            snapshot.a11y_label = node.a11y_label.clone();
            snapshot.a11y_role = node.a11y_role;
            snapshot.a11y_hint = node.a11y_hint.clone();
            snapshot.a11y_disabled = node.a11y_disabled;
        }

        if node.web_view != snapshot.web_view {
            if let Some(ref config) = node.web_view {
                ops.push(MutationOp::LoadWebView {
                    id,
                    config: config.clone(),
                });
            }
            snapshot.web_view = node.web_view.clone();
        }

        if node.platform_slot.is_some() && node.platform_params != snapshot.platform_params {
            ops.push(MutationOp::UpdatePlatformView {
                id,
                params: node.platform_params.clone(),
            });
            snapshot.platform_params = node.platform_params.clone();
        }

        let lazy_template = if node.kind == WidgetKind::LazyList {
            node.lazy_item_count
                .map(|count| (node.lazy_template_id.unwrap_or(0), count))
        } else {
            None
        };
        if lazy_template != snapshot.lazy_template {
            if let Some((template_id, item_count)) = lazy_template {
                ops.push(MutationOp::BindListTemplate {
                    id,
                    template_id,
                    item_count,
                });
            }
            snapshot.lazy_template = lazy_template;
        }

        if node.refreshing != snapshot.refreshing {
            ops.push(MutationOp::SetRefreshing {
                id,
                refreshing: node.refreshing,
            });
            snapshot.refreshing = node.refreshing;
        }

        if node.return_key_type != snapshot.return_key_type {
            if let Some(kind) = node.return_key_type {
                ops.push(MutationOp::SetReturnKeyType { id, kind });
            }
            snapshot.return_key_type = node.return_key_type;
        }

        if node.transform != snapshot.transform {
            if let Some(transform) = node.transform {
                ops.push(MutationOp::SetTransform {
                    id,
                    translate_x: transform.translate_x,
                    translate_y: transform.translate_y,
                    scale_x: transform.scale_x,
                    scale_y: transform.scale_y,
                    rotation_rad: transform.rotation_rad,
                    opacity: transform.opacity,
                });
            }
            snapshot.transform = node.transform;
        }

        if node.progress != snapshot.progress {
            if let Some(value) = node.progress {
                ops.push(MutationOp::SetProgress { id, value });
            }
            snapshot.progress = node.progress;
        }

        let resolved_text_style = node.resolved_text_style(&self.viewport);
        if resolved_text_style != snapshot.text_style {
            ops.push(MutationOp::SetTextStyle {
                id,
                font_size: resolved_text_style.font_size,
                weight: resolved_text_style.weight,
                color_rgba: resolved_text_style.color_rgba,
                font_family: resolved_text_style.font_family.clone(),
            });
            snapshot.text_style = resolved_text_style;
        }

        if node.background != snapshot.background {
            ops.push(MutationOp::SetBackground {
                id,
                color_rgba: node.background.color_rgba,
                corner_radius: node.background.corner_radius,
                border_width: node.background.border_width,
                border_rgba: node.background.border_rgba,
            });
            snapshot.background = node.background;
        }

        let resolved_visibility = node.resolved_visibility(&self.viewport);
        if resolved_visibility != snapshot.visibility {
            ops.push(MutationOp::SetVisibility {
                id,
                hidden: resolved_visibility.hidden,
                opacity: resolved_visibility.opacity,
                transition: node.transition,
            });
            snapshot.visibility = resolved_visibility;
        }

        if node.frame != snapshot.frame {
            if let Some(frame) = node.frame {
                ops.push(MutationOp::SetFrame {
                    id,
                    x: frame.x,
                    y: frame.y,
                    width: frame.width,
                    height: frame.height,
                    transition: node.transition,
                });
            }
            snapshot.frame = node.frame;
        }

        if node.content_size != snapshot.content_size {
            if let Some(size) = node.content_size {
                ops.push(MutationOp::SetContentSize {
                    id,
                    width: size.width,
                    height: size.height,
                });
            }
            snapshot.content_size = node.content_size;
        }

        for (&event, &handler_id) in &node.event_handlers {
            if snapshot.event_handlers.get(&event) != Some(&handler_id) {
                ops.push(MutationOp::BindEvent {
                    id,
                    event,
                    handler_id,
                });
                snapshot.event_handlers.insert(event, handler_id);
            }
        }
    }

    fn alloc_node(&mut self, kind: WidgetKind, parent: Option<NodeId>) -> NodeId {
        let id = self
            .nodes
            .insert_with_key(|id| UiNode::new(id, kind, parent));
        if let Some(parent_id) = parent {
            if let Some(parent_node) = self.nodes.get_mut(parent_id) {
                parent_node.children.push(id);
            }
        } else if self.root.is_none() {
            self.root = Some(id);
        }
        self.layout_dirty = true;
        id
    }

    fn alloc_handler_id(&mut self) -> HandlerId {
        self.next_handler_id += 1;
        self.next_handler_id
    }
}

type FrameLoop = Box<dyn FnMut(u64) -> bool>;

/// Nodes restyled per frame from the off-screen backlog of a reconciled rebuild.
pub const RESTYLE_NODES_PER_FRAME: usize = 48;

thread_local! {
    static FRAME_LOOPS: RefCell<Vec<FrameLoop>> = const { RefCell::new(Vec::new()) };
}

/// Starts a per-frame loop from anywhere on the UI thread (an `on_tap` handler, an effect):
/// `callback` runs once per presented frame with that frame's virtual-clock time (ms) until it
/// returns `false`. It is installed by the next flush, which the event that started it triggers.
///
/// ```
/// use std::{cell::Cell, rc::Rc};
/// let mut rt = scion_core::Runtime::new();
/// let frames = Rc::new(Cell::new(0));
/// let counted = frames.clone();
/// scion_core::frame_loop(move |_now| {
///     counted.set(counted.get() + 1);
///     counted.get() < 3
/// });
/// rt.flush_mutations();
/// for _ in 0..5 {
///     rt.advance_clock(6); // 165Hz-ish frames
/// }
/// assert_eq!(frames.get(), 3);
/// assert_eq!(rt.clock().pending_count(), 0, "the display can idle again");
/// ```
pub fn frame_loop(callback: impl FnMut(u64) -> bool + 'static) {
    FRAME_LOOPS.with(|l| l.borrow_mut().push(Box::new(callback)));
}

/// Tag on the hidden nodes backing [`UiContext::use_derived`] and [`UiContext::use_effect`].
pub const HOOK_TAG: &str = "scion:hook";

/// Scoped UI builder context used inside [`Runtime::build`] and container closures.
///
/// All builder methods return a concrete [`NodeBuilder<'_>`] — zero nested generic widget types.
pub struct UiContext<'a> {
    runtime: &'a mut Runtime,
    current_parent: Option<NodeId>,
}

impl<'a> UiContext<'a> {
    /// Returns the current [`Viewport`] state for responsive UI decisions.
    #[inline]
    pub fn viewport(&self) -> Viewport {
        self.runtime.viewport()
    }

    /// Returns the active [`ThemeStyle`] (`Unified` or `PlatformNative`).
    #[inline]
    pub fn theme_style(&self) -> ThemeStyle {
        self.runtime.theme_style()
    }

    /// Sets the active [`ThemeStyle`] (`Unified` or `PlatformNative`).
    pub fn set_theme_style(&mut self, style: ThemeStyle) {
        self.runtime.set_theme_style(style);
    }

    /// Allocates a new `Copy` [`Signal<T>`] within the runtime.
    pub fn create_signal<T: 'static>(&self, initial: T) -> Signal<T> {
        self.runtime.create_keyed_signal(self.current_parent, initial)
    }

    /// [`Runtime::register_hot_extra`] from inside a build.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    pub fn register_hot_extra(
        &self,
        name: impl Into<String>,
        encode: impl Fn() -> Option<String> + 'static,
        restore: impl Fn(&mut Runtime, &str) -> Result<(), String> + 'static,
    ) {
        self.runtime.register_hot_extra(name, encode, restore);
    }

    /// The props the native app embedding this screen passed (`""` when the screen runs as a
    /// standalone app); see [`crate::host`]. Decode with `serde_json` into your own type.
    #[must_use]
    pub fn host_props(&self) -> String {
        crate::host::props()
    }

    /// Creates and registers a new BLoC [`Store<B>`] inside the runtime.
    pub fn create_store<B: Bloc>(&mut self, initial_state: B::State) -> Store<B> {
        self.runtime.create_store::<B>(initial_state)
    }

    /// A [`Query<T>`](crate::Query) owned by the runtime: the declarative async cache with
    /// `Idle` / `Loading` / `Ready` / `Stale` / `Error` states. Like every hook it is created
    /// inside the build, so a screen needs no `&Runtime` plumbing.
    ///
    /// ```
    /// use scion_core::{QueryState, Runtime};
    /// let mut rt = Runtime::new();
    /// let users = rt.build(|cx| {
    ///     let users = cx.use_query::<Vec<String>>();
    ///     cx.reactive_text(move || match users.state() {
    ///         QueryState::Ready(list) => format!("{} users", list.len()),
    ///         _ => "Loading…".to_string(),
    ///     });
    ///     users
    /// });
    /// users.begin_load();
    /// users.resolve(vec!["ada".into()]);
    /// assert_eq!(users.state_untracked(), QueryState::Ready(vec!["ada".to_string()]));
    /// ```
    pub fn use_query<T: Clone + 'static>(&mut self) -> crate::Query<T> {
        crate::Query::new(self.runtime)
    }

    /// Runs `future` on the UI thread, where it can read and write signals directly. It belongs to
    /// the enclosing container and is cancelled (dropped mid-`await`) when that container is
    /// removed, so a screen's requests die with the screen.
    ///
    /// ```
    /// use scion_core::Runtime;
    /// let mut rt = Runtime::new();
    /// let greeting = rt.build(|cx| {
    ///     let greeting = cx.use_state(String::from("Loading…"));
    ///     cx.screen(|cx| {
    ///         cx.spawn(async move {
    ///             // e.g. `let user = scion::net::fetch(..).await?;`
    ///             greeting.set("Hello".into());
    ///         });
    ///     });
    ///     greeting
    /// });
    /// rt.flush_mutations();
    /// assert_eq!(greeting.get_untracked(), "Hello");
    /// ```
    pub fn spawn(&mut self, future: impl std::future::Future<Output = ()> + 'static) -> crate::TaskId {
        let owner = self.current_parent;
        self.runtime.executor.spawn(owner, Box::pin(future))
    }

    /// React's `useState` / Flutter's `setState` field: a `Copy` [`Signal<T>`] owned by the
    /// runtime. Builders run once; reading the signal inside a `reactive` closure, a
    /// [`UiContext::use_derived`] or a [`UiContext::use_effect`] re-runs only that code on `set`.
    ///
    /// ```
    /// use scion_core::Runtime;
    /// let mut rt = Runtime::new();
    /// rt.build(|cx| {
    ///     let count = cx.use_state(0);
    ///     cx.button("+1").on_tap(move || count.update(|n| *n += 1));
    ///     cx.reactive_text(move || format!("Count: {}", count.get()));
    /// });
    /// ```
    pub fn use_state<T: 'static>(&mut self, initial: T) -> Signal<T> {
        self.runtime.create_keyed_signal(self.current_parent, initial)
    }

    /// React's `useMemo` / a Flutter computed getter: a signal holding `compute()`, recomputed
    /// whenever a signal `compute` reads changes. Dependents update only when the value differs.
    ///
    /// ```
    /// use scion_core::Runtime;
    /// let mut rt = Runtime::new();
    /// let (price, total) = rt.build(|cx| {
    ///     let price = cx.use_state(20);
    ///     let total = cx.use_derived(move || price.get() * 3);
    ///     (price, total)
    /// });
    /// price.set(25);
    /// rt.flush_mutations();
    /// assert_eq!(total.get_untracked(), 75);
    /// ```
    pub fn use_derived<T: Clone + PartialEq + 'static>(
        &mut self,
        compute: impl Fn() -> T + 'static,
    ) -> Signal<T> {
        let derived = self.runtime.signals.create(compute());
        self.hook_node(move || {
            derived.set_if_changed(compute());
        });
        derived
    }

    /// React's `useEffect` / Flutter's `didUpdateWidget`: runs `effect` now and again whenever a
    /// signal it reads changes (the dependency list is tracked automatically). The effect lives
    /// as long as the enclosing container; writing a signal it also reads re-runs it, capped per
    /// frame.
    ///
    /// ```
    /// use scion_core::Runtime;
    /// let mut rt = Runtime::new();
    /// let (query, runs) = rt.build(|cx| {
    ///     let query = cx.use_state(String::new());
    ///     let runs = cx.use_state(0);
    ///     cx.vstack(|cx| {
    ///         cx.use_effect(move || {
    ///             let _ = query.get();
    ///             runs.update(|n| *n += 1);
    ///         });
    ///     });
    ///     (query, runs)
    /// });
    /// query.set("shoes".into());
    /// rt.flush_mutations();
    /// assert_eq!(runs.get_untracked(), 2);
    /// ```
    pub fn use_effect(&mut self, effect: impl Fn() + 'static) {
        self.hook_node(effect);
    }

    /// A hidden, layout-free node ([`HOOK_TAG`]) whose reactive closure is `run`, so hooks reuse
    /// the node dependency tracking and are disposed with their parent's subtree.
    fn hook_node(&mut self, run: impl Fn() + 'static) {
        let id = match self.current_parent {
            Some(parent) => self.runtime.alloc_node(WidgetKind::View, Some(parent)),
            // Top-level hook: keep it detached so it never becomes the root.
            None => {
                self.runtime.layout_dirty = true;
                self.runtime.nodes.insert_with_key(|id| UiNode::new(id, WidgetKind::View, None))
            }
        };
        NodeBuilder { runtime: self.runtime, id }
            .tag(HOOK_TAG)
            .hidden(true)
            .reactive(move |_| run());
    }

    /// Creates and registers a new debug-inspectable BLoC [`Store<B>`] inside the runtime.
    pub fn create_debug_store<B>(&self, initial_state: B::State) -> Store<B>
    where
        B: Bloc,
        B::State: fmt::Debug,
        B::Event: fmt::Debug,
    {
        self.runtime.create_debug_store::<B>(initial_state)
    }

    /// Retrieves the app-wide singleton [`Store<B>`] by `TypeId` (zero `BlocProvider` nesting).
    pub fn use_store<B: Bloc>(&self) -> Store<B> {
        self.runtime.use_store::<B>()
    }

    /// Retrieves the app-wide singleton [`Store<B>`] by `TypeId`, or `None` if unregistered.
    pub fn try_use_store<B: Bloc>(&self) -> Option<Store<B>> {
        self.runtime.try_use_store::<B>()
    }

    /// Registers a [`StoreObserver`] middleware hook on the runtime.
    pub fn add_store_observer(&self, observer: impl StoreObserver) {
        self.runtime.add_store_observer(observer);
    }

    /// Creates a [`WidgetKind::Screen`] root container with automatic safe-area injection.
    pub fn screen(&mut self, children: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'_> {
        self.container(WidgetKind::Screen, ContainerKind::VStack, children)
    }

    /// Creates a vertical flex stack (`WidgetKind::View` + `ContainerKind::VStack`).
    pub fn vstack(&mut self, children: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'_> {
        self.container(WidgetKind::View, ContainerKind::VStack, children)
    }

    /// Creates a horizontal flex stack (`WidgetKind::View` + `ContainerKind::HStack`).
    pub fn hstack(&mut self, children: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'_> {
        self.container(WidgetKind::View, ContainerKind::HStack, children)
    }

    /// Creates an adaptive stack that automatically switches between `VStack`
    /// (`viewport.usable_width() < breakpoint_width`) and `HStack`
    /// (`viewport.usable_width() >= breakpoint_width`) on every resize or rotation.
    pub fn adaptive_stack(
        &mut self,
        breakpoint_width: f32,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'_> {
        self.container(
            WidgetKind::View,
            ContainerKind::AdaptiveStack { breakpoint_width },
            children,
        )
    }

    /// Creates a centered, readable content column (`width_pct(100.0)` + `max_width(max_width)`
    /// + horizontal centering) so forms and cards never stretch awkwardly on foldables or tablets.
    pub fn readable_container(
        &mut self,
        max_width: f32,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'_> {
        self.vstack(children)
            .width_pct(100.0)
            .max_width(max_width)
            .align_self(Align::Center)
    }

    /// Creates an overlapping stack (`WidgetKind::View` + `ContainerKind::ZStack`).
    pub fn zstack(&mut self, children: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'_> {
        self.container(WidgetKind::View, ContainerKind::ZStack, children)
    }

    /// Creates a responsive CSS Grid container (`repeat(auto-fit, minmax(min_item_width, 1fr))`).
    pub fn auto_grid(
        &mut self,
        min_item_width: f32,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'_> {
        self.container(
            WidgetKind::View,
            ContainerKind::AutoGrid { min_item_width },
            children,
        )
    }

    /// Creates a generic box container (`WidgetKind::View` + `ContainerKind::Box`).
    pub fn view(&mut self, children: impl FnOnce(&mut UiContext<'_>)) -> NodeBuilder<'_> {
        self.container(WidgetKind::View, ContainerKind::Box, children)
    }

    /// Creates a top-level overlay portal rendered above the active router stack (Toasts, Alert
    /// Dialogs, Popovers) without z-index fighting.
    ///
    /// The overlay's visibility is driven reactively by the `visible` signal; when
    /// `dismiss_on_backdrop` is set, tapping the backdrop sets `visible` to `false`.
    pub fn overlay(
        &mut self,
        visible: Signal<bool>,
        dismiss_on_backdrop: bool,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::View, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.layout.container = ContainerKind::ZStack;
            node.is_overlay = true;
            node.overlay_dismiss_on_backdrop = dismiss_on_backdrop;
        }
        self.with_parent(id, children);
        let builder = NodeBuilder {
            runtime: self.runtime,
            id,
        }
        .reactive(move |patch| {
            patch.set_hidden(!visible.get());
        });
        if dismiss_on_backdrop {
            builder.on_tap(move || visible.set(false))
        } else {
            builder
        }
    }

    /// Creates a native [`WidgetKind::ProgressBar`] with the given [`ProgressValue`]
    /// (`UIProgressView` / Android `ProgressBar` / HTML `<progress>`).
    pub fn progress_bar(&mut self, value: ProgressValue) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::ProgressBar, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.progress = Some(value);
        }
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Creates a GPU [`WidgetKind::Shimmer`] skeleton placeholder (animated entirely on the
    /// compositor; zero per-frame Rust CPU work).
    pub fn shimmer(&mut self) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::Shimmer, self.current_parent);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Creates a native [`WidgetKind::ScrollView`] with the given [`ScrollAxis`].
    pub fn scroll_view(
        &mut self,
        axis: ScrollAxis,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::ScrollView, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.layout.container = ContainerKind::VStack;
            node.layout.scroll_axis = axis;
        }
        self.with_parent(id, children);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Creates a static native [`WidgetKind::Text`] leaf node.
    pub fn text(&mut self, text: impl Into<String>) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::Text, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.text = Some(text.into());
        }
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Creates a reactive native [`WidgetKind::Text`] leaf node whose text automatically
    /// recomputes whenever any [`Signal`] read inside `text_fn` changes.
    pub fn reactive_text(&mut self, text_fn: impl Fn() -> String + 'static) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::Text, self.current_parent);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
        .reactive(move |patch| {
            patch.set_text(text_fn());
        })
    }

    /// Creates a native tappable [`WidgetKind::Button`] control.
    pub fn button(&mut self, label: impl Into<String>) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::Button, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.text = Some(label.into());
        }
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Creates a native [`WidgetKind::TextInput`] with two-way reactive [`Signal<String>`] binding.
    ///
    /// Reading `binding` keeps the native input text synchronized when Rust updates the signal,
    /// and native `TextChanged` events write back into `binding`.
    pub fn text_input(&mut self, binding: Signal<String>) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::TextInput, self.current_parent);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
        .reactive(move |patch| {
            patch.set_text(binding.get());
        })
        .on_text_changed(move |next| {
            binding.set_if_changed(next);
        })
    }

    /// Creates a multi-line [`WidgetKind::RichTextInput`] with two-way [`Signal<String>`] binding.
    /// It shows three lines at first; change that with [`NodeBuilder::min_lines`].
    pub fn rich_text_input(&mut self, binding: Signal<String>) -> NodeBuilder<'_> {
        let id = self
            .runtime
            .alloc_node(WidgetKind::RichTextInput, self.current_parent);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
        .min_lines(3)
        .reactive(move |patch| {
            patch.set_text(binding.get());
        })
        .on_text_changed(move |next| {
            binding.set_if_changed(next);
        })
    }

    /// Creates a sandboxed [`WidgetKind::WebView`] that loads only what `config` allows. Give it a
    /// size: web content has no intrinsic one.
    pub fn web_view(&mut self, config: WebViewConfig) -> NodeBuilder<'_> {
        let id = self
            .runtime
            .alloc_node(WidgetKind::WebView, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.web_view = Some(config);
        }
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Mounts the native view that the platform host registered for `slot`, sized and clipped to
    /// the bounds `taffy` computes. Give it a size: the runtime cannot measure it.
    ///
    /// The host registers a factory per slot (`scion_ios::register_platform_view`,
    /// `scion_android::register_platform_view`); the view it returns fills this node's frame,
    /// is clipped to it, sits in z-order where this node sits among its siblings, and is
    /// released (the host's unmount handler runs) when the node is removed.
    pub fn platform_view(&mut self, slot: impl Into<NativeViewSlot>) -> NodeBuilder<'_> {
        self.platform_view_with(slot, "")
    }

    /// [`Self::platform_view`] with creation `params` (JSON by convention) for the host factory.
    /// Later changes go through `patch.set_platform_params(..)` in a `.reactive` closure, which
    /// reaches the host's update handler without recreating the view.
    ///
    /// ```
    /// use scion_core::{GestureOwnership, MutationOp, Runtime};
    /// let mut rt = Runtime::new();
    /// let map = rt.build(|cx| {
    ///     cx.platform_view_with("map", r#"{"lat":48.85,"lng":2.35}"#)
    ///         .gesture_ownership(GestureOwnership::HostFirst)
    ///         .height(240.0)
    ///         .id()
    /// });
    /// let ops = rt.flush_mutations();
    /// assert!(ops.iter().any(|op| matches!(op,
    ///     MutationOp::BindPlatformView { id, params, gestures: GestureOwnership::HostFirst, .. }
    ///         if *id == map && params.contains("48.85"))));
    /// ```
    pub fn platform_view_with(
        &mut self,
        slot: impl Into<NativeViewSlot>,
        params: impl Into<String>,
    ) -> NodeBuilder<'_> {
        let id = self
            .runtime
            .alloc_node(WidgetKind::PlatformView, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.platform_slot = Some(slot.into());
            node.platform_params = params.into();
        }
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Turns application lifecycle events into events on `store`.
    pub fn on_lifecycle<B: Bloc>(
        &mut self,
        store: Store<B>,
        map: impl Fn(LifecycleEvent) -> Option<B::Event> + 'static,
    ) {
        self.runtime.on_lifecycle(store, map);
    }

    /// Creates a virtualized [`WidgetKind::LazyList`] backed by an item count and item builder.
    pub fn lazy_list(
        &mut self,
        item_count: usize,
        item_builder: impl Fn(&mut UiContext<'_>, usize) -> NodeId + 'static,
    ) -> NodeBuilder<'_> {
        self.lazy_list_templated(0, item_count, item_builder)
    }

    /// Creates a virtualized [`WidgetKind::LazyList`] with an explicit native reuse pool `template_id`.
    pub fn lazy_list_templated(
        &mut self,
        template_id: u32,
        item_count: usize,
        item_builder: impl Fn(&mut UiContext<'_>, usize) -> NodeId + 'static,
    ) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::LazyList, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.lazy_item_count = Some(item_count);
            node.lazy_template_id = Some(template_id);
            node.layout.scroll_axis = ScrollAxis::Vertical;
        }
        self.runtime
            .lazy_item_builders
            .insert(id, Box::new(item_builder));
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Creates a native [`WidgetKind::Image`] leaf node (`UIImageView` / `ImageView`).
    pub fn image(&mut self, source: ImageSource) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(WidgetKind::Image, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.image = Some((source, ContentMode::Cover));
            node.a11y_role = A11yRole::Image;
        }
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Creates an explicit [`WidgetKind::MetalSurface`] GPU leaf node (`CAMetalLayer` / `SurfaceView`)
    /// strictly isolated for `wgpu` rendering.
    pub fn metal_surface(&mut self) -> NodeBuilder<'_> {
        let id = self
            .runtime
            .alloc_node(WidgetKind::MetalSurface, self.current_parent);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    fn container(
        &mut self,
        kind: WidgetKind,
        container: ContainerKind,
        children: impl FnOnce(&mut UiContext<'_>),
    ) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(kind, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.layout.container = container;
        }
        self.with_parent(id, children);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    fn with_parent(&mut self, parent_id: NodeId, f: impl FnOnce(&mut UiContext<'_>)) {
        let prev = self.current_parent;
        self.current_parent = Some(parent_id);
        f(self);
        self.current_parent = prev;
    }
}

/// Concrete, zero-generic fluent builder for configuring a single [`UiNode`] in the arena.
pub struct NodeBuilder<'a> {
    runtime: &'a mut Runtime,
    id: NodeId,
}

impl<'a> NodeBuilder<'a> {
    /// Returns the generational [`NodeId`] of the node being configured.
    #[inline]
    pub fn id(&self) -> NodeId {
        self.id
    }

    /// Assigns a semantic inspection tag for `scion mcp` and `scion verify`.
    pub fn tag(self, tag: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.tag = Some(tag.into());
        }
        self
    }

    /// Sets inner padding insets in logical points.
    pub fn padding(self, padding: Insets) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.padding = padding;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets uniform inner padding on all four sides in logical points.
    pub fn padding_all(self, value: f32) -> Self {
        self.padding(Insets::all(value))
    }

    /// Sets padding on the edge where reading starts (left in LTR, right in RTL).
    pub fn padding_start(self, value: f32) -> Self {
        self.edit_layout(|layout| layout.padding_logical.start = Some(value))
    }

    /// Sets padding on the edge where reading ends (right in LTR, left in RTL).
    pub fn padding_end(self, value: f32) -> Self {
        self.edit_layout(|layout| layout.padding_logical.end = Some(value))
    }

    /// Sets outer margin insets in logical points.
    pub fn margin(self, margin: Insets) -> Self {
        self.edit_layout(|layout| layout.margin = margin)
    }

    /// Sets margin on the edge where reading starts (left in LTR, right in RTL).
    pub fn margin_start(self, value: f32) -> Self {
        self.edit_layout(|layout| layout.margin_logical.start = Some(value))
    }

    /// Sets margin on the edge where reading ends (right in LTR, left in RTL).
    pub fn margin_end(self, value: f32) -> Self {
        self.edit_layout(|layout| layout.margin_logical.end = Some(value))
    }

    fn edit_layout(self, edit: impl FnOnce(&mut LayoutStyle)) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            edit(&mut node.layout);
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets gap spacing between children in logical points.
    pub fn gap(self, gap: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.gap = gap;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets explicit width constraint.
    pub fn width(self, width: impl Into<Dimension>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.width = width.into();
            node.layout.width_pct = None;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets width as a percentage of parent width (`0.0..=100.0`).
    pub fn width_pct(self, pct: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.width_pct = Some(pct);
            node.layout.width = Dimension::Percent(pct);
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets explicit height constraint.
    pub fn height(self, height: impl Into<Dimension>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.height = height.into();
            node.layout.height_pct = None;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets height as a percentage of parent height (`0.0..=100.0`).
    pub fn height_pct(self, pct: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.height_pct = Some(pct);
            node.layout.height = Dimension::Percent(pct);
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets minimum width constraint (accepts `f32` points or [`Dimension`]).
    pub fn min_width(self, min_width: impl Into<Dimension>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.min_width = min_width.into();
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets minimum height constraint (accepts `f32` points or [`Dimension`]).
    pub fn min_height(self, min_height: impl Into<Dimension>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.min_height = min_height.into();
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets maximum width constraint (accepts `f32` points or [`Dimension`]).
    pub fn max_width(self, max_width: impl Into<Dimension>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.max_width = max_width.into();
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets maximum height constraint (accepts `f32` points or [`Dimension`]).
    pub fn max_height(self, max_height: impl Into<Dimension>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.max_height = max_height.into();
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets a fixed aspect ratio (`width / height`, e.g., `16.0 / 9.0` or `1.0`).
    pub fn aspect_ratio(self, ratio: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.aspect_ratio = Some(ratio);
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets flex grow factor.
    pub fn flex_grow(self, flex_grow: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.flex_grow = flex_grow;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets flex shrink factor.
    pub fn flex_shrink(self, flex_shrink: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.flex_shrink = flex_shrink;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Enables or disables flex line wrapping (`FlexWrap::Wrap`).
    pub fn flex_wrap(self, wrap: bool) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.flex_wrap = wrap;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Shorthand for `.flex_wrap(true)` enabling multi-line flex wrapping.
    pub fn wrap(self) -> Self {
        self.flex_wrap(true)
    }

    /// Sets a fluid clamped font size (`clamp(min, viewport.width * vw_pct / 100.0, max)`).
    pub fn fluid_font(self, min: f32, vw_pct: f32, max: f32) -> Self {
        let vp = self.runtime.viewport;
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            let fluid = FluidValue::new(min, vw_pct, max);
            node.layout.fluid_font_size = Some(fluid);
            node.text_style.font_size = fluid.resolve(&vp);
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets a fluid clamped uniform padding (`clamp(min, viewport.width * vw_pct / 100.0, max)`).
    pub fn fluid_padding(self, min: f32, vw_pct: f32, max: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.fluid_padding = Some(FluidValue::new(min, vw_pct, max));
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets a fluid clamped child gap (`clamp(min, viewport.width * vw_pct / 100.0, max)`).
    pub fn fluid_gap(self, min: f32, vw_pct: f32, max: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.fluid_gap = Some(FluidValue::new(min, vw_pct, max));
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Registers a conditional [`ResponsiveRule`] evaluated automatically on every [`Viewport`] change.
    pub fn responsive_rule(
        self,
        condition: ResponsiveCondition,
        configure: impl FnOnce(ResponsiveStyle) -> ResponsiveStyle,
    ) -> Self {
        let style = configure(ResponsiveStyle::new());
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.responsive_rules.push(ResponsiveRule { condition, style });
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Applies style overrides when `viewport.size_tier() == SizeTier::CompactNarrow` (`< 360pt`).
    pub fn on_compact_narrow(
        self,
        configure: impl FnOnce(ResponsiveStyle) -> ResponsiveStyle,
    ) -> Self {
        self.responsive_rule(ResponsiveCondition::SizeTier(SizeTier::CompactNarrow), configure)
    }

    /// Applies style overrides when `viewport.size_class() == SizeClass::Compact` (`< 600pt`).
    pub fn on_compact(self, configure: impl FnOnce(ResponsiveStyle) -> ResponsiveStyle) -> Self {
        self.responsive_rule(ResponsiveCondition::SizeClass(SizeClass::Compact), configure)
    }

    /// Applies style overrides when `viewport.size_class() == SizeClass::Medium` (`600..840pt`).
    pub fn on_medium(self, configure: impl FnOnce(ResponsiveStyle) -> ResponsiveStyle) -> Self {
        self.responsive_rule(ResponsiveCondition::SizeClass(SizeClass::Medium), configure)
    }

    /// Applies style overrides when `viewport.size_class() == SizeClass::Expanded` (`>= 840pt`).
    pub fn on_expanded(self, configure: impl FnOnce(ResponsiveStyle) -> ResponsiveStyle) -> Self {
        self.responsive_rule(ResponsiveCondition::SizeClass(SizeClass::Expanded), configure)
    }

    /// Applies style overrides when `viewport.orientation() == Orientation::Landscape`.
    pub fn on_landscape(self, configure: impl FnOnce(ResponsiveStyle) -> ResponsiveStyle) -> Self {
        self.responsive_rule(ResponsiveCondition::Orientation(Orientation::Landscape), configure)
    }

    /// Applies style overrides when `viewport.orientation() == Orientation::Portrait`.
    pub fn on_portrait(self, configure: impl FnOnce(ResponsiveStyle) -> ResponsiveStyle) -> Self {
        self.responsive_rule(ResponsiveCondition::Orientation(Orientation::Portrait), configure)
    }

    /// Sets cross-axis alignment.
    pub fn align_items(self, align: Align) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.align_items = align;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets per-child cross-axis alignment override (`align-self`).
    pub fn align_self(self, align: Align) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.align_self = Some(align);
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets main-axis justification.
    pub fn justify_content(self, justify: Justify) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.justify_content = justify;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Replaces the entire [`LayoutStyle`] for this node.
    pub fn layout(self, layout: LayoutStyle) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout = layout;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Disables automatic safe-area inset injection on a [`WidgetKind::Screen`] node.
    pub fn ignore_safe_area(self) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.ignore_safe_area = true;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Configures IME keyboard avoidance behavior on a [`WidgetKind::Screen`] node.
    pub fn avoid_keyboard(self, behavior: KeyboardBehavior) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.avoid_keyboard = behavior;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets placeholder text on a [`WidgetKind::TextInput`] node.
    pub fn placeholder(self, placeholder: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.placeholder = Some(placeholder.into());
        }
        self
    }

    /// Sets base font size in logical points.
    pub fn font_size(self, font_size: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.text_style.font_size = font_size;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets font weight, accepting either a raw numeric weight (`.font_weight(700)`) or the
    /// [`FontWeight`] enum (`.font_weight(FontWeight::Bold)`).
    pub fn font_weight(self, weight: impl IntoFontWeight) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.text_style.weight = weight.into_weight();
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets the registered custom font family name resolved via [`Runtime::register_font`].
    ///
    /// All three platforms resolve the same family to identical glyph metrics (CoreText on iOS,
    /// `Typeface` on Android, `@font-face` on Web).
    pub fn font_family(self, family: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.text_style.font_family = Some(family.into());
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets text foreground color (`0xRRGGBBAA`).
    pub fn text_color(self, color_rgba: u32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.text_style.color_rgba = color_rgba;
        }
        self
    }

    /// Sets background fill color (`0xRRGGBBAA`).
    pub fn background(self, color_rgba: u32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.background.color_rgba = color_rgba;
        }
        self
    }

    /// Sets corner radius in logical points.
    pub fn corner_radius(self, corner_radius: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.background.corner_radius = corner_radius;
        }
        self
    }

    /// Sets border stroke width and color (`0xRRGGBBAA`).
    pub fn border(self, border_width: f32, border_rgba: u32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.background.border_width = border_width;
            node.background.border_rgba = border_rgba;
        }
        self
    }

    /// Sets hidden visibility state.
    pub fn hidden(self, hidden: bool) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.visibility.hidden = hidden;
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Sets alpha opacity in `0.0..=1.0`.
    pub fn opacity(self, opacity: f32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.visibility.opacity = opacity;
        }
        self
    }

    /// Sets [`ContentMode`] (`Cover`, `Contain`, `Fill`) on a [`WidgetKind::Image`] node.
    pub fn content_mode(self, mode: ContentMode) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id)
            && let Some((_, ref mut current)) = node.image {
                *current = mode;
            }
        self
    }

    /// Sets the placeholder fill shown on a [`WidgetKind::Image`] while a remote URL loads or
    /// after it fails. Accepts a raw `u32` (`0xRRGGBBAA`) or an [`Rgba`].
    pub fn placeholder_color(self, color: impl Into<Rgba>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.placeholder_color = Some(color.into());
        }
        self
    }

    /// Sets the bundled fallback asset shown on a [`WidgetKind::Image`] when a remote URL fails.
    pub fn fallback_asset(self, asset: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.fallback_asset = Some(asset.into());
        }
        self
    }

    /// Sets the native keyboard return-key action on a [`WidgetKind::TextInput`].
    pub fn return_key_type(self, kind: ReturnKeyType) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.return_key_type = Some(kind);
        }
        self
    }

    /// Attaches a declarative 120fps OS-thread [`TransitionSpec`] to frame and visibility updates.
    pub fn transition(self, spec: TransitionSpec) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.transition = Some(spec);
        }
        self
    }

    /// Sets the spoken accessibility label (`accessibilityLabel` on iOS, `contentDescription` on Android).
    pub fn a11y_label(self, label: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.a11y_label = Some(label.into());
        }
        self
    }

    /// Sets the semantic accessibility role (`UIAccessibilityTraits` / Android accessibility role).
    pub fn a11y_role(self, role: A11yRole) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.a11y_role = role;
        }
        self
    }

    /// Sets the spoken accessibility hint, describing what activating the node does.
    pub fn a11y_hint(self, hint: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.a11y_hint = Some(hint.into());
        }
        self
    }

    /// A stable identifier for UI tests: `accessibilityIdentifier` on iOS (XCUITest,
    /// Maestro `id:`), the node's `resource-id` and view tag on Android (Espresso
    /// `withResourceName`, UiAutomator, Maestro `id:`), `data-testid` on the web. It is never
    /// spoken: VoiceOver and TalkBack keep reading the label.
    ///
    /// ```
    /// use scion_core::{MutationOp, Runtime};
    /// let mut rt = Runtime::new();
    /// let pay = rt.build(|cx| cx.button("Pay").test_id("checkout.pay").a11y_label("Pay now").id());
    /// let ops = rt.flush_mutations();
    /// assert!(ops.iter().any(|op| matches!(op,
    ///     MutationOp::SetAccessibility { id, test_id: Some(t), label: Some(l), .. }
    ///         if *id == pay && t == "checkout.pay" && l == "Pay now")));
    /// ```
    pub fn test_id(self, id: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.test_id = Some(id.into());
        }
        self
    }

    /// Sets this node's accessibility role, label, hint and disabled state together.
    pub fn semantics(self, semantics: SemanticsNode) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.a11y_role = semantics.role.map_or(A11yRole::None, A11yRole::from);
            node.a11y_label = semantics.label;
            node.a11y_hint = semantics.hint;
            node.a11y_disabled = semantics.disabled;
        }
        self
    }

    /// Sets how many lines a [`WidgetKind::RichTextInput`] shows before its content grows it.
    pub fn min_lines(self, lines: u16) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.min_lines = lines.max(1);
            self.runtime.layout_dirty = true;
        }
        self
    }

    /// Binds a navigation callback to a [`WidgetKind::WebView`], including the OAuth and 3-D Secure
    /// callbacks its policy intercepts.
    pub fn on_navigation(self, callback: impl Fn(NavigationEvent) + 'static) -> Self {
        self.on_event(EventKind::Navigation, move |payload| {
            if let EventPayload::Navigation(event) = payload {
                callback(event);
            }
        })
    }

    /// Runs `hook` when this node is removed, to release what a native view holds.
    pub fn on_dispose(self, hook: impl FnOnce() + 'static) -> Self {
        self.runtime
            .dispose_hooks
            .entry(self.id)
            .or_default()
            .push(Box::new(hook));
        self
    }

    /// Overrides the native item reuse pool `template_id` on a [`WidgetKind::LazyList`] node.
    pub fn template_id(self, template_id: u32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.lazy_template_id = Some(template_id);
        }
        self
    }

    /// Binds a tap (`TouchUpInside` / `OnClick`) callback to this node.
    pub fn on_tap(self, callback: impl Fn() + 'static) -> Self {
        self.on_event(EventKind::Tap, move |_| callback())
    }

    /// Binds a text-changed callback (`EditingChanged` / `TextWatcher`) to this node.
    pub fn on_text_changed(self, callback: impl Fn(String) + 'static) -> Self {
        self.on_event(EventKind::TextChanged, move |payload| {
            if let EventPayload::Text(text) = payload {
                callback(text);
            }
        })
    }

    /// Binds a keyboard submit / return-key callback (`Submit`) to a [`WidgetKind::TextInput`].
    pub fn on_submit(self, callback: impl Fn() + 'static) -> Self {
        self.on_event(EventKind::Submit, move |_| callback())
    }

    /// Binds a long-press gesture callback (`UILongPressGestureRecognizer` / `OnLongClickListener`).
    pub fn on_long_press(self, callback: impl Fn() + 'static) -> Self {
        self.on_event(EventKind::LongPress, move |_| callback())
    }

    /// Binds a directional swipe gesture callback (`UISwipeGestureRecognizer` / touch detector).
    pub fn on_swipe(self, callback: impl Fn(SwipeDirection) + 'static) -> Self {
        self.on_event(EventKind::Swipe, move |payload| {
            if let EventPayload::Swipe(direction) = payload {
                callback(direction);
            }
        })
    }

    /// Binds a pull-to-refresh callback on a `ScrollView` / `LazyList` (`UIRefreshControl` /
    /// swipe-refresh). Pair with [`Self::refreshing`] to drive the native spinner state.
    pub fn on_refresh(self, callback: impl Fn() + 'static) -> Self {
        self.on_event(EventKind::Refresh, move |_| callback())
    }

    /// Reactively binds the pull-to-refresh spinner state to a `Signal<bool>`, emitting
    /// [`MutationOp::SetRefreshing`] whenever it changes.
    pub fn refreshing(self, refreshing: Signal<bool>) -> Self {
        self.reactive(move |patch| {
            patch.set_refreshing(refreshing.get());
        })
    }

    /// Binds an interactive pan gesture callback delivering [`PanEvent`] phases with cumulative
    /// translation and velocity (for swipeable cards, rubber-band drawers, interactive sheets).
    pub fn on_pan(self, callback: impl Fn(PanEvent) + 'static) -> Self {
        self.on_event(EventKind::Pan, move |payload| {
            if let EventPayload::Pan(event) = payload {
                callback(event);
            }
        })
    }

    /// Applies a [`Transform`] on the GPU compositor fast path (no layout pass).
    pub fn transform(self, transform: Transform) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.transform = Some(transform);
        }
        self
    }

    /// Attaches an interruptible, velocity-retaining [`SpringSpec`] to this node's animations.
    pub fn spring(self, spec: SpringSpec) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.spring = Some(spec);
        }
        self
    }

    /// Tags this node as a shared element for hero transitions matched across routes / sheets.
    pub fn shared_element(self, tag: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.shared_element = Some(tag.into());
        }
        self
    }

    /// Docks this container to the top of the software keyboard, tracking the IME animation curve.
    pub fn keyboard_docked(self) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.keyboard_docked = true;
        }
        self
    }

    /// Schedules a staggered entrance animation: this node animates in after `delay_ms * index`.
    pub fn entrance_stagger(self, index: usize, delay_ms: u32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.entrance_stagger = Some((index, delay_ms));
        }
        self
    }

    /// Fires native [`HapticStyle`] feedback when this node is tapped.
    pub fn haptic(self, style: impl Into<HapticStyle>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.haptic = Some(style.into());
        }
        self
    }

    /// Registers a lifecycle callback fired once, inside the reactive context, the first time this
    /// node is mounted to native views (typically on a `Screen` to kick off data loads).
    pub fn on_appear(self, callback: impl Fn() + 'static) -> Self {
        self.runtime
            .on_appear_hooks
            .insert(self.id, Box::new(callback));
        self
    }

    /// Binds a typed native event callback for `event` and records its [`HandlerId`].
    pub fn on_event(self, event: EventKind, callback: impl Fn(EventPayload) + 'static) -> Self {
        let handler_id = self.runtime.alloc_handler_id();
        self.runtime
            .event_handlers
            .insert(handler_id, Box::new(callback));
        if let Some(node) = self.runtime.nodes.get_mut(self.id)
            && let Some(previous) = node.event_handlers.insert(event, handler_id) {
                self.runtime.event_handlers.remove(&previous);
            }
        self
    }

    /// Registers a reactive patch closure for this node and evaluates it immediately once
    /// to establish fine-grained [`Signal`] dependencies.
    ///
    /// Whenever any [`Signal`] read during `updater` is mutated, **only** this [`NodeId`]
    /// (and other subscribers of that signal) will be marked dirty and re-evaluated on the
    /// next [`Runtime::flush_mutations`] pass.
    pub fn reactive(self, updater: impl Fn(&mut NodePatch<'_>) + 'static) -> Self {
        let boxed: ReactiveUpdater = Box::new(updater);
        self.runtime.reactive_updaters.insert(self.id, boxed);
        self.runtime.re_evaluate_reactive_node(self.id);
        self
    }

    /// Who keeps a touch that begins on this embedded native view (`PlatformView` nodes only):
    /// [`GestureOwnership::ScionFirst`] (default) lets the enclosing scroll container take a
    /// drag; [`GestureOwnership::HostFirst`] leaves every touch to the native view.
    pub fn gesture_ownership(self, ownership: GestureOwnership) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.platform_gestures = ownership;
        }
        self
    }

    /// Raw OS View Escape Hatch: registers a post-mount callback receiving the underlying
    /// platform view handle (`&mut UIView` on iOS, `&mut JObject` on Android) so developers
    /// can embed MapKit, camera previews, or custom SDKs without waiting for wrapper crates.
    pub fn with_native_view(self, hook: impl Fn(&mut dyn Any) + 'static) -> Self {
        self.runtime
            .native_view_hooks
            .entry(self.id)
            .or_default()
            .push(Box::new(hook));
        self
    }
}
