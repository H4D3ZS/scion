//! Native Stack, Tabs & Bottom Sheet Router for Project Scion.
//!
//! Driven by `scion-core`'s built-in BLoC [`Store`] so route stacks, active tabs,
//! bottom sheets, and deep links participate in fine-grained [`Selector`] updates,
//! `StoreObserver` analytics, and deterministic `VirtualClock` testing—with `Copy`
//! handle ergonomics (`Router<R>`) and zero nested generic widget types.
//!
//! Route changes emit [`MutationOp::PushRoute`], [`MutationOp::PopRoute`],
//! [`MutationOp::PresentSheet`], and [`MutationOp::DismissSheet`], which tell the host about the
//! change but carry no content: render the screen from the router's current route.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use scion_core::{Bloc, Effect, MutationOp, Runtime, Selector, Store, UiContext};

mod fixture;
pub mod probe;

pub use fixture::{RouteFixture, ScreenState};

/// Unique, monotonically increasing identity of one screen entry on a navigation stack.
///
/// Two instances of the same route (for example pushing `Profile(42)` -> `Post(7)` -> `Profile(42)`)
/// receive distinct [`EntryId`]s so [`scion_core::UiContext::keyed`] and `RouterHost` keep their
/// local state, scroll offsets, and exit animations separate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryId(pub u64);

static NEXT_ENTRY_ID: AtomicU64 = AtomicU64::new(1);

impl EntryId {
    fn next() -> Self {
        Self(NEXT_ENTRY_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// One mounted or queued entry on a router stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteEntry<R> {
    /// Stable instance identity used as the key for screen mounting and result delivery.
    pub id: EntryId,
    /// User route value for this entry.
    pub route: R,
    /// `true` when presented modally via [`Router::present`], `false` for normal stack pushes.
    pub modal: bool,
}

/// What kind of navigation change produced the current [`RouterState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionKind {
    /// Initial state before any navigation occurred.
    None,
    /// A route was pushed onto the active stack.
    Push,
    /// One or more routes were popped from the active stack.
    Pop,
    /// A route was presented modally.
    Present,
    /// A modal route was dismissed.
    Dismiss,
    /// The top route or stack was replaced in place.
    Replace,
    /// The active tab changed.
    SwitchTab,
    /// An auth gate opened or closed.
    Gate,
}

/// Resolved destination of a deep link URL, supporting both single-route pushes and multi-route
/// stack targets (optionally switching to a specific tab).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeepLinkTarget<R> {
    /// Optional tab index to activate before applying [`Self::routes`].
    pub tab: Option<usize>,
    /// Routes to apply in bottom-to-top order. Must be non-empty to match.
    pub routes: Vec<R>,
    /// When `true`, replaces the target tab's stack with [`Self::routes`]; when `false`, pushes
    /// [`Self::routes`] onto the existing stack.
    pub replace_stack: bool,
}

impl<R> DeepLinkTarget<R> {
    /// Pushes a single route onto the active tab's stack.
    pub fn push(route: R) -> Self {
        Self {
            tab: None,
            routes: vec![route],
            replace_stack: false,
        }
    }

    /// Replaces the active tab's stack with `routes` (bottom to top).
    pub fn stack(routes: Vec<R>) -> Self {
        Self {
            tab: None,
            routes,
            replace_stack: true,
        }
    }

    /// Switches to `tab` and replaces its stack with `routes` (bottom to top).
    pub fn in_tab(tab: usize, routes: Vec<R>) -> Self {
        Self {
            tab: Some(tab),
            routes,
            replace_stack: true,
        }
    }

    /// Switches to `tab` and pushes `route` onto its stack.
    pub fn push_in_tab(tab: usize, route: R) -> Self {
        Self {
            tab: Some(tab),
            routes: vec![route],
            replace_stack: false,
        }
    }
}

type ResultCallback = Box<dyn FnOnce(Option<Box<dyn Any>>)>;

thread_local! {
    static PENDING_RESULTS: RefCell<HashMap<EntryId, ResultCallback>> = RefCell::new(HashMap::new());
}

/// Whether somebody waits for what the screen of `entry` answers ([`Router::push_for_result`]).
fn waits_for_a_result(entry: EntryId) -> bool {
    PENDING_RESULTS.with(|map| map.borrow().contains_key(&entry))
}

fn settle_dropped(dropped: &[EntryId], resolved: Option<(EntryId, Box<dyn Any>)>) {
    let mut resolved = resolved;
    for &id in dropped {
        let cb = PENDING_RESULTS.with(|map| map.borrow_mut().remove(&id));
        if let Some(cb) = cb {
            let value = match resolved.as_ref() {
                Some((rid, _)) if *rid == id => resolved.take().map(|(_, v)| v),
                _ => None,
            };
            cb(value);
        }
    }
}

/// Lockstep storage for a stack's `Vec<R>` (for zero-cost `&[R]` slicing) and `Vec<RouteEntry<R>>`.
#[derive(Clone, Debug, PartialEq)]
struct EntryStack<R: Route> {
    routes: Vec<R>,
    entries: Vec<RouteEntry<R>>,
}

impl<R: Route> EntryStack<R> {
    fn new() -> Self {
        Self {
            routes: Vec::new(),
            entries: Vec::new(),
        }
    }

    fn single(root: R) -> Self {
        let mut s = Self::new();
        s.push(root, false);
        s
    }

    fn push(&mut self, route: R, modal: bool) -> EntryId {
        let id = EntryId::next();
        self.routes.push(route.clone());
        self.entries.push(RouteEntry { id, route, modal });
        id
    }

    /// The stack that `left` tells of, and the id of the first route that nothing can be made of: that screen is left
    /// out with everything that was opened from it. `root` is what the app says is at the bottom.
    fn restored(left: Vec<SavedEntry>, root: Option<&R>, saved: &mut SavedNames) -> (Self, Option<String>) {
        let mut stack = Self::new();
        for (name, (modal, id)) in left {
            // The app has just said what the root is, whether or not it can read its id.
            let known = root.filter(|root| stack.len() == 0 && root.route_id() == id).cloned();
            let Some(route) = known.or_else(|| R::from_route_id(&id)) else { return (stack, Some(id)) };
            saved.names.insert(stack.push(route, modal), name);
        }
        (stack, None)
    }

    fn pop(&mut self) -> Option<RouteEntry<R>> {
        self.routes.pop();
        self.entries.pop()
    }

    /// Drops everything from depth `keep` up, and returns it.
    fn truncate(&mut self, keep: usize) -> Vec<RouteEntry<R>> {
        if self.entries.len() <= keep {
            return Vec::new();
        }
        self.routes.truncate(keep);
        self.entries.split_off(keep)
    }

    /// The depth of the topmost modal entry, which may have pushed others on top of itself.
    fn modal_depth(&self) -> Option<usize> {
        self.entries.iter().rposition(|entry| entry.modal)
    }

    fn replace_top(&mut self, route: R) -> Option<RouteEntry<R>> {
        let id = EntryId::next();
        if let (Some(r), Some(e)) = (self.routes.last_mut(), self.entries.last_mut()) {
            let old = e.clone();
            *r = route.clone();
            *e = RouteEntry { id, route, modal: e.modal };
            Some(old)
        } else {
            self.push(route, false);
            None
        }
    }

    fn replace_all(&mut self, routes: Vec<R>) -> Vec<RouteEntry<R>> {
        let old = std::mem::take(&mut self.entries);
        self.routes.clear();
        for route in routes {
            self.push(route, false);
        }
        old
    }

