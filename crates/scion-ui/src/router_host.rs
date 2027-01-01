//! Native-feeling screen host for [`scion_router::Router`].
//!
//! [`RouterHost`] maps typed routes to plain Rust screen-builder closures (`|cx, route| ...`) with
//! zero nested generics:
//!
//! - **Lazy tab mounting & alive tab roots:** an unvisited tab is not built until first selected;
//!   once visited, each tab's stack stays mounted (hidden + `inert`) so its local signals and
//!   scroll position survive tab switches.
//! - **Scoped screen disposal:** when a screen pops or is replaced, its [`scion_core::UiContext::keyed`]
//!   child is removed and its scope ends, disposing every signal, store, task, frame loop, and
//!   lifecycle handler it created.
//! - **Platform transitions & interruption:** on native hosts (iOS slide + 30% parallax with
//!   interactive edge-back velocity handoff; Android Material shared-axis fade + predictive back),
//!   start poses travel through `MotionKind::Animate` with [`Spring::INSTANT`] so the retained tree
//!   always stays at its final identity pose (keeping web and headless previews exact without a
//!   motion player). Reduced motion disables sliding transitions automatically.
//! - **Pages out of cards:** a page pushed with [`crate::hero::push`] grows out of the card that was touched, follows a finger
//!   back as a card, and goes into the one it came from.
//! - **OS deep links:** cold-launch and running URLs automatically forward into
//!   [`Router::handle_deep_link`] (honoring installed auth gates and deep-link stack targets).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use scion_core::{
    Align, ContainerKind, Dimension, EventKind, EventPayload, NodeBuilder, NodeId, PanEvent, ROUTE_TAG,
    Signal, SwipeDirection, UiContext, after_ms, announce_screen, dismiss_keyboard, native,
};
use scion_layout::{ABOVE_BAR_TAG, UNDER_BAR_TAG};
use scion_layout::motion::page::PAGE_SPRING;
use scion_layout::motion::{
    MotionCommand, MotionKind, MotionTransform, STACK_PARALLAX, Spring, enqueue, is_played,
    reduced_motion, spring_settle_time,
};
use scion_router::{EntryId, Route, RouteEntry, Router, RouterState, TransitionKind};

#[inline]
fn play_motion(node: NodeId, kind: MotionKind) {
    enqueue(MotionCommand {
        node,
        kind,
        haptic: None,
    });
}

use crate::components::tab_dock_with;
use crate::hero;
use crate::native::{NativeTabs, TabBadge, native_tab_bar_height};
use crate::theme::Theme;

/// Duration (ms) an exiting screen stays mounted (as `inert`) while animating off-screen.
const EXIT_SETTLE_MS: u64 = 340;
/// Height of a [`tab_dock`](crate::components::tab_dock) above the bottom inset.
const DOCK_HEIGHT: f32 = 52.0;
/// Spring used for native push/pop/modal transitions.
const TRANSITION_SPRING: Spring = Spring {
    response: 0.34,
    damping_ratio: 0.94,
};

/// Visual transition style used by [`RouterHost`] when animating route changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionStyle {
    /// Picks [`Self::Ios`] on iOS and [`Self::Material`] elsewhere.
    Auto,
    /// Horizontal slide with 30% parallax on the underlying screen and vertical modal sheet slide.
    Ios,
    /// Material 3 shared-axis horizontal slide + crossfade and vertical rise for modals.
    Material,
    /// Instant swaps with no transition motion.
    None,
}

impl TransitionStyle {
    #[inline]
    fn resolve(self) -> Self {
        match self {
            Self::Auto => {
                if cfg!(target_os = "ios") {
                    Self::Ios
                } else {
                    Self::Material
                }
            }
            other => other,
        }
    }
}

/// The tab bar of [`RouterHost::mount_with_tabs`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabBarStyle {
    /// A [`tab_dock`](crate::components::tab_dock) under the screens.
    #[default]
    Docked,
    /// The dock over the screens, which show through its glass. [`Self::Docked`] where the host has no
    /// glass, because an opaque bar over content gains nothing.
    Floating,
    /// The platform's own bar over the screens ([`NativeTabs`]). [`Self::Docked`] where the host has
    /// none, and with fewer than two tabs or more than five.
    Native,
}

impl TabBarStyle {
    /// How tall the bar is over the screens, without the bottom inset; `None` for one under them.
    fn over(self, tabs: usize) -> Option<f32> {
        match self {
            Self::Floating if native::supports(native::GLASS) => Some(DOCK_HEIGHT),
            Self::Native if native::supports(native::TAB_BAR) && (2..=5).contains(&tabs) => Some(native_tab_bar_height()),
            _ => None,
        }
    }
}

/// Key held by `cx.keyed`: compares strictly by [`EntryId`] so distinct pushes of the same route
/// stay separate while rebuilding never confuses them.
#[derive(Clone, Debug)]
struct HostKey<R: Route> {
    entry: RouteEntry<R>,
}

impl<R: Route> PartialEq for HostKey<R> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.entry.id == other.entry.id
    }
}

impl<R: Route> Eq for HostKey<R> {}

struct ExitingScreen<R: Route> {
    entry: RouteEntry<R>,
    token: u64,
}

struct PendingEnter {
    entry_id: EntryId,
    start: MotionTransform,
    spring: Spring,
}

struct HostState<R: Route> {
    visited_tabs: Vec<bool>,
    last_revision: u64,
    last_top: Option<RouteEntry<R>>,
    nodes: HashMap<EntryId, NodeId>,
    exiting: Option<ExitingScreen<R>>,
    /// Screen beneath the active top that stays visible while covered/uncovered by a transition.
    uncovered: Option<EntryId>,
    uncovered_token: u64,
    /// Screen beneath the active top revealed by an iOS interactive edge-back drag.
    drag_beneath: Option<EntryId>,
    /// `true` during an interactive back drag so commit hands velocity straight into `spring_to`.
    dragging: bool,
    /// Node currently owning [`MotionKind::BackGesture`].
    back_node: Option<NodeId>,
    /// The pages that grew out of a card, and the screen that card is on.
    out_of_cards: HashMap<EntryId, EntryId>,
    /// The page that grows out of a card as soon as `cx.keyed` mounts it.
    pending_open: Option<(EntryId, NodeId)>,
    /// Start-pose animation queued for a brand-new entering node as soon as `cx.keyed` mounts it.
    pending_enter: Option<PendingEnter>,
    /// Pending back-gesture rebind to apply after `cx.keyed` finishes mounting a newly created top:
    /// `(top, the screen under it, whether it is a card pulled down to dismiss)`.
    pending_back: Option<(EntryId, Option<EntryId>, bool)>,
    /// Screen a reader is sent to once `cx.keyed` has mounted it.
    pending_announce: Option<EntryId>,
    next_token: u64,
}

impl<R: Route> HostState<R> {
    /// `visited_tab` is the tab the app opens on, or `None` when it opens on a closed gate and
    /// so has not shown a tab at all yet.
    fn new(
        tab_count: usize,
        visited_tab: Option<usize>,
        initial_top: RouteEntry<R>,
        revision: u64,
    ) -> Self {
        let mut visited_tabs = vec![false; tab_count.max(1)];
        if let Some(slot) = visited_tab.and_then(|tab| visited_tabs.get_mut(tab)) {
            *slot = true;
        }
        Self {
            visited_tabs,
            last_revision: revision,
            last_top: Some(initial_top),
            nodes: HashMap::new(),
            exiting: None,
            uncovered: None,
            uncovered_token: 0,
            drag_beneath: None,
            dragging: false,
            back_node: None,
            out_of_cards: HashMap::new(),
            pending_open: None,
            pending_enter: None,
            pending_back: None,
            pending_announce: None,
            next_token: 1,
        }
    }

    fn bump_token(&mut self) -> u64 {
        let t = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        t
    }
}

/// Mounts the screens driven by a [`Router<R>`] inside a reactive `ZStack`, handling lazy tab
/// mounting, scroll & state preservation, scoped screen disposal, interactive back gestures,
/// platform transitions, and incoming OS deep links.
pub struct RouterHost<R: Route> {
    router: Router<R>,
    above_bar: bool,
    style: TransitionStyle,
    connect_deep_links: bool,
    tab_bar: TabBarStyle,
    badge: Option<TabBadge>,
    search: Option<usize>,
}

