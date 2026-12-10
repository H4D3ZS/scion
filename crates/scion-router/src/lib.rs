//! Native Stack, Tabs & Bottom Sheet Router for Project Scion.
//!
//! Driven by `scion-core`'s built-in BLoC [`Store`] so route stacks, active tabs,
//! bottom sheets, and deep links participate in fine-grained [`Selector`] updates,
//! `StoreObserver` analytics, and deterministic `VirtualClock` testing—with `Copy`
//! handle ergonomics (`Router<R>`) and zero nested generic widget types.
//!
//! Native route transitions emit [`MutationOp::PushRoute`], [`MutationOp::PopRoute`],
//! [`MutationOp::PresentSheet`], and [`MutationOp::DismissSheet`] backed by
//! `UINavigationController` / `UISheetPresentationController` on iOS and
//! `OnBackInvokedCallback` / sheet overlays on Android.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fmt;

use scion_core::{Bloc, Effect, MutationOp, Runtime, Selector, Store, UiContext};

/// Application route contract implemented by user-defined route enums.
pub trait Route: Clone + PartialEq + Eq + 'static {
    /// Stable string identifier for this route (used in native transitions, deep links, and logs).
    fn route_id(&self) -> String;

    /// Optional native navigation bar title displayed by `UINavigationController` / Android back stack.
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

    /// Rebuilds a route from its [`Self::route_id`], so `scion dev` hot reloads keep the
    /// navigation stack. Defaults to [`Self::parse_deep_link`]; routes that are not deep-linkable
    /// override it (or reload back to their root).
    fn from_route_id(route_id: &str) -> Option<Self> {
        Self::parse_deep_link(route_id)
    }
}

/// Active native bottom sheet presentation state.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetPresentation {
    /// Stable identifier of the currently presented bottom sheet.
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
/// it returns `false`, and the primary stack saved for restoration.
#[derive(Clone, Debug, PartialEq)]
struct RouteGate<R: Route> {
    predicate: GatePredicate,
    fallback: R,
    saved_stack: Option<Vec<R>>,
    active: bool,
}

/// Immutable-by-convention state managed by [`RouterBloc<R>`].
#[derive(Clone, Debug, PartialEq)]
pub struct RouterState<R: Route> {
    tabs: Vec<Vec<R>>,
    active_tab: usize,
    active_sheet: Option<SheetPresentation>,
    pending_ops: Vec<MutationOp>,
    last_deep_link_matched: bool,
    gate: Option<RouteGate<R>>,
}

/// Re-evaluates an installed [`RouteGate`] against its predicate, swapping the active tab stack
/// to the fallback route when access is denied and restoring the saved primary stack when
/// access is restored. No-op when no gate is installed or its state already matches.
fn apply_gate<R: Route>(state: &mut RouterState<R>) {
    let Some(gate) = state.gate.as_ref() else {
        return;
    };
    let allowed = gate.predicate.eval();
    let active = gate.active;
    if !allowed && !active {
        let fallback = gate.fallback.clone();
        let route_id = fallback.route_id();
        let title = fallback.title();
        let saved = state.tabs[state.active_tab].clone();
        state.tabs[state.active_tab] = vec![fallback];
        if let Some(g) = state.gate.as_mut() {
            g.saved_stack = Some(saved);
            g.active = true;
        }
        state.pending_ops.push(MutationOp::PushRoute {
            route_id,
            title,
            animated: false,
        });
    } else if allowed && active {
        let saved = state.gate.as_mut().and_then(|g| {
            g.active = false;
            g.saved_stack.take()
        });
        if let Some(saved) = saved {
            state.tabs[state.active_tab] = saved;
        }
        if let Some(top) = state.tabs[state.active_tab].last().cloned() {
            state.pending_ops.push(MutationOp::PushRoute {
                route_id: top.route_id(),
                title: top.title(),
                animated: false,
            });
        }
    }
}