    fn clear(&mut self) -> Vec<RouteEntry<R>> {
        self.routes.clear();
        std::mem::take(&mut self.entries)
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn routes(&self) -> &[R] {
        &self.routes
    }

    fn entries(&self) -> &[RouteEntry<R>] {
        &self.entries
    }
}

/// Application route contract implemented by user-defined route enums.
pub trait Route: Clone + PartialEq + Eq + 'static {
    /// Stable string identifier for this route (used in native transitions, deep links, and logs).
    fn route_id(&self) -> String;

    /// A title for this route, carried by [`MutationOp::PushRoute`]. Nothing draws it on its own: a
    /// screen shows the title it builds. Only an app that calls [`Router::flush_to_runtime`] passes it
    /// on, and then Android names its activity after it.
    fn title(&self) -> Option<String> {
        None
    }

    /// Parses an incoming deep link URL (for example `"lippie://settings/profile"`) into a typed route.
    ///
    /// Returns `None` if the URL does not match any known route.
    fn parse_deep_link(url: &str) -> Option<Self> {
        let _ = url;
        None
    }

    /// Parses an incoming deep link URL into a full [`DeepLinkTarget`] (optional target tab plus a
    /// stack of routes). Defaults to pushing [`Self::parse_deep_link`] onto the active tab.
    fn parse_deep_link_stack(url: &str) -> Option<DeepLinkTarget<Self>> {
        Self::parse_deep_link(url).map(DeepLinkTarget::push)
    }

    /// Rebuilds a route from its [`Self::route_id`], so `scion dev` hot reloads keep the
    /// navigation stack. Defaults to [`Self::parse_deep_link`]; routes that are not deep-linkable
    /// override it (or reload back to their root).
    fn from_route_id(route_id: &str) -> Option<Self> {
        Self::parse_deep_link(route_id)
    }

    /// Whether this screen comes back after the system ended the app in the background. Its [`Self::route_id`] is then on
    /// the disk of the phone, in plain text. `false` for one whose id is a secret, such as a link to set a new password,
    /// and for one that must not be opened twice. What was opened from it stays away with it.
    ///
    /// A route that [`Self::from_route_id`] does not make again from its id, just as it was, is never written.
    fn comes_back(&self) -> bool {
        true
    }

    /// Every screen of the app, so that `scion verify` can open each one: tab roots, pushed and modal
    /// routes, routes with parameters and the values to open them with, what someone signed out sees,
    /// and the empty, loading and error states. See [`RouteFixture`].
    ///
    /// Empty by default, and then only the screen the app launches on is verified, which the report says.
    /// Nothing can tell that a route is missing from the list, so keep a test beside it that matches on
    /// the enum without a wildcard.
    fn every_route() -> Vec<RouteFixture<Self>> {
        Vec::new()
    }
}

/// Active native bottom sheet presentation state.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetPresentation {
    /// Stable identifier of the currently presented bottom sheet. It is saved with the screens, in plain text: a name
    /// such as `"share"`, and no place for data.
    pub id: String,
    /// Normalized detent heights in `(0.0, 1.0]` (e.g., `vec![0.5, 1.0]`).
    pub detents: Vec<f32>,
}

/// A `Copy` wrapper around a gate's `fn() -> bool` predicate whose `PartialEq` compares function
/// addresses via [`std::ptr::fn_addr_eq`] (bare `fn` pointer `==` is lint-flagged as unreliable).
#[derive(Clone, Copy)]
pub struct GatePredicate(fn() -> bool);

impl GatePredicate {
    #[inline]
    fn eval(self) -> bool {
        (self.0)()
    }
}

impl PartialEq for GatePredicate {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

impl Eq for GatePredicate {}

impl fmt::Debug for GatePredicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GatePredicate(fn)")
    }
}

/// An installed authentication/authorization gate: a predicate, the `fallback` route shown while
/// it returns `false`, and the stack built on top of that fallback (sign-in, then sign-up, ...).
/// The tabs behind a closed gate are never touched, so opening it shows them as they were.
#[derive(Clone, Debug, PartialEq)]
struct RouteGate<R: Route> {
    predicate: GatePredicate,
    fallback: R,
    stack: EntryStack<R>,
    active: bool,
}

/// Immutable-by-convention state managed by [`RouterBloc<R>`].
#[derive(Clone, Debug, PartialEq)]
pub struct RouterState<R: Route> {
    tabs: Vec<EntryStack<R>>,
    active_tab: usize,
    active_sheet: Option<SheetPresentation>,
    pending_ops: Vec<MutationOp>,
    last_deep_link_matched: bool,
    gate: Option<RouteGate<R>>,
    last_transition: TransitionKind,
    last_animated: bool,
    revision: u64,
    dropped_entries: Vec<EntryId>,
    saved: SavedNames,
    /// The id of the route each tab was made with, which names the tab in saved state: an update may put another
    /// tab before it.
    tab_ids: Vec<String>,
    /// What was open over the gate in an earlier process, such as the second step of a sign-up, until this one
    /// installs its gate.
    over_gate: Vec<SavedEntry>,
}

/// The name of an entry in saved state, whether it is modal, and the id of its route.
type SavedEntry = (String, (bool, String));

/// What the entries that came from an earlier process are called in saved state. An [`EntryId`] counts from one in
/// each process, so what a screen kept is found by the process that opened it, too.
#[derive(Clone, Debug, Default, PartialEq)]
struct SavedNames {
    /// How often the app was brought back since it was last started afresh.
    process: u32,
    names: HashMap<EntryId, String>,
}

impl SavedNames {
    fn of(&self, id: EntryId) -> String {
        self.names.get(&id).cloned().unwrap_or_else(|| format!("{}.{}", self.process, id.0))
    }
}

/// Closes an open [`RouteGate`] whose predicate denies access: the fallback covers every tab and
/// an open sheet is dismissed. No-op when no gate is installed or it is already closed.
fn close_gate<R: Route>(state: &mut RouterState<R>) {
    let Some(gate) = state.gate.as_mut() else {
        return;
    };
    if gate.active || gate.predicate.eval() {
        return;
    }
    gate.active = true;
    let dropped = gate.stack.replace_all(vec![gate.fallback.clone()]);
    state.dropped_entries.extend(dropped.into_iter().map(|e| e.id));
    // Only over the same screen: a lock is no sign-up.
    let left = std::mem::take(&mut state.over_gate);
    if left.first().is_some_and(|(_, (_, id))| *id == gate.fallback.route_id()) {
        let (stack, _) = EntryStack::restored(left, Some(&gate.fallback), &mut state.saved);
        gate.stack = stack;
    }
    if state.active_sheet.take().is_some() {
        state.pending_ops.push(MutationOp::DismissSheet { animated: false });
    }
    state.last_transition = TransitionKind::Gate;
    state.last_animated = false;
    state.revision = state.revision.wrapping_add(1);
    show_top(state);
}

/// Re-evaluates an installed [`RouteGate`] against its predicate, closing it when access is denied
/// and uncovering the tabs when access is restored.
fn apply_gate<R: Route>(state: &mut RouterState<R>) {
    let Some(gate) = state.gate.as_mut() else {
        return;
    };
    if gate.active && gate.predicate.eval() {
        gate.active = false;
        let dropped = gate.stack.clear();
        state.dropped_entries.extend(dropped.into_iter().map(|e| e.id));
        state.last_transition = TransitionKind::Gate;
        state.last_animated = false;
        state.revision = state.revision.wrapping_add(1);
        show_top(state);
    } else {
        close_gate(state);
    }
}

/// Queues the native op that shows the visible route without a transition.
fn show_top<R: Route>(state: &mut RouterState<R>) {
    let (route_id, title) = (state.current().route_id(), state.current().title());
    state.pending_ops.push(MutationOp::PushRoute {
        route_id,
        title,
        animated: false,
    });
}