impl<R: Route> RouterHost<R> {
    /// Creates a [`RouterHost`] driven by `router`.
    #[must_use]
    pub const fn new(router: Router<R>) -> Self {
        Self {
            router,
            above_bar: false,
            style: TransitionStyle::Auto,
            connect_deep_links: true,
            tab_bar: TabBarStyle::Docked,
            badge: None,
            search: None,
        }
    }

    /// Marks the host container with [`ABOVE_BAR_TAG`] so full `cx.screen(..)` screens inside it
    /// do not apply bottom safe-area or keyboard padding a second time above a bottom dock.
    #[must_use]
    pub const fn above_bar(mut self, above_bar: bool) -> Self {
        self.above_bar = above_bar;
        self
    }

    /// Selects the transition animation style (defaults to [`TransitionStyle::Auto`]).
    #[must_use]
    pub const fn transition_style(mut self, style: TransitionStyle) -> Self {
        self.style = style;
        self
    }

    /// Controls whether mounting automatically wires OS incoming URLs (iOS `OPEN_URL` / Android
    /// `NEW_INTENT`, including cold-launch links) into [`Router::handle_deep_link`] (default `true`).
    #[must_use]
    pub const fn connect_deep_links(mut self, connect: bool) -> Self {
        self.connect_deep_links = connect;
        self
    }

    /// Selects the bar of [`Self::mount_with_tabs`] (defaults to [`TabBarStyle::Docked`]). The router
    /// owns the tabs whichever it is: a bar only shows which one is current and reports a tap.
    #[must_use]
    pub const fn tab_bar(mut self, style: TabBarStyle) -> Self {
        self.tab_bar = style;
        self
    }

    /// Has each tab of [`Self::mount_with_tabs`] ask `badge` what its badge says, by its place. Read a signal
    /// in it and the badge follows. `None` is no badge, and an empty text is a dot.
    #[must_use]
    pub fn tab_badges(mut self, badge: impl Fn(usize) -> Option<String> + 'static) -> Self {
        self.badge = Some(Rc::new(badge));
        self
    }

    /// Makes the tab at `index` the one that searches: from iOS 26 [`TabBarStyle::Native`] sets it apart.
    #[must_use]
    pub const fn search_tab(mut self, index: usize) -> Self {
        self.search = Some(index);
        self
    }

    /// Mounts the screen stage, invoking `build(cx, route)` lazily for each screen instance.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        build: impl Fn(&mut UiContext<'_>, &R) + 'static,
    ) -> NodeBuilder<'a> {
        let router = self.router;
        let style = self.style.resolve();

        if self.connect_deep_links {
            wire_deep_links(cx, router);
        }

        let vp = cx.viewport();
        let rtl = vp.direction.is_rtl();
        let stage_size = Rc::new(Cell::new((
            if vp.width > 0.0 { vp.width } else { 390.0 },
            if vp.height > 0.0 { vp.height } else { 844.0 },
        )));

        let (tab_count, initial_tab, initial_top, initial_rev, starts_gated, initial_back) =
            router.store().with_state(|s| {
                (
                    s.tab_count(),
                    s.active_tab(),
                    s.top_entry().clone(),
                    s.revision(),
                    s.is_gated(),
                    way_back(s, style),
                )
            });
        let host = Rc::new(RefCell::new(HostState::new(
            tab_count,
            // An app that opens on its gate has not visited a tab yet. Counting one as visited
            // would build that tab's root behind the gate: its screen would read whatever the
            // app knows before anyone has signed in, and keep showing it afterwards, because
            // the built subtree is reused once the gate opens.
            (!starts_gated).then_some(initial_tab),
            initial_top,
            initial_rev,
        )));
        // No change of the stack tells of a screen that is open already: after the system ended the app, or when the tree is
        // built again for the dark or another text size. Without this the way back from it led out of the app.
        host.borrow_mut().pending_back = initial_back;
        let tick = cx.component_state(0u64);
        let rev = router.store().select(RouterState::revision);
        let build = Rc::new(build);

        let keys_host = Rc::clone(&host);
        let keys_size = Rc::clone(&stage_size);
        let build_host = Rc::clone(&host);
        let build_fn = Rc::clone(&build);

        let stage = cx.keyed(
            ContainerKind::ZStack,
            move || {
                let _ = tick.get();
                let _ = rev.get();
                let (w, h) = keys_size.get();
                router.store().with_state(|state| {
                    let mut hstate = keys_host.borrow_mut();

                    if state.revision() != hstate.last_revision {
                        sync_transition(
                            &mut hstate,
                            state,
                            style,
                            // From right to left the next screen comes from the left, as the way back is at the right.
                            if rtl { -w } else { w },
                            h,
                            tick,
                            Rc::clone(&keys_host),
                        );
                    }

                    // Build ordered ZStack keys:
                    // 1. Visited inactive tabs (hidden + inert, keeping state and scroll alive)
                    // 2. Active stack (or gated stack when gated) bottom-to-top
                    // 3. Exiting screen on top while its exit animation settles
                    let mut keys: Vec<HostKey<R>> = Vec::new();
                    let gated = state.is_gated();
                    let active_tab = state.active_tab();

                    for tab_idx in 0..state.tab_count() {
                        if !gated && tab_idx == active_tab {
                            continue;
                        }
                        if hstate.visited_tabs.get(tab_idx).copied().unwrap_or(false) {
                            for entry in state.tab_entries(tab_idx) {
                                keys.push(HostKey { entry: entry.clone() });
                            }
                        }
                    }
                    for entry in state.entries() {
                        keys.push(HostKey { entry: entry.clone() });
                    }
                    if let Some(exiting) = &hstate.exiting
                        && !keys.iter().any(|k| k.entry.id == exiting.entry.id)
                    {
                        keys.push(HostKey { entry: exiting.entry.clone() });
                    }

                    // Prune node registry for any entries no longer in keys.
                    hstate
                        .nodes
                        .retain(|id, _| keys.iter().any(|k| k.entry.id == *id));
                    let HostState { out_of_cards, nodes, .. } = &mut *hstate;
                    out_of_cards.retain(|id, over| {
                        nodes.contains_key(over) && keys.iter().any(|k| k.entry.id == *id)
                    });

                    keys
                })
            },
            move |cx, key: &HostKey<R>| {
                let entry_id = key.entry.id;
                let route = key.entry.route.clone();
                cx.restore_screen(
                    router.store().with_state(|state| state.saved_name(entry_id)),
                    move || router.store().with_state(|state| state.is_written(entry_id)),
                );
                let vis_host = Rc::clone(&build_host);
                let swipe_host = Rc::clone(&build_host);
                let builder = Rc::clone(&build_fn);

                let screen = cx
                    .view(move |cx| {
                        hero::take_picture();
                        builder(cx, &route);
                    })
                    .tag(format!("{ROUTE_TAG}{}", key.entry.route.route_id()))
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .on_event(EventKind::Swipe, move |payload| {
                        handle_back_gesture_event(
                            router,
                            entry_id,
                            payload,
                            style,
                            &swipe_host,
                            tick,
                        );
                    })
                    .reactive(move |patch| {
                        let _ = tick.get();
                        let _ = rev.get();
                        let is_top = router.store().with_state(|s| s.top_entry().id == entry_id);
                        let hstate = vis_host.borrow();
                        let is_exiting = hstate
                            .exiting
                            .as_ref()
                            .is_some_and(|e| e.entry.id == entry_id);
                        let is_uncovered = hstate.uncovered == Some(entry_id)
                            || hstate.drag_beneath == Some(entry_id);
                        let visible = is_top || is_exiting || is_uncovered;
                        // Only the resting top screen takes input; covered or exiting screens are inert.
                        let interactive = is_top && !is_exiting;
                        patch.set_hidden(!visible);
                        patch.set_inert(!interactive);
                    });

                let node_id = screen.id();
                {
                    let mut hstate = build_host.borrow_mut();
                    hstate.nodes.insert(entry_id, node_id);
                    let picture = hero::take_picture();
                    if let Some((_, card)) = hstate.pending_open.take_if(|(id, _)| *id == entry_id) {
                        play_motion(node_id, MotionKind::OpenFrom { card, picture, spring: PAGE_SPRING });
                    }
                    if let Some(enter) = hstate.pending_enter.take() {
                        if enter.entry_id == entry_id {
                            play_motion(
                                node_id,
                                MotionKind::Animate {
                                    to: enter.start,
                                    spring: Spring::INSTANT,
                                },
                            );
                            play_motion(
                                node_id,
                                MotionKind::Animate {
                                    to: MotionTransform::IDENTITY,
                                    spring: enter.spring,
                                },
                            );
                        } else {
                            hstate.pending_enter = Some(enter);
                        }
                    }
                    if let Some((top_id, beneath_id, card)) = hstate.pending_back
                        && top_id == entry_id
                    {
                        hstate.pending_back = None;
                        apply_back_gesture(&mut hstate, node_id, beneath_id, card);
                    }
                    if hstate.pending_announce == Some(entry_id) {
                        hstate.pending_announce = None;
                        announce_screen(node_id);
                    }
                }
                screen
            },
        );

        let size_track = Rc::clone(&stage_size);
        let stage = stage
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .flex_grow(1.0)
            // Without a zero minimum the stage cannot shrink below the tallest screen in it, and
            // a bar under it (the tab dock) is pushed off the bottom of the window.
            .min_height(Dimension::Px(0.0))
            .reactive(move |patch| {
                if let Some(frame) = patch.frame()
                    && frame.width > 0.0
                    && frame.height > 0.0
                {
                    size_track.set((frame.width, frame.height));
                }
            });

        if self.above_bar {
            stage.tag(ABOVE_BAR_TAG)
        } else {
            stage
        }
    }

    /// Mounts a full tabbed app shell: [`RouterHost`] above a [`tab_dock`](crate::components::tab_dock) wired to
    /// [`Router::switch_tab`]. Tapping the active tab pops it to its root; the tab dock hides
    /// automatically while an auth gate is closed or a modal route is presented.
    pub fn mount_with_tabs<'a>(
        mut self,
        cx: &'a mut UiContext<'_>,
        tabs: &[(&str, &str)],
        theme: Theme,
        build: impl Fn(&mut UiContext<'_>, &R) + 'static,
    ) -> NodeBuilder<'a> {
        let router = self.router;
        let style = self.tab_bar;
        let over = style.over(tabs.len());
        let (badge, search) = (self.badge.take(), self.search);
        self.above_bar = over.is_none();
        let tabs: Vec<(String, String)> = tabs
            .iter()
            .map(|(s, l)| ((*s).to_string(), (*l).to_string()))
            .collect();
        let active_tab = router.select_tab();
        let hide_dock = router.store().select(|s| s.is_gated() || s.is_modal());
        let shell = move |cx: &mut UiContext<'_>| {
            let stage = self.mount(cx, build);
            if let Some(height) = over {
                stage.tag(format!("{UNDER_BAR_TAG}{height}"));
            }

            let tab_refs: Vec<(&str, &str)> = tabs
                .iter()
                .map(|(s, l)| (s.as_str(), l.as_str()))
                .collect();
            let is_active = move |i| active_tab.get() == i;
            let on_select = move |i| {
                if router.active_tab() == i {
                    if router.can_pop() {
                        router.pop_to_root(true);
                    }
                } else {
                    router.switch_tab(i);
                }
            };
            let bar = if over.is_some() && style == TabBarStyle::Native {
                NativeTabs::new(&tab_refs, theme).with(badge, search).mount(cx, is_active, on_select)
            } else {
                tab_dock_with(cx, &tab_refs, theme, badge, is_active, on_select)
            };
            let bar = bar.reactive(move |patch| {
                let hide = hide_dock.get();
                patch.set_hidden(hide);
                patch.set_inert(hide);
            });
            if over.is_some() {
                bar.align_self(Align::End);
            }
        };
        if over.is_some() { cx.zstack(shell) } else { cx.vstack(shell) }
        .background(theme.surface)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
    }
}

