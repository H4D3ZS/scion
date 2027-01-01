//! What a hand does to a picture and to a list (`scion_ui::gestures`): zoom with two fingers, and drag a row to another place.
//!
//! Both are the engine's motion, like everything in [`crate::motion`]: the view follows the fingers, resists past its ends,
//! and is let go with the speed it had.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use scion_core::{
    ContentMode, Dimension, EventKind, EventPayload, HapticStyle, ImageSource, Insets, LayoutStyle, MotionRequest, NodeBuilder, NodeId,
    PanEvent, PanMotionAxis, PanMotionConfig, ScrollAxis, Signal, SpringConfig, UiContext, ZoomMotionConfig, request_motion,
};
use scion_layout::motion::MotionKind;

use crate::motion::{MotionModifiers, animate, play_with_haptic, scroll_to};
use crate::virtualize::{LIVE_SCROLL_TAG, OVERSCAN_ROWS, pool_size, window_start};

/// A picture that two fingers zoom, and that stays in its place: give it a size, and what is outside of it is cut off.
///
/// `label` is what a screen reader says of it. A double tap goes closer to that point and back. See [`ZoomMotionConfig`] for the
/// scales, for a picture that can be turned, and for what VoiceOver and TalkBack call going closer and going back.
///
/// An `.on_tap(..)` on it is called once for a tap, as soon as it is clear that no second one follows.
///
/// ```
/// use scion_ui::prelude::*;
/// use scion_ui::gestures::zoomable_image;
/// # let mut rt = Runtime::new();
/// # rt.build(|cx| {
/// let photo = ImageSource::Url("https://example.com/kyoto.jpg".into());
/// zoomable_image(cx, photo, "A street in Kyoto", scion_core::ZoomMotionConfig::new())
///     .width(Dimension::Percent(100.0))
///     .height(Dimension::Percent(100.0));
/// # });
/// ```
pub fn zoomable_image<'a>(
    cx: &'a mut UiContext<'_>,
    source: ImageSource,
    label: impl Into<String>,
    config: ZoomMotionConfig,
) -> NodeBuilder<'a> {
    let label = label.into();
    cx.zstack(move |cx| {
        cx.image(source)
            .content_mode(ContentMode::Contain)
            .a11y_label(label)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .on_zoom_motion(config);
    })
    .tag(scion_core::native::CLIP)
}

/// How much larger a row is while it is in the hand.
const LIFTED_SCALE: f32 = 1.03;
/// The longest a row takes to its place. After that the rows no longer glide when the list moves them.
const SETTLED_MS: u64 = 700;
/// How fast the list scrolls while a row is held at its edge, in lengths of a row a second.
const EDGE_ROWS_PER_SEC: f32 = 9.0;

/// A recycled list whose rows can be dragged to another place. On iOS and Android: a browser has no long press to lift a row
/// with, and there the list only scrolls.
///
/// A finger that rests on a row lifts it, and the others make room as it passes them. At the upper and lower edge the list
/// scrolls. A row is known by its key and not by its number, so an item that comes in or goes away under the finger, from a sync,
/// does not have it drag another one. If the item in the hand goes away, the drag ends.
///
/// Dragging must not be the only way: someone who cannot drag needs a menu or a button that moves an item too.
///
/// # When to save the new order
///
/// Give the list a copy of the order to work on, and not what the app saves. Open a page of its own for it, "Change the order", and
/// put the items into a signal there. Each step of a drag changes that copy only. Save once, when the person taps "Done", and not at
/// all if nothing moved; one write is also one thing to undo. So nothing is saved while a finger moves, and the page under the finger
/// is not built again, because it does not read what the app saves.
///
/// If the saved list can change meanwhile, from a sync, take only the order from the copy: an item that was removed does not come
/// back, and a new one goes to the end.
///
/// A page of its own is also the simple answer where the list would be inside a page that scrolls, and two scrollers would want the
/// same finger.
///
/// The plan that comes to mind first is to save when a row is put down. The list does not report that moment, only each step, and
/// the design that does not need it is the better one: a person who moves five rows has made one change.
///
/// ```
/// use scion_ui::prelude::*;
/// use scion_ui::gestures::{ReorderableList, move_onto};
/// #[derive(Clone)]
/// struct Trip { id: u64, city: String }
/// # let mut rt = Runtime::new();
/// # rt.build(|cx| {
/// let trips = cx.create_signal(vec![Trip { id: 7, city: "Kyoto".into() }, Trip { id: 9, city: "Porto".into() }]);
/// ReorderableList::new(56.0, 600.0).mount(
///     cx,
///     move || trips.with(|trips| trips.iter().map(|trip| trip.id).collect()),
///     move |id, onto| trips.update(|trips| move_onto(trips, |trip| trip.id, id, onto)),
///     move |cx, row| {
///         cx.reactive_text(move || trips.with(|trips| trips.get(row.get()).map_or(String::new(), |trip| trip.city.clone())));
///     },
/// );
/// # });
/// ```
#[derive(Clone, Copy, Debug)]
pub struct ReorderableList {
    row_height: f32,
    gap: f32,
    viewport_height: f32,
}