impl<R: Route> RouterState<R> {
    /// Creates a single-tab router state rooted at `initial_route`.
    pub fn single(initial_route: R) -> Self {
        Self {
            tab_ids: vec![initial_route.route_id()],
            tabs: vec![EntryStack::single(initial_route)],
            active_tab: 0,
            active_sheet: None,
            pending_ops: Vec::new(),
            last_deep_link_matched: false,
            gate: None,
            last_transition: TransitionKind::None,
            last_animated: false,
            revision: 0,
            dropped_entries: Vec::new(),
            saved: SavedNames::default(),
            over_gate: Vec::new(),
        }
    }

    /// Creates a multi-tab router state with one root route per tab.
    ///
    /// # Panics
    /// Panics if `tab_roots` is empty.
    pub fn with_tabs(tab_roots: Vec<R>) -> Self {
        assert!(
            !tab_roots.is_empty(),
            "RouterState::with_tabs requires at least one root route"
        );
        Self {
            tab_ids: tab_roots.iter().map(Route::route_id).collect(),
            tabs: tab_roots.into_iter().map(EntryStack::single).collect(),
            active_tab: 0,
            active_sheet: None,
            pending_ops: Vec::new(),
            last_deep_link_matched: false,
            gate: None,
            last_transition: TransitionKind::None,
            last_animated: false,
            revision: 0,
            dropped_entries: Vec::new(),
            saved: SavedNames::default(),
            over_gate: Vec::new(),
        }
    }

    /// Returns the currently visible top route on the active tab.
    #[inline]
    pub fn current(&self) -> &R {
        self.stack()
            .last()
            .expect("each router tab stack always contains at least its root route")
    }

    /// Returns the currently visible top [`RouteEntry`].
    #[inline]
    pub fn top_entry(&self) -> &RouteEntry<R> {
        self.entries()
            .last()
            .expect("each router tab stack always contains at least its root entry")
    }

    /// Returns `true` while the visible screen was presented modally, or was pushed from one that was.
    #[inline]
    pub fn is_modal(&self) -> bool {
        self.entries().iter().any(|entry| entry.modal)
    }

    /// Returns the visible navigation stack (bottom to top): the active tab's, or the one on top
    /// of the gate's fallback while the gate is closed.
    #[inline]
    pub fn stack(&self) -> &[R] {
        match &self.gate {
            Some(gate) if gate.active => gate.stack.routes(),
            _ => self.tabs[self.active_tab].routes(),
        }
    }

    /// Returns the visible navigation stack's entries (bottom to top) with their stable
    /// [`EntryId`]s and modal flags.
    #[inline]
    pub fn entries(&self) -> &[RouteEntry<R>] {
        match &self.gate {
            Some(gate) if gate.active => gate.stack.entries(),
            _ => self.tabs[self.active_tab].entries(),
        }
    }

    /// Returns the stack entries for tab `index` (empty if `index` is out of bounds).
    #[inline]
    pub fn tab_entries(&self, index: usize) -> &[RouteEntry<R>] {
        self.tabs.get(index).map_or(&[], EntryStack::entries)
    }

    /// Returns the transition kind of the most recent navigation change.
    #[inline]
    pub fn last_transition(&self) -> TransitionKind {
        self.last_transition
    }

    /// Returns whether the most recent navigation change asked for animation.
    #[inline]
    pub fn last_animated(&self) -> bool {
        self.last_animated
    }

    /// Monotonic counter incremented on every navigation change.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the screen of `entry` is written down now: its route may be, and so may all below it.
    #[doc(hidden)]
    #[must_use]
    pub fn is_written(&self, entry: EntryId) -> bool {
        let gate = self.gate.as_ref().filter(|gate| gate.active);
        let over_gate = gate.map(|gate| (&gate.stack, gate.fallback.route_id()));
        let tabs = self.tabs.iter().zip(self.tab_ids.iter().cloned());
        tabs.chain(over_gate).any(|(stack, root)| {
            let entries = stack.entries();
            entries.iter().take(nav_state::written(entries, Some(&root))).any(|written| written.id == entry)
        })
    }

    /// What the screen of `entry` is called in saved state. `RouterHost` keeps the state of the screen under it.
    #[doc(hidden)]
    #[must_use]
    pub fn saved_name(&self, entry: EntryId) -> String {
        self.saved.of(entry)
    }

    fn stack_mut(&mut self) -> &mut EntryStack<R> {
        match &mut self.gate {
            Some(gate) if gate.active => &mut gate.stack,
            _ => &mut self.tabs[self.active_tab],
        }
    }

    /// Returns the index of the currently selected tab.
    #[inline]
    pub fn active_tab(&self) -> usize {
        self.active_tab
    }

    /// Returns the total number of tabs managed by this router.
    #[inline]
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Returns the current navigation stack depth (minimum `1`).
    #[inline]
    pub fn depth(&self) -> usize {
        self.stack().len()
    }

    /// Returns `true` if more than one route is stacked and the top one can pop.
    #[inline]
    pub fn can_pop(&self) -> bool {
        self.stack().len() > 1
    }

    /// Returns the currently presented bottom sheet, if any.
    #[inline]
    pub fn active_sheet(&self) -> Option<&SheetPresentation> {
        self.active_sheet.as_ref()
    }

    /// Returns native [`MutationOp`]s queued by recent router transitions that have not yet been
    /// drained into the frame diff queue.
    #[inline]
    pub fn pending_ops(&self) -> &[MutationOp] {
        &self.pending_ops
    }

    /// Returns `true` if the most recent [`RouterEvent::DeepLink`] parsed and navigated cleanly.
    #[inline]
    pub fn last_deep_link_matched(&self) -> bool {
        self.last_deep_link_matched
    }

    /// Returns `true` while an installed auth gate is denying access (showing its fallback route).
    #[inline]
    pub fn is_gated(&self) -> bool {
        self.gate.as_ref().is_some_and(|g| g.active)
    }
}

/// Events dispatched into [`RouterBloc<R>`] to drive native navigation and modal sheets.
#[derive(Clone, Debug, PartialEq)]
pub enum RouterEvent<R: Route> {
    /// Pushes `route` onto the active tab's navigation stack.
    Push {
        /// Destination route.
        route: R,
        /// Whether to animate the native platform transition.
        animated: bool,
    },
    /// Presents `route` modally above the active tab's navigation stack.
    Present {
        /// Modal destination route.
        route: R,
        /// Whether to animate the modal presentation.
        animated: bool,
    },
    /// Dismisses the topmost modal route and everything pushed from it (no-op without one).
    Dismiss {
        /// Whether to animate the modal dismissal.
        animated: bool,
    },
    /// Pops the top route from the active tab's stack (no-op if already at the root route).
    Pop {
        /// Whether to animate the native platform pop transition.
        animated: bool,
    },
    /// Pops back to the root route of the active tab.
    PopToRoot {
        /// Whether to animate the native platform pop transitions.
        animated: bool,
    },
    /// Replaces the current top route on the active tab without growing stack depth.
    Replace {
        /// Replacement route.
        route: R,
    },
    /// Switches the active tab index (clamped/ignored if out of bounds).
    SwitchTab {
        /// Zero-based destination tab index.
        index: usize,
    },
    /// Records an open bottom sheet for the app to show; see [`Router::present_sheet`].
    PresentSheet {
        /// Stable sheet identifier.
        id: String,
        /// Normalized detent heights in `(0.0, 1.0]`.
        detents: Vec<f32>,
    },
    /// Dismisses the currently presented bottom sheet, if any.
    DismissSheet,
    /// Parses an incoming URL via [`Route::parse_deep_link`] and pushes it onto the active stack.
    DeepLink {
        /// Raw deep link URL string.
        url: String,
    },
    /// Installs an auth gate: a `fn() -> bool` predicate and the `fallback` route shown while it
    /// returns `false`. Evaluated immediately on install.
    InstallGate {
        /// Access predicate; `false` switches the active view to `fallback`.
        predicate: GatePredicate,
        /// Route displayed while access is denied.
        fallback: R,
    },
    /// Re-evaluates the installed auth gate (dispatch after a sign-in/sign-out state change).
    EvaluateGate,
    /// Clears queued native [`MutationOp`]s after they have been flushed into [`Runtime`].
    ClearPendingOps,
    /// `scion dev` puts the stacks from before a hot reload back.
    #[doc(hidden)]
    Restored(Box<RouterState<R>>),
    /// Clears recently removed [`EntryId`]s after pending result waiters have been settled.
    ClearDroppedEntries,
}