/// Applies transition state updates and queues native start/end motion commands on revision change. `width` is how
/// far to the side the next screen waits, and below zero when that is the left.
fn sync_transition<R: Route>(
    hstate: &mut HostState<R>,
    state: &scion_router::RouterState<R>,
    style: TransitionStyle,
    width: f32,
    height: f32,
    tick: Signal<u64>,
    host_ref: Rc<RefCell<HostState<R>>>,
) {
    hstate.last_revision = state.revision();
    if !state.is_gated()
        && let Some(slot) = hstate.visited_tabs.get_mut(state.active_tab())
    {
        *slot = true;
    }

    let prev_top = hstate.last_top.clone();
    let next_top = state.top_entry().clone();
    let transition = state.last_transition();
    let was_dragging = std::mem::take(&mut hstate.dragging);
    hstate.drag_beneath = None;

    if prev_top.as_ref().map(|e| e.id) != Some(next_top.id) {
        dismiss_keyboard();
        // A screen reader is reading the screen that is leaving: send it to the one arriving, once
        // that screen is mounted (a brand-new one is announced where it is registered below).
        if let Some(&node) = hstate.nodes.get(&next_top.id) {
            announce_screen(node);
        } else {
            hstate.pending_announce = Some(next_top.id);
        }
    }

    let should_animate = state.last_animated()
        && style != TransitionStyle::None
        && is_played()
        && !reduced_motion();
    // Taken in any case, so that the next push does not find it.
    let card = hero::take_card();

    // Finalize any older exiting screen before starting a new transition (interruption handling).
    hstate.exiting = None;
    hstate.uncovered = None;
    hstate.pending_open = None;
    hstate.pending_enter = None;
    hstate.pending_back = None;

    if let Some(prev) = prev_top
        && prev.id != next_top.id
        && should_animate
    {
        match transition {
            TransitionKind::Push if card.is_some() => {
                hstate.out_of_cards.insert(next_top.id, prev.id);
                hstate.pending_open = card.map(|card| (next_top.id, card));
                schedule_uncovered(hstate, prev.id, page_settles_ms(), tick, Rc::clone(&host_ref));
            }
            TransitionKind::Pop if hstate.out_of_cards.get(&prev.id) == Some(&next_top.id) => {
                hstate.out_of_cards.remove(&prev.id);
                if let Some(&prev_node) = hstate.nodes.get(&prev.id) {
                    play_motion(prev_node, MotionKind::CloseInto { spring: PAGE_SPRING });
                    schedule_exit(hstate, prev, page_settles_ms(), tick, Rc::clone(&host_ref));
                }
            }
            TransitionKind::Push => {
                let start = match style {
                    TransitionStyle::Ios => MotionTransform {
                        translate_x: width,
                        ..MotionTransform::IDENTITY
                    },
                    _ => MotionTransform {
                        translate_x: width * 0.08,
                        opacity: 0.0,
                        ..MotionTransform::IDENTITY
                    },
                };
                queue_enter(hstate, next_top.id, start, TRANSITION_SPRING);
                if let Some(&prev_node) = hstate.nodes.get(&prev.id) {
                    let out = match style {
                        TransitionStyle::Ios => MotionTransform {
                            translate_x: -width * STACK_PARALLAX,
                            ..MotionTransform::IDENTITY
                        },
                        _ => MotionTransform {
                            translate_x: -width * 0.05,
                            opacity: 0.0,
                            ..MotionTransform::IDENTITY
                        },
                    };
                    play_motion(
                        prev_node,
                        MotionKind::Animate {
                            to: out,
                            spring: TRANSITION_SPRING,
                        },
                    );
                    schedule_uncovered(hstate, prev.id, EXIT_SETTLE_MS, tick, Rc::clone(&host_ref));
                }
            }
            TransitionKind::Present => {
                let start = match style {
                    TransitionStyle::Ios => MotionTransform {
                        translate_y: height,
                        ..MotionTransform::IDENTITY
                    },
                    _ => MotionTransform {
                        translate_y: height * 0.12,
                        opacity: 0.0,
                        ..MotionTransform::IDENTITY
                    },
                };
                queue_enter(hstate, next_top.id, start, TRANSITION_SPRING);
                schedule_uncovered(hstate, prev.id, EXIT_SETTLE_MS, tick, Rc::clone(&host_ref));
            }
            TransitionKind::Pop => {
                if !was_dragging {
                    let start = match style {
                        TransitionStyle::Ios => MotionTransform {
                            translate_x: -width * STACK_PARALLAX,
                            ..MotionTransform::IDENTITY
                        },
                        _ => MotionTransform {
                            translate_x: -width * 0.05,
                            opacity: 0.0,
                            ..MotionTransform::IDENTITY
                        },
                    };
                    queue_enter(hstate, next_top.id, start, TRANSITION_SPRING);
                } else if let Some(&next_node) = hstate.nodes.get(&next_top.id) {
                    // Interactive back commit: animate smoothly from the dragged position.
                    play_motion(
                        next_node,
                        MotionKind::Animate {
                            to: MotionTransform::IDENTITY,
                            spring: TRANSITION_SPRING,
                        },
                    );
                }
                if let Some(&prev_node) = hstate.nodes.get(&prev.id) {
                    let out = match style {
                        TransitionStyle::Ios => MotionTransform {
                            translate_x: width,
                            ..MotionTransform::IDENTITY
                        },
                        _ => MotionTransform {
                            translate_x: width * 0.08,
                            opacity: 0.0,
                            ..MotionTransform::IDENTITY
                        },
                    };
                    play_motion(
                        prev_node,
                        MotionKind::Animate {
                            to: out,
                            spring: TRANSITION_SPRING,
                        },
                    );
                    schedule_exit(hstate, prev, EXIT_SETTLE_MS, tick, Rc::clone(&host_ref));
                }
            }
            TransitionKind::Dismiss => {
                if let Some(&prev_node) = hstate.nodes.get(&prev.id) {
                    let out = match style {
                        TransitionStyle::Ios => MotionTransform {
                            translate_y: height,
                            ..MotionTransform::IDENTITY
                        },
                        _ => MotionTransform {
                            translate_y: height * 0.12,
                            opacity: 0.0,
                            ..MotionTransform::IDENTITY
                        },
                    };
                    play_motion(
                        prev_node,
                        MotionKind::Animate {
                            to: out,
                            spring: TRANSITION_SPRING,
                        },
                    );
                    schedule_exit(hstate, prev, EXIT_SETTLE_MS, tick, Rc::clone(&host_ref));
                }
            }
            TransitionKind::SwitchTab
            | TransitionKind::Replace
            | TransitionKind::Gate
            | TransitionKind::None => {
                if let Some(&next_node) = hstate.nodes.get(&next_top.id) {
                    play_motion(
                        next_node,
                        MotionKind::Animate {
                            to: MotionTransform::IDENTITY,
                            spring: Spring::INSTANT,
                        },
                    );
                }
            }
        }
    } else if is_played() && let Some(&next_node) = hstate.nodes.get(&next_top.id) {
        // Non-animated or reduced-motion arrival: reset any leftover transform instantly.
        play_motion(
            next_node,
            MotionKind::Animate {
                to: MotionTransform::IDENTITY,
                spring: Spring::INSTANT,
            },
        );
    }

    // Update interactive / predictive back gesture ownership for the new top screen.
    if let Some(old_back) = hstate.back_node.take() {
        play_motion(old_back, MotionKind::EndBackGesture);
    }
    if let Some((top, beneath, card)) = way_back(state, style) {
        if let Some(&top_node) = hstate.nodes.get(&top) {
            apply_back_gesture(hstate, top_node, beneath, card);
        } else {
            hstate.pending_back = Some((top, beneath, card));
        }
    }

    hstate.last_top = Some(next_top);
}