/// Moves the item named `key` to the place of the one named `onto`, and the ones between them up or down by one. Does nothing
/// when either is not there any more.
pub fn move_onto<T, K: PartialEq>(items: &mut Vec<T>, key_of: impl Fn(&T) -> K, key: &K, onto: &K) {
    let place = |key: &K| items.iter().position(|item| key_of(item) == *key);
    if let (Some(from), Some(to)) = (place(key), place(onto)) {
        let item = items.remove(from);
        items.insert(to, item);
    }
}

impl ReorderableList {
    /// Rows of `row_height` in a list that is `viewport_height` high.
    #[must_use]
    pub const fn new(row_height: f32, viewport_height: f32) -> Self {
        Self { row_height, gap: 0.0, viewport_height }
    }

    /// Sets the space between rows.
    #[must_use]
    pub const fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Mounts the list of the items that `keys()` names, in their order. A key belongs to one item for as long as that is there,
    /// as with `cx.keyed`: its id, and not its place.
    ///
    /// `on_move(key, onto)` is called at each step of a drag and has to move the item `key` to the place of `onto`, which lies
    /// next to it: [`move_onto`] does. A list that leaves it where it is has refused the step.
    ///
    /// `cell(cx, index)` builds a row once, as in [`virtual_list`](crate::virtualize::virtual_list): read `index.get()` in its
    /// reactive closures, and look the item up with `get`.
    pub fn mount<'a, K: Clone + PartialEq + 'static>(
        self,
        cx: &'a mut UiContext<'_>,
        keys: impl Fn() -> Vec<K> + 'static,
        on_move: impl Fn(&K, &K) + 'static,
        cell: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
    ) -> NodeBuilder<'a> {
        let Self { row_height, gap, viewport_height } = self;
        let pitch = (row_height + gap).max(1.0);
        let pool = pool_size(viewport_height, pitch, OVERSCAN_ROWS);
        let state = Rc::new(Reorder {
            pitch,
            row_height,
            viewport_height,
            rows: (0..pool).map(|slot| cx.component_state(slot)).collect(),
            nodes: RefCell::new(Vec::with_capacity(pool)),
            list: Cell::new(NodeId::default()),
            // Signals, because a tree that is built again finds the list scrolled and these where they were.
            scroll: cx.component_state(0.0),
            first: cx.component_state(0),
            count: cx.component_state(0),
            hand: cx.component_state(None),
            lifts: cx.component_state(0),
            glides: cx.component_state(false),
            is_felt: Cell::new(false),
            known: RefCell::new(Vec::new()),
            keys: Box::new(keys),
            on_move: Box::new(on_move),
        });
        // Before anything asks for the row in the hand. Another number of slots is another tree, in views that know no finger.
        if state.hand().is_some_and(|hand| hand.slots != pool) {
            state.forget_the_hand();
        }
        let (body, scrolled) = (Rc::clone(&state), Rc::clone(&state));
        let list = cx
            .scroll_view(ScrollAxis::Vertical, move |cx| {
                let count = body.count;
                cx.zstack(move |cx| {
                    let follow = Rc::clone(&body);
                    cx.use_effect(move || follow.follow_the_items());
                    for (slot, row) in body.rows.iter().copied().enumerate() {
                        let state = Rc::clone(&body);
                        let drag = PanMotionConfig::new(PanMotionAxis::Y).snap_y(vec![0.0]).after_long_press();
                        let node = cx
                            .view(|cx| cell(cx, row))
                            .on_pan_motion(drag)
                            .on_pan(move |event| state.on_pan(slot, event))
                            .reactive(move |patch| {
                                let row = row.get();
                                patch.set_hidden(row >= count.get());
                                patch.set_layout(LayoutStyle {
                                    width: Dimension::Percent(100.0),
                                    height: Dimension::Px(row_height),
                                    margin: Insets { top: row as f32 * pitch, ..Insets::ZERO },
                                    ..LayoutStyle::default()
                                });
                            })
                            .id();
                        body.nodes.borrow_mut().push(node);
                    }
                    // Once the rows are there: one that turns up somewhere else is told not to fly.
                    let window = Rc::clone(&body);
                    cx.use_effect(move || window.keep_window());
                })
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| {
                    patch.set_min_height(Dimension::Px((count.get() as f32 * pitch - gap).max(0.0)));
                });
            })
            .tag(LIVE_SCROLL_TAG)
            .on_event(EventKind::Scroll, move |payload| {
                if let EventPayload::Scroll { y, .. } = payload {
                    scrolled.on_scroll(y);
                }
            })
            .height(Dimension::Px(viewport_height));
        state.list.set(list.id());
        state.hold_on();
        list
    }
}