/// Native ops kept for a host that may ask for them ([`Router::flush_to_runtime`]). Most apps never
/// do, and the oldest of theirs go.
const MAX_PENDING_OPS: usize = 256;

/// [`Bloc`] implementation backing [`Router<R>`].
pub struct RouterBloc<R: Route>(std::marker::PhantomData<fn() -> R>);

impl<R: Route> Bloc for RouterBloc<R> {
    type State = RouterState<R>;
    type Event = RouterEvent<R>;

    fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
        // Navigation never outruns a sign-out that nobody reported with `EvaluateGate`.
        if matches!(
            event,
            RouterEvent::Push { .. }
                | RouterEvent::Present { .. }
                | RouterEvent::Replace { .. }
                | RouterEvent::SwitchTab { .. }
                | RouterEvent::PresentSheet { .. }
                | RouterEvent::DeepLink { .. }
        ) {
            let was_open = !state.is_gated();
            close_gate(state);
            // The gate closing is the answer to this request; a link is kept for later below.
            if was_open
                && state.is_gated()
                && !matches!(event, RouterEvent::DeepLink { .. } | RouterEvent::SwitchTab { .. })
            {
                return Effect::none();
            }
        }
        match event {
            RouterEvent::Push { route, animated } => {
                let route_id = route.route_id();
                let title = route.title();
                state.stack_mut().push(route, false);
                state.last_transition = TransitionKind::Push;
                state.last_animated = animated;
                state.revision = state.revision.wrapping_add(1);
                state.pending_ops.push(MutationOp::PushRoute {
                    route_id,
                    title,
                    animated,
                });
            }
            RouterEvent::Present { route, animated } => {
                let route_id = route.route_id();
                let title = route.title();
                state.stack_mut().push(route, true);
                state.last_transition = TransitionKind::Present;
                state.last_animated = animated;
                state.revision = state.revision.wrapping_add(1);
                state.pending_ops.push(MutationOp::PushRoute {
                    route_id,
                    title,
                    animated,
                });
            }
            RouterEvent::Dismiss { animated } => {
                if let Some(depth) = state.stack_mut().modal_depth().filter(|depth| *depth > 0) {
                    let dropped = state.stack_mut().truncate(depth);
                    state.pending_ops.extend(dropped.iter().map(|_| MutationOp::PopRoute { animated }));
                    state.dropped_entries.extend(dropped.into_iter().map(|e| e.id));
                    state.last_transition = TransitionKind::Dismiss;
                    state.last_animated = animated;
                    state.revision = state.revision.wrapping_add(1);
                }
            }
            RouterEvent::Pop { animated } => {
                let stack = state.stack_mut();
                if stack.len() > 1
                    && let Some(popped) = stack.pop()
                {
                    let was_modal = popped.modal;
                    state.dropped_entries.push(popped.id);
                    state.last_transition = if was_modal {
                        TransitionKind::Dismiss
                    } else {
                        TransitionKind::Pop
                    };
                    state.last_animated = animated;
                    state.revision = state.revision.wrapping_add(1);
                    state.pending_ops.push(MutationOp::PopRoute { animated });
                }
            }
            RouterEvent::PopToRoot { animated } => {
                let dropped = state.stack_mut().truncate(1);
                let popped = dropped.len();
                let was_modal = dropped.last().is_some_and(|e| e.modal);
                state.dropped_entries.extend(dropped.into_iter().map(|e| e.id));
                if popped > 0 {
                    state.last_transition = if was_modal {
                        TransitionKind::Dismiss
                    } else {
                        TransitionKind::Pop
                    };
                    state.last_animated = animated;
                    state.revision = state.revision.wrapping_add(1);
                }
                for _ in 0..popped {
                    state.pending_ops.push(MutationOp::PopRoute { animated });
                }
            }
            RouterEvent::Replace { route } => {
                let route_id = route.route_id();
                let title = route.title();
                if let Some(old) = state.stack_mut().replace_top(route) {
                    state.dropped_entries.push(old.id);
                }
                state.last_transition = TransitionKind::Replace;
                state.last_animated = false;
                state.revision = state.revision.wrapping_add(1);
                state.pending_ops.push(MutationOp::PushRoute {
                    route_id,
                    title,
                    animated: false,
                });
            }
            RouterEvent::SwitchTab { index } => {
                if index < state.tabs.len() && index != state.active_tab {
                    state.active_tab = index;
                    state.last_transition = TransitionKind::SwitchTab;
                    state.last_animated = false;
                    state.revision = state.revision.wrapping_add(1);
                }
            }
            RouterEvent::PresentSheet { id, detents } => {
                let normalized: Vec<f32> = if detents.is_empty() {
                    vec![0.5, 1.0]
                } else {
                    detents
                        .into_iter()
                        .map(|d| d.clamp(0.1, 1.0))
                        .collect()
                };
                state.active_sheet = Some(SheetPresentation {
                    id: id.clone(),
                    detents: normalized.clone(),
                });
                state.pending_ops.push(MutationOp::PresentSheet {
                    sheet_id: id,
                    detents: normalized,
                    animated: true,
                });
            }
            RouterEvent::DismissSheet => {
                if state.active_sheet.take().is_some() {
                    state
                        .pending_ops
                        .push(MutationOp::DismissSheet { animated: true });
                }
            }
            RouterEvent::DeepLink { url } => {
                if let Some(target) = R::parse_deep_link_stack(&url)
                    && !target.routes.is_empty()
                {
                    state.last_deep_link_matched = true;
                    // Whoever follows a link wants to see its screen, not a sheet that was open over another one.
                    if state.active_sheet.take().is_some() {
                        state.pending_ops.push(MutationOp::DismissSheet { animated: true });
                    }
                    let tab_idx = target
                        .tab
                        .filter(|&i| i < state.tabs.len())
                        .unwrap_or(state.active_tab);
                    let switched = tab_idx != state.active_tab;
                    if switched {
                        state.active_tab = tab_idx;
                    }
                    let mut changed = switched;
                    if target.replace_stack {
                        let dropped = state.tabs[tab_idx].replace_all(target.routes);
                        state.dropped_entries.extend(dropped.into_iter().map(|e| e.id));
                        changed = true;
                    } else if target.routes.len() == 1 {
                        let route = target.routes.into_iter().next().unwrap();
                        let already_top = state.tabs[tab_idx]
                            .routes()
                            .last()
                            .is_some_and(|top| top == &route);
                        if !already_top {
                            state.tabs[tab_idx].push(route, false);
                            changed = true;
                        }
                    } else {
                        for route in target.routes {
                            state.tabs[tab_idx].push(route, false);
                        }
                        changed = true;
                    }
                    if changed && !state.is_gated() {
                        let top = state.tabs[tab_idx].routes().last().unwrap();
                        let route_id = top.route_id();
                        let title = top.title();
                        state.last_transition = if target.replace_stack || switched {
                            TransitionKind::Replace
                        } else {
                            TransitionKind::Push
                        };
                        state.last_animated = !target.replace_stack && !switched;
                        state.revision = state.revision.wrapping_add(1);
                        state.pending_ops.push(MutationOp::PushRoute {
                            route_id,
                            title,
                            animated: true,
                        });
                    }
                } else {
                    state.last_deep_link_matched = false;
                }
            }
            RouterEvent::InstallGate {
                predicate,
                fallback,
            } => {
                // An app that is built again, for another appearance, installs its gate again. What is open over it stays:
                // a sign-up goes on where it was.
                let open = state.gate.take().filter(|gate| gate.active && gate.fallback == fallback);
                state.gate = Some(RouteGate {
                    predicate,
                    fallback,
                    active: open.is_some(),
                    stack: open.map_or_else(EntryStack::new, |gate| gate.stack),
                });
                apply_gate(state);
                // An open one had nothing over it, and one that closes later starts at its own screen.
                state.over_gate.clear();
            }
            RouterEvent::EvaluateGate => {
                apply_gate(state);
            }
            RouterEvent::ClearPendingOps => {
                state.pending_ops.clear();
            }
            RouterEvent::Restored(restored) => *state = *restored,
            RouterEvent::ClearDroppedEntries => {
                state.dropped_entries.clear();
            }
        }
        let excess = state.pending_ops.len().saturating_sub(MAX_PENDING_OPS);
        state.pending_ops.drain(..excess);
        Effect::none()
    }
}