/// How long (ms) the screens at both ends of a page's flight are shown.
fn page_settles_ms() -> u64 {
    (f64::from(spring_settle_time(PAGE_SPRING)) * 1000.0).ceil() as u64
}

fn queue_enter<R: Route>(
    hstate: &mut HostState<R>,
    entry_id: EntryId,
    start: MotionTransform,
    spring: Spring,
) {
    if let Some(&node) = hstate.nodes.get(&entry_id) {
        play_motion(
            node,
            MotionKind::Animate {
                to: start,
                spring: Spring::INSTANT,
            },
        );
        play_motion(
            node,
            MotionKind::Animate {
                to: MotionTransform::IDENTITY,
                spring,
            },
        );
    } else {
        hstate.pending_enter = Some(PendingEnter {
            entry_id,
            start,
            spring,
        });
    }
}

/// The screen that the user can go back from, the one beneath it, and whether it is a card that is pulled down.
fn way_back<R: Route>(state: &RouterState<R>, style: TransitionStyle) -> Option<(EntryId, Option<EntryId>, bool)> {
    let [.., beneath, top] = state.entries() else { return None };
    // A card modal is pulled down to dismiss on iOS, where a leading-edge drag means nothing on
    // one; elsewhere it goes back the way every other screen does.
    // Android has no such gesture whatever the style, and the system back gesture is always there.
    let card = top.modal && style == TransitionStyle::Ios && !cfg!(target_os = "android");
    Some((top.id, Some(beneath.id), card))
}

fn apply_back_gesture<R: Route>(
    hstate: &mut HostState<R>,
    top_node: NodeId,
    beneath_entry: Option<EntryId>,
    card: bool,
) {
    let beneath = beneath_entry.and_then(|id| hstate.nodes.get(&id).copied());
    play_motion(
        top_node,
        if card {
            MotionKind::DismissGesture { beneath }
        } else {
            MotionKind::BackGesture { beneath }
        },
    );
    hstate.back_node = Some(top_node);
}

fn schedule_exit<R: Route>(
    hstate: &mut HostState<R>,
    entry: RouteEntry<R>,
    after: u64,
    tick: Signal<u64>,
    host_ref: Rc<RefCell<HostState<R>>>,
) {
    let token = hstate.bump_token();
    hstate.exiting = Some(ExitingScreen { entry, token });
    after_ms(after, move || {
        let mut h = host_ref.borrow_mut();
        if h.exiting.as_ref().is_some_and(|e| e.token == token) {
            h.exiting = None;
            drop(h);
            tick.update(|n| *n = n.wrapping_add(1));
        }
    });
}

fn schedule_uncovered<R: Route>(
    hstate: &mut HostState<R>,
    entry_id: EntryId,
    after: u64,
    tick: Signal<u64>,
    host_ref: Rc<RefCell<HostState<R>>>,
) {
    let token = hstate.bump_token();
    hstate.uncovered = Some(entry_id);
    hstate.uncovered_token = token;
    after_ms(after, move || {
        let mut h = host_ref.borrow_mut();
        if h.uncovered_token == token {
            h.uncovered = None;
            drop(h);
            tick.update(|n| *n = n.wrapping_add(1));
        }
    });
}

fn handle_back_gesture_event<R: Route>(
    router: Router<R>,
    entry_id: EntryId,
    payload: EventPayload,
    style: TransitionStyle,
    host_ref: &Rc<RefCell<HostState<R>>>,
    tick: Signal<u64>,
) {
    match payload {
        EventPayload::Pan(PanEvent::Began) => {
            let beneath = router.store().with_state(|s| {
                let entries = s.entries();
                (entries.last().is_some_and(|e| e.id == entry_id) && entries.len() > 1)
                    .then(|| entries[entries.len() - 2].id)
            });
            if let Some(beneath_id) = beneath {
                let mut h = host_ref.borrow_mut();
                h.dragging = true;
                h.drag_beneath = Some(beneath_id);
                // It went out of sight as it was covered. Where the screens slide, the host moves it along itself.
                if style != TransitionStyle::Ios
                    && let Some(&beneath) = h.nodes.get(&beneath_id)
                {
                    let to = MotionTransform::IDENTITY;
                    play_motion(beneath, MotionKind::Animate { to, spring: Spring::INSTANT });
                }
                drop(h);
                tick.update(|n| *n = n.wrapping_add(1));
            }
        }
        EventPayload::Pan(PanEvent::Ended { .. }) => {
            let mut h = host_ref.borrow_mut();
            let was_active = h.dragging || h.drag_beneath.is_some();
            h.dragging = false;
            // It is seen until the page over it is back in its place, and not only while the finger is down.
            if let Some(beneath) = h.drag_beneath.take() {
                let after = if h.out_of_cards.contains_key(&entry_id) { page_settles_ms() } else { EXIT_SETTLE_MS };
                schedule_uncovered(&mut h, beneath, after, tick, Rc::clone(host_ref));
            }
            drop(h);
            if was_active {
                tick.update(|n| *n = n.wrapping_add(1));
            }
        }
        EventPayload::Swipe(SwipeDirection::Right)
            if router.top_entry().id == entry_id && router.can_pop() =>
        {
            router.pop();
        }
        // A card pulled far enough down goes away, and its presenter comes back with it.
        EventPayload::Swipe(SwipeDirection::Down)
            if router.top_entry().id == entry_id
                && router.store().with_state(|s| s.is_modal() && s.can_pop()) =>
        {
            router.dismiss();
        }
        _ => {}
    }
}