impl<R: Route> RouterState<R> {
    /// Creates a single-tab router state rooted at `initial_route`.
    pub fn single(initial_route: R) -> Self {
        Self {
            tabs: vec![vec![initial_route]],
            active_tab: 0,
            active_sheet: None,
            pending_ops: Vec::new(),
            last_deep_link_matched: false,
            gate: None,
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
            tabs: tab_roots.into_iter().map(|r| vec![r]).collect(),
            active_tab: 0,
            active_sheet: None,
            pending_ops: Vec::new(),
            last_deep_link_matched: false,
            gate: None,
        }
    }

    /// Returns the currently visible top route on the active tab.
    #[inline]
    pub fn current(&self) -> &R {
        self.tabs[self.active_tab]
            .last()
            .expect("each router tab stack always contains at least its root route")
    }

    /// Returns the full navigation stack for the active tab (bottom to top).
    #[inline]
    pub fn stack(&self) -> &[R] {
        &self.tabs[self.active_tab]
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

    /// Returns the current navigation stack depth on the active tab (minimum `1`).
    #[inline]
    pub fn depth(&self) -> usize {
        self.tabs[self.active_tab].len()
    }

    /// Returns `true` if the active tab has more than one route and can pop back.
    #[inline]
    pub fn can_pop(&self) -> bool {
        self.tabs[self.active_tab].len() > 1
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
    /// Presents a native bottom sheet (`UISheetPresentationController` / Android sheet overlay).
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
}

/// [`Bloc`] implementation backing [`Router<R>`].
pub struct RouterBloc<R: Route>(std::marker::PhantomData<fn() -> R>);

impl<R: Route> Bloc for RouterBloc<R> {
    type State = RouterState<R>;
    type Event = RouterEvent<R>;

    fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
        match event {
            RouterEvent::Push { route, animated } => {
                let route_id = route.route_id();
                let title = route.title();
                state.tabs[state.active_tab].push(route);
                state.pending_ops.push(MutationOp::PushRoute {
                    route_id,
                    title,
                    animated,
                });
            }
            RouterEvent::Pop { animated } => {
                let stack = &mut state.tabs[state.active_tab];
                if stack.len() > 1 {
                    stack.pop();
                    state.pending_ops.push(MutationOp::PopRoute { animated });
                }
            }
            RouterEvent::PopToRoot { animated } => {
                let stack = &mut state.tabs[state.active_tab];
                while stack.len() > 1 {
                    stack.pop();
                    state.pending_ops.push(MutationOp::PopRoute { animated });
                }
            }
            RouterEvent::Replace { route } => {
                let route_id = route.route_id();
                let title = route.title();
                let stack = &mut state.tabs[state.active_tab];
                if let Some(top) = stack.last_mut() {
                    *top = route;
                } else {
                    stack.push(route);
                }
                state.pending_ops.push(MutationOp::PushRoute {
                    route_id,
                    title,
                    animated: false,
                });
            }
            RouterEvent::SwitchTab { index } => {
                if index < state.tabs.len() && index != state.active_tab {
                    state.active_tab = index;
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
                if let Some(route) = R::parse_deep_link(&url) {
                    state.last_deep_link_matched = true;
                    let already_top = state.tabs[state.active_tab]
                        .last()
                        .is_some_and(|top| top == &route);
                    if !already_top {
                        let route_id = route.route_id();
                        let title = route.title();
                        state.tabs[state.active_tab].push(route);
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
                state.gate = Some(RouteGate {
                    predicate,
                    fallback,
                    saved_stack: None,
                    active: false,
                });
                apply_gate(state);
            }
            RouterEvent::EvaluateGate => {
                apply_gate(state);
            }
            RouterEvent::ClearPendingOps => {
                state.pending_ops.clear();
            }
        }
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

/// Hot-reload snapshot of a router: tab stacks of route ids and the active tab.
#[cfg(debug_assertions)]
mod hot {
    use super::{Route, Router, RouterEvent};

    const TAB: char = '\u{1e}';
    const ROUTE: char = '\u{1f}';

    type Parts = (
        String,
        Box<dyn Fn() -> Option<String>>,
        Box<dyn Fn(&mut scion_core::Runtime, &str) -> Result<(), String>>,
    );

    /// The extra's name, encoder and restorer.
    pub(super) fn parts<R: Route>(router: Router<R>) -> Parts {
        (
            format!("router:{}", std::any::type_name::<R>()),
            Box::new(move || Some(encode(router))),
            Box::new(move |rt, raw| restore(rt, router, raw)),
        )
    }

    fn encode<R: Route>(router: Router<R>) -> String {
        router.store.with_state(|s| {
            let tabs: Vec<String> = s.tabs.iter().map(|stack| {
                stack.iter().map(Route::route_id).collect::<Vec<_>>().join(&ROUTE.to_string())
            }).collect();
            format!("{}{TAB}{}", s.active_tab, tabs.join(&TAB.to_string()))
        })
    }

    fn restore<R: Route>(rt: &mut scion_core::Runtime, router: Router<R>, raw: &str) -> Result<(), String> {
        let mut parts = raw.split(TAB);
        let active: usize = parts.next().and_then(|a| a.parse().ok()).ok_or("unreadable router snapshot")?;
        let mut missing = Vec::new();
        for (index, stack) in parts.enumerate() {
            if index >= router.store.with_state(|s| s.tabs.len()) {
                break;
            }
            router.store.dispatch(RouterEvent::SwitchTab { index });
            router.store.dispatch(RouterEvent::PopToRoot { animated: false });
            for (depth, id) in stack.split(ROUTE).filter(|id| !id.is_empty()).enumerate() {
                let Some(route) = R::from_route_id(id) else {
                    missing.push(id.to_string());
                    break;
                };
                if depth == 0 {
                    if router.store.with_state(|s| s.current() != &route) {
                        router.store.dispatch(RouterEvent::Replace { route });
                    }
                } else {
                    router.store.dispatch(RouterEvent::Push { route, animated: false });
                }
            }
        }
        router.store.dispatch(RouterEvent::SwitchTab { index: active });
        router.flush_to_runtime(rt);
        match missing.as_slice() {
            [] => Ok(()),
            ids => Err(format!("route(s) {ids:?} cannot be rebuilt from their id; implement Route::from_route_id")),
        }
    }
}

impl<R: Route> Router<R> {
    fn hot(self, rt: &Runtime) -> Self {
        #[cfg(debug_assertions)]
        {
            let (name, encode, restore) = hot::parts(self);
            rt.register_hot_extra(name, encode, restore);
        }
        #[cfg(not(debug_assertions))]
        let _ = rt;
        self
    }

    /// Registers a single-tab [`Router<R>`] inside `rt` rooted at `initial_route`.
    pub fn new(rt: &Runtime, initial_route: R) -> Self {
        let store = rt.create_store::<RouterBloc<R>>(RouterState::single(initial_route));
        Self { store }.hot(rt)
    }

    /// Registers a multi-tab [`Router<R>`] inside `rt` with one root route per tab.
    pub fn with_tabs(rt: &Runtime, tab_roots: Vec<R>) -> Self {
        let store = rt.create_store::<RouterBloc<R>>(RouterState::with_tabs(tab_roots));
        Self { store }.hot(rt)
    }

    /// Registers a single-tab [`Router<R>`] inside a [`UiContext`].
    pub fn create(cx: &mut UiContext<'_>, initial_route: R) -> Self {
        let store = cx.create_store::<RouterBloc<R>>(RouterState::single(initial_route));
        let router = Self { store };
        #[cfg(debug_assertions)]
        {
            let (name, encode, restore) = hot::parts(router);
            cx.register_hot_extra(name, encode, restore);
        }
        router
    }

    /// Registers a multi-tab [`Router<R>`] inside a [`UiContext`].
    pub fn create_with_tabs(cx: &mut UiContext<'_>, tab_roots: Vec<R>) -> Self {
        let store = cx.create_store::<RouterBloc<R>>(RouterState::with_tabs(tab_roots));
        let router = Self { store };
        #[cfg(debug_assertions)]
        {
            let (name, encode, restore) = hot::parts(router);
            cx.register_hot_extra(name, encode, restore);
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

    /// Pushes `route` onto the active tab's navigation stack with native transition animation.
    pub fn push(self, route: R) {
        self.push_animated(route, true);
    }

    /// Pushes `route` onto the active tab's navigation stack with explicit animation control.
    pub fn push_animated(self, route: R, animated: bool) {
        self.store.dispatch(RouterEvent::Push { route, animated });
    }

    /// Pops the top route from the active tab's navigation stack with animation.
    pub fn pop(self) {
        self.pop_animated(true);
    }

    /// Pops the top route from the active tab's navigation stack with explicit animation control.
    pub fn pop_animated(self, animated: bool) {
        self.store.dispatch(RouterEvent::Pop { animated });
    }

    /// Pops all pushed routes on the active tab back to its root route.
    pub fn pop_to_root(self, animated: bool) {
        self.store.dispatch(RouterEvent::PopToRoot { animated });
    }

    /// Replaces the top route on the active tab without increasing stack depth.
    pub fn replace(self, route: R) {
        self.store.dispatch(RouterEvent::Replace { route });
    }

    /// Switches to the tab at `index`, preserving every tab's independent navigation stack.
    pub fn switch_tab(self, index: usize) {
        self.store.dispatch(RouterEvent::SwitchTab { index });
    }

    /// Presents a native modal bottom sheet (`UISheetPresentationController` / Android sheet overlay).
    pub fn present_sheet(self, sheet_id: impl Into<String>, detents: Vec<f32>) {
        self.store.dispatch(RouterEvent::PresentSheet {
            id: sheet_id.into(),
            detents,
        });
    }

    /// Dismisses the currently presented native bottom sheet, if any.
    pub fn dismiss_sheet(self) {
        self.store.dispatch(RouterEvent::DismissSheet);
    }

    /// Attempts to parse `url` via [`Route::parse_deep_link`] and navigate to the resolved route.
    ///
    /// Returns `true` if `url` matched a valid route, or `false` if ignored.
    pub fn handle_deep_link(self, url: &str) -> bool {
        self.store.dispatch(RouterEvent::DeepLink {
            url: url.to_string(),
        });
        self.store.with_state(|s| s.last_deep_link_matched())
    }

    /// Installs an authentication gate: while `predicate()` returns `false`, the active view is
    /// switched to `fallback` (e.g. a login screen) and the primary navigation stack is saved;
    /// when it returns `true` again (after [`Router::refresh_gate`]), the saved stack is restored.
    ///
    /// `predicate` is a plain `fn() -> bool` (a non-capturing closure coerces), typically reading
    /// a global auth `Store` via `Store::from_runtime`. Evaluated immediately on install.
    pub fn gate(self, predicate: fn() -> bool, fallback: R) {
        self.store.dispatch(RouterEvent::InstallGate {
            predicate: GatePredicate(predicate),
            fallback,
        });
    }

    /// Re-evaluates the installed auth gate. Dispatch this right after the auth state changes
    /// (sign-in or sign-out) so the router shows the fallback or restores the primary stack.
    pub fn refresh_gate(self) {
        self.store.dispatch(RouterEvent::EvaluateGate);
    }

    /// Returns `true` while the installed auth gate is denying access (showing its fallback).
    pub fn is_gated(self) -> bool {
        self.store.with_state(|s| s.is_gated())
    }

    /// Returns a clone of the currently active top route.
    pub fn current(self) -> R {
        self.store.with_state(|s| s.current().clone())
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

    /// Drains queued native navigation [`MutationOp`]s and enqueues them directly onto `rt`
    /// so the next `rt.flush_mutations()` forwards them to `scion-ios` / `scion-android`.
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
        let pushes = fresh.flush_mutations().into_iter().filter(|op| matches!(op, MutationOp::PushRoute { animated: false, .. })).count();
        assert_eq!(pushes, 2, "restored routes reach the mounter without animation");
    }
}
