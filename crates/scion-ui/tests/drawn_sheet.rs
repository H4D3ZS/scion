//! The sheet that Scion draws itself, where the system has none to give it, as on Android. It is opened the way `mount_native`
//! asks for, directly in a screen, and that screen stands over a bar of tabs.
//!
//! Each test is one thing a person needs of it. On the emulator the end of the sheet lay behind the tabs, nothing above it went dark,
//! and a short flick sent it out of sight and left it open. What the host does with a finger and with the button that goes back is in
//! the host's own tests.
//!
//! The tests look at two things on purpose. Where the sheet lies, and where it rests after a drag, they read from the layout and the
//! motion engine. What a finger finds they work out from the operations a host was told. So a repair that changes one and not the other
//! does not pass, and the last button out of reach beside four green tests is not a fault of that test: the sheet has its new place, and
//! the host still holds it in its page.
//!
//! This is half of what an overlay has to keep. That what is typed in it stays as private as where it was called, that it goes with
//! its screen and is hidden with it, and that the views beside it keep their places, is in `scion-core/tests/overlay_tests.rs`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use scion_core::{EventKind, EventPayload, Frame, Insets, MotionHost, MutationOp, NodeId, PanEvent, PanPhase, PanSample, Runtime, Viewport, drain_requests, native, node_id_from_u64};
use scion_layout::{LayoutEngine, MockTextMeasurer};
use scion_router::{Route, Router};
use scion_ui::prelude::*;
use scion_ui::router_host::{RouterHost, TabBarStyle};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Goals;

impl Route for Goals {
    fn route_id(&self) -> String {
        "goals".into()
    }
}

/// A phone as the emulator has it: 1080 by 2340 pixels at 2.75 to a point, with its two bars.
const WINDOW: (f32, f32) = (392.0, 850.0);
const BARS: Insets = Insets { top: 49.0, bottom: 48.0, left: 0.0, right: 0.0 };
/// The bar over the content of a sheet, by which it is taken hold of and closed.
const HEAD: f32 = 60.0;

/// Where the sheet is called: in the screen it belongs to, as `mount_native` asks for, or after the tabs and so over all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Called {
    InItsScreen,
    OverTheTabs,
}

/// What a host holds: its views, one in the other, as the operations told it. What is drawn over what is only here. The tree of the
/// app says who owns a sheet, and that stays its screen wherever the sheet is drawn.
#[derive(Default)]
struct Host {
    inside: HashMap<NodeId, Vec<NodeId>>,
    frames: HashMap<NodeId, Frame>,
    hidden: HashSet<NodeId>,
}

impl Host {
    fn take(&mut self, ops: &[MutationOp]) {
        for op in ops {
            match *op {
                MutationOp::AttachChild { parent, child, index } => {
                    self.let_go(child);
                    let inside = self.inside.entry(parent).or_default();
                    inside.insert(index.min(inside.len()), child);
                }
                MutationOp::DetachChild { child, .. } => self.let_go(child),
                MutationOp::DestroyView { id } => {
                    self.let_go(id);
                    self.inside.remove(&id);
                }
                // Frames count from the window.
                MutationOp::SetFrame { id, x, y, width, height, .. } => {
                    self.frames.insert(id, Frame { x, y, width, height });
                }
                MutationOp::SetVisibility { id, hidden: true, .. } => {
                    self.hidden.insert(id);
                }
                MutationOp::SetVisibility { id, hidden: false, .. } => {
                    self.hidden.remove(&id);
                }
                // `bringToFront`: in front of what is in the same view, and of nothing else.
                MutationOp::PresentOverlay { id, .. } => {
                    if let Some(inside) = self.inside.values_mut().find(|inside| inside.contains(&id)) {
                        inside.retain(|other| *other != id);
                        inside.push(id);
                    }
                }
                _ => {}
            }
        }
    }

    fn let_go(&mut self, id: NodeId) {
        for inside in self.inside.values_mut() {
            inside.retain(|other| *other != id);
        }
    }

