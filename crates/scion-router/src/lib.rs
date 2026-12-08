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
}

/// Active native bottom sheet presentation state.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetPresentation {
    /// Stable identifier of the currently presented bottom sheet.
    pub id: String,
    /// Normalized detent heights in `(0.0, 1.0]` (e.g., `vec![0.5, 1.0]`).
    pub detents: Vec<f32>,
}

/// Immutable-by-convention state managed by [`RouterBloc<R>`].
#[derive(Clone, Debug, PartialEq)]
pub struct RouterState<R: Route> {
    tabs: Vec<Vec<R>>,
    active_tab: usize,
    active_sheet: Option<SheetPresentation>,
    pending_ops: Vec<MutationOp>,
    last_deep_link_matched: bool,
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

impl<R: Route> Router<R> {
    /// Registers a single-tab [`Router<R>`] inside `rt` rooted at `initial_route`.
    pub fn new(rt: &Runtime, initial_route: R) -> Self {
        let store = rt.create_store::<RouterBloc<R>>(RouterState::single(initial_route));
        Self { store }
    }

    /// Registers a multi-tab [`Router<R>`] inside `rt` with one root route per tab.
    pub fn with_tabs(rt: &Runtime, tab_roots: Vec<R>) -> Self {
        let store = rt.create_store::<RouterBloc<R>>(RouterState::with_tabs(tab_roots));
        Self { store }
    }

    /// Registers a single-tab [`Router<R>`] inside a [`UiContext`].
    pub fn create(cx: &UiContext<'_>, initial_route: R) -> Self {
        let store = cx.create_store::<RouterBloc<R>>(RouterState::single(initial_route));
        Self { store }
    }

    /// Registers a multi-tab [`Router<R>`] inside a [`UiContext`].
    pub fn create_with_tabs(cx: &UiContext<'_>, tab_roots: Vec<R>) -> Self {
        let store = cx.create_store::<RouterBloc<R>>(RouterState::with_tabs(tab_roots));
        Self { store }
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
