//! Flat `SlotMap<NodeId, UiNode>` runtime, concrete `NodeBuilder<'_>`, event dispatch,
//! native view escape hatch hooks, and minimal-delta `MutationOp` emission.

mod keyed;
mod overlays;
mod restoring;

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
use crate::id::{HandlerId, NodeId, NodeMap, SignalId, StoreId, TimerId};
use crate::lifecycle::{LaunchReason, LifecycleEvent};
use crate::media::{ImageFetcher, ImageLoader};
use crate::media::Rgba;
use crate::component::{Binding, Hosts, Property};
use crate::control::{A11yState, A11yTree, ControlStyle};
use crate::motion::PlayId;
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
use crate::restore::{Restore, ScrollBacks};
use crate::restore::Way;
use crate::scope::{Ended, HookKind, Scope};
use crate::semantics::SemanticsNode;
use crate::signal::{is_forgotten, 
    Signal, SignalStore, SignalStoreExt, active_scope, enter_scope, enter_store, install_default_store,
};
#[cfg(debug_assertions)]
use crate::store::{StoreDebugSnapshot, StoreTransitionRecord};
use crate::store::{
    Bloc, ClockHub, EffectDispatcher, MainThreadWaker, Store, StoreObserver, StoreRegistry,
    TaskHandle, TaskSpawner, enter_store_registry, install_default_store_registry,
};
use crate::surface::{Corners, Gradient, Shadow, SurfaceStyle};
use crate::viewport::{Appearance, FluidValue, Insets, Orientation, SizeClass, SizeTier, ThemeStyle, Viewport};