/// Lightweight, `Copy` handle to a native Stack, Tabs & Bottom Sheet router backed by a
/// [`Store<RouterBloc<R>>`].
///
/// Closures and native button callbacks can capture `Router<R>` directly (`move || router.push(...)`)
/// with zero `Rc::clone` boilerplate.
pub struct Router<R: Route> {
    store: Store<RouterBloc<R>>,
}

impl<R: Route> Copy for Router<R> {}

impl<R: Route> Clone for Router<R> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: Route> fmt::Debug for Router<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Router").field("store", &self.store).finish()
    }
}

impl<R: Route> PartialEq for Router<R> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.store == other.store
    }
}

impl<R: Route> Eq for Router<R> {}

/// Where the app is, as text: every tab's stack, the tab that is open and the sheet. It is part of
/// [`Runtime::snapshot_state`], and the same text `scion dev` carries a router across a hot reload.
mod nav_state {
    use super::{
        EntryStack, MutationOp, Route, RouteEntry, RouterState, SavedEntry, SavedNames, SheetPresentation, TransitionKind,
        waits_for_a_result,
    };
    use scion_core::Restore;

    /// The process and the id of the open tab, the sheet, the stack over a closed gate, and those of the tabs by id.
    type Saved = ((u32, (String, u32)), (Option<(String, Vec<f32>)>, (Vec<SavedEntry>, Vec<(String, Vec<SavedEntry>)>)));

    /// The id of tab `index`, and which one of that id it is.
    fn tab_name<R: Route>(state: &RouterState<R>, index: usize) -> (String, u32) {
        let id = state.tab_ids.get(index).cloned().unwrap_or_default();
        let before = state.tab_ids.iter().take(index).filter(|other| **other == id).count();
        (id, u32::try_from(before).unwrap_or(u32::MAX))
    }

    /// How many screens of a stack are written down, from the bottom: up to the first that must not be, or that nothing
    /// could be made of again. `root` is what the app itself puts at the bottom.
    pub(super) fn written<R: Route>(entries: &[RouteEntry<R>], root: Option<&str>) -> usize {
        let goes = |(depth, entry): (usize, &RouteEntry<R>)| {
            let id = entry.route.route_id();
            let is_made_again = (depth == 0 && root == Some(id.as_str())) || R::from_route_id(&id).as_ref() == Some(&entry.route);
            // The one who waits for its answer is gone when the app comes back.
            entry.route.comes_back() && is_made_again && !waits_for_a_result(entry.id)
        };
        entries.iter().enumerate().take_while(|entry| goes(*entry)).count()
    }

    pub(super) fn encode<R: Route>(state: &RouterState<R>) -> String {
        encode_with(state, written)
    }

    /// Everything, for a hot reload: it stays in the memory of the app.
    #[cfg(debug_assertions)]
    pub(super) fn encode_all<R: Route>(state: &RouterState<R>) -> String {
        encode_with(state, |entries, _| entries.len())
    }

    fn encode_with<R: Route>(state: &RouterState<R>, written: fn(&[RouteEntry<R>], Option<&str>) -> usize) -> String {
        let entry = |entry: &RouteEntry<R>| (state.saved.of(entry.id), (entry.modal, entry.route.route_id()));
        let stack = |stack: &EntryStack<R>, root: Option<&str>| {
            let entries = stack.entries();
            entries.iter().take(written(entries, root)).map(entry).collect::<Vec<_>>()
        };
        let gate = state.gate.as_ref().filter(|gate| gate.active);
        let over_gate = gate.map(|gate| stack(&gate.stack, Some(&gate.fallback.route_id())));
        // A sheet goes with the screen it is open over.
        let top = match gate {
            Some(gate) => (&gate.stack, Some(gate.fallback.route_id())),
            None => (&state.tabs[state.active_tab], state.tab_ids.get(state.active_tab).cloned()),
        };
        let is_top_written = written(top.0.entries(), top.1.as_deref()) == top.0.entries().len();
        let sheet = state.active_sheet.as_ref().filter(|_| is_top_written).map(|sheet| (sheet.id.clone(), sheet.detents.clone()));
        let tabs = state.tabs.iter().zip(&state.tab_ids).map(|(tab, id)| (id.clone(), stack(tab, Some(id)))).collect();
        let stacks = (over_gate.unwrap_or_else(|| state.over_gate.clone()), tabs);
        let saved: Saved = ((state.saved.process, tab_name(state, state.active_tab)), (sheet, stacks));
        saved.save()
    }

    /// `state` with the stacks that `raw` tells of, and the ids of the routes that nothing can be made of. A gate stays
    /// what it is: it covers the stacks and does not change them.
    ///
    /// `None` for a text that [`encode`] did not write.
    pub(super) fn decode<R: Route>(state: &RouterState<R>, raw: &str) -> Option<(RouterState<R>, Vec<String>)> {
        let ((process, active), (sheet, (over_gate, mut tabs))) = Saved::restore(raw)?;
        let mut next = state.clone();
        let mut missing = Vec::new();
        next.saved = SavedNames { process: process.wrapping_add(1), ..SavedNames::default() };
        next.over_gate = over_gate;
        // By the id of the tab. One the app no longer has is left out, and a new one is at its root.
        for (stack, id) in next.tabs.iter_mut().zip(&state.tab_ids) {
            let Some(at) = tabs.iter().position(|(saved, _)| saved == id) else { continue };
            let (_, saved) = tabs.remove(at);
            let (restored, unknown) = EntryStack::restored(saved, stack.routes().first(), &mut next.saved);
            missing.extend(unknown);
            if restored.len() > 0 {
                next.pending_ops.extend(restored.routes().iter().skip(1).map(|route| MutationOp::PushRoute {
                    route_id: route.route_id(),
                    title: route.title(),
                    animated: false,
                }));
                next.dropped_entries.extend(stack.entries().iter().map(|entry| entry.id));
                *stack = restored;
            }
        }
        if let Some(index) = (0..next.tabs.len()).find(|index| tab_name(state, *index) == active) {
            next.active_tab = index;
        }
        next.active_sheet = sheet.map(|(id, detents)| SheetPresentation { id, detents });
        next.last_transition = TransitionKind::Replace;
        next.last_animated = false;
        next.revision = next.revision.wrapping_add(1);
        Some((next, missing))
    }
}