/// The row that is in the hand.
#[derive(Clone, Debug)]
struct Hand<K> {
    slot: usize,
    /// How many slots the list had.
    slots: usize,
    node: NodeId,
    key: K,
    /// How far down the page it was when it was lifted.
    top: f32,
    /// How far the finger went since.
    moved: f32,
    /// Where the list was scrolled to when it was lifted.
    scroll: f32,
}

/// Moves the item with the first key to the place of the one with the second.
type OnMove<K> = Box<dyn Fn(&K, &K)>;

struct Reorder<K: 'static> {
    pitch: f32,
    row_height: f32,
    viewport_height: f32,
    /// The row each slot shows.
    rows: Vec<Signal<usize>>,
    nodes: RefCell<Vec<NodeId>>,
    list: Cell<NodeId>,
    scroll: Signal<f32>,
    first: Signal<usize>,
    count: Signal<usize>,
    hand: Signal<Option<Hand<K>>>,
    /// Counts the lifts, so that what the last one left to do does not disturb the next.
    lifts: Signal<u32>,
    /// Whether the rows glide when the list moves them: from a lift until the last row is in its place.
    glides: Signal<bool>,
    /// Whether the finger that has a row has said anything in this tree.
    is_felt: Cell<bool>,
    /// The keys as they were read last.
    known: RefCell<Vec<K>>,
    keys: Box<dyn Fn() -> Vec<K>>,
    on_move: OnMove<K>,
}