type ReactiveUpdater = Box<dyn Fn(&mut NodePatch<'_>)>;
type EventCallback = Box<dyn Fn(EventPayload)>;
type OnAppearHook = Box<dyn Fn()>;
type NativeViewHook = Box<dyn Fn(&mut dyn Any)>;
type LifecycleHandler = Box<dyn Fn(LifecycleEvent)>;
type LaunchHandler = Box<dyn Fn(&LaunchReason)>;
type DisposeHook = Box<dyn FnOnce()>;
type LazyItemBuilder = Box<dyn Fn(&mut UiContext<'_>, usize) -> NodeId>;

/// What a native event runs, and where it came from.
struct Handler {
    node: NodeId,
    event: EventKind,
    run: EventCallback,
}

/// A store whose state survives process death through a [`StateSnapshot`](crate::StateSnapshot).
struct PersistedStore {
    key: String,
    store: StoreId,
    encode: Box<dyn Fn() -> String>,
    restore: Box<dyn Fn(&str) -> bool>,
}

/// Snapshot of the last state flushed to the native platform view for a mounted [`NodeId`].
#[derive(Clone, Debug, PartialEq)]
struct MountedSnapshot {
    text: Option<String>,
    image: Option<(ImageSource, ContentMode)>,
    placeholder_color: Option<Rgba>,
    a11y_label: Option<String>,
    a11y_role: A11yRole,
    a11y_hint: Option<String>,
    a11y_disabled: bool,
    a11y_state: A11yState,
    a11y_tree: A11yTree,
    test_id: Option<String>,
    web_view: Option<WebViewConfig>,
    platform_params: String,
    lazy_template: Option<(u32, usize)>,
    text_style: ResolvedTextStyle,
    /// `Viewport::font_scale` and `Viewport::scale_factor` when the platform last applied this node.
    scales: (f32, f32),
    background: BackgroundStyle,
    surface: Option<Box<SurfaceStyle>>,
    visibility: VisibilityStyle,
    frame: Option<Frame>,
    content_size: Option<Size>,
    event_handlers: BTreeMap<EventKind, HandlerId>,
    refreshing: bool,
    return_key_type: Option<ReturnKeyType>,
    transform: Option<Transform>,
    progress: Option<ProgressValue>,
    control: Option<ControlStyle>,
}

/// Core Project Scion UI runtime owning the flat `SlotMap<NodeId, UiNode>` arena,
/// reactive [`Signal`] store, [`Viewport`] state, seekable [`VirtualClock`], and
/// frame-diffing [`MutationOp`] emitter.
pub struct Runtime {
    /// Each in a block of its own: the table keeps the size of the largest screen there ever was, and a view is over a kilobyte.
    nodes: SlotMap<NodeId, Box<UiNode>>,
    root: Option<NodeId>,
    signals: Rc<RefCell<SignalStore>>,
    stores: Rc<RefCell<StoreRegistry>>,
    viewport: Viewport,
    theme_style: ThemeStyle,
    clock_hub: Rc<RefCell<ClockHub>>,
    reactive_updaters: NodeMap<ReactiveUpdater>,
    event_handlers: HashMap<HandlerId, Handler>,
    /// The signal each text input writes typed text to, whatever `on_text_changed` the app adds.
    text_bindings: NodeMap<Signal<String>>,
    /// The slider or switch each `ValueChanged` handler belongs to.
    control_handlers: HashMap<HandlerId, NodeId>,
    native_view_hooks: HashMap<NodeId, Vec<NativeViewHook>>,
    lazy_item_builders: HashMap<NodeId, LazyItemBuilder>,
    /// The containers whose children follow a list ([`UiContext::keyed`]).
    keyed: NodeMap<Box<dyn keyed::KeyedChildren>>,
    overlays: Vec<NodeId>,
    /// Set when a keyed container built a child: the running flush mounts it.
    children_added: bool,
    mounted: NodeMap<Box<MountedSnapshot>>,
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
    /// The frames that the last layout pass changed, as they were.
    frames_before: crate::id::NodeMap<Frame>,
    /// Whether the next frame that is synchronized belongs to another pass than the ones before it.
    is_new_pass: bool,
    /// Typeface of text that names none, as a font family or traits list.
    default_font: Option<String>,
    font_generation: u32,
    focus: FocusManager,
    image_loader: Option<ImageLoader>,
    on_appear_hooks: HashMap<NodeId, OnAppearHook>,
    dispose_hooks: HashMap<NodeId, Vec<DisposeHook>>,
    lifecycle_state: Option<LifecycleEvent>,
    /// Each with the scope it was registered in, which it ends with.
    lifecycle_handlers: Vec<(Option<Scope>, LifecycleHandler)>,
    launch: LaunchReason,
    last_start_did_not_leave: bool,
    /// Each with the scope it was registered in, which it ends with.
    launch_handlers: Vec<(Option<Scope>, LaunchHandler)>,
    /// What [`UiContext::own`] was given outside any container.
    owned: Vec<Box<dyn std::any::Any>>,
    persisted_stores: RefCell<Vec<PersistedStore>>,
    /// Saved stores that nobody has asked for yet.
    saved_stores: RefCell<BTreeMap<String, String>>,
    /// What the last process could not keep.
    left_out: Vec<crate::restore::LeftOut>,
    /// Where the scrollers of the screens that came back were, until the next layout.
    scroll_backs: ScrollBacks,
    /// Keyed signals and extras captured across hot reloads (`scion dev`).
    #[cfg(any(debug_assertions, feature = "devtools"))]
    hot: RefCell<crate::hot::HotRegistry>,
    /// What to run when a play is over (see [`on_play_end`]).
    play_ends: HashMap<PlayId, PlayEnd>,
    /// The nodes whose reactive closure read [`NodePatch::viewport`] when it last ran.
    viewport_readers: BTreeSet<NodeId>,
    appearance: Appearance,
    /// What the host says, which `viewport.dark_mode` is not while the app keeps its own appearance.
    system_is_dark: bool,
    needs_restyle: bool,
    /// What [`crate::region`] said when this tree was made.
    region_generation: u32,
    /// Whether this tree is built over the state of another ([`Self::successor`]), until its first
    /// flush disposes what it did not take over.
    takes_over: bool,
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
        Self::over(signals, stores, clock_hub, viewport)
    }

    /// An empty tree over this state.
    fn over(
        signals: Rc<RefCell<SignalStore>>,
        stores: Rc<RefCell<StoreRegistry>>,
        clock_hub: Rc<RefCell<ClockHub>>,
        viewport: Viewport,
    ) -> Self {
        install_default_store(&signals);
        install_default_store_registry(&stores);
        signals.borrow().set_building(true);
        Self {
            nodes: SlotMap::with_key(),
            overlays: Vec::new(),
            root: None,
            signals,
            stores,
            viewport,
            theme_style: ThemeStyle::Unified,
            clock_hub,
            reactive_updaters: NodeMap::default(),
            event_handlers: HashMap::new(),
            text_bindings: NodeMap::default(),
            control_handlers: HashMap::default(),
            native_view_hooks: HashMap::new(),
            lazy_item_builders: HashMap::new(),
            keyed: NodeMap::default(),
            children_added: false,
            mounted: NodeMap::default(),
            full_diff_pending: false,
            deferred_diff: std::collections::HashSet::new(),
            offscreen_restyle: std::collections::VecDeque::new(),
            executor: crate::exec::Executor::default(),
            pending_structural_ops: Vec::new(),
            next_handler_id: 0,
            layout_dirty: true,
            frames_before: crate::id::NodeMap::default(),
            is_new_pass: false,
            default_font: None,
            font_generation: 0,
            focus: FocusManager::new(),
            image_loader: None,
            on_appear_hooks: HashMap::new(),
            dispose_hooks: HashMap::new(),
            lifecycle_state: None,
            lifecycle_handlers: Vec::new(),
            launch: LaunchReason::User,
            last_start_did_not_leave: false,
            launch_handlers: Vec::new(),
            owned: Vec::new(),
            persisted_stores: RefCell::default(),
            saved_stores: RefCell::default(),
            left_out: Vec::new(),
            scroll_backs: Vec::new(),
            #[cfg(any(debug_assertions, feature = "devtools"))]
            hot: RefCell::new(crate::hot::HotRegistry::default()),
            play_ends: HashMap::new(),
            viewport_readers: BTreeSet::new(),
            appearance: Appearance::System,
            system_is_dark: viewport.dark_mode,
            needs_restyle: false,
            region_generation: crate::region::generation(),
            takes_over: false,
        }
    }

    /// The runtime a host builds this tree again in, with the viewport of this one. Run the app's
    /// builder in it, then call [`Self::adopt_mounted_from`] with this one, which is of no other use
    /// any more.
    ///
    /// When it is only the look that changed ([`Self::needs_restyle`]) the new tree is built over the
    /// state of this one. Every `use_state` and `create_store` of the builder, and of each open
    /// screen, returns the signal or store it returned the first time, with the value it has now: the
    /// route, a half-filled form, what was loaded. What is derived or selected is worked out again,
    /// and what the new tree does not ask for is disposed. Tasks, repeating timers, frame loops, store
    /// observers and what was given to [`UiContext::own`] end, since the builder starts them again. A
    /// [`Query`](crate::Query) that was waiting says
    /// [`Failure::Inconclusive`](crate::Failure::Inconclusive) unless the builder loads it again.
    ///
    /// Otherwise the app asked to start over (`request_rebuild`), and the new runtime is empty. Either
    /// way it knows what the platform told this one: the lifecycle state and why the app was opened.
    ///
    /// ```
    /// use scion_core::{Runtime, Viewport};
    /// let app = |rt: &mut Runtime| {
    ///     rt.build(|cx| {
    ///         let dark = cx.viewport().dark_mode;
    ///         let name = cx.use_state(String::new());
    ///         cx.text_input(name).text_color(if dark { 0xFFFF_FFFF } else { 0x0000_00FF });
    ///         name
    ///     })
    /// };
    /// let mut rt = Runtime::new();
    /// let name = app(&mut rt);
    /// rt.flush_mutations();
    /// name.set("Ada".into());
    ///
    /// rt.set_viewport(Viewport { dark_mode: true, ..rt.viewport() });
    /// assert!(rt.needs_restyle());
    /// let mut dark = rt.successor();
    /// assert_eq!(app(&mut dark), name, "the same signal");
    /// assert!(dark.adopt_mounted_from(&rt), "in the views that are there");
    /// assert_eq!(name.get_untracked(), "Ada");
    /// ```
    #[must_use]
    pub fn successor(&mut self) -> Self {
        let viewport = self.host_viewport();
        let is_forgotten = self.signals.borrow().is_forgotten;
        // Also when the phone went dark in the same moment: that would hand over what a person left.
        let is_the_same = self.needs_restyle() && !is_forgotten;
        self.needs_restyle = false;
        let mut next = if is_the_same {
            self.hand_over(viewport)
        } else {
            Self::with_viewport(viewport)
        };
        // The app goes on, so the platform does not say these again.
        next.lifecycle_state = self.lifecycle_state;
        // A notification somebody tapped is theirs.
        next.launch = if is_forgotten { LaunchReason::User } else { self.launch.clone() };
        // And what the last process could not keep.
        if !is_forgotten {
            next.left_out.clone_from(&self.left_out);
            next.last_start_did_not_leave = self.last_start_did_not_leave;
        }
        next
    }

    /// Ends what the builder starts again, and offers it the rest.
    fn hand_over(&mut self, viewport: Viewport) -> Self {
        // What the old tree asked for and no flush has picked up yet.
        self.install_requested_frame_loops();
        {
            let _sig_guard = enter_store(&self.signals);
            let _store_guard = enter_store_registry(&self.stores);
            // First, as in `end_scope`. And before the builder: a subscription that says "over" when
            // it is dropped would say it of the one that took its place.
            let root = self.signals.borrow().root_scope();
            drop((root.take_kept(), std::mem::take(&mut self.owned), std::mem::take(&mut self.dispose_hooks)));
            self.executor.cancel_all();
            let repeating = self.clock_hub.borrow_mut().take_repeating();
            drop(repeating);
            let observers = self.stores.borrow_mut().take_observers();
            drop(observers);
        }
        self.signals.borrow_mut().begin_again();
        let mut next =
            Self::over(Rc::clone(&self.signals), Rc::clone(&self.stores), Rc::clone(&self.clock_hub), viewport);
        next.takes_over = true;
        next.saved_stores = std::mem::take(&mut self.saved_stores);
        next.scroll_backs = std::mem::take(&mut self.scroll_backs);
        next
    }

    pub(crate) fn signals(&self) -> &Rc<RefCell<SignalStore>> {
        &self.signals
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
    #[track_caller]
    pub fn create_store<B: Bloc>(&self, initial_state: B::State) -> Store<B> {
        self.stores.borrow_mut().create_store::<B>(initial_state)
    }

    /// Creates and registers a new BLoC [`Store<B>`] with debug inspection enabled
    /// (recording `Debug`-formatted events and state snapshots under `#[cfg(debug_assertions)]`
    /// for `scion mcp` `get_stores`).
    #[track_caller]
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
        let handler: LifecycleHandler = Box::new(move |event| {
            if let Some(event) = map(event) {
                store.dispatch(event);
            }
        });
        self.lifecycle_handlers.push((self.scope(), handler));
    }

    /// The last foreground, inactive or background event received, or `None` before the first.
    #[inline]
    pub fn lifecycle_state(&self) -> Option<LifecycleEvent> {
        self.lifecycle_state
    }

    /// Delivers an application lifecycle event from the platform host to every
    /// [`Self::on_lifecycle`] store.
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
        for (scope, handler) in &self.lifecycle_handlers {
            let _scope = scope.as_ref().map(enter_scope);
            handler(event);
        }
        true
    }

    /// Why the app was last opened. While the app is being built this is what the tree is built for.
    #[inline]
    pub fn launch_reason(&self) -> &LaunchReason {
        &self.launch
    }

    /// Runs `handler` each time the app is opened, after it was built: for the opening it was built
    /// for and for every later one, such as a tapped notification. A link in it has its own way to
    /// the router, so this is for what the router cannot do: a payload to act on, a tap to count.
    ///
    /// ```
    /// use std::{cell::Cell, rc::Rc};
    /// use scion_core::{LaunchReason, Runtime};
    /// let mut rt = Runtime::new();
    /// let taps = Rc::new(Cell::new(0));
    /// let counted = Rc::clone(&taps);
    /// rt.on_launch(move |reason| {
    ///     if let LaunchReason::Notification { .. } = reason {
    ///         counted.set(counted.get() + 1);
    ///     }
    /// });
    /// rt.dispatch_launch(LaunchReason::User); // the platform host calls this
    /// assert_eq!(taps.get(), 0);
    /// ```
    pub fn on_launch(&mut self, handler: impl Fn(&LaunchReason) + 'static) {
        self.launch_handlers.push((self.scope(), Box::new(handler)));
    }

    /// Records `reason` for [`Self::launch_reason`] and tells nobody. A platform host calls it
    /// before the app is built.
    pub fn set_launch_reason(&mut self, reason: LaunchReason) {
        self.launch = reason;
    }

    /// The last start came back and did not leave in the normal way; **it does not say that it crashed**. What it came back
    /// with is not used again, so this start begins from the beginning, and an app can say so. It is known before the app is
    /// built and is true for one start.
    ///
    /// It errs towards silence: an app that was out of front for a moment, returned and ended then says nothing, and
    /// neither does one that had begun from the beginning. A line that is missing is better than one that is false.
    #[must_use]
    pub fn last_start_did_not_leave(&self) -> bool {
        self.last_start_did_not_leave
    }

    /// Records it for [`Self::last_start_did_not_leave`]. A platform host calls it before the app is built.
    #[doc(hidden)]
    pub fn set_last_start_did_not_leave(&mut self, it_did_not: bool) {
        self.last_start_did_not_leave = it_did_not;
    }

    /// Delivers one opening of the app from the platform host. Unlike a lifecycle event a repeat
    /// is delivered again: the user did it twice. Returns `true` when a handler ran, so that the
    /// host flushes what it changed.
    pub fn dispatch_launch(&mut self, reason: LaunchReason) -> bool {
        self.launch = reason;
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        for (scope, handler) in &self.launch_handlers {
            let _scope = scope.as_ref().map(enter_scope);
            handler(&self.launch);
        }
        !self.launch_handlers.is_empty()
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
    /// flush so `.font_family(...)` resolves to it on every platform.
    pub fn register_font(&mut self, font: FontAsset) {
        self.font_generation += 1;
        self.layout_dirty = true;
        self.pending_structural_ops.push(MutationOp::RegisterFont {
            family: font.family,
            weight: font.weight,
            bytes: font.bytes,
        });
    }

    /// Counts the fonts registered so far: text measured before a font arrived is measured again.
    #[must_use]
    pub const fn font_generation(&self) -> u32 {
        self.font_generation
    }

    /// Sets the typeface of every text, button and input created after this call that does not name
    /// its own with [`NodeBuilder::font_family`]. Call it first thing in the app's builder.
    pub fn set_default_font(&mut self, family: impl Into<String>) {
        self.default_font = crate::text_traits::set(None, "font", &family.into());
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

    /// Returns a thread-safe callback that posts a UI-thread closure into this runtime's async
    /// inbox and wakes the main loop. Useful for OS callbacks (such as incoming deep links) whose
    /// payload is `Send` even when a store's full event type is not.
    #[must_use]
    pub fn ui_poster(&self) -> UiPoster {
        let reg = self.stores.borrow();
        let inbox = reg.inbox();
        let waker = reg.waker();
        Arc::new(move |job: Box<dyn FnOnce() + Send>| {
            if let Ok(mut queue) = inbox.lock() {
                queue.push(job);
            }
            if let Some(w) = &waker {
                w.wake();
            }
        })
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
    #[track_caller]
    pub fn create_signal<T: 'static>(&self, initial: T) -> Signal<T> {
        self.create_keyed_signal(None, initial)
    }

    /// Creates a signal keyed for hot reload under the nearest user-tagged ancestor of `scope`.
    #[cfg_attr(not(any(debug_assertions, feature = "devtools")), allow(unused_variables))]
    #[track_caller]
    fn create_keyed_signal<T: 'static>(&self, scope: Option<NodeId>, initial: T) -> Signal<T> {
        let signal = self.signals.create(initial);
        #[cfg(any(debug_assertions, feature = "devtools"))]
        self.hot.borrow_mut().track::<T>(scope, signal.id());
        signal
    }

    /// The hot-reload component key for signals created under `scope`: the nearest ancestor with
    /// a user tag (framework tags start with `scion:`) or a [`ROUTE_TAG`], or
    /// [`crate::hot::APP_COMPONENT`]. `None` when `scope` was removed (its signals belong to
    /// unmounted content).
    #[cfg(any(debug_assertions, feature = "devtools"))]
    fn hot_component(&self, scope: Option<NodeId>) -> Option<String> {
        let mut cur = scope;
        while let Some(id) = cur {
            let node = self.nodes.get(id)?;
            if let Some(tag) = node.tag.as_deref().filter(|t| !t.starts_with("scion:") || t.starts_with(ROUTE_TAG)) {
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
        // A secret does not travel: the code that comes next may show it somewhere else.
        let shown = |id| signals.value_any(id).filter(|_| !signals.is_secret(id));
        self.hot.borrow().snapshot(&|scope| self.hot_component(scope), |id, codec| codec.encode(shown(id)?))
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
        drop_requested();
        self.play_ends.clear();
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

    /// The viewport as the platform host last reported it. It differs from [`Self::viewport`] in
    /// `dark_mode` while the app keeps its own appearance ([`Self::set_appearance`]). A host compares
    /// with this one, and changes this one when it reports a part, such as the keyboard.
    #[must_use]
    pub const fn host_viewport(&self) -> Viewport {
        Viewport { dark_mode: self.system_is_dark, ..self.viewport }
    }

    /// Shows the app light or dark whatever the system does, or as the system does again. Call it
    /// first thing in the app's builder, with what the user chose; everything built after it sees the
    /// result in [`UiContext::viewport`].
    ///
    /// Writing `dark_mode` into [`Self::set_viewport`] instead looks the same at first. The next
    /// viewport the host reports, for a rotation or the keyboard, then undoes it.
    ///
    /// ```
    /// use scion_core::{Appearance, Runtime, Viewport};
    /// let mut rt = Runtime::with_viewport(Viewport { dark_mode: true, ..Viewport::default() });
    /// rt.set_appearance(Appearance::Light);
    /// assert!(!rt.viewport().dark_mode);
    /// // The host reports the keyboard, and that the system is still dark.
    /// rt.set_viewport(Viewport { dark_mode: true, keyboard_height: 300.0, ..rt.viewport() });
    /// assert!(!rt.viewport().dark_mode);
    /// assert_eq!(rt.viewport().keyboard_height, 300.0);
    /// ```
    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.appearance = appearance;
        self.set_viewport(self.host_viewport());
    }

    /// Whether the appearance or the text size switched since this tree was built, or the day or the region that it shows
    /// ([`crate::region`]). Its colors, the sizes computed from the text size, its dates and its amounts were chosen while it was
    /// built, so the host builds it again, over [`Self::successor`].
    #[must_use]
    pub fn needs_restyle(&self) -> bool {
        self.needs_restyle || (self.root.is_some() && crate::region::is_out_of_date(self.region_generation))
    }

    /// Says that a size this tree was built with is not right any more, so that [`Self::needs_restyle`] is `true`. For a host whose
    /// platform draws a bar higher or lower in the window as it is now.
    pub const fn restyle(&mut self) {
        self.needs_restyle = true;
    }

    /// Whether the app's builder runs because the appearance or the text size switched, over the state the
    /// app already has ([`Self::successor`]). What it would read from disk is older. [`Self::restore_state`] does
    /// nothing then; anything else that puts back what was saved asks this first.
    #[must_use]
    pub const fn is_restyling(&self) -> bool {
        self.takes_over
    }

    /// Updates the [`Viewport`] state (e.g., on OS rotation, keyboard frame change,
    /// Dynamic Type change, or dark mode switch), marks layout dirty, and marks every node dirty that
    /// depends on it: `FluidValue`, `AdaptiveStack`, `ResponsiveRule`, and a `.reactive(..)` closure
    /// that reads [`NodePatch::viewport`].
    pub fn set_viewport(&mut self, viewport: Viewport) {
        self.system_is_dark = viewport.dark_mode;
        let viewport = Viewport { dark_mode: self.appearance.is_dark(viewport.dark_mode), ..viewport };
        if self.viewport != viewport {
            let font_rescaled = self.viewport.font_scale != viewport.font_scale;
            let redensified = self.viewport.scale_factor != viewport.scale_factor;
            // The builder chose colors by the one and computes sizes from the other, and it ran once.
            self.needs_restyle |= self.root.is_some() && (font_rescaled || self.viewport.dark_mode != viewport.dark_mode);
            self.viewport = viewport;
            self.layout_dirty = true;
            let mut store = self.signals.borrow_mut();
            for (id, node) in self.nodes.iter() {
                if node.is_viewport_responsive() || (font_rescaled && node.is_text_bearing()) || redensified {
                    store.mark_node_dirty(id);
                }
            }
            for id in &self.viewport_readers {
                store.mark_node_dirty(*id);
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
        self.executor.spawn(None, None, Box::pin(future))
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
        let ones = ONE_SHOTS.with(|l| std::mem::take(&mut *l.borrow_mut()));
        for (delay_ms, scope, callback) in ones {
            if scope.as_ref().is_some_and(|scope| !scope.is_live()) {
                continue;
            }
            let id = self.schedule_after(delay_ms, callback);
            if let Some(scope) = scope {
                let hub = self.clock_hub.borrow();
                scope.own_timer(id, |timer| hub.clock.has_timer(timer));
            }
        }
    }

    fn install_requested_play_ends(&mut self) {
        self.play_ends.extend(PLAY_ENDS.with(|ends| std::mem::take(&mut *ends.borrow_mut())));
    }

    /// Runs what the app registered for the plays a host's engine reports as over (see
    /// [`MotionEngine::take_ended`](crate::MotionEngine::take_ended)). `true` when anything ran,
    /// so that the host flushes what it changed.
    pub fn end_plays(&mut self, ended: Vec<(PlayId, bool)>) -> bool {
        if ended.is_empty() {
            return false;
        }
        self.install_requested_play_ends();
        let mut ran = false;
        for (id, finished) in ended {
            if let Some(callback) = self.play_ends.remove(&id) {
                self.enter(|| callback(finished));
                ran = true;
            }
        }
        ran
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
        self.install_requested_frame_loops();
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
                drop(hub);
                self.install_requested_frame_loops();
                continue;
            }
            let cb_opt = self.clock_hub.borrow_mut().callbacks.remove(&id);
            if let Some(mut cb) = cb_opt {
                cb();
                if is_repeating && self.clock_hub.borrow().clock.has_timer(id) {
                    self.clock_hub.borrow_mut().callbacks.insert(id, cb);
                }
                self.install_requested_frame_loops();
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
        self.nodes.get(id).map(|node| &**node)
    }

    /// Returns an iterator over all `(NodeId, &UiNode)` entries in the arena.
    #[inline]
    pub fn nodes(&self) -> impl Iterator<Item = (NodeId, &UiNode)> {
        self.nodes.iter().map(|(id, node)| (id, &**node))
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
        self.is_new_pass = true;
    }

    /// Where a node was before the last layout pass that moved anything; `None` for one that pass left where it was.
    #[must_use]
    pub fn frame_before(&self, id: NodeId) -> Option<Frame> {
        self.frames_before.get(&id).copied()
    }

    /// Queues a native navigation or list-recycling [`MutationOp`] (such as `PushRoute`,
    /// `PopRoute`, `PresentSheet`, `DismissSheet`, or `UpdateListItem`) into the next frame diff.
    pub fn push_mutation_op(&mut self, op: MutationOp) {
        self.pending_structural_ops.push(op);
    }

    /// Emits a [`MutationOp::UpdateListItem`] recycling hint for a pooled `LazyList` slot.
    #[deprecated(note = "it recycles rows of `lazy_list`, which shows nothing; use `scion_ui::virtual_list`")]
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
        if std::mem::take(&mut self.is_new_pass) {
            self.frames_before.clear();
        }
        if let Some(before) = node.frame.replace(frame).filter(|_| changed) {
            self.frames_before.insert(id, before);
        }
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
            if was_mounted && !self.is_overlay(id) && self.mounted.contains_key(&parent_id) {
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

        // Asked while the way up is still there.
        let shown_in = self.shown_in(id);
        let was_overlay = if let Some(removed) = self.nodes.remove(id) {
            for handler_id in removed.event_handlers.values() {
                self.event_handlers.remove(handler_id);
                self.control_handlers.remove(handler_id);
            }
            removed.is_overlay
        } else {
            false
        };

        if was_overlay {
            self.overlays.retain(|overlay| *overlay != id);
        }
        self.signals.borrow_mut().remove_node(id);
        self.reactive_updaters.remove(&id);
        self.viewport_readers.remove(&id);
        self.text_bindings.remove(&id);
        self.native_view_hooks.remove(&id);
        self.lazy_item_builders.remove(&id);
        self.focus.remove(id);
        self.on_appear_hooks.remove(&id);
        for hook in self.dispose_hooks.remove(&id).unwrap_or_default() {
            self.enter(hook);
        }
        if let Some(keyed) = self.keyed.remove(&id) {
            for scope in keyed.scopes() {
                self.end_scope(&scope);
            }
        }
        if let Some(loader) = self.image_loader.as_mut() {
            loader.unmount(id);
        }

        if self.mounted.remove(&id).is_some() {
            if was_overlay {
                if let Some(parent) = shown_in.filter(|parent| self.mounted.contains_key(parent)) {
                    self.pending_structural_ops.push(MutationOp::DetachChild { parent, child: id });
                }
                self.pending_structural_ops
                    .push(MutationOp::DismissOverlay { id });
            }
            self.pending_structural_ops
                .push(MutationOp::DestroyView { id });
        }
    }

    /// The scope that what is created now belongs to.
    fn scope(&self) -> Option<Scope> {
        self.signals.borrow().scope()
    }

    /// Disposes what `scope` owns, once its nodes are gone.
    fn end_scope(&mut self, scope: &Scope) {
        // A child that is open went with its nodes. One that waits to be asked for again has none.
        for child in scope.remaining_children() {
            self.end_scope(&child);
        }
        let Ended { signals, stores, timers, kept } = scope.end();
        // First: what is dropped here may still write the signals of the child.
        self.enter(|| drop(kept));
        self.executor.cancel_ended();
        for timer in timers {
            self.cancel_timer(timer);
        }
        self.lifecycle_handlers.retain(|(scope, _)| scope.as_ref().is_none_or(Scope::is_live));
        self.launch_handlers.retain(|(scope, _)| scope.as_ref().is_none_or(Scope::is_live));
        // By store, not by scope: a screen may persist a store of the app.
        self.persisted_stores.get_mut().retain(|entry| !stores.contains(&entry.store));
        self.dispose_owned(&stores, &signals);
    }

    fn dispose_owned(&mut self, stores: &[StoreId], signals: &[SignalId]) {
        let states = self.stores.borrow_mut().dispose(stores, signals);
        drop(states);
        self.signals.dispose_ids(signals);
        #[cfg(any(debug_assertions, feature = "devtools"))]
        self.hot.borrow_mut().forget(signals);
    }

    /// Disposes what the hooks of `scope` made in the tree before this one and did not ask for again.
    fn dispose_leftovers(&mut self, scope: &Scope) {
        let (signals, stores) = scope.leftovers();
        self.dispose_owned(&stores, &signals);
    }

    /// Dispatches a native OS event (e.g., iOS `UIButton` tap or Android `EditText` change)
    /// into its registered Rust callback inside this runtime's reactive context.
    ///
    /// Returns `true` if `handler_id` was found and invoked. What a user does inside an
    /// [inert](NodeBuilder::inert) node is not delivered.
    pub fn dispatch_event(&mut self, handler_id: HandlerId, payload: EventPayload) -> bool {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        crate::devtools::frame::note_event(&payload);
        if self.event_handlers.get(&handler_id).is_some_and(|handler| self.is_ignored(handler)) {
            return false;
        }
        let Some(handler) = self.event_handlers.remove(&handler_id) else {
            return false;
        };
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        // The control already shows what the user chose. An app that keeps another value (a switch
        // it refuses to turn) differs from that, so the next flush puts the control back.
        if let EventPayload::Value(value) = payload
            && let Some(&id) = self.control_handlers.get(&handler_id)
            && let Some(control) = self.mounted.get_mut(&id).and_then(|snapshot| snapshot.control.as_mut())
        {
            control.value = value;
            self.signals.borrow_mut().mark_node_dirty(id);
        }
        (handler.run)(payload);
        self.event_handlers.insert(handler_id, handler);
        true
    }

    /// Tells the `.on_pan(..)` of the dragged view about a sample that also goes to the motion engine.
    /// `false` when the view has none. A drag the system took away ends without a velocity: nobody let
    /// go of it.
    pub fn dispatch_pan(&mut self, sample: &crate::motion::PanSample) -> bool {
        use crate::motion::PanPhase;
        let event = match sample.phase {
            PanPhase::Began => PanEvent::Began,
            PanPhase::Changed => PanEvent::Changed { dx: sample.tx, dy: sample.ty, vx: sample.vx, vy: sample.vy },
            PanPhase::Ended => PanEvent::Ended { vx: sample.vx, vy: sample.vy },
            PanPhase::Cancelled => PanEvent::Ended { vx: 0.0, vy: 0.0 },
        };
        self.send(sample.node, EventKind::Pan, EventPayload::Pan(event))
    }

    /// Whether `handler` answers to something a user did inside an inert node. What the platform
    /// reports by itself (focus lost, a scroll that settled, a page that loaded) still arrives.
    fn is_ignored(&self, handler: &Handler) -> bool {
        let acted = matches!(
            handler.event,
            EventKind::Tap
                | EventKind::LongPress
                | EventKind::Swipe
                | EventKind::Pan
                | EventKind::Submit
                | EventKind::ValueChanged
        );
        acted && std::iter::successors(self.nodes.get(handler.node), |node| self.nodes.get(node.parent?)).any(|node| node.inert)
    }

    /// Sends `payload` to what `id` has bound to `event`. `false` when that is nothing.
    fn send(&mut self, id: NodeId, event: EventKind, payload: EventPayload) -> bool {
        let handler = self.nodes.get(id).and_then(|node| node.event_handlers.get(&event)).copied();
        handler.is_some_and(|handler| self.dispatch_event(handler, payload))
    }

    /// Does what a finger's tap on `id` does: runs its `on_tap`, or turns a switch. `false` when the
    /// node takes no taps or is a disabled switch. For tests and agents; the hosts send their own
    /// events.
    ///
    /// ```
    /// use scion_core::Runtime;
    /// let mut rt = Runtime::new();
    /// let on = rt.create_signal(false);
    /// let wifi = rt.build(|cx| cx.switch(on).id());
    /// # rt.flush_mutations();
    /// assert!(rt.tap(wifi));
    /// assert!(rt.enter(|| on.get_untracked()));
    /// ```
    pub fn tap(&mut self, id: NodeId) -> bool {
        match self.nodes.get(id).and_then(|node| node.control) {
            Some(control) if !control.enabled => false,
            Some(control) if self.nodes[id].kind.component().binds == Some(Binding::Toggle) => {
                let turned = f32::from(u8::from(!control.is_on()));
                self.send(id, EventKind::ValueChanged, EventPayload::Value(turned))
            }
            _ => self.send(id, EventKind::Tap, EventPayload::Click),
        }
    }

    /// Replaces the text of the field `id`, or moves a slider to the number `text` says, as far as
    /// its range and steps let it. `false` when the node is neither, is a disabled slider, or
    /// `text` is not a number.
    ///
    /// A component such as a search bar is a box around its field, and its `test_id` is on the box: with one text field
    /// inside, that one is meant.
    pub fn enter_text(&mut self, id: NodeId, text: &str) -> bool {
        let id = self.only_field_in(id).unwrap_or(id);
        match self.nodes.get(id).and_then(|node| node.control) {
            Some(control) => {
                let value = text.trim().parse().ok().filter(|value: &f32| value.is_finite());
                value.filter(|_| control.enabled && self.nodes[id].kind.component().binds == Some(Binding::Number)).is_some_and(|value| {
                    self.send(id, EventKind::ValueChanged, EventPayload::Value(control.snap(value)))
                })
            }
            None => self.send(id, EventKind::TextChanged, EventPayload::Text(text.to_owned())),
        }
    }

    /// The text field inside the container `id`, if there is exactly one.
    fn only_field_in(&self, id: NodeId) -> Option<NodeId> {
        let (mut left, mut found) = (self.nodes.get(id)?.children.clone(), None);
        while let Some(at) = left.pop() {
            let Some(node) = self.nodes.get(at) else { continue };
            if matches!(node.kind, WidgetKind::TextInput | WidgetKind::RichTextInput) && found.replace(at).is_some() {
                return None;
            }
            left.extend(&node.children);
        }
        found
    }

    /// Invokes all `.with_native_view(|view| ...)` post-mount escape hatch callbacks registered
    /// on `id`, passing the platform's opaque view handle: `Retained<UIView>` on iOS, and
    /// `Global<JObject<'static>>` on Android -- a global reference, because the hook may outlive
    /// the JNI call that mounted the view. Returns the number of hooks invoked.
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
        self.install_requested_play_ends();
        let _sig_guard = enter_store(&self.signals);
        let _store_guard = enter_store_registry(&self.stores);
        self.settle_root();
        // Woken `async` tasks run first, so what they write lands in this flush.
        let spawned = self.signals.borrow_mut().take_spawned();
        for (scope, future) in spawned {
            if scope.as_ref().is_none_or(Scope::is_live) {
                self.executor.spawn(None, scope, future);
            }
        }
        let main = self.stores.borrow().waker();
        let signals = Rc::clone(&self.signals);
        self.executor.poll_ready(main, || signals.borrow().is_forgotten);
        self.install_requested_frame_loops();
        // Focus requests wait for the mounts below: a host cannot focus a view it has not created.
        let is_focus = |op: &MutationOp| matches!(op, MutationOp::SetFocus { .. });
        let mut ops = std::mem::take(&mut self.pending_structural_ops);
        let mut focus_ops = Vec::new();
        if ops.iter().any(is_focus) {
            (focus_ops, ops) = ops.into_iter().partition(is_focus);
        }
        let focus_asked = !focus_ops.is_empty();

        // 1. Mount any newly created nodes in top-down tree order (parents before children).
        let mount_order = self.collect_unmounted_in_tree_order();
        let mut next_places = NodeMap::default();
        for id in mount_order {
            self.emit_mount_ops(id, &mut ops, &mut next_places);
        }
        ops.extend(focus_ops);

        // 1b. After an adopted rebuild, diff every visible node against what is mounted; hidden
        // subtrees (inactive tabs, closed sheets) wait until they are shown.
        let switch_frame = std::mem::take(&mut self.full_diff_pending);
        if switch_frame && let Some(root) = self.root {
            self.diff_subtree(root, &mut ops);
        }
        if switch_frame {
            self.run_on_appear_hooks();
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
                // What a keyed container took out or moved.
                ops.append(&mut self.pending_structural_ops);
                self.emit_diff_ops(id, &mut ops);
                if !self.deferred_diff.is_empty()
                    && self.nodes.get(id).is_some_and(|n| !n.visibility.hidden)
                    && self.deferred_diff.remove(&id)
                {
                    self.diff_subtree(id, &mut ops);
                }
            }
            if std::mem::take(&mut self.children_added) {
                for id in self.collect_unmounted_in_tree_order() {
                    self.emit_mount_ops(id, &mut ops, &mut next_places);
                }
            }
        }

        if !ops.is_empty() {
            self.follow_their_screens(&mut ops);
        }

        // 3. Recompute synthesized labels for any mounted `A11yTree::Group` whose descendants
        // changed text, visibility, accessibility metadata, or children during this flush.
        if !ops.is_empty() {
            self.refresh_affected_a11y_groups(&mut ops);
        }

        // Focus asked for in the same frame is newer than the request to put the keyboard away.
        if self.signals.borrow_mut().take_blur_request() && !focus_asked {
            ops.push(MutationOp::SetFocus { id: self.focus.blur() });
        }
        // Last, so a screen reader starts reading the screen as this frame leaves it.
        let announced = self.signals.borrow_mut().take_screen_announcement();
        if let Some(id) = announced
            && self.nodes.contains_key(id)
        {
            ops.push(MutationOp::AnnounceScreen { id });
        }
        self.install_requested_frame_loops();
        self.install_requested_play_ends();
        ops
    }

    /// Returns the spoken accessibility label for `id`: explicit `.a11y_label(..)` first, or for
    /// [`A11yTree::Group`] containers without one, the joined visible non-hidden descendant text.
    #[must_use]
    pub fn effective_a11y_label(&self, id: NodeId) -> Option<String> {
        let node = self.nodes.get(id)?;
        if node.a11y_tree == A11yTree::Hidden {
            return None;
        }
        if node.a11y_label.is_some() {
            return node.a11y_label.clone();
        }
        if node.a11y_tree != A11yTree::Group {
            return None;
        }
        let mut parts = Vec::new();
        self.collect_group_labels(id, &mut parts);
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(", "))
        }
    }

    fn collect_group_labels(&self, parent: NodeId, out: &mut Vec<String>) {
        let Some(node) = self.nodes.get(parent) else {
            return;
        };
        for &child_id in &node.children {
            let Some(child) = self.nodes.get(child_id) else {
                continue;
            };
            if child.a11y_tree == A11yTree::Hidden || child.resolved_visibility(&self.viewport).hidden {
                continue;
            }
            if let Some(ref label) = child.a11y_label {
                let trimmed = label.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                    continue;
                }
            }
            if matches!(child.kind, WidgetKind::Text | WidgetKind::Button)
                && let Some(ref text) = child.text
            {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                    continue;
                }
            }
            self.collect_group_labels(child_id, out);
        }
    }

    /// Returns `true` if `id` or any ancestor is marked [`A11yTree::Hidden`].
    #[must_use]
    pub fn is_a11y_hidden(&self, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(nid) = cur {
            let Some(node) = self.nodes.get(nid) else {
                break;
            };
            if node.a11y_tree == A11yTree::Hidden {
                return true;
            }
            cur = node.parent;
        }
        false
    }

    /// Returns `true` if any strict ancestor of `id` is marked [`A11yTree::Group`].
    #[must_use]
    pub fn is_inside_a11y_group(&self, id: NodeId) -> bool {
        let mut cur = self.nodes.get(id).and_then(|n| n.parent);
        while let Some(nid) = cur {
            let Some(node) = self.nodes.get(nid) else {
                break;
            };
            if node.a11y_tree == A11yTree::Group {
                return true;
            }
            cur = node.parent;
        }
        false
    }

    /// The semantics `id` exposes, including synthesized labels for [`A11yTree::Group`] nodes.
    #[must_use]
    pub fn node_semantics(&self, id: NodeId) -> SemanticsNode {
        let Some(node) = self.nodes.get(id) else {
            return SemanticsNode::default();
        };
        let mut sem = node.semantics();
        if sem.label.is_none() {
            sem.label = self.effective_a11y_label(id);
        }
        sem
    }

    fn refresh_affected_a11y_groups(&mut self, ops: &mut Vec<MutationOp>) {
        let mut groups: Vec<NodeId> = Vec::new();
        for op in ops.iter() {
            let candidate = match op {
                MutationOp::SetText { id, .. }
                | MutationOp::SetVisibility { id, .. }
                | MutationOp::SetAccessibility { id, .. }
                | MutationOp::SetA11yTree { id, .. } => Some(*id),
                MutationOp::AttachChild { parent, .. }
                | MutationOp::DetachChild { parent, .. } => Some(*parent),
                _ => None,
            };
            let Some(mut cur) = candidate else {
                continue;
            };
            // Include `cur` itself when it is the parent of an attach/detach, plus all ancestors.
            let include_self = matches!(
                op,
                MutationOp::AttachChild { .. } | MutationOp::DetachChild { .. }
            );
            if !include_self {
                let Some(parent) = self.nodes.get(cur).and_then(|n| n.parent) else {
                    continue;
                };
                cur = parent;
            }
            let mut cursor = Some(cur);
            while let Some(nid) = cursor {
                let Some(node) = self.nodes.get(nid) else {
                    break;
                };
                if node.a11y_tree == A11yTree::Group
                    && node.a11y_label.is_none()
                    && self.mounted.contains_key(&nid)
                    && !groups.contains(&nid)
                {
                    groups.push(nid);
                }
                cursor = node.parent;
            }
        }
        for gid in groups {
            let eff = self.effective_a11y_label(gid);
            let Some(node) = self.nodes.get(gid) else {
                continue;
            };
            let role = node.a11y_role;
            let hint = node.a11y_hint.clone();
            let disabled = node.a11y_disabled;
            let test_id = node.test_id.clone();
            if let Some(snapshot) = self.mounted.get_mut(&gid)
                && snapshot.a11y_label != eff
            {
                ops.push(MutationOp::SetAccessibility {
                    id: gid,
                    label: eff.clone(),
                    role,
                    hint,
                    disabled,
                    test_id,
                });
                snapshot.a11y_label = eff;
            }
        }
    }

    /// Runs the `on_appear` hooks of an adopted tree, parents first. Its views are already mounted,
    /// so `emit_mount_ops` never runs them.
    fn run_on_appear_hooks(&mut self) {
        if self.on_appear_hooks.is_empty() {
            return;
        }
        let detached: BTreeSet<NodeId> = self
            .nodes
            .iter()
            .filter(|(id, node)| node.parent.is_none() && Some(*id) != self.root)
            .map(|(id, _)| id)
            .collect();
        let mut stack: Vec<NodeId> = detached.into_iter().rev().chain(self.root).collect();
        while let Some(id) = stack.pop() {
            if let Some(node) = self.nodes.get(id) {
                stack.extend(node.children.iter().rev().copied());
            }
            if let Some(hook) = self.on_appear_hooks.remove(&id) {
                hook();
            }
        }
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

    /// `next_places` says for a parent which of its children is mounted next, if they come in their order as they nearly
    /// always do. To look each one up among its siblings would be to walk all of them for each.
    fn emit_mount_ops(&mut self, id: NodeId, ops: &mut Vec<MutationOp>, next_places: &mut NodeMap<overlays::Place>) {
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

        if let Some((parent, index)) = self.native_place(id, next_places) {
            ops.push(MutationOp::AttachChild { parent, child: id, index });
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
            if let Some(ref text) = node.placeholder {
                ops.push(MutationOp::SetPlaceholder { id, text: text.clone() });
            }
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

        if let Some(control) = node.control {
            ops.push(MutationOp::SetControl { id, control });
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

        let eff_a11y_label = self.effective_a11y_label(id);
        if eff_a11y_label.is_some()
            || node.a11y_role != A11yRole::None
            || node.a11y_hint.is_some()
            || node.a11y_disabled
            || node.test_id.is_some()
        {
            ops.push(MutationOp::SetAccessibility {
                id,
                label: eff_a11y_label.clone(),
                role: node.a11y_role,
                hint: node.a11y_hint.clone(),
                disabled: node.a11y_disabled,
                test_id: node.test_id.clone(),
            });
        }

        if node.a11y_state != A11yState::default() {
            ops.push(MutationOp::SetA11yState { id, state: node.a11y_state.clone() });
        }

        if node.a11y_tree != A11yTree::Auto {
            ops.push(MutationOp::SetA11yTree { id, tree: node.a11y_tree });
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

        if let Some(surface) = &node.surface {
            ops.push(MutationOp::SetSurface { id, surface: surface.clone() });
        }

        let resolved_visibility = self.shown_visibility(&node);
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
            Box::new(MountedSnapshot {
                text: node.text,
                image: node.image,
                placeholder_color: node.placeholder_color,
                a11y_label: eff_a11y_label,
                a11y_role: node.a11y_role,
                a11y_hint: node.a11y_hint,
                a11y_disabled: node.a11y_disabled,
                a11y_state: node.a11y_state,
                a11y_tree: node.a11y_tree,
                test_id: node.test_id,
                web_view: node.web_view,
                platform_params: node.platform_params,
                lazy_template,
                text_style: resolved_text_style,
                scales: (self.viewport.font_scale, self.viewport.scale_factor),
                background: node.background,
                surface: node.surface,
                visibility: resolved_visibility,
                frame: node.frame,
                content_size: node.content_size,
                event_handlers: node.event_handlers,
                refreshing: node.refreshing,
                return_key_type: node.return_key_type,
                transform: node.transform,
                progress: node.progress,
                control: node.control,
            }),
        );

        if let Some(hook) = self.on_appear_hooks.remove(&id) {
            hook();
        }
    }

    fn re_evaluate_reactive_node(&mut self, id: NodeId) {
        let updater = self.reactive_updaters.remove(&id);
        let keyed = self.keyed.remove(&id);
        if updater.is_none() && keyed.is_none() {
            return;
        }

        self.signals.borrow_mut().clear_node_subscriptions(id);
        if let Some(updater) = updater {
            let (layout_changed, reads_viewport) = {
                let _tracking = self.signals.push_tracking(id);
                if let Some(node) = self.nodes.get_mut(id) {
                    let mut patch = NodePatch::new(node, self.viewport);
                    updater(&mut patch);
                    (patch.layout_changed(), patch.reads_viewport())
                } else {
                    (false, false)
                }
            };
            if reads_viewport {
                self.viewport_readers.insert(id);
            } else {
                self.viewport_readers.remove(&id);
            }
            if layout_changed {
                self.layout_dirty = true;
            }
            self.reactive_updaters.insert(id, updater);
            self.note_secret(id);
        }
        if let Some(mut keyed) = keyed {
            keyed.sync(self, id);
            self.keyed.insert(id, keyed);
        }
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
        // A native field keeps what was typed for its undo, and a scroller where it was.
        if old.signals.borrow().is_forgotten {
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
                // Sent only when the view mounts.
                || n.placeholder != o.placeholder
                || n.platform_gestures != o.platform_gestures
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
                && n.min_lines == o.min_lines
                && n.background.border_width == o.background.border_width;
        }
        self.mounted = old.mounted.clone();
        self.focus.adopt(&old.focus);
        let frames: Vec<(NodeId, Option<Frame>, Option<Size>)> = old
            .nodes
            .iter()
            .map(|(id, o)| (id, o.frame, o.content_size))
            .collect();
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
        if !self.mounted.contains_key(&id) {
            return;
        }
        let eff_a11y_label = self.effective_a11y_label(id);
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let resolved_visibility = self.shown_visibility(node);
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

        if node.placeholder_color != snapshot.placeholder_color {
            if let Some(color) = node.placeholder_color {
                ops.push(MutationOp::SetImagePlaceholder { id, color_rgba: color.to_u32() });
            }
            snapshot.placeholder_color = node.placeholder_color;
        }

        if eff_a11y_label != snapshot.a11y_label
            || node.a11y_role != snapshot.a11y_role
            || node.a11y_hint != snapshot.a11y_hint
            || node.a11y_disabled != snapshot.a11y_disabled
            || node.test_id != snapshot.test_id
        {
            ops.push(MutationOp::SetAccessibility {
                id,
                label: eff_a11y_label.clone(),
                role: node.a11y_role,
                hint: node.a11y_hint.clone(),
                disabled: node.a11y_disabled,
                test_id: node.test_id.clone(),
            });
            snapshot.test_id = node.test_id.clone();
            snapshot.a11y_label = eff_a11y_label;
            snapshot.a11y_role = node.a11y_role;
            snapshot.a11y_hint = node.a11y_hint.clone();
            snapshot.a11y_disabled = node.a11y_disabled;
        }

        if node.a11y_state != snapshot.a11y_state {
            ops.push(MutationOp::SetA11yState { id, state: node.a11y_state.clone() });
            snapshot.a11y_state.clone_from(&node.a11y_state);
        }

        if node.a11y_tree != snapshot.a11y_tree {
            ops.push(MutationOp::SetA11yTree { id, tree: node.a11y_tree });
            snapshot.a11y_tree = node.a11y_tree;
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

        // The platform multiplies sizes by these scales when it applies an op, so a new scale needs
        // the op again. `scion-layout` does the same for frames.
        let scales = (self.viewport.font_scale, self.viewport.scale_factor);
        let redensified = snapshot.scales.1 != scales.1;

        if redensified || node.transform != snapshot.transform {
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

        if node.control != snapshot.control {
            if let Some(control) = node.control {
                ops.push(MutationOp::SetControl { id, control });
            }
            snapshot.control = node.control;
        }

        let resolved_text_style = node.resolved_text_style(&self.viewport);
        // As at mount: a node with nothing of its own is left with the native look.
        let has_text_style = node.is_text_bearing() || resolved_text_style != ResolvedTextStyle::default();
        if (snapshot.scales != scales && has_text_style) || resolved_text_style != snapshot.text_style {
            ops.push(MutationOp::SetTextStyle {
                id,
                font_size: resolved_text_style.font_size,
                weight: resolved_text_style.weight,
                color_rgba: resolved_text_style.color_rgba,
                font_family: resolved_text_style.font_family.clone(),
            });
            snapshot.text_style = resolved_text_style;
        }

        if (redensified && node.background != BackgroundStyle::default()) || node.background != snapshot.background {
            ops.push(MutationOp::SetBackground {
                id,
                color_rgba: node.background.color_rgba,
                corner_radius: node.background.corner_radius,
                border_width: node.background.border_width,
                border_rgba: node.background.border_rgba,
            });
            snapshot.background = node.background;
        }

        if (redensified && node.surface.is_some()) || node.surface != snapshot.surface {
            ops.push(MutationOp::SetSurface { id, surface: node.surface.clone().unwrap_or_default() });
            snapshot.surface.clone_from(&node.surface);
        }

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

        snapshot.scales = scales;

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
            .insert_with_key(|id| Box::new(UiNode::new(id, kind, parent)));
        if self.default_font.is_some()
            && matches!(kind, WidgetKind::Text | WidgetKind::Button | WidgetKind::TextInput | WidgetKind::RichTextInput)
            && let Some(node) = self.nodes.get_mut(id)
        {
            node.text_style.font_family.clone_from(&self.default_font);
        }
        if let Some(parent_id) = parent {
            if let Some(parent_node) = self.nodes.get_mut(parent_id) {
                parent_node.children.push(id);
            }
        } else if self.root.is_none() {
            self.root = Some(id);
        }
        if matches!(kind, WidgetKind::ScrollView | WidgetKind::LazyList) {
            let was_at = self.signals.borrow().hook_scope().own_scroller(id);
            self.scroll_backs.extend(was_at.map(|(x, y)| (id, x, y)));
        }
        self.layout_dirty = true;
        id
    }

    fn alloc_handler_id(&mut self) -> HandlerId {
        self.next_handler_id += 1;
        self.next_handler_id
    }
}

/// Where `id` is among `children`: at `next`, or somewhere else.
fn place_among(children: &[NodeId], id: NodeId, next: usize) -> usize {
    if children.get(next) == Some(&id) {
        return next;
    }
    children.iter().position(|child| *child == id).unwrap_or(0)
}

type FrameLoop = Box<dyn FnMut(u64) -> bool>;
type PlayEnd = Box<dyn FnOnce(bool)>;

/// Nodes restyled per frame from the off-screen backlog of a reconciled rebuild.
pub const RESTYLE_NODES_PER_FRAME: usize = 48;

/// Thread-safe callback that posts a UI-thread closure into a [`Runtime`]'s async inbox.
pub type UiPoster = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

type OneShot = (u64, Option<Scope>, Box<dyn FnMut()>);

thread_local! {
    static FRAME_LOOPS: RefCell<Vec<FrameLoop>> = const { RefCell::new(Vec::new()) };
    static ONE_SHOTS: RefCell<Vec<OneShot>> = const { RefCell::new(Vec::new()) };
    static PLAY_ENDS: RefCell<Vec<(PlayId, PlayEnd)>> = const { RefCell::new(Vec::new()) };
}

/// Drops what was asked for on this thread and not installed yet. It belongs to the thread and not to a runtime, so the
/// next one would run it.
pub(crate) fn drop_requested() {
    let loops = FRAME_LOOPS.with(RefCell::take);
    let ones = ONE_SHOTS.with(RefCell::take);
    let ends = PLAY_ENDS.with(RefCell::take);
    // Outside of the borrows: what one holds may ask for another when it goes.
    drop((loops, ones, ends));
}

/// Schedules a one-shot callback on the [`VirtualClock`] after `delay_ms` from anywhere on the UI
/// thread (an event handler, a reactive patch, or a screen transition). Installed on the next
/// flush; does zero per-frame work while waiting, and is cancelled if the [`UiContext::keyed`]
/// child that started it ends first.
pub fn after_ms(delay_ms: u64, callback: impl FnOnce() + 'static) {
    if is_forgotten() {
        return;
    }
    let scope = active_scope();
    let owner = scope.clone();
    let mut callback = Some(callback);
    let run = move || {
        if let Some(cb) = callback.take() {
            let _scope = scope.as_ref().map(enter_scope);
            cb();
        }
    };
    ONE_SHOTS.with(|l| l.borrow_mut().push((delay_ms, owner, Box::new(run))));
}

/// Runs `callback` once the play `id` is over, with whether it ran to its end. Call it from
/// anywhere on the UI thread before the play starts. A rebuild of the screen drops it, and so does
/// the end of the [`UiContext::keyed`] child that asked.
pub fn on_play_end(id: PlayId, callback: impl FnOnce(bool) + 'static) {
    if is_forgotten() {
        return;
    }
    let scope = active_scope();
    let run = move |finished| {
        if scope.as_ref().is_some_and(|scope| !scope.is_live()) {
            return;
        }
        let _scope = scope.as_ref().map(enter_scope);
        callback(finished);
    };
    PLAY_ENDS.with(|ends| ends.borrow_mut().push((id, Box::new(run))));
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
///
/// A loop started from inside a [`UiContext::keyed`] child, such as a routed screen, ends with it.
pub fn frame_loop(mut callback: impl FnMut(u64) -> bool + 'static) {
    if is_forgotten() {
        return;
    }
    let scope = active_scope();
    let run = move |now| {
        if scope.as_ref().is_some_and(|scope| !scope.is_live()) {
            return false;
        }
        let _scope = scope.as_ref().map(enter_scope);
        callback(now)
    };
    FRAME_LOOPS.with(|l| l.borrow_mut().push(Box::new(run)));
}

/// Tag on the hidden nodes backing [`UiContext::use_derived`] and [`UiContext::use_effect`].
pub const HOOK_TAG: &str = "scion:hook";

/// Start of the tag on the container of a routed screen; the route's id follows. A screen that is
/// shown again is where it was left: the iOS mounter puts the scroll views of any other revealed
/// subtree back to the top, but not of these. Hot reload keys the state of each screen by it.
pub const ROUTE_TAG: &str = "scion:route:";

/// Scoped UI builder context used inside [`Runtime::build`] and container closures.
///
/// All builder methods return a concrete [`NodeBuilder<'_>`] — zero nested generic widget types.
pub struct UiContext<'a> {
    runtime: &'a mut Runtime,
    current_parent: Option<NodeId>,
}

impl<'a> UiContext<'a> {
    pub(crate) fn runtime(&self) -> &Runtime {
        self.runtime
    }

    /// The [`Viewport`] while this is built. It is read once: a size or padding computed from it stays
    /// when the window changes. What has to follow the keyboard or a rotation reads
    /// [`NodePatch::viewport`] in a `.reactive(..)` closure, or uses `.on_compact(..)` and the fluid
    /// values. The text size and light and dark need neither: the tree is built again when they switch
    /// ([`Runtime::successor`]).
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
    #[track_caller]
    pub fn create_signal<T: 'static>(&self, initial: T) -> Signal<T> {
        self.runtime.create_keyed_signal(self.current_parent, initial)
    }

    /// [`Self::create_signal`] for what a component of the framework keeps for itself, such as the rows that a list shows at
    /// the moment. It is the same signal when the app is built again for the dark, and nobody would miss it: where a
    /// line makes another number of them by then, each starts again, and the screen keeps what was typed on it.
    ///
    /// Not for what a control is bound to, and not for an app: there, what was written may belong to something else now.
    #[doc(hidden)]
    #[track_caller]
    pub fn component_state<T: 'static>(&self, initial: T) -> Signal<T> {
        let signal = self.create_signal(initial);
        self.runtime.signals.borrow_mut().of_component(signal.id());
        signal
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
    #[track_caller]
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
    #[track_caller]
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
        let (owner, scope) = (self.current_parent, self.runtime.scope());
        let id = self.runtime.executor.spawn(owner, scope, Box::pin(future));
        // A keyed child is built in a flush that has already started its tasks, so ask for another one.
        crate::store::wake_main();
        id
    }

    /// Keeps `value` until the enclosing container is removed, or the [`Self::keyed`] child it is
    /// called in, and drops it then. Give it the subscriptions a screen makes with the device
    /// (`sdk::network::on_change`, `sdk::location::watch_position`), which last until they are
    /// dropped, so that they end with the screen.
    ///
    /// ```
    /// use std::rc::Rc;
    /// use scion_core::{ContainerKind, Runtime};
    /// let mut rt = Runtime::new();
    /// let subscription = Rc::new(());
    /// let held = Rc::downgrade(&subscription);
    /// let open = rt.build(|cx| {
    ///     let open = cx.use_state(vec![subscription]);
    ///     cx.keyed(ContainerKind::VStack, move || open.with(|o| (0..o.len()).collect()), move |cx, _: &usize| {
    ///         cx.own(open.with(|o| Rc::clone(&o[0])));
    ///         cx.text("screen")
    ///     });
    ///     open
    /// });
    /// open.set(Vec::new());
    /// rt.flush_mutations();
    /// assert!(held.upgrade().is_none());
    /// ```
    pub fn own(&mut self, value: impl std::any::Any) {
        let value: Box<dyn std::any::Any> = Box::new(value);
        match (self.current_parent, self.runtime.scope()) {
            // Directly in a keyed child: the container is not the child's and outlives it.
            (parent, Some(scope)) if parent == scope.container() => scope.keep(value),
            (Some(parent), _) => {
                self.runtime.dispose_hooks.entry(parent).or_default().push(Box::new(move || drop(value)));
            }
            (None, _) => self.runtime.owned.push(value),
        }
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
    #[track_caller]
    pub fn use_state<T: 'static>(&mut self, initial: T) -> Signal<T> {
        self.runtime.create_keyed_signal(self.current_parent, initial)
    }

    /// Returns a thread-safe callback that posts work onto this runtime's UI-thread inbox and
    /// wakes the main loop (see [`Runtime::ui_poster`]).
    #[must_use]
    pub fn ui_poster(&self) -> UiPoster {
        self.runtime.ui_poster()
    }

    /// Has `signal` come back with the screen after the system ended the app in the background. Everything that a
    /// control of the framework is bound to does so by itself: fields, switches, choices, open sheets. Use this
    /// for what the user chose in another way, above all when something that comes back depends on it: a sheet
    /// about item 7 needs to know the 7.
    ///
    /// It has the saved value when this returns, so call it right after the hook that made the signal, before
    /// anything is computed from it. The same goes for what [`Self::dynamic`] and [`Self::keyed`] are keyed on: what
    /// is under a key is found under the same key. Not for secrets, and not for what the app can load or compute.
    ///
    /// ```
    /// use scion_core::Runtime;
    /// let app = |rt: &mut Runtime| rt.build(|cx| {
    ///     let editing = cx.use_state(None::<u32>);
    ///     cx.restores(editing);
    ///     cx.reactive_text(move || format!("{:?}", editing.get()));
    ///     editing
    /// });
    /// let mut rt = Runtime::new();
    /// let editing = app(&mut rt);
    /// rt.flush_mutations();
    /// editing.set(Some(7));
    /// let saved = rt.snapshot_state(|_| None); // the host does this as the app leaves the screen
    /// drop(rt);
    ///
    /// let mut rt = Runtime::new(); // a new process
    /// rt.restore_state(&saved);
    /// let editing = app(&mut rt);
    /// rt.flush_mutations();
    /// assert_eq!(editing.get_untracked(), Some(7));
    /// ```
    pub fn restores<T: Restore>(&self, signal: Signal<T>) {
        self.restores_as(signal, T::save, T::restore);
    }

    /// [`Self::restores`] for a type without a text of its own. `read` answers `None` for a text it cannot read.
    pub fn restores_as<T: 'static>(
        &self,
        signal: Signal<T>,
        save: impl Fn(&T) -> String + 'static,
        read: impl FnOnce(&str) -> Option<T>,
    ) {
        self.keep(signal, save, read, Way::Needed);
    }

    fn keep<T: 'static>(
        &self,
        signal: Signal<T>,
        save: impl Fn(&T) -> String + 'static,
        read: impl FnOnce(&str) -> Option<T>,
        way: Way,
    ) {
        let mut signals = self.runtime.signals.borrow_mut();
        if self.runtime.is_in_private(self.current_parent) {
            signals.hide(signal.id());
            return;
        }
        // For a box that is marked private once what is in it is built.
        if let Some(parent) = self.current_parent {
            signals.bound(parent, signal.id());
        }
        let replaced = signals.keep(signal, save, read, way);
        drop(signals);
        // Outside the borrow: a value may hold what writes a signal when it goes.
        drop(replaced);
    }

    /// [`Self::restores`] for what a component keeps for itself and nobody would miss, such as the month a calendar was
    /// turned to. When it does not fit, or the component is there more than once, it is left out and the screen comes
    /// back all the same.
    #[doc(hidden)]
    pub fn restores_if_it_fits<T: Restore>(&self, signal: Signal<T>) {
        self.keep(signal, T::save, T::restore, Way::Light);
    }

    /// [`Self::restores`] for a text in which somebody types a number or an amount that the app reads with
    /// [`region`](crate::region::region). The same text is another number elsewhere: `1.800` is almost two in Boston and a
    /// thousand eight hundred in Vienna. When the region changes the text gets the signs of the new one, so the number stays
    /// what it was, and a field that was filled with [`plain_amount`](crate::region::Region::plain_amount) is not another one.
    ///
    /// Call it right after the hook, before a control is bound to the signal. A field of `scion-ui` with a rule for numbers does
    /// it by itself.
    ///
    /// ```
    /// use scion_core::region::{Region, region, set_region};
    /// use scion_core::Runtime;
    /// let app = |rt: &mut Runtime| {
    ///     rt.build(|cx| {
    ///         let weight = cx.use_state(String::new());
    ///         cx.restores_number(weight);
    ///         cx.text_input(weight);
    ///         weight
    ///     })
    /// };
    /// let mut rt = Runtime::new();
    /// let weight = app(&mut rt);
    /// weight.set("1.800".into());
    /// assert_eq!(region().read_number(&weight.get_untracked()), Some(1.8));
    ///
    /// set_region(Region { decimal: ',', grouping: Some('.'), ..Region::default() });
    /// let mut next = rt.successor();
    /// app(&mut next);
    /// assert_eq!(weight.get_untracked(), "1,800");
    /// assert_eq!(region().read_number(&weight.get_untracked()), Some(1.8));
    /// ```
    pub fn restores_number(&self, signal: Signal<String>) {
        // The tree that is left writes it, and the next one reads it, each with the region it was built in.
        let here = crate::region::region();
        self.restores_as(signal, move |typed| here.without_signs(typed), move |kept| Some(here.with_signs(kept)));
    }

    /// [`Self::restores`] for a signal that starts from a suggestion which moves by itself, such as the date of today or
    /// the next free hour. What somebody chose comes back though the suggestion is another one by then, also when it was
    /// the suggestion of that day; when nobody chose anything, today's suggestion stands. To choose is to write the
    /// signal, whoever does it.
    ///
    /// Not for a field that shows a stored record: that one is only right over the same record.
    pub fn restores_over<T: Restore>(&self, signal: Signal<T>) {
        self.keep(signal, T::save, T::restore, Way::OverSuggestion);
    }

    /// Has the screen start afresh when `signal` came back with something that `is_right` does not allow: a control knows
    /// its range, and eight seats may be five by now. Call it after the signal was bound.
    pub fn allows<T: 'static>(&self, signal: Signal<T>, is_right: impl FnOnce(&T) -> bool) {
        self.runtime.signals.borrow_mut().allow(signal, is_right);
    }

    /// Keeps `signal` out of what comes back with the screen, also when a control is bound to it. For what the app stores
    /// itself, such as a setting that is written when its switch is turned: another device or a background task may have
    /// changed it since, and what is stored is right. Call it right after the hook that made the signal.
    pub fn never_restores<T: 'static>(&self, signal: Signal<T>) {
        self.runtime.signals.borrow_mut().never_write(signal.id());
    }

    /// Whether this screen was left with something that did not come back, for the app to say so: a value it starts
    /// from is another one now, or it was too much to keep. A screen comes back whole or not at all, so this one is as
    /// new. Ask it while the screen is built.
    #[must_use]
    pub fn started_afresh(&self) -> bool {
        self.runtime.signals.borrow().hook_scope().started_afresh()
    }

    /// Makes the [`Self::keyed`] child that is being built a screen, first thing in its builder: it comes back whole or
    /// not at all. What it kept is found by `name`, so the name belongs to the child and not to its place. It is
    /// written down only while `is_written` says so.
    #[doc(hidden)]
    pub fn restore_screen(&self, name: String, is_written: impl Fn() -> bool + 'static) {
        if let Some(scope) = self.runtime.scope() {
            scope.set_screen(Rc::new(is_written));
            // It held something: on lines of another build of the app, or among more than there was room for.
            if self.runtime.signals.borrow().root_scope().take_lost(&name) {
                scope.say_afresh();
            }
            scope.set_name(name);
        }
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
        let (derived, unused) = self.runtime.signals.hook(HookKind::Derived, compute());
        if let Some(value) = unused {
            derived.set_if_changed(value);
        }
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
    ///
    /// Its first run is no change. It does not write over what the user had put into a field and what came back with the
    /// screen: an effect that clears the city when another country is chosen leaves both when the app is opened again.
    pub fn use_effect(&mut self, effect: impl Fn() + 'static) {
        self.runtime.signals.borrow_mut().is_first_run = true;
        self.hook_node(effect);
        self.runtime.signals.borrow_mut().is_first_run = false;
    }

    /// A hidden, layout-free node ([`HOOK_TAG`]) whose reactive closure is `run`, so hooks reuse
    /// the node dependency tracking and are disposed with their parent's subtree.
    fn hook_node(&mut self, run: impl Fn() + 'static) {
        let id = match self.current_parent {
            Some(parent) => self.runtime.alloc_node(WidgetKind::View, Some(parent)),
            // Top-level hook: keep it detached so it never becomes the root.
            None => {
                self.runtime.layout_dirty = true;
                self.runtime.nodes.insert_with_key(|id| Box::new(UiNode::new(id, WidgetKind::View, None)))
            }
        };
        NodeBuilder { runtime: self.runtime, id }
            .tag(HOOK_TAG)
            .hidden(true)
            .reactive(move |_| run());
    }

    /// Creates and registers a new debug-inspectable BLoC [`Store<B>`] inside the runtime.
    #[track_caller]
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

    /// Creates an overlapping stack (`WidgetKind::View` + `ContainerKind::ZStack`). `justify_content` places
    /// its children across it, and `align_items` from top to bottom.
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
    /// It covers the window and lies in front of everything in it, wherever it is called: its view is put into that of the root. Only
    /// from within a sheet of the system it covers that sheet, which lies in front of the root. In the tree it stays where it was
    /// called: it is private in what is private, it goes with its screen, and while its screen is hidden, as in a tab that is not
    /// shown, so is the overlay. A screen that is only transparent, or that moves away, takes nothing along: the overlay stays as it
    /// is until the screen is hidden or its own signal says so. Of two that are open the one that was made later is in front.
    ///
    /// The overlay's visibility is driven reactively by the `visible` signal; when
    /// `dismiss_on_backdrop` is set, tapping the backdrop sets `visible` to `false`.
    ///
    /// Android's Back does the same for the overlay that was opened last, whatever `dismiss_on_backdrop`
    /// says. For one that the user has to answer, see [`NodeBuilder::requires_answer`].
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
            self.runtime.overlays.push(id);
            node.overlay_dismiss_on_backdrop = dismiss_on_backdrop;
            node.a11y_tree = A11yTree::Modal;
        }
        self.with_parent(id, children);
        let builder = NodeBuilder {
            runtime: self.runtime,
            id,
        }
        .reactive(move |patch| {
            patch.set_hidden(!visible.get());
        })
        // The system's way back. The same event tells of a gesture that begins or is given up, which closes nothing.
        .on_event(EventKind::Swipe, move |payload| {
            if matches!(payload, EventPayload::Swipe(_)) {
                visible.set(false);
            }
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

    fn control(&mut self, kind: WidgetKind, control: ControlStyle) -> NodeBuilder<'_> {
        let id = self.runtime.alloc_node(kind, self.current_parent);
        if let Some(node) = self.runtime.nodes.get_mut(id) {
            node.control = Some(control);
        }
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
    }

    /// Creates a native [`WidgetKind::Slider`] over `range`, bound both ways to `value`. It fills
    /// the width it is given; name it with [`NodeBuilder::a11y_label`].
    ///
    /// ```
    /// use scion_core::{EventPayload, Runtime};
    /// let mut rt = Runtime::new();
    /// let volume = rt.create_signal(30.0);
    /// let slider = rt.build(|cx| cx.slider(volume, 0.0..=100.0).step(10.0).a11y_label("Volume").id());
    /// # rt.flush_mutations();
    /// # let handler = rt.get_node(slider).unwrap().event_handlers[&scion_core::EventKind::ValueChanged];
    /// // What the host sends when the user drags the thumb:
    /// rt.dispatch_event(handler, EventPayload::Value(70.0));
    /// assert_eq!(rt.enter(|| volume.get_untracked()), 70.0);
    /// ```
    pub fn slider(&mut self, value: Signal<f32>, range: std::ops::RangeInclusive<f32>) -> NodeBuilder<'_> {
        self.restores(value);
        self.allows(value, |at| range.contains(at));
        self.control(WidgetKind::Slider, ControlStyle::slider(range))
            .bound_to(value)
            .reactive(move |patch| patch.set_control_value(value.get()))
            .on_value_changed(move |new| {
                value.set_if_changed(new);
            })
    }

    /// Creates a native [`WidgetKind::Switch`] bound both ways to `on`. Name it with
    /// [`NodeBuilder::a11y_label`].
    pub fn switch(&mut self, on: Signal<bool>) -> NodeBuilder<'_> {
        self.restores(on);
        self.switch_part(on).bound_to(on)
    }

    /// [`Self::switch`] for a component that uses one to talk to the host. It does not come back with the screen.
    #[doc(hidden)]
    pub fn switch_part(&mut self, on: Signal<bool>) -> NodeBuilder<'_> {
        self.control(WidgetKind::Switch, ControlStyle::default())
            .reactive(move |patch| patch.set_control_value(f32::from(u8::from(on.get()))))
            .on_value_changed(move |new| {
                on.set_if_changed(new >= 0.5);
            })
    }

    /// Creates a native [`WidgetKind::Spinner`]: work of unknown length is going on.
    pub fn spinner(&mut self) -> NodeBuilder<'_> {
        self.control(WidgetKind::Spinner, ControlStyle::default())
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
        self.restores(binding);
        let id = self
            .runtime
            .alloc_node(WidgetKind::TextInput, self.current_parent);
        self.runtime.bind_text(id, binding);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
        .reactive(move |patch| {
            patch.set_text(binding.get());
        })
        .on_text_changed(|_| {})
    }

    /// Creates a multi-line [`WidgetKind::RichTextInput`] with two-way [`Signal<String>`] binding.
    /// It shows three lines at first; change that with [`NodeBuilder::min_lines`].
    pub fn rich_text_input(&mut self, binding: Signal<String>) -> NodeBuilder<'_> {
        self.restores(binding);
        let id = self
            .runtime
            .alloc_node(WidgetKind::RichTextInput, self.current_parent);
        self.runtime.bind_text(id, binding);
        NodeBuilder {
            runtime: self.runtime,
            id,
        }
        .min_lines(3)
        .reactive(move |patch| {
            patch.set_text(binding.get());
        })
        .on_text_changed(|_| {})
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

    /// Why the app was last opened (see [`Runtime::launch_reason`]).
    #[must_use]
    pub fn launch_reason(&self) -> &LaunchReason {
        self.runtime.launch_reason()
    }

    /// Runs `handler` each time the app is opened (see [`Runtime::on_launch`]).
    pub fn on_launch(&mut self, handler: impl Fn(&LaunchReason) + 'static) {
        self.runtime.on_launch(handler);
    }

    /// Creates a virtualized [`WidgetKind::LazyList`] backed by an item count and item builder.
    #[deprecated(note = "no host builds its rows, so nothing is shown; use `scion_ui::virtual_list`")]
    pub fn lazy_list(
        &mut self,
        item_count: usize,
        item_builder: impl Fn(&mut UiContext<'_>, usize) -> NodeId + 'static,
    ) -> NodeBuilder<'_> {
        #[allow(deprecated)]
        self.lazy_list_templated(0, item_count, item_builder)
    }

    /// Creates a virtualized [`WidgetKind::LazyList`] with an explicit native reuse pool `template_id`.
    #[deprecated(note = "no host builds its rows, so nothing is shown; use `scion_ui::virtual_list`")]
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
        let scope = self.runtime.scope();
        let build = move |cx: &mut UiContext<'_>, index: usize| {
            let _scope = scope.as_ref().map(enter_scope);
            item_builder(cx, index)
        };
        self.runtime.lazy_item_builders.insert(id, Box::new(build));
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
    ///
    /// A node carries **one** tag. A second call replaces the first, which is how an author loses a
    /// `scion:` tag without being told: `.tag(GLASS).tag("home-dock")` keeps `"home-dock"`, mounts a
    /// plain view, and leaves `native::refused()` empty, so nothing anywhere reports the glass that
    /// was asked for and never arrived. Replacing a `scion:` tag therefore panics in debug builds.
    /// To label a node that already requests something from the host, put the label on a parent or a
    /// child.
    #[track_caller]
    pub fn tag(self, tag: impl Into<String>) -> Self {
        let tag = tag.into();
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            debug_assert!(
                !matches!(&node.tag, Some(old) if *old != tag && old.starts_with("scion:")),
                "this node already asks the host for `{}`, and tagging it `{tag}` throws that away \
                 silently -- the host mounts a plain view and nothing reports the difference. A node \
                 carries one tag: label a parent or a child instead.",
                node.tag.as_deref().unwrap_or_default()
            );
            // The hosts refuse a component or a glass on the wrong node themselves, and say so.
            let refused = tag.starts_with("scion:native:") || tag.starts_with(crate::native::GLASS);
            debug_assert!(
                refused || node.kind.component().may_ask(&tag),
                "`{tag}` asks a host for something it looks for on another kind of node, so on a {:?} it is \
                 a plain name and nothing happens. `scion_core::component` has the requests of each kind.",
                node.kind
            );
            node.tag = Some(tag);
        }
        self
    }

    /// Records the caller as the place this node was given its entrance or exit
    /// (see [`UiNode::motion_site`]). The first one recorded wins.
    #[track_caller]
    #[doc(hidden)]
    pub fn mark_motion_site(self) -> Self {
        let site = std::panic::Location::caller();
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.motion_site.get_or_insert(site);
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

    /// Panics in debug builds when no host honours `property` on a node of this kind (its row in
    /// [`crate::component`]). The call would compile and do nothing, which from outside looks like a
    /// host that is broken.
    #[track_caller]
    fn takes(&self, property: Property) {
        if cfg!(debug_assertions)
            && let Some(node) = self.runtime.nodes.get(self.id)
        {
            let row = node.kind.component();
            assert!(
                row.takes(property) != Hosts::NONE,
                "no host honours {property:?} on a {}, so this call does nothing",
                row.name,
            );
        }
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

    /// Lets a row wrap (`true`), or keeps it in one line whatever happens to its words (`false`).
    ///
    /// Most rows need neither. A row that says nothing stays in one line as long as every word in it has room for itself,
    /// and wraps where one would break. `true` also sends a long text to a line of its own that could have taken two lines
    /// beside its neighbour. `false` is for a row that is one line by its nature, such as the tabs of a bar.
    pub fn flex_wrap(self, wrap: bool) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.layout.flex_wrap = wrap;
            node.layout.never_wraps = !wrap;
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

    /// Sets main-axis justification. In a `zstack` it places every child across the stack: `Center` and
    /// `align_items(Align::Center)` put an icon in the middle of its circle.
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
    #[track_caller]
    pub fn placeholder(self, placeholder: impl Into<String>) -> Self {
        self.takes(Property::Placeholder);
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

    /// Sets the typeface: a family registered with [`Runtime::register_font`], one installed on the
    /// device, or a system design (`"rounded"`, `"serif"`, `"monospace"`, `"system"`).
    ///
    /// Text is measured and drawn with the same font on every platform; a family nobody knows shows
    /// the system font.
    pub fn font_family(self, family: impl Into<String>) -> Self {
        let family = family.into();
        self.edit_font_family(|existing| {
            if family.starts_with(crate::TEXT_TRAITS_PREFIX) {
                crate::text_traits::restyle(existing, Some(family))
            } else {
                crate::text_traits::set(existing, "font", &family)
            }
        })
    }

    /// Sets the line height as a multiple of the font size (`1.4` for reading text, `1.1` for large
    /// titles). Without it, lines are as tall as the font asks for.
    pub fn line_height(self, multiple: f32) -> Self {
        self.edit_font_family(|existing| crate::text_traits::set(existing, "lh", &multiple.to_string()))
    }

    /// Sets the extra space between letters in ems (`-0.02` tightens a large title, `0.08` opens up
    /// small capitals), so it grows with the font.
    pub fn letter_spacing(self, em: f32) -> Self {
        self.edit_font_family(|existing| crate::text_traits::set(existing, "ls", &em.to_string()))
    }

    /// Aligns the text inside its frame. It shows when the frame is wider than the text.
    pub fn text_align(self, align: crate::TextAlign) -> Self {
        self.edit_font_family(|existing| crate::text_traits::set(existing, "align", align.name()))
    }

    /// Limits the text to `lines` lines, ending in an ellipsis; `0` shows every line.
    pub fn max_lines(self, lines: u16) -> Self {
        self.edit_font_family(|existing| crate::text_traits::set(existing, "lines", &lines.to_string()))
    }

    fn edit_font_family(self, edit: impl FnOnce(Option<&str>) -> Option<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.text_style.font_family = edit(node.text_style.font_family.as_deref());
            node.note_masking();
            self.runtime.layout_dirty = true;
        }
        self.runtime.note_secret(self.id);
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

    /// Casts a drop shadow. A node with one does not clip its children to its rounded corners, so
    /// that the shadow shows.
    pub fn shadow(self, shadow: Shadow) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.surface.get_or_insert_default().shadow = Some(shadow);
        }
        self
    }

    /// Paints `gradient` over the background color, under the border and the children.
    pub fn gradient(self, gradient: Gradient) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.surface.get_or_insert_default().gradient = Some(gradient);
        }
        self
    }

    /// Chooses the corners [`Self::corner_radius`] applies to (`Corners::TOP` for a sheet).
    ///
    /// Children are clipped to the chosen corners, except on Android when they are three, or two
    /// that face each other across the box.
    pub fn corners(self, corners: Corners) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.surface.get_or_insert_default().corners = corners;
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

    /// Takes this node and everything inside it out of use: taps, long presses, swipes and submits
    /// do nothing while `inert` is `true`. It is for content that is covered or on its way out, so
    /// that a second tap does not count twice. Looks and accessibility stay as they are; to show a
    /// control as unavailable, use `a11y_disabled` and its disabled style.
    ///
    /// ```
    /// use scion_core::{EventKind, EventPayload, Runtime};
    /// let mut rt = Runtime::new();
    /// let (closing, taps) = rt.build(|cx| {
    ///     let (closing, taps) = (cx.use_state(false), cx.use_state(0));
    ///     cx.vstack(|cx| {
    ///         cx.button("Buy").on_tap(move || {
    ///             taps.update(|n| *n += 1);
    ///             closing.set(true);
    ///         });
    ///     })
    ///     .reactive(move |patch| patch.set_inert(closing.get()));
    ///     (closing, taps)
    /// });
    /// let buy = rt.nodes().find_map(|(_, n)| n.event_handlers.get(&EventKind::Tap).copied()).unwrap();
    /// for _ in 0..2 {
    ///     rt.dispatch_event(buy, EventPayload::Click);
    ///     rt.flush_mutations();
    /// }
    /// assert_eq!(taps.get_untracked(), 1);
    /// # assert!(closing.get_untracked());
    /// ```
    pub fn inert(self, inert: bool) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.inert = inert;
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
    #[track_caller]
    pub fn content_mode(self, mode: ContentMode) -> Self {
        self.takes(Property::Image);
        if let Some(node) = self.runtime.nodes.get_mut(self.id)
            && let Some((_, ref mut current)) = node.image {
                *current = mode;
            }
        self
    }

    /// Sets the placeholder fill shown on a [`WidgetKind::Image`] while a remote URL loads or
    /// after it fails. Accepts a raw `u32` (`0xRRGGBBAA`) or an [`Rgba`].
    #[track_caller]
    pub fn placeholder_color(self, color: impl Into<Rgba>) -> Self {
        self.takes(Property::PlaceholderColor);
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.placeholder_color = Some(color.into());
        }
        self
    }

    /// Sets the bundled fallback asset shown on a [`WidgetKind::Image`] when a remote URL fails.
    #[deprecated(note = "no host reads it; use `placeholder_color`, or put a bundled image behind the remote one")]
    pub fn fallback_asset(self, asset: impl Into<String>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.fallback_asset = Some(asset.into());
        }
        self
    }

    /// Sets the native keyboard return-key action on a [`WidgetKind::TextInput`].
    #[track_caller]
    pub fn return_key_type(self, kind: ReturnKeyType) -> Self {
        self.takes(Property::ReturnKey);
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.return_key_type = Some(kind);
        }
        self
    }

    /// Chooses the keyboard a text field opens with. Without it, the one that fits
    /// [`Self::content_type`].
    ///
    /// It asks for keys, and checks nothing: a hardware keyboard and a paste can enter anything.
    #[track_caller]
    pub fn keyboard(self, keyboard: crate::Keyboard) -> Self {
        self.takes(Property::Entry);
        self.edit_font_family(|existing| crate::text_traits::set_keyboard(existing, keyboard))
    }

    /// Says what a text field asks for, so that the system can offer to fill it in, and picks the
    /// keyboard that fits.
    ///
    /// ```
    /// use scion_core::{Keyboard, Runtime, TextContent};
    /// let mut rt = Runtime::new();
    /// rt.build(|cx| {
    ///     let (email, password) = (cx.use_state(String::new()), cx.use_state(String::new()));
    ///     cx.vstack(|cx| {
    ///         cx.text_input(email).content_type(TextContent::Username).keyboard(Keyboard::Email);
    ///         cx.text_input(password).font_family("scion:secure").content_type(TextContent::Password);
    ///     });
    /// });
    /// ```
    #[track_caller]
    pub fn content_type(self, content: crate::TextContent) -> Self {
        self.takes(Property::Entry);
        self.edit_font_family(|existing| crate::text_traits::set_content(existing, content))
    }

    /// Marks what this field holds as a secret that the user may see, such as a tax number. It is not saved with the
    /// screen when the app leaves it, and no tool repeats it. On a container it marks everything in it, also what is
    /// built in it later: each field, and what each switch, choice and date in it is bound to. So it can follow a
    /// component that puts a label over its field. A field that masks its text, or whose [`Self::content_type`] is a
    /// password, a code or a card, is one already.
    pub fn private(self) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.is_private = true;
        }
        let mut below = vec![self.id];
        while let Some(id) = below.pop() {
            let Some(node) = self.runtime.nodes.get_mut(id) else { continue };
            below.extend(node.children.iter().copied());
            self.runtime.signals.borrow_mut().hide_under(id);
            if self.runtime.text_bindings.contains_key(&id) {
                node.is_secret = true;
                self.runtime.note_secret(id);
            }
        }
        self
    }

    /// Says that this component is bound to `signal`, for one that asked for it before it had a node. A component that
    /// is marked [`Self::private`] is then a secret as a field is.
    #[doc(hidden)]
    #[must_use]
    pub fn bound_to<T: 'static>(self, signal: Signal<T>) -> Self {
        self.runtime.signals.borrow_mut().bound(self.id, signal.id());
        self
    }

    /// Chooses which letters the keyboard makes capital by itself. Without it, those that fit
    /// [`Self::content_type`] and [`Self::keyboard`]: names get theirs, an address for mail does not, and
    /// prose starts each sentence with one.
    #[track_caller]
    pub fn capitals(self, capitals: crate::Capitals) -> Self {
        self.takes(Property::Entry);
        self.edit_font_family(|existing| crate::text_traits::set_capitals(existing, capitals))
    }

    /// Chooses whether the keyboard corrects words, marks unknown ones and curls quotes. Without it, it
    /// does so in prose only. Turn it off for a code or a handle, which it would change and remember.
    #[track_caller]
    pub fn autocorrect(self, corrects: bool) -> Self {
        self.takes(Property::Entry);
        self.edit_font_family(|existing| crate::text_traits::set_corrects(existing, corrects))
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

    /// Sets what assistive technology says about the node's state. For a state that changes, use
    /// [`NodePatch::set_a11y_state`] in `.reactive(..)`.
    ///
    /// ```
    /// use scion_core::{A11yRole, A11yState, Runtime};
    /// let mut rt = Runtime::new();
    /// let agreed = rt.create_signal(false);
    /// rt.build(|cx| {
    ///     cx.hstack(|cx| { cx.text("I agree"); })
    ///         .on_tap(move || agreed.update(|on| *on = !*on))
    ///         .a11y_role(A11yRole::Checkbox)
    ///         .a11y_label("I agree")
    ///         .reactive(move |patch| patch.set_a11y_state(A11yState::checked(agreed.get())))
    ///         .id()
    /// });
    /// ```
    pub fn a11y_state(self, state: A11yState) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.a11y_state = state;
        }
        self
    }

    /// Sets how assistive technology navigates this node and its children (`Auto`, `Group`,
    /// `Modal`, or `Hidden`).
    pub fn a11y_tree(self, tree: A11yTree) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.a11y_tree = tree;
        }
        self
    }

    /// Groups this node and its descendants into one single assistive-technology item (such as a
    /// settings row with title, subtitle and chevron). Without `.a11y_label(..)`, visible
    /// non-hidden child text is joined in tree order.
    pub fn a11y_group(self) -> Self {
        self.a11y_tree(A11yTree::Group)
    }

    /// Marks this container as modal: traps VoiceOver, TalkBack and web screen readers inside
    /// while visible, hides siblings behind it, and keeps its children navigable.
    pub fn a11y_modal(self) -> Self {
        self.a11y_tree(A11yTree::Modal)
    }

    /// Marks decorative content as silent to assistive technology (along with its descendants).
    pub fn a11y_hidden(self, hidden: bool) -> Self {
        self.a11y_tree(if hidden { A11yTree::Hidden } else { A11yTree::Auto })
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
    #[track_caller]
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
    #[deprecated(note = "it configures `lazy_list`, which shows nothing; use `scion_ui::virtual_list`")]
    pub fn template_id(self, template_id: u32) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.lazy_template_id = Some(template_id);
        }
        self
    }

    /// Binds a tap (`TouchUpInside` / `OnClick`) callback to this node. It replaces an earlier one,
    /// including the one a widget such as `toggle_switch` or `checkbox` sets for itself.
    pub fn on_tap(self, callback: impl Fn() + 'static) -> Self {
        self.on_event(EventKind::Tap, move |_| callback())
    }

    /// Binds a text-changed callback (`EditingChanged` / `TextWatcher`) to this node. The signal
    /// bound to a text input already holds the new text when this runs, so a filter may write it
    /// again; a second call replaces only the first callback.
    #[track_caller]
    pub fn on_text_changed(self, callback: impl Fn(String) + 'static) -> Self {
        self.on_event(EventKind::TextChanged, move |payload| {
            if let EventPayload::Text(text) = payload {
                callback(text);
            }
        })
    }

    /// Binds a focus callback to a [`WidgetKind::TextInput`]: `true` when the field takes the
    /// keyboard (`EditingDidBegin` / `onFocusChange`), `false` when it gives it up. Validating a
    /// field when the user leaves it, rather than on every keystroke, is what this is for.
    #[track_caller]
    pub fn on_focus_changed(self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_event(EventKind::FocusChanged, move |payload| {
            if let EventPayload::Focus(focused) = payload {
                callback(focused);
            }
        })
    }

    /// Runs `callback` with a slider's new value while the user moves it, or with `1.0` / `0.0` when
    /// they turn a switch on or off. It replaces the binding `slider` and `switch` come with, so
    /// write the signal yourself.
    #[track_caller]
    pub fn on_value_changed(self, callback: impl Fn(f32) + 'static) -> Self {
        self.on_event(EventKind::ValueChanged, move |payload| {
            if let EventPayload::Value(value) = payload {
                callback(value);
            }
        })
    }

    /// The gap between the values a slider can take. The default, `0.0`, is any value.
    #[track_caller]
    pub fn step(self, step: f32) -> Self {
        self.with_control(|control| {
            control.step = if step.is_finite() { step.max(0.0) } else { 0.0 };
            control.value = control.snap(control.value);
        })
    }

    /// Whether a slider or switch can be used.
    #[track_caller]
    pub fn control_enabled(self, enabled: bool) -> Self {
        self.with_control(|control| control.enabled = enabled)
    }

    /// Colors a slider, switch or spinner: `active` for the filled or on part, `track` for the
    /// rest, `thumb` for the knob. Packed `0xRRGGBBAA`; `0` leaves the platform's own.
    #[track_caller]
    pub fn control_colors(self, active: u32, track: u32, thumb: u32) -> Self {
        self.with_control(|control| {
            (control.active_rgba, control.track_rgba, control.thumb_rgba) = (active, track, thumb);
        })
    }

    #[track_caller]
    fn with_control(self, change: impl FnOnce(&mut ControlStyle)) -> Self {
        self.takes(Property::Control);
        if let Some(control) = self.runtime.nodes.get_mut(self.id).and_then(|node| node.control.as_mut()) {
            change(control);
        }
        self
    }

    /// Binds a keyboard submit / return-key callback (`Submit`) to a [`WidgetKind::TextInput`].
    #[track_caller]
    pub fn on_submit(self, callback: impl Fn() + 'static) -> Self {
        self.on_event(EventKind::Submit, move |_| callback())
    }

    /// Binds a long-press gesture callback (`UILongPressGestureRecognizer` / `OnLongClickListener`).
    pub fn on_long_press(self, callback: impl Fn() + 'static) -> Self {
        self.on_event(EventKind::LongPress, move |_| callback())
    }

    /// Binds a directional swipe callback. Hosts send it for the system back gesture, and iOS for a
    /// card that is dragged down and away, and never for a swipe on this node; use [`Self::on_pan_motion`] for that.
    #[deprecated(note = "hosts send it only for the system back gesture; use `on_pan_motion`, and `on_pan` for where it ends")]
    pub fn on_swipe(self, callback: impl Fn(SwipeDirection) + 'static) -> Self {
        self.on_event(EventKind::Swipe, move |payload| {
            if let EventPayload::Swipe(direction) = payload {
                callback(direction);
            }
        })
    }

    /// Has neither Android's Back nor a tap outside close this [`overlay`](UiContext::overlay), so that the
    /// user has to answer it. Give it a button that sets its signal. It still goes when its screen does.
    ///
    /// ```
    /// use scion_core::{EventKind, Runtime};
    /// let mut rt = Runtime::new();
    /// let asks = rt.create_signal(true);
    /// let overlay = rt.build(|cx| {
    ///     cx.overlay(asks, false, move |cx| {
    ///         cx.button("Accept").on_tap(move || asks.set(false));
    ///     })
    ///     .requires_answer()
    ///     .id()
    /// });
    /// assert!(!rt.get_node(overlay).unwrap().event_handlers.contains_key(&EventKind::Swipe));
    /// ```
    pub fn requires_answer(self) -> Self {
        let Some(node) = self.runtime.nodes.get_mut(self.id).filter(|node| node.is_overlay) else { return self };
        let outside = std::mem::take(&mut node.overlay_dismiss_on_backdrop).then_some(EventKind::Tap);
        for event in [Some(EventKind::Swipe), outside].into_iter().flatten() {
            if let Some(closes) = node.event_handlers.remove(&event) {
                self.runtime.event_handlers.remove(&closes);
            }
        }
        self
    }

    /// Binds a pull-to-refresh callback on a `ScrollView` / `LazyList` (`UIRefreshControl`,
    /// iOS only). Pair with [`Self::refreshing`] to drive the native spinner state.
    #[track_caller]
    pub fn on_refresh(self, callback: impl Fn() + 'static) -> Self {
        self.on_event(EventKind::Refresh, move |_| callback())
    }

    /// Reactively binds the pull-to-refresh spinner state to a `Signal<bool>`, emitting
    /// [`MutationOp::SetRefreshing`] whenever it changes.
    #[track_caller]
    pub fn refreshing(self, refreshing: Signal<bool>) -> Self {
        self.takes(Property::Refreshing);
        self.reactive(move |patch| {
            patch.set_refreshing(refreshing.get());
        })
    }

    /// Hears about the drag of a node that has `.on_pan_motion(..)` as well, which is what moves it:
    /// [`PanEvent`] phases with cumulative translation and velocity, for a sheet that closes when it is
    /// let go far enough down. Without `.on_pan_motion(..)` nothing watches the node for a drag.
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

    /// Records a [`SpringSpec`] on this node, which no host plays anything with.
    ///
    /// Every motion names its own spring. In `scion_ui`, a press is `.interactive_press()` or
    /// `.touch_feedback(theme)`, a move of the layout is `.layout_transition(spring)`, and anything
    /// else is `animate(node).spring(spring)`.
    #[deprecated(note = "no host reads it; use `interactive_press`, `layout_transition(spring)` or `animate(node).spring(spring)`")]
    pub fn spring(self, spec: SpringSpec) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.spring = Some(spec);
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

    /// Fires native [`HapticStyle`] feedback when this node is tapped, or when a switch turns or a
    /// slider moves from one [`step`](Self::step) to the next.
    pub fn haptic(self, style: impl Into<HapticStyle>) -> Self {
        if let Some(node) = self.runtime.nodes.get_mut(self.id) {
            node.haptic = Some(style.into());
        }
        self
    }

    /// Registers a lifecycle callback fired once, inside the reactive context, the first time this
    /// node is mounted to native views (typically on a `Screen` to kick off data loads).
    pub fn on_appear(self, callback: impl Fn() + 'static) -> Self {
        let scope = self.runtime.scope();
        let hook = move || {
            let _scope = scope.as_ref().map(enter_scope);
            callback();
        };
        self.runtime.on_appear_hooks.insert(self.id, Box::new(hook));
        self
    }

    /// Binds a typed native event callback for `event` and records its [`HandlerId`].
    ///
    /// Panics in debug builds when no host raises `event` from a node of this kind: the callback would
    /// never run, which looks exactly like a user who never did the thing. A component that wraps its
    /// own input has to offer its own callback.
    #[track_caller]
    pub fn on_event(self, event: EventKind, callback: impl Fn(EventPayload) + 'static) -> Self {
        if cfg!(debug_assertions)
            && let Some(node) = self.runtime.nodes.get(self.id)
        {
            let row = node.kind.component();
            assert!(
                row.raises(event) != Hosts::NONE,
                "no host raises {event:?} from a {}, so this callback can never run",
                row.name,
            );
        }
        let handler_id = self.runtime.alloc_handler_id();
        let scope = self.runtime.scope();
        let callback = move |payload| {
            let _scope = scope.as_ref().map(enter_scope);
            callback(payload);
        };
        let callback: EventCallback = match self.runtime.text_bindings.get(&self.id).copied() {
            Some(binding) if event == EventKind::TextChanged => Box::new(move |payload| {
                if let EventPayload::Text(text) = &payload {
                    binding.set_if_changed(text.clone());
                }
                callback(payload);
            }),
            _ => Box::new(callback),
        };
        self.runtime.event_handlers.insert(handler_id, Handler { node: self.id, event, run: callback });
        if event == EventKind::ValueChanged {
            self.runtime.control_handlers.insert(handler_id, self.id);
        }
        if let Some(node) = self.runtime.nodes.get_mut(self.id)
            && let Some(previous) = node.event_handlers.insert(event, handler_id) {
                self.runtime.event_handlers.remove(&previous);
                self.runtime.control_handlers.remove(&previous);
            }
        self
    }

    /// Registers a reactive patch closure for this node and evaluates it immediately once
    /// to establish fine-grained [`Signal`] dependencies.
    ///
    /// Whenever any [`Signal`] read during `updater` is mutated, **only** this [`NodeId`]
    /// (and other subscribers of that signal) will be marked dirty and re-evaluated on the
    /// next [`Runtime::flush_mutations`] pass.
    ///
    /// A node may have several: each call adds to the ones before it, including the binding of
    /// `reactive_text` and `text_input`, and runs after them.
    pub fn reactive(self, updater: impl Fn(&mut NodePatch<'_>) + 'static) -> Self {
        let scope = self.runtime.scope();
        let updater = move |patch: &mut NodePatch<'_>| {
            let _scope = scope.as_ref().map(enter_scope);
            updater(patch);
        };
        let boxed: ReactiveUpdater = match self.runtime.reactive_updaters.remove(&self.id) {
            Some(earlier) => Box::new(move |patch| {
                earlier(patch);
                updater(patch);
            }),
            None => Box::new(updater),
        };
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
    /// platform view handle -- `Retained<UIView>` on iOS, `Global<JObject<'static>>` on Android --
    /// so developers can embed MapKit, camera previews, or custom SDKs without waiting for wrapper
    /// crates. Downcast the `&mut dyn Any` to the host's type; the Android handle is a global
    /// reference rather than a borrowed `JObject`, since the hook may outlive the mounting JNI call.
    pub fn with_native_view(self, hook: impl Fn(&mut dyn Any) + 'static) -> Self {
        self.runtime
            .native_view_hooks
            .entry(self.id)
            .or_default()
            .push(Box::new(hook));
        self
    }
}