/// Hot-reload snapshot of a router, which is the same text as [`nav_state`].
#[cfg(debug_assertions)]
mod hot {
    use super::{Route, Router, RouterEvent, nav_state};

    type Parts = (
        String,
        Box<dyn Fn() -> Option<String>>,
        Box<dyn Fn(&mut scion_core::Runtime, &str) -> Result<(), String>>,
    );

    /// The extra's name, encoder and restorer.
    pub(super) fn parts<R: Route>(router: Router<R>) -> Parts {
        (
            format!("router:{}", std::any::type_name::<R>()),
            Box::new(move || Some(router.store.with_state(nav_state::encode_all))),
            Box::new(move |rt, raw| {
                rt.enter(|| {
                    let decoded = router.store.with_state(|state| nav_state::decode(state, raw));
                    let (state, missing) = decoded.ok_or("unreadable router snapshot")?;
                    router.store.dispatch(RouterEvent::Restored(Box::new(state)));
                    if missing.is_empty() {
                        return Ok(());
                    }
                    Err(format!("route(s) {missing:?} cannot be rebuilt from their id; implement Route::from_route_id"))
                })
            }),
        )
    }
}

impl<R: Route> Router<R> {
    /// Has the stacks come back after the system ended the app ([`Runtime::persist_store`]). A router whose app was
    /// brought back is where it was as soon as it is made, so that a gate and a link that come next find it there.
    fn lasting(self, rt: &Runtime) -> Self {
        let made = rt.enter(|| self.store.with_state(RouterState::clone));
        rt.persist_store(rt.free_key(&Self::saved_as()), self.store, nav_state::encode, Self::reader(made));
        self.hot(rt)
    }

    /// A second router of the same routes gets a key of its own, by the order they are made in.
    fn saved_as() -> String {
        format!("scion:router:{}", std::any::type_name::<R>())
    }

    fn reader(made: RouterState<R>) -> impl Fn(&str) -> Option<RouterState<R>> {
        move |raw| {
            let (state, missing) = nav_state::decode(&made, raw)?;
            #[cfg(debug_assertions)]
            for id in missing {
                eprintln!("[scion] the screen {id:?} was open and cannot be opened again: Route::from_route_id does not know it");
            }
            #[cfg(not(debug_assertions))]
            drop(missing);
            Some(state)
        }
    }

    fn hot(self, rt: &Runtime) -> Self {
        #[cfg(debug_assertions)]
        {
            let (name, encode, restore) = hot::parts(self);
            rt.register_hot_extra(name, encode, restore);
            probe::note(self);
        }
        #[cfg(not(debug_assertions))]
        let _ = rt;
        self
    }

    /// Registers a single-tab [`Router<R>`] inside `rt` rooted at `initial_route`.
    pub fn new(rt: &Runtime, initial_route: R) -> Self {
        let store = rt.create_store::<RouterBloc<R>>(RouterState::single(initial_route));
        Self { store }.lasting(rt)
    }

    /// Registers a multi-tab [`Router<R>`] inside `rt` with one root route per tab.
    pub fn with_tabs(rt: &Runtime, tab_roots: Vec<R>) -> Self {
        let store = rt.create_store::<RouterBloc<R>>(RouterState::with_tabs(tab_roots));
        Self { store }.lasting(rt)
    }

    /// Registers a single-tab [`Router<R>`] inside a [`UiContext`].
    pub fn create(cx: &mut UiContext<'_>, initial_route: R) -> Self {
        let made = RouterState::single(initial_route);
        let store = cx.create_store::<RouterBloc<R>>(made.clone());
        cx.persist_store(cx.free_key(&Self::saved_as()), store, nav_state::encode, Self::reader(made));
        let router = Self { store };
        #[cfg(debug_assertions)]
        {
            let (name, encode, restore) = hot::parts(router);
            cx.register_hot_extra(name, encode, restore);
            probe::note(router);
        }
        router
    }

    /// Registers a multi-tab [`Router<R>`] inside a [`UiContext`].
    pub fn create_with_tabs(cx: &mut UiContext<'_>, tab_roots: Vec<R>) -> Self {
        let made = RouterState::with_tabs(tab_roots);
        let store = cx.create_store::<RouterBloc<R>>(made.clone());
        cx.persist_store(cx.free_key(&Self::saved_as()), store, nav_state::encode, Self::reader(made));
        let router = Self { store };
        #[cfg(debug_assertions)]
        {
            let (name, encode, restore) = hot::parts(router);
            cx.register_hot_extra(name, encode, restore);
            probe::note(router);
        }
        router
    }

    /// Retrieves the singleton [`Router<R>`] registered in the active [`Runtime`].
    pub fn from_runtime(rt: &Runtime) -> Self {
        Self {
            store: rt.use_store::<RouterBloc<R>>(),
        }
    }

    /// Retrieves the singleton [`Router<R>`] inside a [`UiContext`].
    pub fn from_context(cx: &UiContext<'_>) -> Self {
        Self {
            store: cx.use_store::<RouterBloc<R>>(),
        }
    }

    /// Returns the underlying BLoC [`Store<RouterBloc<R>>`].
    #[inline]
    pub fn store(self) -> Store<RouterBloc<R>> {
        self.store
    }

    fn flush_dropped(self, resolved: Option<(EntryId, Box<dyn Any>)>) {
        let dropped = self.store.with_state(|s| s.dropped_entries.clone());
        if !dropped.is_empty() {
            self.store.dispatch(RouterEvent::ClearDroppedEntries);
            settle_dropped(&dropped, resolved);
        }
    }

    /// Pushes `route` onto the active tab's navigation stack with native transition animation.
    pub fn push(self, route: R) {
        self.push_animated(route, true);
    }

    /// Pushes `route` onto the active tab's navigation stack with explicit animation control.
    pub fn push_animated(self, route: R, animated: bool) {
        self.store.dispatch(RouterEvent::Push { route, animated });
        self.flush_dropped(None);
    }

    /// Presents `route` modally above the active tab's navigation stack with animation.
    pub fn present(self, route: R) {
        self.present_animated(route, true);
    }

    /// Presents `route` modally with explicit animation control.
    pub fn present_animated(self, route: R, animated: bool) {
        self.store.dispatch(RouterEvent::Present { route, animated });
        self.flush_dropped(None);
    }

    /// Dismisses the topmost modal route with animation, together with everything pushed from it.
    /// Without a modal route it does nothing.
    pub fn dismiss(self) {
        self.dismiss_animated(true);
    }

    /// [`Self::dismiss`] with explicit animation control.
    pub fn dismiss_animated(self, animated: bool) {
        self.store.dispatch(RouterEvent::Dismiss { animated });
        self.flush_dropped(None);
    }