fn wire_deep_links<R: Route>(cx: &UiContext<'_>, router: Router<R>) {
    #[cfg(target_os = "ios")]
    {
        let post = cx.ui_poster();
        scion_ios::hook_bus::register(scion_ios::hook_bus::OPEN_URL, move |url| {
            if url.is_empty() {
                return;
            }
            let url = url.to_string();
            post(Box::new(move || {
                router.handle_deep_link(&url);
            }));
        });
    }
    #[cfg(target_os = "android")]
    {
        let post = cx.ui_poster();
        scion_android::hook_bus::register(scion_android::hook_bus::NEW_INTENT, move |url| {
            if url.is_empty() {
                return;
            }
            let url = url.to_string();
            post(Box::new(move || {
                router.handle_deep_link(&url);
            }));
        });
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let _ = (cx, router);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::{Runtime, Viewport};
    use scion_layout::motion;
    use scion_router::DeepLinkTarget;
    use std::cell::Cell;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum DemoRoute {
        Home,
        Explore,
        Profile,
        Detail(u32),
        SheetModal,
        Login,
    }

    impl Route for DemoRoute {
        fn route_id(&self) -> String {
            match self {
                Self::Home => "home".into(),
                Self::Explore => "explore".into(),
                Self::Profile => "profile".into(),
                Self::Detail(n) => format!("detail/{n}"),
                Self::SheetModal => "modal".into(),
                Self::Login => "login".into(),
            }
        }

        fn parse_deep_link_stack(url: &str) -> Option<DeepLinkTarget<Self>> {
            if url == "demo://explore/detail/9" {
                return Some(DeepLinkTarget::in_tab(1, vec![Self::Explore, Self::Detail(9)]));
            }
            None
        }
    }

    fn card_app(style: TransitionStyle) -> (Runtime, Router<DemoRoute>, NodeId, NodeId) {
        motion::set_played(true);
        motion::set_reduced_motion(false);
        let _ = motion::drain();
        let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 844.0, ..Viewport::default() });
        let picture = Rc::new(Cell::new(NodeId::default()));
        let shown = Rc::clone(&picture);
        let router = rt.build(|cx| {
            let router = Router::create(cx, DemoRoute::Home);
            RouterHost::new(router).transition_style(style).mount(cx, move |cx, route| {
                if *route == DemoRoute::Home {
                    hero::Heroic::hero(cx.view(|_| {}), "a card");
                } else {
                    shown.set(hero::Heroic::hero_of_page(cx.view(|_| {})).id());
                    hero::Heroic::hero_of_page(cx.view(|_| {}));
                }
            });
            router
        });
        rt.flush_mutations();
        let _ = motion::drain();
        let card = hero::node("a card").unwrap();
        rt.enter(|| assert!(hero::push(router, "a card", DemoRoute::Detail(1))));
        rt.flush_mutations();
        let page = motion::drain().into_iter().find_map(|command| match command.kind {
            MotionKind::OpenFrom { card: from, picture: what, .. } => {
                assert_eq!((from, what), (card, Some(picture.get())), "the first picture of the page");
                Some(command.node)
            }
            MotionKind::Animate { .. } => panic!("the page would slide as well: {command:?}"),
            _ => None,
        });
        (rt, router, page.expect("the page grows out of the card"), card)
    }

    fn pushed_the_old_way(rt: &mut Runtime, router: Router<DemoRoute>) -> bool {
        rt.enter(|| router.push(DemoRoute::Detail(2)));
        rt.flush_mutations();
        motion::drain().iter().all(|command| !matches!(command.kind, MotionKind::OpenFrom { .. }))
    }

    #[test]
    fn a_page_goes_back_into_the_card_it_came_out_of() {
        for style in [TransitionStyle::Ios, TransitionStyle::Material] {
            let (mut rt, router, page, _) = card_app(style);
            assert!(pushed_the_old_way(&mut rt, router), "one push, one card");
            rt.enter(|| router.pop());
            rt.flush_mutations();
            assert!(motion::drain().iter().all(|command| !matches!(command.kind, MotionKind::CloseInto { .. })));

            rt.enter(|| router.pop());
            rt.flush_mutations();
            let commands = motion::drain();
            assert!(commands.iter().any(|c| c.node == page && matches!(c.kind, MotionKind::CloseInto { .. })), "{commands:?}");
            assert!(commands.iter().all(|c| !matches!(c.kind, MotionKind::Animate { .. })), "{commands:?}");
            // It stays until it has landed, and no longer.
            rt.advance_clock(page_settles_ms() - 1);
            rt.flush_mutations();
            assert!(rt.get_node(page).is_some());
            rt.advance_clock(2);
            rt.flush_mutations();
            assert!(rt.get_node(page).is_none());
        }
        motion::set_played(false);
    }

    #[test]
    fn a_page_leaves_as_others_do_when_its_card_is_not_where_it_goes() {
        let (mut rt, router, page, _) = card_app(TransitionStyle::Ios);
        rt.enter(|| router.push(DemoRoute::Explore));
        rt.flush_mutations();
        let _ = motion::drain();
        rt.enter(|| router.pop_to_root(true));
        rt.flush_mutations();
        let commands = motion::drain();
        assert!(commands.iter().all(|c| !matches!(c.kind, MotionKind::CloseInto { .. })), "{commands:?}");
        assert!(rt.get_node(page).is_none());
        motion::set_played(false);
    }

    #[test]
    fn a_push_from_a_card_that_is_not_there_or_with_less_motion_is_a_push() {
        let (mut rt, router, ..) = card_app(TransitionStyle::Ios);
        rt.enter(|| assert!(!hero::push(router, "no such card", DemoRoute::Detail(3))));
        rt.flush_mutations();
        assert_eq!(router.top_entry().route, DemoRoute::Detail(3));
        assert!(motion::drain().iter().any(|c| matches!(c.kind, MotionKind::Animate { .. })));
        motion::set_reduced_motion(true);
        rt.enter(|| assert!(hero::push(router, "a card", DemoRoute::Detail(4))));
        rt.flush_mutations();
        assert!(motion::drain().iter().all(|c| !matches!(c.kind, MotionKind::OpenFrom { .. })));
        motion::set_reduced_motion(false);
        assert!(pushed_the_old_way(&mut rt, router), "the card of a push that did not fly is forgotten");
        motion::set_played(false);
    }

    /// On Android the screen under a swipe back had faded out as it was covered, so the page shrank over nothing.
    #[test]
    fn the_screen_beneath_is_seen_as_soon_as_a_finger_takes_the_top_one() {
        let (rt, router, page, card) = card_app(TransitionStyle::Material);
        let home = rt.get_node(card).unwrap().parent.unwrap();
        let state = Rc::new(RefCell::new(HostState::new(1, Some(0), router.top_entry(), 0)));
        let entries = router.store().with_state(|s| s.entries().iter().map(|entry| entry.id).collect::<Vec<_>>());
        state.borrow_mut().nodes = HashMap::from([(entries[0], home), (entries[1], page)]);
        let tick = rt.create_signal(0u64);
        rt.enter(|| {
            handle_back_gesture_event(
                router,
                entries[1],
                EventPayload::Pan(PanEvent::Began),
                TransitionStyle::Material,
                &state,
                tick,
            );
        });
        assert_eq!(state.borrow().drag_beneath, Some(entries[0]));
        let shown = MotionKind::Animate { to: MotionTransform::IDENTITY, spring: Spring::INSTANT };
        assert!(motion::drain().iter().any(|c| c.node == home && c.kind == shown));
        // Given up, it stays until the page is back over it.
        rt.enter(|| {
            let ended = EventPayload::Pan(PanEvent::Ended { vx: 0.0, vy: 0.0 });
            handle_back_gesture_event(router, entries[1], ended, TransitionStyle::Material, &state, tick);
        });
        assert_eq!((state.borrow().drag_beneath, state.borrow().uncovered), (None, Some(entries[0])));
        motion::set_played(false);
    }

    /// Every rule of the tabbed shell, with each bar: the bar is drawn by someone else, and the router
    /// still decides.
    #[test]
    fn gates_lazy_tabs_and_links_do_not_depend_on_who_draws_the_bar() {
        static OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let allow = |open| OPEN.store(open, std::sync::atomic::Ordering::Relaxed);
        motion::set_played(false);
        for (style, declared, base) in [
            (TabBarStyle::Docked, &[native::TAB_BAR, native::GLASS][..], native::GLASS),
            (TabBarStyle::Floating, &[native::GLASS], native::GLASS),
            (TabBarStyle::Native, &[native::TAB_BAR], native::TAB_BAR),
            (TabBarStyle::Native, &[], native::GLASS),
        ] {
            allow(false);
            native::declare(declared);
            let viewport = Viewport {
                width: 390.0,
                height: 844.0,
                safe_insets: scion_core::Insets { bottom: 34.0, ..Default::default() },
                ..Viewport::default()
            };
            let mut rt = Runtime::with_viewport(viewport);
            let built = Rc::new(RefCell::new(Vec::new()));
            let seen = Rc::clone(&built);
            let router = rt.build(|cx| {
                let router = Router::create_with_tabs(cx, vec![DemoRoute::Home, DemoRoute::Explore]);
                router.gate(|| OPEN.load(std::sync::atomic::Ordering::Relaxed), DemoRoute::Login);
                RouterHost::new(router).tab_bar(style).mount_with_tabs(
                    cx,
                    &[("house", "Home"), ("safari", "Explore")],
                    crate::theme::Theme::light(),
                    move |cx, route| {
                        seen.borrow_mut().push(route.route_id());
                        cx.screen(|cx| {
                            cx.text(route.route_id());
                        });
                    },
                );
                router
            });
            let mut layout = scion_layout::LayoutEngine::new();
            let mut frames = |rt: &mut Runtime| {
                rt.flush_mutations();
                let _ = layout.compute(rt, &mut scion_layout::MockTextMeasurer::new());
                let node = |tag: &str| rt.nodes().find(|(_, n)| n.tag.as_deref() == Some(tag)).map(|(id, _)| id);
                let bar = node(base).expect("a bar");
                let mut at = Some(bar);
                let mut hidden = false;
                while let Some(n) = at.and_then(|id| rt.get_node(id)) {
                    hidden |= n.visibility.hidden;
                    at = n.parent;
                }
                (hidden, layout.frame(bar), node("scion:route:home").and_then(|id| layout.frame(id)))
            };
            assert!(frames(&mut rt).0, "{style:?}: no bar on the sign-in screen");
            assert_eq!(*built.borrow(), ["login"], "{style:?}: nothing is built behind a gate");

            allow(true);
            rt.enter(|| router.refresh_gate());
            let (hidden, bar, home) = frames(&mut rt);
            let (bar, home) = (bar.unwrap(), home.unwrap());
            assert!(!hidden);
            assert_eq!(*built.borrow(), ["login", "home"], "{style:?}: a tab is built when it is first seen");
            assert!((bar.y + bar.height - 844.0).abs() < 0.5, "{style:?}: at the bottom edge: {bar:?}");
            let over = style != TabBarStyle::Docked && !declared.is_empty();
            let bottom = if over { 844.0 } else { bar.y };
            assert!((home.y + home.height - bottom).abs() < 0.5, "{style:?}: {home:?} against {bar:?}");

            assert!(rt.enter(|| router.handle_deep_link("demo://explore/detail/9")));
            frames(&mut rt);
            assert_eq!(rt.enter(|| (router.active_tab(), router.current())), (1, DemoRoute::Detail(9)));
            let tabs = rt.nodes().find(|(_, n)| n.tag.as_deref() == Some(native::TAB_BAR)).map(|(id, _)| id);
            if let Some(tabs) = tabs {
                let model = native::read(&rt, tabs).unwrap();
                let current: Vec<bool> = model.items.iter().map(|item| item.selected).collect();
                assert_eq!(current, [false, true]);
                // The current tab again: to its root.
                rt.dispatch_event(model.items[1].tap.unwrap(), EventPayload::Click);
                assert_eq!(rt.enter(|| router.current()), DemoRoute::Explore);
            }
            rt.enter(|| router.present(DemoRoute::SheetModal));
            assert!(frames(&mut rt).0, "{style:?}: no bar under a modal");
        }
        native::declare(&[]);
    }

    /// A gated app shows its login screen with the tab dock hidden. The screens still sit in the
    /// container tagged `scion:above-bar`, so without checking that the bar is actually there the
    /// login screen would drop the bottom inset and run under the home indicator.
    #[test]
    fn a_hidden_tab_dock_does_not_own_the_bottom_inset() {
        motion::set_played(false);
        static OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let viewport = Viewport {
            width: 393.0,
            height: 851.0,
            safe_insets: scion_core::Insets { top: 49.0, bottom: 48.0, left: 0.0, right: 0.0 },
            ..Viewport::default()
        };
        let mut rt = Runtime::with_viewport(viewport);
        let theme = crate::theme::Theme::light();

        let router = rt.build(|cx| {
            let router =
                Router::create_with_tabs(cx, vec![DemoRoute::Home, DemoRoute::Explore]);
            router.gate(|| OPEN.load(std::sync::atomic::Ordering::Relaxed), DemoRoute::Login);
            RouterHost::new(router).mount_with_tabs(
                cx,
                &[("house", "Home"), ("safari", "Explore")],
                theme,
                move |cx, route| {
                    crate::responsive::PageScaffold::new(theme).mount_with_footer(
                        cx,
                        |cx| {
                            cx.text(route.route_id());
                        },
                        |cx| {
                            crate::components::sticky_bar(cx, theme, |cx| {
                                cx.text("Continue");
                            });
                        },
                    );
                },
            );
            router
        });
        rt.flush_mutations();
        assert!(rt.enter(|| router.is_gated()), "the gate starts closed");

        let mut layout = scion_layout::LayoutEngine::new();
        let mut measurer = scion_layout::MockTextMeasurer::new();
        let _ = layout.compute(&mut rt, &mut measurer);
        // The dock keeps a spacer of its own, and so does every mounted screen: this is the one
        // inside the screen named, which is the only one the gate moves.
        let bottom_spacer = |rt: &Runtime, layout: &scion_layout::LayoutEngine, route: &str| {
            let screen = rt
                .nodes()
                .find(|(_, n)| n.tag.as_deref() == Some(&format!("scion:route:{route}")[..]))
                .map(|(id, _)| id)
                .expect("the mounted screen");
            let mut stack = vec![screen];
            while let Some(id) = stack.pop() {
                let Some(node) = rt.get_node(id) else { continue };
                if node.tag.as_deref() == Some(scion_layout::SAFE_BOTTOM_TAG) {
                    return layout.frame(id).map_or(0.0, |f| f.height);
                }
                stack.extend(node.children.iter().copied());
            }
            panic!("no bottom spacer under {route}");
        };
        assert!(
            (bottom_spacer(&rt, &layout, "login") - 48.0).abs() < 0.5,
            "with the dock hidden the screen keeps the bottom inset"
        );

        // Open the gate: the dock comes back and takes the bottom edge over again.
        OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
        rt.enter(|| router.refresh_gate());
        rt.flush_mutations();
        let _ = layout.compute(&mut rt, &mut measurer);
        assert!(
            bottom_spacer(&rt, &layout, "home") < 0.5,
            "with the dock shown it owns the bottom inset, and the screen adds none"
        );
    }

    /// Nothing behind a closed gate is built. A screen behind a lock reads what the app knows —
    /// a name, a balance — and a built subtree is reused, so a tab root built before anyone
    /// signed in would still be showing the signed-out state afterwards.
    #[test]
    fn a_closed_gate_builds_nothing_behind_it() {
        motion::set_played(false);
        static OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
        let mut rt = Runtime::with_viewport(Viewport::default());
        let built: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&built);
        // What the signed-out app knows, and what signing in tells it.
        let who: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
        let name = Rc::clone(&who);

        let router = rt.build(|cx| {
            let router = Router::create_with_tabs(cx, vec![DemoRoute::Home, DemoRoute::Explore]);
            router.gate(|| OPEN.load(std::sync::atomic::Ordering::Relaxed), DemoRoute::Login);
            RouterHost::new(router).mount(cx, move |cx, route| {
                seen.borrow_mut().push(route.route_id());
                cx.text(format!("{} {}", route.route_id(), name.borrow()));
            });
            router
        });
        rt.flush_mutations();
        assert_eq!(*built.borrow(), vec!["login"], "a gated launch builds only its gate screen");

        // Sign in, which is also where the app learns who this is.
        *who.borrow_mut() = "Alex".to_string();
        OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
        rt.enter(|| router.refresh_gate());
        rt.flush_mutations();
        assert_eq!(*built.borrow(), vec!["login", "home"], "the tab root is built on the way in");
        assert!(
            rt.nodes().any(|(_, n)| n.text.as_deref() == Some("home Alex")),
            "the tab root reads the app as it is after the gate opens, not before"
        );
    }

    #[test]
    fn lazy_tab_mounting_and_popped_screen_disposal() {
        motion::set_played(false);
        let mut rt = Runtime::with_viewport(Viewport::default());
        let mounted: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&mounted);

        let router = rt.build(|cx| {
            let router = Router::create_with_tabs(
                cx,
                vec![DemoRoute::Home, DemoRoute::Explore, DemoRoute::Profile],
            );
            RouterHost::new(router).mount(cx, move |cx, route| {
                seen.borrow_mut().push(route.route_id());
                let _local = cx.use_state(0u32);
                cx.text(route.route_id());
            });
            router
        });
        rt.flush_mutations();
        assert_eq!(*mounted.borrow(), vec!["home"], "unvisited tabs stay unmounted");
        let baseline_signals = rt.signal_count();

        // Push Detail(1), then pop it: its scoped signal is disposed on the same flush.
        rt.enter(|| router.push(DemoRoute::Detail(1)));
        rt.flush_mutations();
        assert_eq!(*mounted.borrow(), vec!["home", "detail/1"]);
        assert_eq!(rt.signal_count(), baseline_signals + 1);

        rt.enter(|| router.pop());
        rt.flush_mutations();
        assert_eq!(rt.signal_count(), baseline_signals, "popped screen scope disposed");

        // Switching to Explore mounts it lazily; returning to Home keeps Explore alive (no rebuild).
        rt.enter(|| router.switch_tab(1));
        rt.flush_mutations();
        assert_eq!(*mounted.borrow(), vec!["home", "detail/1", "explore"]);

        rt.enter(|| router.switch_tab(0));
        rt.flush_mutations();
        rt.enter(|| router.switch_tab(1));
        rt.flush_mutations();
        assert_eq!(
            *mounted.borrow(),
            vec!["home", "detail/1", "explore"],
            "returning to a visited tab reuses its mounted tree"
        );
    }

    #[test]
    fn native_transitions_emit_start_pose_and_settle_exiting_screen_on_virtual_clock() {
        let _ = motion::drain();
        motion::set_played(true);
        motion::set_reduced_motion(false);
        let mut rt = Runtime::with_viewport(Viewport {
            width: 390.0,
            height: 844.0,
            ..Viewport::default()
        });
        let router = rt.build(|cx| {
            let router = Router::create(cx, DemoRoute::Home);
            RouterHost::new(router)
                .transition_style(TransitionStyle::Ios)
                .mount(cx, |cx, route| {
                    let _s = cx.use_state(route.route_id());
                    cx.text(route.route_id());
                });
            router
        });
        rt.flush_mutations();
        let baseline = rt.signal_count();
        let _ = motion::drain();

        // Push animates from +width (INSTANT) to IDENTITY and attaches BackGesture.
        rt.enter(|| router.push(DemoRoute::Detail(42)));
        rt.flush_mutations();
        let cmds = motion::drain();
        assert!(
            cmds.iter().any(|c| matches!(
                c.kind,
                MotionKind::Animate { to, spring } if (to.translate_x - 390.0).abs() < 1.0 && spring.is_instant()
            )),
            "expected instant off-screen start pose: {cmds:?}"
        );
        assert!(
            cmds.iter().any(|c| matches!(c.kind, MotionKind::BackGesture { beneath: Some(_) })),
            "expected interactive back gesture with beneath screen: {cmds:?}"
        );

        // Pop keeps Detail(42) mounted (inert) while animating out, then disposes it after 340ms.
        rt.enter(|| router.pop());
        rt.flush_mutations();
        assert_eq!(rt.signal_count(), baseline + 1, "exiting screen stays alive during exit");
        let pop_cmds = motion::drain();
        assert!(
            pop_cmds.iter().any(|c| matches!(c.kind, MotionKind::EndBackGesture)),
            "pop ends back gesture on popped screen: {pop_cmds:?}"
        );

        rt.advance_clock(EXIT_SETTLE_MS);
        rt.flush_mutations();
        assert_eq!(rt.signal_count(), baseline, "exiting screen disposed once animation settled");
        motion::set_played(false);
    }

    /// The system had ended the app on a second page, or it was built again for the dark: Back led out of the app.
    #[test]
    fn a_screen_that_is_open_when_the_host_is_built_has_its_way_back() {
        motion::set_played(true);
        motion::set_reduced_motion(false);
        for (depth, style) in [(0, TransitionStyle::Ios), (1, TransitionStyle::Ios), (2, TransitionStyle::Material)] {
            let _ = motion::drain();
            let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 844.0, ..Viewport::default() });
            let router = rt.build(|cx| {
                let router = Router::create(cx, DemoRoute::Home);
                (0..depth).for_each(|id| router.push(DemoRoute::Detail(id)));
                RouterHost::new(router).transition_style(style).mount(cx, |cx, route| {
                    cx.text(route.route_id());
                });
                router
            });
            rt.flush_mutations();
            let armed = |cmds: &[motion::MotionCommand]| {
                cmds.iter().filter(|c| matches!(c.kind, MotionKind::BackGesture { beneath: Some(_) })).count()
            };
            assert_eq!(armed(&motion::drain()), usize::from(depth > 0), "{depth} pages over the first");
            if depth > 0 {
                rt.enter(|| router.pop());
                rt.flush_mutations();
                let after = motion::drain();
                assert!(after.iter().any(|c| matches!(c.kind, MotionKind::EndBackGesture)), "{after:?}");
                assert_eq!(armed(&after), usize::from(depth > 1), "{after:?}");
            }
        }
        motion::set_played(false);
    }

    /// A finger that pushes, pops, presents and dismisses faster than the transitions settle must
    /// not leave a screen behind, a gesture armed on a screen that is gone, or two transitions
    /// running on one screen.
    #[test]
    fn rapid_navigation_leaves_one_screen_one_gesture_and_nothing_stale() {
        let _ = motion::drain();
        motion::set_played(true);
        motion::set_reduced_motion(false);
        let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 844.0, ..Viewport::default() });
        let router = rt.build(|cx| {
            let router = Router::create(cx, DemoRoute::Home);
            RouterHost::new(router).transition_style(TransitionStyle::Ios).mount(cx, |cx, route| {
                let _s = cx.use_state(route.route_id());
                cx.text(route.route_id());
            });
            router
        });
        rt.flush_mutations();
        let baseline = rt.signal_count();
        let _ = motion::drain();

        // Each of these lands in its own frame, none of them given the 340ms to settle.
        for step in 0..6 {
            rt.enter(|| match step % 4 {
                0 => router.push(DemoRoute::Detail(step)),
                1 => router.present(DemoRoute::SheetModal),
                2 => router.dismiss(),
                _ => router.pop(),
            });
            rt.flush_mutations();
            let cmds = motion::drain();
            let armed = cmds
                .iter()
                .filter(|c| matches!(c.kind, MotionKind::BackGesture { .. } | MotionKind::DismissGesture { .. }))
                .count();
            assert!(armed <= 1, "step {step} armed {armed} gestures: {cmds:?}");
        }

        // One screen is on its way out at a time, and it is the only one still alive.
        rt.advance_clock(EXIT_SETTLE_MS);
        rt.flush_mutations();
        rt.advance_clock(EXIT_SETTLE_MS);
        rt.flush_mutations();
        // Home, the screen pushed in step 4 and the card presented in step 5 — and nothing else.
        assert_eq!(rt.signal_count(), baseline + 2, "nothing stranded by the transitions it cut off");

        rt.enter(|| router.pop_to_root(false));
        rt.flush_mutations();
        rt.advance_clock(EXIT_SETTLE_MS);
        rt.flush_mutations();
        assert_eq!(rt.signal_count(), baseline, "back at the root every other screen is disposed");
        motion::set_played(false);
    }

    #[test]
    fn every_navigation_sends_a_screen_reader_to_the_screen_that_arrives() {
        let _ = motion::drain();
        let mut rt = Runtime::new();
        let router = rt.build(|cx| {
            let router = Router::create(cx, DemoRoute::Home);
            RouterHost::new(router).mount(cx, |cx, route| {
                cx.text(route.route_id());
            });
            router
        });
        rt.flush_mutations();

        let announced = |ops: &[scion_core::MutationOp]| {
            ops.iter()
                .filter_map(|op| match op {
                    scion_core::MutationOp::AnnounceScreen { id } => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let tagged = |rt: &Runtime, route: &DemoRoute| {
            let tag = format!("{ROUTE_TAG}{}", route.route_id());
            rt.nodes().find(|(_, node)| node.tag.as_deref() == Some(tag.as_str())).map(|(id, _)| id)
        };

        rt.enter(|| router.push(DemoRoute::Detail(7)));
        let ops = rt.flush_mutations();
        let detail = tagged(&rt, &DemoRoute::Detail(7)).expect("the pushed screen is mounted");
        assert_eq!(announced(&ops), vec![detail], "a push reads the screen that arrived");

        rt.enter(|| router.pop());
        let ops = rt.flush_mutations();
        let home = tagged(&rt, &DemoRoute::Home).expect("home stayed mounted");
        assert_eq!(announced(&ops), vec![home], "a pop reads the screen it went back to");

        // Nothing moved, so there is nothing to read again.
        let ops = rt.flush_mutations();
        assert!(announced(&ops).is_empty());
    }

    /// In Arabic a page is turned the other way. The screen came from the right all the same.
    #[test]
    fn from_right_to_left_the_next_screen_comes_from_the_left() {
        for (direction, side) in [(scion_core::LayoutDirection::Ltr, 390.0), (scion_core::LayoutDirection::Rtl, -390.0)] {
            let _ = motion::drain();
            motion::set_played(true);
            motion::set_reduced_motion(false);
            let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 844.0, direction, ..Viewport::default() });
            let router = rt.build(|cx| {
                let router = Router::create(cx, DemoRoute::Home);
                RouterHost::new(router).transition_style(TransitionStyle::Ios).mount(cx, |cx, route| {
                    cx.text(route.route_id());
                });
                router
            });
            rt.flush_mutations();
            let moves = |rt: &mut Runtime| -> Vec<f32> {
                let _ = motion::drain();
                rt.flush_mutations();
                let to = |kind: MotionKind| match kind {
                    MotionKind::Animate { to, .. } => Some(to.translate_x),
                    _ => None,
                };
                motion::drain().into_iter().filter_map(|command| to(command.kind)).filter(|x| *x != 0.0).collect()
            };
            rt.enter(|| router.push(DemoRoute::Detail(1)));
            // The one that goes follows the one that comes, a third as far.
            assert_eq!(moves(&mut rt), [-side * STACK_PARALLAX, side], "{direction:?}");
            rt.enter(|| router.pop());
            let back = moves(&mut rt);
            assert!(back.contains(&side), "{direction:?}: it leaves to where it came from: {back:?}");
        }
        motion::set_played(false);
    }

    #[test]
    fn a_card_modal_takes_the_dismiss_gesture_and_a_pulled_card_goes_away() {
        let _ = motion::drain();
        motion::set_played(true);
        motion::set_reduced_motion(false);
        let mut rt = Runtime::with_viewport(Viewport { width: 390.0, height: 844.0, ..Viewport::default() });
        let router = rt.build(|cx| {
            let router = Router::create(cx, DemoRoute::Home);
            RouterHost::new(router).transition_style(TransitionStyle::Ios).mount(cx, |cx, route| {
                cx.text(route.route_id());
            });
            router
        });
        rt.flush_mutations();
        let _ = motion::drain();

        rt.enter(|| router.present(DemoRoute::SheetModal));
        rt.flush_mutations();
        let cmds = motion::drain();
        assert!(
            cmds.iter().any(|c| matches!(c.kind, MotionKind::DismissGesture { beneath: Some(_) })),
            "a presented card is pulled down, not swiped back: {cmds:?}"
        );
        assert!(
            !cmds.iter().any(|c| matches!(c.kind, MotionKind::BackGesture { .. })),
            "and takes no leading-edge gesture: {cmds:?}"
        );

        // What the host hears when a finger takes the card far enough down.
        assert!(rt.enter(|| router.store().with_state(|s| s.is_modal())));
        let tag = format!("{ROUTE_TAG}{}", DemoRoute::SheetModal.route_id());
        let card = rt
            .nodes()
            .find(|(_, node)| node.tag.as_deref() == Some(tag.as_str()))
            .map(|(id, _)| id)
            .expect("the card is mounted");
        let handler = rt
            .get_node(card)
            .and_then(|node| node.event_handlers.get(&EventKind::Swipe).copied())
            .expect("the card hears swipes");
        assert!(rt.dispatch_event(handler, EventPayload::Swipe(SwipeDirection::Down)));
        rt.flush_mutations();
        assert!(!rt.enter(|| router.store().with_state(|s| s.is_modal())), "the card is gone");
        motion::set_played(false);
    }

    #[test]
    fn reduced_motion_skips_exit_hold_and_disposes_immediately() {
        let _ = motion::drain();
        motion::set_played(true);
        motion::set_reduced_motion(true);
        let mut rt = Runtime::new();
        let router = rt.build(|cx| {
            let router = Router::create(cx, DemoRoute::Home);
            RouterHost::new(router)
                .transition_style(TransitionStyle::Ios)
                .mount(cx, |cx, route| {
                    let _s = cx.use_state(route.route_id());
                    cx.text(route.route_id());
                });
            router
        });
        rt.flush_mutations();
        let baseline = rt.signal_count();

        rt.enter(|| router.push(DemoRoute::Detail(7)));
        rt.flush_mutations();
        rt.enter(|| router.pop());
        rt.flush_mutations();
        assert_eq!(rt.signal_count(), baseline, "reduced motion disposes immediately");
        motion::set_reduced_motion(false);
        motion::set_played(false);
    }

    #[test]
    fn deep_link_stack_and_modal_results_work_through_host() {
        motion::set_played(false);
        let mut rt = Runtime::new();
        let got = Rc::new(Cell::new(None::<u32>));
        let got_cb = Rc::clone(&got);

        let router = rt.build(|cx| {
            let router = Router::create_with_tabs(cx, vec![DemoRoute::Home, DemoRoute::Explore]);
            RouterHost::new(router).mount(cx, |cx, route| {
                cx.text(route.route_id());
            });
            router
        });
        rt.flush_mutations();

        // Deep link stack switches to Explore tab and builds [Explore, Detail(9)].
        assert!(rt.enter(|| router.handle_deep_link("demo://explore/detail/9")));
        rt.flush_mutations();
        assert_eq!(rt.enter(|| router.active_tab()), 1);
        assert_eq!(rt.enter(|| router.current()), DemoRoute::Detail(9));
        assert_eq!(rt.enter(|| router.depth()), 2);

        // Modal present_for_result -> pop_with delivers typed result cleanly.
        rt.enter(|| {
            router.present_for_result(DemoRoute::SheetModal, move |res: Option<u32>| {
                got_cb.set(res);
            });
        });
        rt.flush_mutations();
        assert!(rt.enter(|| router.is_modal()));

        rt.enter(|| router.pop_with(99u32));
        rt.flush_mutations();
        assert_eq!(got.get(), Some(99));
        assert!(!rt.enter(|| router.is_modal()));

        // Auth gate shows Login fallback while denied, and reveals the tabs when open.
        static ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        rt.enter(|| {
            router.gate(|| ALLOWED.load(std::sync::atomic::Ordering::Relaxed), DemoRoute::Login);
        });
        rt.flush_mutations();
        assert_eq!(rt.enter(|| router.current()), DemoRoute::Login);
        ALLOWED.store(true, std::sync::atomic::Ordering::Relaxed);
        rt.enter(|| router.refresh_gate());
        rt.flush_mutations();
        assert_eq!(rt.enter(|| router.current()), DemoRoute::Detail(9));
    }
}