/// Builders no host acts on say so at compile time. Each comes twice: refused where a deprecation is
/// an error, and compiling where it is let through, so nothing else can be what refused it. To give
/// one of them a meaning, make a host act on it, then replace its pair with a test of that.
///
/// ```compile_fail
/// #![deny(deprecated)]
/// # scion_core::Runtime::new().build(|cx| {
/// cx.view(|_| {}).spring(scion_core::SpringSpec::snappy());
/// # });
/// ```
/// ```
/// #![allow(deprecated)]
/// # scion_core::Runtime::new().build(|cx| {
/// cx.view(|_| {}).spring(scion_core::SpringSpec::snappy());
/// # });
/// ```
#[cfg(doctest)]
struct BuildersNoHostActsOn;

#[cfg(test)]
mod place_tests {
    use super::*;

    #[test]
    fn a_child_is_found_where_it_is_expected_and_where_it_is_not() {
        let mut nodes = SlotMap::<NodeId, ()>::with_key();
        let all: Vec<NodeId> = (0..4).map(|_| nodes.insert(())).collect();
        for (next, id) in all.iter().enumerate() {
            assert_eq!(place_among(&all, *id, next), next);
            assert_eq!(place_among(&all, *id, 3 - next), next, "the one that was expected is another");
            assert_eq!(place_among(&all, *id, 9), next, "past the end");
        }
    }
}