    /// Pushes `route` and invokes `on_result(Some(value))` when that entry pops via
    /// [`Self::pop_with`], or `on_result(None)` if it is popped, replaced, or closed without a
    /// result.
    pub fn push_for_result<T: 'static>(
        self,
        route: R,
        on_result: impl FnOnce(Option<T>) + 'static,
    ) {
        let before = self.top_entry().id;
        self.push(route);
        let after = self.top_entry().id;
        if after == before {
            on_result(None);
            return;
        }
        PENDING_RESULTS.with(|map| {
            map.borrow_mut().insert(
                after,
                Box::new(move |val| {
                    on_result(val.and_then(|b| b.downcast::<T>().ok()).map(|b| *b));
                }),
            );
        });
    }

    /// Presents `route` modally and invokes `on_result(Some(value))` when it closes via
    /// [`Self::pop_with`], or `on_result(None)` if dismissed without a result.
    pub fn present_for_result<T: 'static>(
        self,
        route: R,
        on_result: impl FnOnce(Option<T>) + 'static,
    ) {
        let before = self.top_entry().id;
        self.present(route);
        let after = self.top_entry().id;
        if after == before {
            on_result(None);
            return;
        }
        PENDING_RESULTS.with(|map| {
            map.borrow_mut().insert(
                after,
                Box::new(move |val| {
                    on_result(val.and_then(|b| b.downcast::<T>().ok()).map(|b| *b));
                }),
            );
        });
    }

    /// Pops the top route (stack or modal) and delivers `Some(result)` to its
    /// [`Self::push_for_result`] or [`Self::present_for_result`] callback, if one is waiting.
    pub fn pop_with<T: 'static>(self, result: T) {
        self.pop_with_animated(result, true);
    }

    /// Like [`Self::pop_with`] with explicit animation control.
    pub fn pop_with_animated<T: 'static>(self, result: T, animated: bool) {
        let top = self.top_entry().id;
        if !self.can_pop() {
            return;
        }
        self.store.dispatch(RouterEvent::Pop { animated });
        self.flush_dropped(Some((top, Box::new(result))));
    }

    /// Pops the top route from the active tab's navigation stack with animation.
    pub fn pop(self) {
        self.pop_animated(true);
    }

    /// Pops the top route from the active tab's navigation stack with explicit animation control.
    pub fn pop_animated(self, animated: bool) {
        self.store.dispatch(RouterEvent::Pop { animated });
        self.flush_dropped(None);
    }

    /// Pops all pushed routes on the active tab back to its root route.
    pub fn pop_to_root(self, animated: bool) {
        self.store.dispatch(RouterEvent::PopToRoot { animated });
        self.flush_dropped(None);
    }

    /// Replaces the top route on the active tab without increasing stack depth.
    pub fn replace(self, route: R) {
        self.store.dispatch(RouterEvent::Replace { route });
        self.flush_dropped(None);
    }

    /// Switches to the tab at `index`, preserving every tab's independent navigation stack.
    pub fn switch_tab(self, index: usize) {
        self.store.dispatch(RouterEvent::SwitchTab { index });
        self.flush_dropped(None);
    }

    /// Records that the sheet `sheet_id` is open. **It puts nothing on screen**: show a
    /// `scion_ui::BottomSheet` while [`Self::select_sheet_id`] names it, or [`Self::present`] a route.
    ///
    /// The router closes it with [`Self::dismiss_sheet`], and by itself when a gate closes over it. The
    /// detents are kept in [`Self::active_sheet`]. The native op behind it opens an empty sheet, on iOS
    /// only, for an app that calls [`Self::flush_to_runtime`].
    pub fn present_sheet(self, sheet_id: impl Into<String>, detents: Vec<f32>) {
        self.store.dispatch(RouterEvent::PresentSheet {
            id: sheet_id.into(),
            detents,
        });
        self.flush_dropped(None);
    }

    /// Records that no sheet is open any more.
    pub fn dismiss_sheet(self) {
        self.store.dispatch(RouterEvent::DismissSheet);
    }

    /// Attempts to parse `url` via [`Route::parse_deep_link_stack`] (falling back to
    /// [`Route::parse_deep_link`]) and navigate to the resolved target. The sheet of [`Self::present_sheet`] closes.
    ///
    /// Returns `true` if `url` matched a valid route, or `false` if ignored.
    pub fn handle_deep_link(self, url: &str) -> bool {
        self.store.dispatch(RouterEvent::DeepLink {
            url: url.to_string(),
        });
        self.flush_dropped(None);
        self.store.with_state(|s| s.last_deep_link_matched())
    }

    /// Installs an authentication gate: while `predicate()` returns `false`, `fallback` (e.g. a
    /// login screen) covers every tab; when it returns `true` again (after
    /// [`Router::refresh_gate`]), the tabs are shown as they were.
    ///
    /// Navigating re-checks the predicate, so a push after an unreported sign-out shows the
    /// fallback instead. While the gate is closed, pushes stack on the fallback (sign-up,
    /// password reset), and a deep link waits on the tab until access is restored: open links and
    /// notifications with [`Router::handle_deep_link`], not [`Router::push`].
    ///
    /// `predicate` is a plain `fn() -> bool` (a non-capturing closure coerces), typically reading
    /// a global auth `Store` via `Store::from_runtime`. Evaluated immediately on install.
    pub fn gate(self, predicate: fn() -> bool, fallback: R) {
        self.store.dispatch(RouterEvent::InstallGate {
            predicate: GatePredicate(predicate),
            fallback,
        });
        self.flush_dropped(None);
    }

    /// Re-evaluates the installed auth gate. Dispatch this right after the auth state changes
    /// (sign-in or sign-out) so the router shows the fallback or restores the primary stack.
    pub fn refresh_gate(self) {
        self.store.dispatch(RouterEvent::EvaluateGate);
        self.flush_dropped(None);
    }

    /// Returns `true` while the installed auth gate is denying access (showing its fallback).
    pub fn is_gated(self) -> bool {
        self.store.with_state(|s| s.is_gated())
    }

    /// Returns a clone of the currently active top route.
    pub fn current(self) -> R {
        self.store.with_state(|s| s.current().clone())
    }

    /// Returns a clone of the currently active top [`RouteEntry`].
    pub fn top_entry(self) -> RouteEntry<R> {
        self.store.with_state(|s| s.top_entry().clone())
    }

    /// Returns a clone of the visible navigation stack entries (bottom to top).
    pub fn entries(self) -> Vec<RouteEntry<R>> {
        self.store.with_state(|s| s.entries().to_vec())
    }

    /// Returns `true` while the visible screen was presented modally, or was pushed from one that was.
    pub fn is_modal(self) -> bool {
        self.store.with_state(RouterState::is_modal)
    }

    /// Returns the total number of tabs managed by this router.
    pub fn tab_count(self) -> usize {
        self.store.with_state(RouterState::tab_count)
    }

    /// Returns the active tab index.
    pub fn active_tab(self) -> usize {
        self.store.with_state(|s| s.active_tab())
    }

    /// Returns the current navigation stack depth on the active tab.
    pub fn depth(self) -> usize {
        self.store.with_state(|s| s.depth())
    }

    /// Returns `true` if the active tab can pop back.
    pub fn can_pop(self) -> bool {
        self.store.with_state(|s| s.can_pop())
    }

    /// Returns the currently active bottom sheet presentation, if any.
    pub fn active_sheet(self) -> Option<SheetPresentation> {
        self.store.with_state(|s| s.active_sheet().cloned())
    }

    /// Creates a fine-grained [`Selector<R>`] tracking only the active top route.
    pub fn select_current(self) -> Selector<R> {
        self.store.select(|s| s.current().clone())
    }

    /// Creates a fine-grained [`Selector<RouteEntry<R>>`] tracking the active top stack entry.
    pub fn select_top_entry(self) -> Selector<RouteEntry<R>> {
        self.store.select(|s| s.top_entry().clone())
    }

    /// Creates a fine-grained [`Selector<usize>`] tracking only the active tab index.
    pub fn select_tab(self) -> Selector<usize> {
        self.store.select(|s| s.active_tab())
    }

    /// Creates a fine-grained [`Selector<Option<String>>`] tracking only the active sheet ID.
    pub fn select_sheet_id(self) -> Selector<Option<String>> {
        self.store
            .select(|s| s.active_sheet().map(|sheet| sheet.id.clone()))
    }

    /// Drains all native [`MutationOp`]s queued by router transitions since the last drain.
    pub fn drain_native_ops(self) -> Vec<MutationOp> {
        let ops = self.store.with_state(|s| s.pending_ops().to_vec());
        if !ops.is_empty() {
            self.store.dispatch(RouterEvent::ClearPendingOps);
        }
        ops
    }

    /// Hands the queued navigation [`MutationOp`]s to `rt`, whose next flush sends them to the host.
    /// An app with a `RouterHost` never needs this: its screens and transitions are drawn from the
    /// router's state.
    ///
    /// iOS and the web ignore a push and a pop. Android slides the whole window a little way, and a
    /// push names the activity after [`Route::title`]; a pop leaves that name as it is. Android keeps
    /// no list of these routes, so the back button does not undo a push that was handed over here. It
    /// goes to what is open over the page, then to the page of a `RouterHost` or a screen with
    /// `predictive_back`. With none of them the activity ends.
    pub fn flush_to_runtime(self, rt: &mut Runtime) -> usize {
        let ops = rt.enter(|| self.drain_native_ops());
        let count = ops.len();
        for op in ops {
            rt.push_mutation_op(op);
        }
        count
    }
}

