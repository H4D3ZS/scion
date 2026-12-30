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
/// scales, and for a picture that can be turned.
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

/// A recycled list whose rows can be dragged to another place.
///
/// A finger that rests on a row lifts it, and the others make room as it passes them. At the upper and lower edge the list
/// scrolls. `on_move(from, to)` is called at each step, with rows that lie next to each other, and has to move the item in the
/// app's data: `items.update(|items| items.swap(from, to))` does.
///
/// Dragging must not be the only way: someone who cannot drag needs a menu or a button that moves an item too.
#[derive(Clone, Copy, Debug)]
pub struct ReorderableList {
    row_height: f32,
    gap: f32,
    viewport_height: f32,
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

    /// Mounts the list of `count()` rows. `cell(cx, index)` builds one once, as in
    /// [`virtual_list`](crate::virtualize::virtual_list): read `index.get()` in its reactive closures, and look the item up
    /// with `get`.
    pub fn mount<'a>(
        self,
        cx: &'a mut UiContext<'_>,
        count: impl Fn() -> usize + 'static,
        on_move: impl Fn(usize, usize) + 'static,
        cell: impl Fn(&mut UiContext<'_>, Signal<usize>) + 'static,
    ) -> NodeBuilder<'a> {
        let Self { row_height, gap, viewport_height } = self;
        let pitch = (row_height + gap).max(1.0);
        let pool = pool_size(viewport_height, pitch, OVERSCAN_ROWS);
        let state = Rc::new(Reorder {
            pitch,
            row_height,
            viewport_height,
            rows: (0..pool).map(|slot| cx.create_signal(slot)).collect(),
            nodes: RefCell::new(Vec::with_capacity(pool)),
            list: Cell::new(NodeId::default()),
            scroll: Cell::new(0.0),
            first: Cell::new(0),
            hand: Cell::new(None),
            lifts: Cell::new(0),
            count: Box::new(count),
            on_move: Box::new(on_move),
        });
        let (body, scrolled) = (Rc::clone(&state), Rc::clone(&state));
        let list = cx
            .scroll_view(ScrollAxis::Vertical, move |cx| {
                let height = Rc::clone(&body);
                cx.zstack(move |cx| {
                    for (slot, row) in body.rows.iter().copied().enumerate() {
                        let (state, shown) = (Rc::clone(&body), Rc::clone(&body));
                        let drag = PanMotionConfig::new(PanMotionAxis::Y).snap_y(vec![0.0]).after_long_press();
                        let node = cx
                            .view(|cx| cell(cx, row))
                            .on_pan_motion(drag)
                            .on_pan(move |event| state.on_pan(slot, event))
                            .reactive(move |patch| {
                                let row = row.get();
                                patch.set_hidden(row >= (shown.count)());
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
                })
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| {
                    let rows = (height.count)() as f32;
                    patch.set_min_height(Dimension::Px((rows * pitch - gap).max(0.0)));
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
        list
    }
}

/// The row that is in the hand.
#[derive(Clone, Copy, Debug)]
struct Hand {
    slot: usize,
    /// The row it is now, and the one it was when it was lifted.
    row: usize,
    from: usize,
    /// How far the finger went since.
    moved: f32,
    /// Where the list was scrolled to when it was lifted.
    scroll: f32,
}

struct Reorder {
    pitch: f32,
    row_height: f32,
    viewport_height: f32,
    /// The row each slot shows.
    rows: Vec<Signal<usize>>,
    nodes: RefCell<Vec<NodeId>>,
    list: Cell<NodeId>,
    scroll: Cell<f32>,
    first: Cell<usize>,
    hand: Cell<Option<Hand>>,
    /// Counts the lifts, so that what the last one left to do does not disturb the next.
    lifts: Cell<u32>,
    count: Box<dyn Fn() -> usize>,
    on_move: Box<dyn Fn(usize, usize)>,
}

impl Reorder {
    fn node(&self, slot: usize) -> NodeId {
        self.nodes.borrow().get(slot).copied().unwrap_or_default()
    }

    fn on_pan(self: &Rc<Self>, slot: usize, event: PanEvent) {
        match event {
            PanEvent::Began => self.lift(slot),
            PanEvent::Changed { dy, .. } => {
                if let Some(hand) = self.hand.get().filter(|hand| hand.slot == slot) {
                    self.hand.set(Some(Hand { moved: dy, ..hand }));
                    self.make_room();
                }
            }
            PanEvent::Ended { .. } => self.put_down(slot),
        }
    }

    fn lift(self: &Rc<Self>, slot: usize) {
        if self.hand.get().is_some() {
            return;
        }
        let row = self.rows[slot].get_untracked();
        self.hand.set(Some(Hand { slot, row, from: row, moved: 0.0, scroll: self.scroll.get() }));
        self.lifts.set(self.lifts.get().wrapping_add(1));
        for &node in self.nodes.borrow().iter() {
            request_motion(MotionRequest::LayoutTransition { node, spring: SpringConfig::snappy() });
        }
        let _ = animate(self.node(slot)).scale(LIFTED_SCALE).play();
        let state = Rc::clone(self);
        let mut last = None;
        scion_core::frame_loop(move |now| {
            let passed = last.replace(now).map_or(0, |last| now - last);
            state.scroll_at_the_edge(passed as f32 / 1000.0)
        });
    }

    fn put_down(self: &Rc<Self>, slot: usize) {
        if self.hand.get().is_none_or(|hand| hand.slot != slot) {
            return;
        }
        self.hand.set(None);
        let _ = animate(self.node(slot)).scale(1.0).play();
        let (state, lift) = (Rc::clone(self), self.lifts.get());
        scion_core::after_ms(SETTLED_MS, move || {
            if state.lifts.get() == lift {
                for &node in state.nodes.borrow().iter() {
                    request_motion(MotionRequest::NoLayoutTransition { node });
                }
            }
        });
    }

    /// Lets the row in the hand change places with its neighbours until it is where it is held.
    fn make_room(&self) {
        let Some(mut hand) = self.hand.get() else { return };
        let Some(last) = (self.count)().checked_sub(1) else { return };
        let top = hand.from as f32 * self.pitch + hand.moved + self.scroll.get() - hand.scroll;
        let target = ((top / self.pitch).round().max(0.0) as usize).min(last);
        if target == hand.row {
            return;
        }
        while hand.row != target {
            let next = if target > hand.row { hand.row + 1 } else { hand.row - 1 };
            (self.on_move)(hand.row, next);
            if let Some(neighbour) = self.rows.iter().find(|row| row.get_untracked() == next) {
                neighbour.set(hand.row);
            }
            self.rows[hand.slot].set(next);
            hand.row = next;
        }
        self.hand.set(Some(hand));
        play_with_haptic(self.node(hand.slot), MotionKind::StopPulse, HapticStyle::Selection);
    }

    fn on_scroll(&self, y: f32) {
        let by = y - self.scroll.replace(y);
        let hand = self.hand.get();
        if let Some(hand) = hand {
            // The row lies on the page and the finger does not.
            request_motion(MotionRequest::Nudge { node: self.node(hand.slot), dx: 0.0, dy: by });
        }
        let first = window_start(y, self.pitch, OVERSCAN_ROWS);
        if first != self.first.replace(first) {
            self.recycle(first, hand);
        }
        self.make_room();
    }

    /// Gives the slots whose row left the window the rows that came into it. A drag leaves the slots in any order, so they are
    /// looked for, and the one in the hand stays what it is.
    fn recycle(&self, first: usize, hand: Option<Hand>) {
        let window = first..first + self.rows.len();
        let shown: Vec<usize> = self.rows.iter().map(|row| row.get_untracked()).collect();
        let mut missing = window.clone().filter(|row| !shown.contains(row));
        for (slot, row) in shown.iter().enumerate() {
            if window.contains(row) || hand.is_some_and(|hand| hand.slot == slot) {
                continue;
            }
            let Some(next) = missing.next() else { break };
            self.rows[slot].set(next);
            if hand.is_some() {
                // It turns up somewhere else and does not fly there.
                let node = self.node(slot);
                request_motion(MotionRequest::NoLayoutTransition { node });
                request_motion(MotionRequest::LayoutTransition { node, spring: SpringConfig::snappy() });
            }
        }
    }

    /// Scrolls while the row is held at the upper or lower edge. `false` once nothing is held.
    fn scroll_at_the_edge(&self, secs: f32) -> bool {
        let Some(hand) = self.hand.get() else { return false };
        let top = hand.from as f32 * self.pitch + hand.moved - hand.scroll;
        let margin = self.pitch * 0.75;
        let above = (margin - top).clamp(0.0, margin);
        let below = (top + self.row_height + margin - self.viewport_height).clamp(0.0, margin);
        let speed = (below - above) / margin * EDGE_ROWS_PER_SEC * self.pitch;
        let end = ((self.count)() as f32 * self.pitch - self.viewport_height).max(0.0);
        let to = (self.scroll.get() + speed * secs).clamp(0.0, end);
        if (to - self.scroll.get()).abs() > 0.1 {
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
            let names = rt.create_signal((0..rows).map(|row| format!("row {row}")).collect::<Vec<_>>());
            let mut list = NodeId::default();
            rt.build(|cx| {
                list = ReorderableList::new(ROW, 400.0)
                    .mount(
                        cx,
                        move || names.with(Vec::len),
                        move |from, to| names.update(|names| names.swap(from, to)),
                        move |cx, row| {
                            cx.reactive_text(move || names.with(|names| names.get(row.get()).cloned().unwrap_or_default()));
                        },
                    )
                    .id();
            });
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
}