    /// What a finger at this point of the window finds in `id`: what is drawn last comes first. On both systems a touch ends at the edge
    /// of a view, also for what is in it and reaches out of it.
    fn found_in(&self, id: NodeId, x: f32, y: f32) -> Option<NodeId> {
        let frame = self.frames.get(&id)?;
        let is_over = (frame.x..frame.x + frame.width).contains(&x) && (frame.y..frame.y + frame.height).contains(&y);
        if !is_over || self.hidden.contains(&id) {
            return None;
        }
        let inside = self.inside.get(&id).into_iter().flatten().rev();
        inside.copied().find_map(|child| self.found_in(child, x, y)).or(Some(id))
    }
}

struct Seen {
    rt: Runtime,
    host: Host,
    layout: LayoutEngine,
    motion: MotionHost,
    page: NodeId,
    button: NodeId,
    open: Signal<bool>,
}

impl Seen {
    fn new(called: Called, is_open: bool) -> Self {
        Self::with_stops(called, is_open, &[0.6, 0.92])
    }

    fn with_stops(called: Called, is_open: bool, stops: &'static [f32]) -> Self {
        // What Android declares of this: the glass of a bar, and no sheet.
        native::declare(&[native::GLASS]);
        let _ = drain_requests();
        let mut rt = Runtime::with_viewport(Viewport { width: WINDOW.0, height: WINDOW.1, safe_insets: BARS, ..Viewport::default() });
        let (page, last) = (Rc::new(Cell::new(NodeId::default())), Rc::new(Cell::new(NodeId::default())));
        let (of_page, of_button) = (Rc::clone(&page), Rc::clone(&last));
        let (opened, theme) = (Rc::new(Cell::new(None::<Signal<bool>>)), Theme::light());
        let of_open = Rc::clone(&opened);
        let sheet = Rc::new(move |cx: &mut UiContext<'_>| {
            let open = cx.create_signal(is_open);
            of_open.set(Some(open));
            let of_button = Rc::clone(&of_button);
            BottomSheet::new(theme).title("New goal").detents(stops.to_vec()).mount_native(cx, open, move |cx| {
                for name in ["What for", "How much", "Wanted by"] {
                    cx.text(name).height(Dimension::Px(44.0)).flex_shrink(0.0);
                }
                of_button.set(button(cx, "Start saving", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).id());
            });
        });
        rt.build(|cx| {
            cx.zstack(|cx| {
                let router = Router::create_with_tabs(cx, vec![Goals, Goals]);
                let in_screen = Rc::clone(&sheet);
                RouterHost::new(router).tab_bar(TabBarStyle::Native).mount_with_tabs(cx, &[("house", "Home"), ("target", "Goals")], theme, move |cx, _| {
                    of_page.set(NativeAppBar::new("Goals", theme).inline().page(cx, |cx| {
                        // As full as a page is. One with a single line gives way to the sheet and hides that the two share a column: the
                        // fuller the page, the further down the sheet.
                        for row in 0..14 {
                            cx.text(format!("Goal {row}")).height(Dimension::Px(60.0)).flex_shrink(0.0);
                        }
                    }).id());
                    if called == Called::InItsScreen {
                        in_screen(cx);
                    }
                });
                if called == Called::OverTheTabs {
                    sheet(cx);
                }
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        });
        let mut seen = Self { rt, host: Host::default(), layout: LayoutEngine::new(), motion: MotionHost::new(), page: page.get(), button: last.get(), open: opened.get().expect("a sheet") };
        seen.tell_the_host();
        let frames = seen.layout.compute(&mut seen.rt, &mut MockTextMeasurer::new());
        seen.host.take(&frames);
        seen.play(1_000);
        native::declare(&[]);
        seen
    }

    fn tell_the_host(&mut self) {
        let mut ops = self.rt.flush_mutations();
        self.motion.observe(&mut ops);
        self.host.take(&ops);
    }

    fn play(&mut self, ms: u64) {
        for _ in 0..ms / 16 {
            self.motion.advance(&mut self.rt, 16);
            self.tell_the_host();
        }
    }

    /// Drags the sheet down by `dy` points and lets it go at `speed` points a second, and waits until it is at rest. This is what a
    /// host tells of a finger, with the right speed: whether a host reads that from the finger is for a test of the host.
    fn drag(&mut self, dy: f32, speed: f32) {
        let sheet = self.sheet();
        let pan = self.rt.get_node(sheet).and_then(|node| node.event_handlers.get(&EventKind::Pan)).copied().expect("a sheet that can be dragged");
        let told = [
            (PanPhase::Began, 0.0, 0.0, PanEvent::Began),
            (PanPhase::Changed, dy, 0.0, PanEvent::Changed { dx: 0.0, dy, vx: 0.0, vy: 0.0 }),
            (PanPhase::Ended, dy, speed, PanEvent::Ended { vx: 0.0, vy: speed }),
        ];
        for (phase, ty, vy, event) in told {
            self.motion.push_pan_sample(PanSample { node: sheet, phase, tx: 0.0, ty, vx: 0.0, vy });
            self.play(16);
            self.rt.dispatch_event(pan, EventPayload::Pan(event));
        }
        self.play(2_000);
    }

    /// How many points of the sheet are in the window, above the bar of the system. `None` when it is closed.
    fn left_of_it(&self) -> Option<f32> {
        let sheet = self.sheet();
        let mut above = std::iter::successors(self.rt.get_node(sheet), |node| self.rt.get_node(node.parent?));
        if above.any(|node| node.visibility.hidden) {
            return None;
        }
        let down = self.motion.engine().pose(sheet).map_or(0.0, |pose| pose.translate_y);
        Some((WINDOW.1 - BARS.bottom - self.frame(sheet).y - down).max(0.0))
    }

    /// How far down from its highest place the sheet comes to rest.
    fn stops(&self) -> Vec<f32> {
        self.motion.pan_config(self.sheet()).expect("a sheet that can be dragged").snap_y.clone()
    }

    fn frame(&self, id: NodeId) -> Frame {
        self.layout.frame(id).expect("it was laid out")
    }

    fn sheet(&self) -> NodeId {
        self.rt.nodes().find(|(_, node)| node.tag.as_deref() == Some(SHEET_CONTENT_TAG)).expect("a sheet").0
    }

    /// Whether `id` is `of` or somewhere in it.
    fn is_in(&self, id: NodeId, of: NodeId) -> bool {
        std::iter::successors(Some(id), |id| self.rt.get_node(*id)?.parent).any(|id| id == of)
    }
}

/// A sheet with the frame of the whole window that is still a view of its page would be drawn there and be dead: the repair has two
/// halves, where the sheet lies and in which view it is, and this is the first without the second.
#[test]
fn a_finger_finds_nothing_outside_of_the_view_it_is_in() {
    let [root, page, sheet] = [1, 2, 3].map(|number| node_id_from_u64(1 << 32 | number));
    let at = |id, y, height| MutationOp::SetFrame { id, x: 0.0, y, width: 300.0, height, transition: None };
    let mut host = Host::default();
    host.take(&[at(root, 0.0, 600.0), at(page, 0.0, 400.0), at(sheet, 0.0, 600.0)]);
    host.take(&[MutationOp::AttachChild { parent: root, child: page, index: 0 }, MutationOp::AttachChild { parent: page, child: sheet, index: 0 }]);
    assert_eq!((host.found_in(root, 10.0, 300.0), host.found_in(root, 10.0, 500.0)), (Some(sheet), Some(root)));
    host.take(&[MutationOp::DetachChild { parent: page, child: sheet }, MutationOp::AttachChild { parent: root, child: sheet, index: 1 }]);
    assert_eq!(host.found_in(root, 10.0, 500.0), Some(sheet), "with both halves");
}

/// What has to hold wherever the sheet is called from: it is over everything, and a finger finds its last button.
fn lies_over_everything(called: Called) {
    let (closed, open) = (Seen::new(called, false), Seen::new(called, true));
    assert_eq!(open.frame(open.page), closed.frame(closed.page), "the page is as large as it was before the sheet was opened");
    let veil = open.rt.nodes().find(|(_, node)| node.is_overlay && !node.visibility.hidden).expect("what darkens the page").0;
    let (veil, page) = (open.frame(veil), open.frame(open.page));
    assert!(veil.y <= page.y && veil.y + veil.height >= page.y + page.height, "what darkens the page lies over all of it: {veil:?} over {page:?}");
}

fn its_last_button_can_be_reached(open: &Seen) {
    let button = open.frame(open.button);
    let end = button.y + button.height + open.stops().into_iter().reduce(f32::min).expect("a height to rest at");
    assert!(end <= WINDOW.1 - BARS.bottom, "where the sheet is highest its button ends at {end} points, under the bar of the system");
    // The finger is tried where the button was laid out. That is where it is drawn as well, because this is the sheet at its highest,
    // and only further down is it moved. At a lower stop a finger here would rightly find nothing of it.
    let root = open.rt.root().expect("a root");
    let hit = open.host.found_in(root, button.x + button.width / 2.0, button.y + button.height / 2.0).expect("something is there");
    let what = open.rt.get_node(hit).map(|node| (node.kind, node.tag.clone(), node.text.clone()));
    assert!(open.is_in(hit, open.button), "a finger on the button finds {what:?}");
}

#[test]
fn a_sheet_called_in_its_screen_lies_over_everything() {
    lies_over_everything(Called::InItsScreen);
}

#[test]
fn a_sheet_called_over_the_tabs_lies_over_everything() {
    lies_over_everything(Called::OverTheTabs);
}

#[test]
fn the_last_button_of_a_sheet_called_in_its_screen_can_be_reached() {
    its_last_button_can_be_reached(&Seen::new(Called::InItsScreen, true));
}

#[test]
fn the_last_button_of_a_sheet_called_over_the_tabs_can_be_reached() {
    its_last_button_can_be_reached(&Seen::new(Called::OverTheTabs, true));
}

/// A sheet without stops is as high as what is in it, so its last button is at its foot: over the tabs, and next to the bar of the
/// system. In one with stops and little in it the button is far above both, and nothing that is wrong down there is noticed.
#[test]
fn the_last_button_at_the_foot_of_a_sheet_can_be_reached() {
    for called in [Called::InItsScreen, Called::OverTheTabs] {
        let open = Seen::with_stops(called, true, &[]);
        let (button, page) = (open.frame(open.button), open.frame(open.page));
        assert!(button.y + button.height > WINDOW.1 - 2.0 * BARS.bottom, "this is about the foot, and the button is at {button:?}, the page at {page:?}");
        its_last_button_can_be_reached(&open);
    }
}

/// Over the tabs, where nothing else is in its way, so this is about the heights and about nothing else.
#[test]
fn a_sheet_can_be_taken_hold_of_at_every_height_it_rests_at() {
    let open = Seen::new(Called::OverTheTabs, true);
    let top = open.frame(open.sheet()).y;
    for stop in open.stops() {
        let at = top + stop;
        assert!(at >= 0.0 && at + HEAD <= WINDOW.1 - BARS.bottom, "it rests with its top at {at} points of {}: nothing is left to hold", WINDOW.1);
    }
}

/// A sheet that was thrown away is opened again, and is where it was the first time. On the emulator it was out of sight, open, and
/// nothing could be done on its page.
#[test]
fn a_sheet_that_was_flicked_away_can_be_opened_again() {
    let mut seen = Seen::new(Called::OverTheTabs, true);
    let first = seen.left_of_it();
    seen.drag(150.0, 1_875.0);
    assert_eq!(seen.left_of_it(), None, "the flick closes it");
    let open = seen.open;
    seen.rt.enter(|| open.set(true));
    seen.play(2_000);
    assert_eq!(seen.left_of_it(), first, "opened again");
}

/// No speed is in it, so this is about where the sheet may rest and about nothing else.
#[test]
fn a_sheet_that_is_dragged_slowly_by_150_points_is_closed_or_still_there() {
    let mut open = Seen::new(Called::OverTheTabs, true);
    open.drag(150.0, 0.0);
    let left = open.left_of_it();
    assert!(left.is_none_or(|left| left >= HEAD), "it is open, and {left:?} points of it are in the window");
}

/// 150 points in 80 milliseconds, with the speed told as it is.
#[test]
fn a_short_flick_closes_a_sheet() {
    let mut open = Seen::new(Called::OverTheTabs, true);
    open.drag(150.0, 1_875.0);
    assert_eq!(open.left_of_it(), None, "it was thrown down and is open");
}