/// A typed path segment parsed from a deep-link URL (`{id}` capture).
pub trait FromSegment: Sized {
    /// Parses one URL path segment into `Self`, returning `None` on a type mismatch.
    fn from_segment(segment: &str) -> Option<Self>;
}

impl FromSegment for String {
    #[inline]
    fn from_segment(segment: &str) -> Option<Self> {
        Some(segment.to_string())
    }
}

impl FromSegment for i64 {
    #[inline]
    fn from_segment(segment: &str) -> Option<Self> {
        segment.parse().ok()
    }
}

impl FromSegment for u64 {
    #[inline]
    fn from_segment(segment: &str) -> Option<Self> {
        segment.parse().ok()
    }
}

impl FromSegment for bool {
    #[inline]
    fn from_segment(segment: &str) -> Option<Self> {
        segment.parse().ok()
    }
}

/// Strips a `scheme://` (or `scheme://host`-less) prefix and any query/fragment, returning the
/// bare path used for pattern matching.
fn url_path(url: &str) -> &str {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let path = after_scheme
        .split(['?', '#'])
        .next()
        .unwrap_or(after_scheme);
    path.trim_matches('/')
}

/// Matches `path` against `template` (e.g. `"products/{id}"`), returning the captured dynamic
/// segments in order, or `None` if the shape does not match.
fn match_template(template: &str, path: &str) -> Option<Vec<String>> {
    let t: Vec<&str> = template
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let p: Vec<&str> = path
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if t.len() != p.len() {
        return None;
    }
    let mut caps = Vec::new();
    for (tt, pp) in t.iter().zip(p.iter()) {
        if tt.starts_with('{') && tt.ends_with('}') {
            caps.push((*pp).to_string());
        } else if tt != pp {
            return None;
        }
    }
    Some(caps)
}

/// A typed deep-link routing table mapping URL path patterns to a user route enum `R`.
///
/// Register patterns with typed captures and resolve an incoming URL to a route without hand
/// parsing:
///
/// ```ignore
/// let table = DeepLinkTable::new()
///     .link0("cart", || ShopRoute::Cart)
///     .link1("products/{id}", |id: u64| ShopRoute::Product(id))
///     .link2("orders/{id}/items/{sku}", |id: u64, sku: String| ShopRoute::OrderItem(id, sku));
/// assert_eq!(table.resolve_url("lippie://products/42"), Some(ShopRoute::Product(42)));
/// ```
///
/// Supported capture types (via [`FromSegment`]): `String`, `i64`, `u64`, `bool`. Patterns are
/// tried in registration order; the first shape+type match wins.
pub struct DeepLinkTable<R> {
    #[allow(clippy::type_complexity)]
    routes: Vec<Box<dyn Fn(&str) -> Option<R>>>,
}

impl<R: 'static> Default for DeepLinkTable<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: 'static> fmt::Debug for DeepLinkTable<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeepLinkTable")
            .field("routes", &self.routes.len())
            .finish()
    }
}

impl<R: 'static> DeepLinkTable<R> {
    /// Creates an empty table.
    pub fn new() -> Self {
        Self { routes: Vec::new() }
    }

    /// Registers a static (zero-capture) pattern, e.g. `"cart"`.
    pub fn link0(mut self, template: &str, make: fn() -> R) -> Self {
        let tmpl = template.to_string();
        self.routes.push(Box::new(move |path| {
            let caps = match_template(&tmpl, path)?;
            caps.is_empty().then(make)
        }));
        self
    }

    /// Registers a single-capture pattern, e.g. `"products/{id}"` with `|id: u64| ...`.
    pub fn link1<A: FromSegment + 'static>(mut self, template: &str, make: fn(A) -> R) -> Self {
        let tmpl = template.to_string();
        self.routes.push(Box::new(move |path| {
            let caps = match_template(&tmpl, path)?;
            if caps.len() != 1 {
                return None;
            }
            Some(make(A::from_segment(&caps[0])?))
        }));
        self
    }

    /// Registers a two-capture pattern, e.g. `"orders/{id}/items/{sku}"`.
    pub fn link2<A: FromSegment + 'static, B: FromSegment + 'static>(
        mut self,
        template: &str,
        make: fn(A, B) -> R,
    ) -> Self {
        let tmpl = template.to_string();
        self.routes.push(Box::new(move |path| {
            let caps = match_template(&tmpl, path)?;
            if caps.len() != 2 {
                return None;
            }
            Some(make(
                A::from_segment(&caps[0])?,
                B::from_segment(&caps[1])?,
            ))
        }));
        self
    }

    /// Resolves a bare path (`"products/42"`) to a route.
    pub fn resolve(&self, path: &str) -> Option<R> {
        let path = path.trim_matches('/');
        self.routes.iter().find_map(|r| r(path))
    }

    /// Resolves a full deep-link URL (`"lippie://products/42"`) to a route, stripping the scheme
    /// and any query/fragment first.
    pub fn resolve_url(&self, url: &str) -> Option<R> {
        self.resolve(url_path(url))
    }
}

#[cfg(all(test, debug_assertions))]
mod hot_tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Page {
        Home,
        Cart,
        Item(u32),
        Settings,
    }

    impl Route for Page {
        fn route_id(&self) -> String {
            match self {
                Self::Home => "home".into(),
                Self::Cart => "cart".into(),
                Self::Item(n) => format!("item/{n}"),
                Self::Settings => "settings".into(),
            }
        }
        fn from_route_id(id: &str) -> Option<Self> {
            match id {
                "home" => Some(Self::Home),
                "cart" => Some(Self::Cart),
                "settings" => Some(Self::Settings),
                _ => id.strip_prefix("item/")?.parse().ok().map(Self::Item),
            }
        }
    }

    #[test]
    fn tab_stacks_and_the_active_tab_survive_a_hot_reload() {
        let old = Runtime::new();
        let router = Router::with_tabs(&old, vec![Page::Home, Page::Settings]);
        router.push(Page::Cart);
        router.push(Page::Item(7));
        router.switch_tab(1);
        let snapshot = old.hot_snapshot();
        drop(old);

        let mut fresh = Runtime::new();
        let router = Router::with_tabs(&fresh, vec![Page::Home, Page::Settings]);
        let report = fresh.hot_restore(&snapshot);
        assert_eq!(report.extras, 1, "{report:?}");
        assert_eq!(fresh.enter(|| router.active_tab()), 1);
        fresh.enter(|| router.switch_tab(0));
        let stack = fresh.enter(|| router.store().with_state(|s| s.stack().to_vec()));
        assert_eq!(stack, vec![Page::Home, Page::Cart, Page::Item(7)]);
        router.flush_to_runtime(&mut fresh);
        let pushes = fresh.flush_mutations().into_iter().filter(|op| matches!(op, MutationOp::PushRoute { animated: false, .. })).count();
        assert_eq!(pushes, 2, "restored routes reach the mounter without animation");
    }
}