impl<K: Clone + PartialEq + 'static> Reorder<K> {
    fn node(&self, slot: usize) -> NodeId {
        self.nodes.borrow().get(slot).copied().unwrap_or_default()
    }

    fn hand(&self) -> Option<Hand<K>> {
        self.hand.get_untracked()
    }

    /// The slot in the hand.
    fn held(&self) -> Option<usize> {
        self.hand.with_untracked(|hand| hand.as_ref().map(|hand| hand.slot))
    }

    /// The tree was built again over the state of the one before, as when the phone goes dark, with a row in the hand. In another
    /// view it is in no hand any more. In one of the same name it may be: a host that could keep its views has the finger still on
    /// it, and one that made them anew has not, and nobody says which. So it waits for the finger to say something.
    fn hold_on(&self) {
        if self.hand().is_some_and(|hand| self.node(hand.slot) != hand.node) {
            self.forget_the_hand();
        }
    }

    fn forget_the_hand(&self) {
        self.hand.set(None);
        self.glides.set(false);
    }

    /// The finger that has a row says something. What ended with the tree before starts again.
    fn feel(self: &Rc<Self>) {
        if !self.is_felt.replace(true) {
            self.glide();
            self.watch_the_edge();
        }
    }

    fn glide(&self) {
        self.glides.set(true);
        for &node in self.nodes.borrow().iter() {
            request_motion(MotionRequest::LayoutTransition { node, spring: SpringConfig::snappy() });
        }
    }

    fn watch_the_edge(self: &Rc<Self>) {
        let state = Rc::clone(self);
        let mut last = None;
        scion_core::frame_loop(move |now| {
            let passed = last.replace(now).map_or(0, |last| now - last);
            state.scroll_at_the_edge(passed as f32 / 1000.0)
        });
    }

    fn on_pan(self: &Rc<Self>, slot: usize, event: PanEvent) {
        match event {
            PanEvent::Began => self.lift(slot),
            PanEvent::Changed { dy, .. } => {
                if self.held() == Some(slot) {
                    self.feel();
                    self.hand.update(|hand| hand.iter_mut().for_each(|hand| hand.moved = dy));
                    self.make_room();
                } else {
                    // Its item is gone, or another row is in the hand.
                    request_motion(MotionRequest::LetGo { node: self.node(slot) });
                }
            }
            PanEvent::Ended { .. } => {
                if self.held() == Some(slot) {
                    self.put_down();
                }
            }
        }
    }

    fn lift(self: &Rc<Self>, slot: usize) {
        if self.held().is_some() {
            if self.is_felt.get() {
                return;
            }
            // It was in the hand when the tree was built again, and no finger has said anything since.
            self.put_down();
        }
        let row = self.rows[slot].get_untracked();
        let Some(key) = self.known.borrow().get(row).cloned() else { return };
        let node = self.node(slot);
        let hand = Hand { slot, slots: self.rows.len(), node, key, top: row as f32 * self.pitch, moved: 0.0, scroll: self.scroll.get_untracked() };
        self.hand.set(Some(hand));
        self.lifts.update(|lifts| *lifts = lifts.wrapping_add(1));
        let _ = animate(node).scale(LIFTED_SCALE).play();
        self.is_felt.set(false);
        self.feel();
    }

    fn put_down(self: &Rc<Self>) {
        let Some(hand) = self.hand() else { return };
        self.hand.set(None);
        let _ = animate(self.node(hand.slot)).scale(1.0).play();
        // It may have been far from the window, where its item had gone.
        self.recycle(self.first.get_untracked(), None);
        let (state, lift) = (Rc::clone(self), self.lifts.get_untracked());
        scion_core::after_ms(SETTLED_MS, move || {
            if state.lifts.get_untracked() == lift {
                state.glides.set(false);
                for &node in state.nodes.borrow().iter() {
                    request_motion(MotionRequest::NoLayoutTransition { node });
                }
            }
        });
    }

    /// Reads which items there are. The slot in the hand stays with its item wherever that is now, and is put down if the item
    /// is gone.
    fn follow_the_items(self: &Rc<Self>) {
        let keys = (self.keys)();
        if self.count.get_untracked() != keys.len() {
            self.count.set(keys.len());
        }
        let place = self.hand().map(|hand| (hand.slot, keys.iter().position(|key| *key == hand.key)));
        self.known.replace(keys);
        match place {
            Some((slot, Some(row))) => {
                let was = self.rows[slot].get_untracked();
                if was != row {
                    if let Some(other) = self.rows.iter().find(|other| other.get_untracked() == row) {
                        other.set(was);
                    }
                    self.rows[slot].set(row);
                    // Where nothing showed that row, nothing shows now what was here.
                    self.recycle(self.first.get_untracked(), Some(slot));
                }
            }
            Some((slot, None)) => {
                request_motion(MotionRequest::LetGo { node: self.node(slot) });
                self.put_down();
            }
            None => {}
        }
    }

    /// Lets the row in the hand change places with its neighbours until it is where it is held.
    fn make_room(self: &Rc<Self>) {
        if self.held().is_none() {
            return;
        }
        self.follow_the_items();
        let (Some(hand), Some(last)) = (self.hand(), self.known.borrow().len().checked_sub(1)) else { return };
        let top = hand.top + hand.moved + self.scroll.get_untracked() - hand.scroll;
        let target = ((top / self.pitch).round().max(0.0) as usize).min(last);
        let row = || self.rows[hand.slot].get_untracked();
        let from = row();
        while row() != target {
            let next = if target > row() { row() + 1 } else { row() - 1 };
            let Some(onto) = self.known.borrow().get(next).cloned() else { break };
            (self.on_move)(&hand.key, &onto);
            self.follow_the_items();
            // The app may have refused, or have done something else with it.
            if row() != next || self.held().is_none() {
                break;
            }
        }
        if row() != from {
            play_with_haptic(self.node(hand.slot), MotionKind::StopPulse, HapticStyle::Selection);
        }
    }

    fn on_scroll(self: &Rc<Self>, y: f32) {
        let by = y - self.scroll.get_untracked();
        self.scroll.set(y);
        let held = self.held();
        if let Some(slot) = held {
            // The row lies on the page and the finger does not.
            request_motion(MotionRequest::Nudge { node: self.node(slot), dx: 0.0, dy: by });
        }
        let first = window_start(y, self.pitch, OVERSCAN_ROWS);
        if first != self.first.get_untracked() {
            self.first.set(first);
            self.recycle(first, held);
        }
        self.make_room();
    }

    /// A tree that is built again with another number of slots finds the list scrolled, and the slots at their start.
    fn keep_window(&self) {
        let first = self.first.get();
        self.rows.iter().for_each(|row| _ = row.get());
        self.recycle(first, self.held());
    }

    /// Gives the slots whose row left the window the rows that came into it. A drag leaves the slots in any order, so they are
    /// looked for, and the one in the hand stays what it is.
    fn recycle(&self, first: usize, held: Option<usize>) {
        let window = first..first + self.rows.len();
        let shown: Vec<usize> = self.rows.iter().map(|row| row.get_untracked()).collect();
        let mut missing = window.clone().filter(|row| !shown.contains(row));
        for (slot, row) in shown.iter().enumerate() {
            if window.contains(row) || held == Some(slot) {
                continue;
            }
            let Some(next) = missing.next() else { break };
            self.rows[slot].set(next);
            // It turns up somewhere else and does not fly there, also when the last row that was put down still glides.
            if self.glides.get_untracked() {
                let node = self.node(slot);
                request_motion(MotionRequest::NoLayoutTransition { node });
                if held.is_some() {
                    request_motion(MotionRequest::LayoutTransition { node, spring: SpringConfig::snappy() });
                }
            }
        }
    }

    /// Scrolls while the row is held at the upper or lower edge. `false` once nothing is held.
    fn scroll_at_the_edge(&self, secs: f32) -> bool {
        let Some(hand) = self.hand() else { return false };
        let top = hand.top + hand.moved - hand.scroll;
        let margin = self.pitch * 0.75;
        let above = (margin - top).clamp(0.0, margin);
        let below = (top + self.row_height + margin - self.viewport_height).clamp(0.0, margin);
        let speed = (below - above) / margin * EDGE_ROWS_PER_SEC * self.pitch;
        let (count, scroll) = (self.count.get_untracked(), self.scroll.get_untracked());
        let end = (count as f32 * self.pitch - self.viewport_height).max(0.0);
        let to = (scroll + speed * secs).clamp(0.0, end);
        if (to - scroll).abs() > 0.1 {
            scroll_to(self.list.get(), to, false);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::{MotionHost, PanPhase, PanSample, Runtime, Viewport};
    use scion_layout::{LayoutEngine, MockTextMeasurer};

    const ROW: f32 = 50.0;

    fn app(rt: &mut Runtime, rows: usize) -> (NodeId, Signal<Vec<String>>) {
        rt.build(|cx| {
            let names = cx.create_signal((0..rows).map(|row| format!("row {row}")).collect::<Vec<_>>());
            let list = ReorderableList::new(ROW, 400.0)
                .mount(
                    cx,
                    move || names.get(),
                    move |name, onto| names.update(|names| move_onto(names, String::clone, name, onto)),
                    move |cx, row| {
                        cx.reactive_text(move || names.with(|names| names.get(row.get()).cloned().unwrap_or_default()));
                    },
                )
                .id();
            (list, names)
        })
    }

    /// A screen with a list of names, and the host around it.
    struct Screen {
        rt: Runtime,
        host: MotionHost,
        layout: LayoutEngine,
        names: Signal<Vec<String>>,
        list: NodeId,
        now: f64,
    }

    impl Screen {
        fn new(rows: usize) -> Self {
            let mut rt = Runtime::with_viewport(Viewport { width: 300.0, height: 400.0, ..Viewport::default() });
            let (list, names) = app(&mut rt, rows);
            let mut screen = Self { rt, host: MotionHost::new(), layout: LayoutEngine::new(), names, list, now: 0.0 };
            screen.frame();
            screen
        }

        /// One frame of the display: what waits is flushed, laid out and moved on, and a scroll the app asked for comes back.
        fn frame(&mut self) {
            self.now += 1.0 / 60.0;
            self.rt.advance_clock(17);
            self.flush();
            let scrolls = scion_layout::motion::drain().into_iter().filter_map(|command| match command.kind {
                MotionKind::ScrollTo { y, .. } => Some(y),
                _ => None,
            });
            for y in scrolls.collect::<Vec<_>>() {
                self.scroll(y);
            }
            let _ = self.host.step(self.now, &mut Vec::new());
            self.rt.end_plays(self.host.take_ended());
        }

        fn flush(&mut self) {
            let mut ops = self.rt.flush_mutations();
            ops.extend(self.layout.compute(&mut self.rt, &mut MockTextMeasurer::new()));
            let _ = self.host.observe(&mut ops);
            self.host.drain_requests();
        }

        fn scroll(&mut self, y: f32) {
            let handler = self.rt.get_node(self.list).unwrap().event_handlers[&EventKind::Scroll];
            self.rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y });
            self.flush();
        }

        /// What each row shows, and where: the name, and how far down the page it is seen.
        fn seen(&self) -> Vec<(String, f32)> {
            let mut seen: Vec<(String, f32)> = self
                .rt
                .nodes()
                .filter_map(|(id, node)| {
                    let text = node.text.clone().filter(|text| !text.is_empty())?;
                    let slot = node.parent?;
                    let _ = id;
                    let moved = self.host.engine().pose(slot).map_or(0.0, |pose| pose.translate_y);
                    Some((text, self.layout.frame(slot)?.y + moved))
                })
                .collect();
            seen.sort_by(|a, b| a.1.total_cmp(&b.1));
            seen
        }

        fn slot_of(&self, name: &str) -> NodeId {
            self.rt.nodes().find(|(_, node)| node.text.as_deref() == Some(name)).and_then(|(_, node)| node.parent).unwrap()
        }

        fn drag(&mut self, node: NodeId, phase: PanPhase, ty: f32) {
            let sample = PanSample { node, phase, tx: 0.0, ty, vx: 0.0, vy: 0.0 };
            self.host.push_pan_sample(sample);
            let _ = self.host.step(self.now, &mut Vec::new());
            self.rt.dispatch_pan(&sample);
            self.frame();
        }

        fn rest(&mut self) {
            for _ in 0..240 {
                self.frame();
            }
            assert!(self.host.is_idle(), "it never comes to rest");
        }

        fn names(&self) -> Vec<String> {
            self.names.get_untracked()
        }
    }

    #[test]
    fn a_row_in_the_hand_stays_under_the_finger_and_the_others_make_room() {
        let mut screen = Screen::new(8);
        let row = screen.slot_of("row 1");
        screen.drag(row, PanPhase::Began, 0.0);
        for ty in [10.0, 24.0, 26.0, 60.0, 80.0, 110.0] {
            screen.drag(row, PanPhase::Changed, ty);
            let at = screen.seen().into_iter().find(|(name, _)| name == "row 1").unwrap().1;
            assert!((at - (ROW + ty)).abs() < 0.6, "the finger is at {} and the row at {at}", ROW + ty);
        }
        assert_eq!(screen.names()[..4], ["row 0", "row 2", "row 3", "row 1"], "two places further down");
        screen.drag(row, PanPhase::Ended, 110.0);
        screen.rest();
        let seen = screen.seen();
        for (row, (name, at)) in seen.iter().enumerate() {
            assert_eq!(*name, screen.names()[row]);
            assert!((at - row as f32 * ROW).abs() < 0.5, "{name} rests at {at}");
        }
    }

    #[test]
    fn a_neighbour_glides_and_does_not_jump() {
        let mut screen = Screen::new(8);
        let row = screen.slot_of("row 1");
        screen.drag(row, PanPhase::Began, 0.0);
        screen.drag(row, PanPhase::Changed, 30.0);
        let at = screen.seen().into_iter().find(|(name, _)| name == "row 2").unwrap().1;
        assert!(at > 60.0 && at < 100.0, "on its way from 100 to 50: {at}");
    }

    #[test]
    fn held_at_the_edge_the_list_scrolls_and_the_row_goes_along() {
        let mut screen = Screen::new(100);
        let row = screen.slot_of("row 6");
        screen.drag(row, PanPhase::Began, 0.0);
        screen.drag(row, PanPhase::Changed, 50.0);
        for _ in 0..120 {
            screen.frame();
        }
        let place = screen.names().iter().position(|name| name == "row 6").unwrap();
        assert!(place > 12, "it went to {place}");
        let mut sorted = screen.names();
        sorted.sort_by_key(|name| name[4..].parse::<usize>().unwrap());
        assert_eq!(sorted, (0..100).map(|row| format!("row {row}")).collect::<Vec<_>>(), "nothing is lost");
        let rows: Vec<String> = screen.seen().into_iter().map(|(name, _)| name).collect();
        assert_eq!(rows.iter().filter(|name| *name == "row 6").count(), 1);
        screen.drag(row, PanPhase::Ended, 50.0);
        screen.rest();
        for (name, at) in screen.seen() {
            let place = screen.names().iter().position(|known| *known == name).unwrap();
            assert!((at - place as f32 * ROW).abs() < 0.5, "{name} belongs at {} and is at {at}", place as f32 * ROW);
        }
    }

    #[test]
    fn a_list_that_only_scrolls_shows_its_rows_at_once() {
        let mut screen = Screen::new(100);
        for y in [120.0, 700.0, 2300.0, 0.0] {
            screen.scroll(y);
            assert!(screen.host.engine().is_idle(), "nothing glides");
            let first = (y / ROW) as usize;
            let seen = screen.seen();
            for row in first..first + 8 {
                assert!(seen.iter().any(|(name, at)| *name == format!("row {row}") && *at == row as f32 * ROW), "row {row} at {y}");
            }
        }
    }

    /// Where a name is on the page, or `None` when no row shows it.
    fn at(screen: &Screen, name: &str) -> Option<f32> {
        screen.seen().into_iter().find(|(seen, _)| seen == name).map(|(_, at)| at)
    }

    fn everything_rests(screen: &mut Screen) {
        screen.rest();
        let names = screen.names();
        for (name, at) in screen.seen() {
            let place = names.iter().position(|known| *known == name).unwrap();
            assert!((at - place as f32 * ROW).abs() < 0.5, "{name} belongs at {} and is at {at}", place as f32 * ROW);
        }
    }

    /// The app ended: it was asked to swap row 4 of 4.
    #[test]
    fn a_list_that_gets_shorter_under_the_finger_keeps_the_row_in_the_hand() {
        let mut screen = Screen::new(5);
        let row = screen.slot_of("row 4");
        screen.drag(row, PanPhase::Began, 0.0);
        screen.drag(row, PanPhase::Changed, 2.0);
        screen.names.update(|names| drop(names.remove(0)));
        screen.frame();
        assert_eq!(screen.slot_of("row 4"), row, "the finger still has it");
        for ty in [3.0, 60.0, 400.0, 3.0] {
            screen.drag(row, PanPhase::Changed, ty);
        }
        screen.drag(row, PanPhase::Ended, 3.0);
        assert_eq!(screen.names(), ["row 1", "row 2", "row 3", "row 4"]);
        everything_rests(&mut screen);
    }

    #[test]
    fn a_drag_ends_when_its_item_goes_away() {
        let mut screen = Screen::new(8);
        let row = screen.slot_of("row 2");
        screen.drag(row, PanPhase::Began, 0.0);
        screen.drag(row, PanPhase::Changed, 20.0);
        screen.names.update(|names| names.retain(|name| name != "row 2"));
        screen.frame();
        let left = screen.names();
        for ty in [90.0, 200.0] {
            screen.drag(row, PanPhase::Changed, ty);
        }
        // The finger is still down, and holds nothing: every row is at home.
        for _ in 0..120 {
            screen.frame();
        }
        for (place, name) in left.iter().enumerate() {
            let at = at(&screen, name).unwrap();
            assert!((at - place as f32 * ROW).abs() < 0.6, "{name} hangs on the finger, at {at}");
        }
        screen.drag(row, PanPhase::Ended, 200.0);
        assert_eq!(screen.names(), left, "what came into its place is not dragged");
        everything_rests(&mut screen);
        // And the next one is lifted as if nothing had been.
        let row = screen.slot_of("row 5");
        screen.drag(row, PanPhase::Began, 0.0);
        screen.drag(row, PanPhase::Changed, 55.0);
        assert!((at(&screen, "row 5").unwrap() - (4.0 * ROW + 55.0)).abs() < 0.6);
    }

    /// The finger that had lifted row 4 went on with row 3.
    #[test]
    fn an_item_that_comes_in_above_leaves_the_finger_its_own() {
        let mut screen = Screen::new(8);
        let row = screen.slot_of("row 4");
        screen.drag(row, PanPhase::Began, 0.0);
        screen.drag(row, PanPhase::Changed, 2.0);
        screen.names.update(|names| names.insert(0, "new".into()));
        screen.frame();
        assert_eq!(screen.slot_of("row 4"), row);
        screen.drag(row, PanPhase::Changed, 55.0);
        assert!((at(&screen, "row 4").unwrap() - (4.0 * ROW + 55.0)).abs() < 0.6, "{:?}", at(&screen, "row 4"));
        screen.drag(row, PanPhase::Ended, 55.0);
        assert_eq!(screen.names(), ["new", "row 0", "row 1", "row 2", "row 3", "row 4", "row 5", "row 6", "row 7"]);
        everything_rests(&mut screen);
    }

    /// The list was asked to scroll to 7.65 from 2000.
    #[test]
    fn a_row_that_is_lifted_after_the_tree_was_built_again_leaves_the_list_where_it_is() {
        let mut screen = Screen::new(100);
        screen.scroll(2000.0);
        screen.frame();
        let viewport = screen.rt.viewport();
        screen.rt.set_viewport(Viewport { dark_mode: true, ..viewport });
        let mut next = screen.rt.successor();
        let (list, names) = app(&mut next, 100);
        assert!(next.adopt_mounted_from(&screen.rt));
        (screen.rt, screen.list, screen.names) = (next, list, names);
        screen.host.engine_mut().clear();
        screen.flush();
        let row = screen.slot_of("row 43");
        screen.drag(row, PanPhase::Began, 0.0);
        for _ in 0..30 {
            screen.now += 1.0 / 60.0;
            screen.rt.advance_clock(17);
            screen.flush();
            let asked = scion_layout::motion::drain().into_iter().any(|command| matches!(command.kind, MotionKind::ScrollTo { .. }));
            assert!(!asked, "a finger that rests in the middle scrolls nothing");
        }
    }

    #[test]
    fn a_list_that_refuses_a_step_keeps_its_order() {
        let mut rt = Runtime::with_viewport(Viewport { width: 300.0, height: 400.0, ..Viewport::default() });
        let (mut list, names) = (NodeId::default(), rt.create_signal(vec!["a".to_owned(), "b".to_owned(), "c".to_owned()]));
        rt.build(|cx| {
            let cell = move |cx: &mut UiContext<'_>, row: Signal<usize>| {
                cx.reactive_text(move || names.with(|names| names.get(row.get()).cloned().unwrap_or_default()));
            };
            list = ReorderableList::new(ROW, 400.0).mount(cx, move || names.get(), |_, _| {}, cell).id();
        });
        let mut screen = Screen { rt, host: MotionHost::new(), layout: LayoutEngine::new(), names, list, now: 0.0 };
        screen.frame();
        let row = screen.slot_of("a");
        screen.drag(row, PanPhase::Began, 0.0);
        screen.drag(row, PanPhase::Changed, 120.0);
        screen.drag(row, PanPhase::Ended, 120.0);
        assert_eq!(screen.names(), ["a", "b", "c"]);
        everything_rests(&mut screen);
    }

    #[test]
    fn an_item_goes_to_the_place_of_another_or_stays() {
        let mut items = vec![1, 2, 3, 4];
        move_onto(&mut items, |item| *item, &1, &3);
        assert_eq!(items, [2, 3, 1, 4]);
        move_onto(&mut items, |item| *item, &4, &2);
        assert_eq!(items, [4, 2, 3, 1]);
        move_onto(&mut items, |item| *item, &9, &2);
        assert_eq!(items, [4, 2, 3, 1]);
    }
}
