//! What a hand, a sync and a switch of the look do to a list, a card and a picture, in orders that nobody had thought of.
//!
//! A second reader wrote these sequences to break `scion_ui::gestures` and the engine under it, and each of them did. `random_*`
//! plays 60 lists and 400 pictures; `SCION_SEQUENCES=4000` plays as many as you ask for.

/// How many random sequences to play.
fn sequences(few: u64) -> u64 {
    std::env::var("SCION_SEQUENCES").ok().and_then(|many| many.parse().ok()).unwrap_or(few)
}

use scion_core::motion::{Channel, MotionRequest, SpringConfig, ShapeItem, MotionTransform};
use scion_core::*;
use scion_layout::motion::MotionKind;
use scion_layout::{LayoutEngine, MockTextMeasurer};
use scion_ui::gestures::{ReorderableList, move_onto};
use scion_ui::motion::MotionModifiers;

const ROW: f32 = 50.0;
struct Dice(u64);
impl Dice { fn roll(&mut self, s: usize) -> usize { self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); ((self.0 >> 33) as usize) % s } }

fn app(rt: &mut Runtime, rows: usize) -> (NodeId, Signal<Vec<String>>) {
    rt.build(|cx| {
        let names = cx.use_state((0..rows).map(|r| format!("row {r}")).collect::<Vec<_>>());
        let high = cx.viewport().height;
        let list = ReorderableList::new(ROW, high).mount(cx, move || names.get(),
            move |n, onto| names.update(|names| move_onto(names, String::clone, n, onto)),
            move |cx, row| { cx.reactive_text(move || names.with(|n| n.get(row.get()).cloned().unwrap_or_default())); }).id();
        (list, names)
    })
}

struct Screen { rt: Runtime, host: MotionHost, layout: LayoutEngine, names: Signal<Vec<String>>, list: NodeId, now: f64, y: f32 }
impl Screen {
    fn new(rows: usize) -> Self {
        let _ = drain_requests(); let _ = scion_layout::motion::drain();
        let mut rt = Runtime::with_viewport(Viewport { width: 300.0, height: 400.0, ..Viewport::default() });
        let (list, names) = app(&mut rt, rows);
        let mut s = Self { rt, host: MotionHost::new(), layout: LayoutEngine::new(), names, list, now: 0.0, y: 0.0 };
        s.frame(); s
    }
    fn frame(&mut self) {
        self.now += 1.0 / 60.0;
        self.rt.advance_clock(17);
        self.flush();
        let to: Vec<f32> = scion_layout::motion::drain().into_iter().filter_map(|c| match c.kind { MotionKind::ScrollTo { y, .. } => Some(y), _ => None }).collect();
        for y in to { self.scroll(y); }
        // A native scroll view does not stay past its end.
        let end = (self.names.with_untracked(Vec::len) as f32 * ROW - self.rt.viewport().height).max(0.0);
        if self.y > end { self.scroll(end); }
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
        self.y = y;
        let h = self.rt.get_node(self.list).unwrap().event_handlers[&EventKind::Scroll];
        self.rt.dispatch_event(h, EventPayload::Scroll { x: 0.0, y });
        self.flush();
    }
    fn rows(&self) -> Vec<(String, NodeId, f32, f32)> {
        self.rt.nodes().filter_map(|(_, n)| {
            let t = n.text.clone().filter(|t| !t.is_empty())?; let slot = n.parent?;
            if self.rt.get_node(slot)?.visibility.hidden { return None; }
            let p = self.host.engine().pose(slot);
            Some((t, slot, self.layout.frame(slot)?.y + p.map_or(0.0, |p| p.translate_y), p.map_or(1.0, |p| p.scale_x)))
        }).collect()
    }
    fn slot(&self, name: &str) -> NodeId { self.rows().into_iter().find(|r| r.0 == name).unwrap_or_else(|| panic!("{name} is not shown")).1 }
    fn drag(&mut self, node: NodeId, phase: PanPhase, ty: f32) {
        let s = PanSample { node, phase, tx: 0.0, ty, vx: 0.0, vy: 0.0 };
        self.host.push_pan_sample(s);
        let _ = self.host.step(self.now, &mut Vec::new());
        self.rt.dispatch_pan(&s);
        self.frame();
    }
    fn rest(&mut self) -> bool { for _ in 0..240 { self.frame(); } self.host.is_idle() }
    /// What is wrong with what is seen in the window of the list, at rest.
    fn wrong(&self) -> Option<String> {
        let names = self.names.get_untracked();
        let rows = self.rows();
        for (name, _, at, scale) in &rows {
            let Some(place) = names.iter().position(|n| n == name) else { return Some(format!("{name} is shown and is gone")) };
            if (at - place as f32 * ROW).abs() > 0.5 { return Some(format!("{name} belongs at {} and is at {at}", place as f32 * ROW)); }
            if (scale - 1.0).abs() > 0.001 { return Some(format!("{name} stays at a scale of {scale}")); }
        }
        let first = (self.y / ROW).floor() as usize;
        for (row, name) in names.iter().enumerate().skip(first).take((self.rt.viewport().height / ROW) as usize) {
            let n = rows.iter().filter(|r| r.0 == *name).count();
            if n != 1 { return Some(format!("{name} (row {row}, scrolled to {}) is shown {n} times", self.y)); }
        }
        None
    }
}

/// The item in the hand is moved far away by a sync, and the finger lifts without moving again.
#[test]
fn the_item_in_the_hand_is_sorted_away() {
    let mut s = Screen::new(100);
    let row = s.slot("row 3");
    s.drag(row, PanPhase::Began, 0.0);
    s.drag(row, PanPhase::Changed, 2.0);
    s.names.update(|n| { let i = n.remove(3); n.push(i); });
    s.frame();
    s.drag(row, PanPhase::Ended, 2.0);
    assert!(s.rest());
    assert_eq!(s.wrong(), None);
}

/// No finger at all: a list that got shorter and longer again, scrolled at its end.
#[test]
fn a_list_gets_shorter_at_its_end() {
    let mut s = Screen::new(100);
    s.scroll(4600.0); s.frame();
    s.names.update(|n| n.truncate(20)); s.frame();
    assert!(s.rest());
    assert_eq!(s.wrong(), None);
}

/// The look switches (dark, type size) with a row in the hand. The views stay, and the finger still has the row.
#[test]
fn the_look_switches_with_a_row_in_the_hand() {
    let mut s = Screen::new(100);
    let row = s.slot("row 3");
    s.drag(row, PanPhase::Began, 0.0);
    for ty in [10.0, 20.0, 30.0] { s.drag(row, PanPhase::Changed, ty); }
    for _ in 0..20 { s.frame(); }
    s.rt.set_viewport(Viewport { dark_mode: true, ..s.rt.viewport() });
    let mut next = s.rt.successor();
    let (list, names) = app(&mut next, 100);
    let adopted = next.adopt_mounted_from(&s.rt);
    (s.rt, s.list, s.names) = (next, list, names);
    s.flush();
    for ty in [40.0, 60.0] { s.drag(row, PanPhase::Changed, ty); }
    assert!(adopted, "the views are kept");
    let at = s.rows().into_iter().find(|r| r.1 == row).unwrap();
    assert!(at.0 == "row 3" && (at.2 - (3.0 * ROW + 60.0)).abs() < 0.6, "it is where the finger is: {at:?}");
    s.drag(row, PanPhase::Ended, 60.0);
    assert!(s.rest());
    assert_eq!(s.wrong(), None);
    // And then somebody scrolls the list: a recycled row must simply be there.
    let y0 = s.y;
    s.scroll(y0 + 700.0);
    let mut far = 0.0f32;
    s.frame();
    let names = s.names.get_untracked();
    for (n, _, at, _) in s.rows() { let place = names.iter().position(|x| *x == n).unwrap() as f32 * ROW; far = far.max((at - place).abs()); }
    assert!(far < 0.6, "a row that came into the window is drawn {far} points from its place");
}

impl Screen {
    /// The phone goes dark in a window of this height, in an app whose views cannot be kept: they are new, and no finger is on them.
    fn is_built_again_in_new_views(&mut self, height: f32) {
        self.rt.set_viewport(Viewport { dark_mode: true, height, ..self.rt.viewport() });
        let mut next = self.rt.successor();
        let (list, names) = app(&mut next, 100);
        (self.rt, self.list, self.names) = (next, list, names);
        (self.host, self.layout) = (MotionHost::new(), LayoutEngine::new());
        let y = std::mem::take(&mut self.y);
        self.frame();
        self.scroll(y);
    }
}

/// A row in the last of its views is in the hand, and the next tree has fewer of them: the index of that one is of nothing. Or it
/// has as many, all of them new: the row is in no hand any more, and the next finger has to be able to lift one.
#[test]
fn a_row_is_in_the_hand_when_the_views_are_made_anew() {
    for height in [200.0, 400.0, 900.0] {
        let mut s = Screen::new(100);
        let all: Vec<NodeId> = s.rt.get_node(s.list).and_then(|list| s.rt.get_node(list.children[0])).unwrap().children.clone();
        // The last that can be dragged. Behind the rows is a node of the list itself.
        let last = all.into_iter().rfind(|id| s.rt.get_node(*id).unwrap().event_handlers.contains_key(&EventKind::Pan)).unwrap();
        s.drag(last, PanPhase::Began, 0.0);
        for ty in [-10.0, -30.0] { s.drag(last, PanPhase::Changed, ty); }
        assert!(s.host.engine().pose(last).is_some_and(|pose| pose.scale_x > 1.0), "{height}: the row is in the hand");
        s.is_built_again_in_new_views(height);
        assert!(s.rest(), "{height}: nothing moves any more");
        assert_eq!(s.wrong(), None, "{height}");
        let before = s.names.get_untracked();
        let row = s.slot(&before[1]);
        s.drag(row, PanPhase::Began, 0.0);
        for ty in [20.0, 60.0, 100.0] { s.drag(row, PanPhase::Changed, ty); }
        s.drag(row, PanPhase::Ended, 100.0);
        assert!(s.rest());
        assert_eq!(s.names.get_untracked()[3], before[1], "{height}: another row is lifted and put down two places further");
        assert_eq!(s.wrong(), None, "{height}");
    }
}

/// A row is put down and the list is flung at once. Those that made room may still be on their way, by one row at most.
#[test]
fn a_list_is_flung_right_after_a_drop() {
    for wait in [1, 10, 30, 41, 50] {
        let mut s = Screen::new(100);
        s.scroll(1000.0); s.frame();
        let row = s.slot("row 23");
        s.drag(row, PanPhase::Began, 0.0);
        s.drag(row, PanPhase::Changed, 60.0);
        s.drag(row, PanPhase::Ended, 60.0);
        for _ in 0..wait { s.frame(); }
        let mut far = 0.0f32;
        for i in 1..=12 {
            s.scroll(1000.0 + i as f32 * 40.0); s.frame();
            let names = s.names.get_untracked();
            for (n, slot, at, _) in s.rows() { if slot == row { continue; } let place = names.iter().position(|x| *x == n).unwrap() as f32 * ROW; if place > s.y - 50.0 && place < s.y + 400.0 { far = far.max((at - place).abs()); } }
        }
        assert!(far < ROW + 1.0, "flung {} ms after the drop, a row is drawn {far} points from its place", wait * 17);
    }
}

/// A drag, and the app asks for another tree. The finger was on a view that is gone.
#[test]
fn a_tree_is_replaced_under_a_finger() {
    let _ = drain_requests();
    let build = |rt: &mut Runtime, extra: bool| rt.build(|cx| {
        cx.vstack(|cx| {
            if extra { cx.view(|_| {}).height(Dimension::Px(30.0)).tag("banner"); }
            let card = cx.view(|cx| { cx.text("card"); }).height(Dimension::Px(50.0)).tag("card").id();
            request_motion(MotionRequest::PanMotion { node: card, config: PanMotionConfig::new(PanMotionAxis::Y).snap_y(vec![0.0]) });
            request_motion(MotionRequest::LayoutTransition { node: card, spring: SpringConfig::snappy() });
        });
    });
    let vp = Viewport { width: 300.0, height: 400.0, ..Viewport::default() };
    let card = |rt: &Runtime| rt.nodes().find(|(_, n)| n.tag.as_deref() == Some("card")).unwrap().0;
    let mut rt = Runtime::with_viewport(vp); build(&mut rt, false);
    let (mut host, mut layout) = (MotionHost::new(), LayoutEngine::new());
    let mut ops = rt.flush_mutations(); ops.extend(layout.compute(&mut rt, &mut MockTextMeasurer::new()));
    host.observe(&mut ops); host.drain_requests();
    let old = card(&rt);
    let mut now = 0.0;
    for (phase, ty) in [(PanPhase::Began, 0.0), (PanPhase::Changed, 40.0), (PanPhase::Changed, 80.0)] {
        host.push_pan_sample(PanSample { node: old, phase, tx: 0.0, ty, vx: 0.0, vy: 0.0 }); now += 0.016; host.step(now, &mut Vec::new());
    }
    let mut fresh = Runtime::with_viewport(vp); build(&mut fresh, true);
    let _teardown = host.begin_rebuild(&rt, &fresh);
    rt = fresh; layout = LayoutEngine::new();
    let mut ops = rt.flush_mutations(); ops.extend(layout.compute(&mut rt, &mut MockTextMeasurer::new()));
    host.observe(&mut ops); let _ = host.finish_rebuild(&rt); host.drain_requests();
    for _ in 0..120 { now += 0.016; host.step(now, &mut Vec::new()); }
    let new = card(&rt);
    let rests = host.engine().pose(new).map_or(0.0, |p| p.translate_y);
    assert!(host.is_idle() && rests.abs() < 0.01 && !host.engine().owns(new, Channel::TranslateY), "it is {rests} points from its place");
}

/// A card that grows because the app built its tree again keeps the shape of what is in it.
#[test]
fn a_card_grows_in_a_rebuild() {
    let _ = drain_requests();
    let build = |rt: &mut Runtime, open: bool| rt.build(|cx| {
        cx.vstack(|cx| {
            let card = cx.vstack(|cx| { cx.text("Title").tag("title"); if open { cx.text("more").tag("more"); } }).height(Dimension::Px(if open { 300.0 } else { 80.0 })).tag("card").id();
            request_motion(MotionRequest::LayoutTransition { node: card, spring: SpringConfig::snappy() });
        });
    });
    let by = |rt: &Runtime, tag: &str| rt.nodes().find(|(_, n)| n.tag.as_deref() == Some(tag)).unwrap().0;
    let mut rt = Runtime::new(); build(&mut rt, false);
    let (mut host, mut layout) = (MotionHost::new(), LayoutEngine::new());
    let mut ops = rt.flush_mutations(); ops.extend(layout.compute(&mut rt, &mut MockTextMeasurer::new()));
    host.observe(&mut ops); host.drain_requests(); host.step(0.0, &mut Vec::new());
    let mut fresh = Runtime::new(); build(&mut fresh, true);
    let _ = host.begin_rebuild(&rt, &fresh); rt = fresh; layout = LayoutEngine::new();
    let mut ops = rt.flush_mutations(); ops.extend(layout.compute(&mut rt, &mut MockTextMeasurer::new()));
    host.observe(&mut ops); let _ = host.finish_rebuild(&rt); host.drain_requests();
    host.step(0.016, &mut Vec::new()); host.step(0.032, &mut Vec::new());
    let (card, title) = (by(&rt, "card"), by(&rt, "title"));
    let c = host.engine().pose(card).map_or(1.0, |p| p.scale_y);
    let t = host.engine().pose(title).map_or(1.0, |p| p.scale_y);
    assert!(c < 0.9, "it is on its way: {c}");
    assert!((c * t - 1.0).abs() < 0.01, "the title is drawn at {} of its height", c * t);
}

/// A picture in a growing card is given a way of its own while the card grows. The host hears that it is whole again.
#[test]
fn a_picture_leaves_its_card_on_the_way() {
    let n = |i| node_id_from_i32_pair(0, i);
    let f = |x, y, width, height| Frame { x, y, width, height };
    let mut e = MotionEngine::new();
    let (before, after) = (f(0.0, 0.0, 200.0, 80.0), f(0.0, 0.0, 300.0, 240.0));
    e.start_flip(n(1), e.flip_from_pose(n(1), (0.0, 0.0, 200.0, 80.0), (0.0, 0.0, 300.0, 240.0)), SpringConfig::snappy());
    e.keep_shapes(n(1), before, after, &[ShapeItem { node: n(2), inside: None, kind: WidgetKind::Image, fit: Some(ContentMode::Cover), before: f(0.0, 0.0, 200.0, 80.0), after: f(0.0, 0.0, 300.0, 200.0) }]);
    let mut last = None;
    for i in 0..400 {
        let batch = e.step(1.0 / 60.0);
        for (node, crop) in batch.crops() { if *node == n(2) { last = Some(*crop); } }
        if i == 5 { e.start_flip(n(2), MotionTransform { translate_y: 20.0, ..MotionTransform::identity() }, SpringConfig::snappy()); }
    }
    assert!(e.is_idle());
    assert_eq!(last, Some(None), "the last that a host heard");
}

/// A card whose key left the list, without a rebuild. Its view was taken out of its parent first, and faded where nobody saw it.
#[test]
fn a_keyed_child_leaves_where_it_was() {
    let _ = drain_requests();
    let mut rt = Runtime::new();
    let shown = rt.build(|cx| {
        let shown = cx.create_signal(true);
        cx.keyed(ContainerKind::VStack, move || if shown.get() { vec![0u8] } else { vec![] }, move |cx, _| {
            cx.view(|_| {}).height(Dimension::Px(50.0)).tag("card").exiting(Preset::FadeOut)
        });
        shown
    });
    let card = rt.nodes().find(|(_, n)| n.tag.as_deref() == Some("card")).unwrap().0;
    let (mut host, mut layout) = (MotionHost::new(), LayoutEngine::new());
    let mut ops = rt.flush_mutations(); ops.extend(layout.compute(&mut rt, &mut MockTextMeasurer::new()));
    host.observe(&mut ops); host.drain_requests();
    shown.set(false);
    let mut ops = rt.flush_mutations();
    assert!(ops.iter().any(|op| matches!(op, MutationOp::DetachChild { child, .. } if *child == card)), "the runtime says so");
    assert_eq!(host.observe(&mut ops).len(), 1, "its exit has begun");
    assert!(!ops.iter().any(|op| matches!(op, MutationOp::DetachChild { child, .. } | MutationOp::DestroyView { id: child } if *child == card)), "{ops:?}");
    host.step(0.0, &mut Vec::new()); host.step(0.05, &mut Vec::new());
    let opacity = host.engine().pose(card).map_or(1.0, |p| p.opacity);
    assert!((0.05..0.95).contains(&opacity), "it fades: {opacity}");
}

/// Drags, syncs, scrolls, second fingers and cancels in any order. At rest every row is where it belongs.
fn random(rows: usize, sorts: bool) {
    let (mut bad, mut stuck) = (Vec::new(), 0);
    for seed in 0..sequences(60) {
        let mut d = Dice(seed * 7919 + 11);
        let mut s = Screen::new(rows);
        let mut held: Vec<(NodeId, f32)> = Vec::new();
        let mut fresh = 0;
        for _ in 0..40 {
            match d.roll(12) {
                0 | 1 if held.len() < 2 => {
                    let shown: Vec<_> = s.rows().into_iter().filter(|r| r.2 >= s.y - 20.0 && r.2 < s.y + 380.0 && !held.iter().any(|h| h.0 == r.1)).collect();
                    if !shown.is_empty() { let r = shown[d.roll(shown.len())].1; s.drag(r, PanPhase::Began, 0.0); held.push((r, 0.0)); }
                }
                2..=5 => if !held.is_empty() { let i = d.roll(held.len()); held[i].1 += d.roll(240) as f32 - 120.0; let h = held[i]; s.drag(h.0, PanPhase::Changed, h.1); },
                6 => if !held.is_empty() { let h = held.remove(d.roll(held.len())); s.drag(h.0, if d.roll(3) == 0 { PanPhase::Cancelled } else { PanPhase::Ended }, h.1); },
                7 => { fresh += 1; let at = d.roll(s.names.with_untracked(Vec::len) + 1); let n = format!("new {fresh}"); s.names.update(|v| v.insert(at, n)); }
                8 => { let len = s.names.with_untracked(Vec::len); if len > 0 { let at = d.roll(len); s.names.update(|v| { v.remove(at); }); } }
                9 if sorts => s.names.update(|v| v.reverse()),
                10 if held.is_empty() => { let end = (s.names.with_untracked(Vec::len) as f32 * ROW - 400.0).max(0.0); let y = (d.roll(3000) as f32).min(end); s.scroll(y); }
                _ => {}
            }
            for _ in 0..d.roll(6) { s.frame(); }
        }
        for h in held { s.drag(h.0, PanPhase::Ended, h.1); }
        let before = s.names.get_untracked().len();
        if !s.rest() { stuck += 1; }
        let mut u = s.names.get_untracked(); u.sort(); u.dedup();
        if u.len() != before { bad.push(format!("seed {seed}: a name is lost or doubled")); }
        if let Some(w) = s.wrong() { bad.push(format!("seed {seed}: {w}")); }
    }
    assert!(bad.is_empty() && stuck == 0, "{} wrong at rest, {stuck} never at rest: {:#?}", bad.len(), &bad[..bad.len().min(5)]);
}
#[test]
fn random_short_lists() {
    random(6, false);
}

#[test]
fn random_long_lists() {
    random(60, false);
}

/// A sync turns the whole order round, also under a finger.
#[test]
fn random_lists_that_are_sorted() {
    random(60, true);
}

/// After that, the list is scrolled by a little, and by a row.
#[test]
fn a_list_is_whole_wherever_it_is_scrolled_after_that() {
    let mut s = Screen::new(100);
    let row = s.slot("row 3");
    s.drag(row, PanPhase::Began, 0.0);
    s.drag(row, PanPhase::Changed, 2.0);
    s.names.update(|n| { let i = n.remove(3); n.push(i); });
    s.frame();
    s.drag(row, PanPhase::Ended, 2.0);
    let _ = s.rest();
    for y in [20.0, 60.0, 140.0, 160.0, 240.0] { s.scroll(y); s.frame(); assert_eq!(s.wrong(), None, "scrolled to {y}"); }
}

/// Anything a pair of hands and a host can report to a zoomed picture. At rest it is inside its bounds. Of 4,000 sequences with
/// factors that fingers can make, number 3839 never came to rest; with others, those below.
#[test]
fn random_zoom() {
    zoom(false, (0..sequences(400)).chain([3839]));
    zoom(true, (0..sequences(400)).chain([584, 680, 758]));
}
fn zoom(absurd: bool, seeds: impl Iterator<Item = u64>) {
    let node = node_id_from_i32_pair(0, 1);
    let mut bad = Vec::new();
    for seed in seeds {
        let mut d = Dice(seed * 31 + 7);
        let mut e = MotionEngine::new();
        let mut size = (300.0, 400.0);
        let c = if d.roll(2) == 0 { ZoomMotionConfig::new() } else { ZoomMotionConfig::new().turns() };
        let aspect = [0.0, 1.5, 0.4][d.roll(3)];
        if aspect > 0.0 { e.apply_zoom_input(ZoomInput::Shows { node, aspect }, &c, size); }
        for _ in 0..40 {
            let f = |d: &mut Dice, r: f32| (d.roll(2001) as f32 / 1000.0 - 1.0) * r;
            match d.roll(12) {
                0 => e.apply_zoom_input(ZoomInput::DoubleTap { node, x: f(&mut d, 150.0), y: f(&mut d, 200.0) }, &c, size),
                1 => e.apply_zoom_input(ZoomInput::Step { node, closer: d.roll(2) == 0 }, &c, size),
                2 => { size = [(300.0, 400.0), (400.0, 300.0), (180.0, 180.0), (900.0, 200.0)][d.roll(4)]; e.reconcile(&mut [MutationOp::SetFrame { id: node, x: 0.0, y: 0.0, width: size.0, height: size.1, transition: None }]); }
                3 => { for _ in 0..d.roll(20) { let _ = e.step(1.0 / 60.0); } }
                k => {
                    let phase = [PanPhase::Began, PanPhase::Changed, PanPhase::Changed, PanPhase::Changed, PanPhase::Changed, PanPhase::Ended, PanPhase::Cancelled, PanPhase::Began][k - 4];
                    let mut s = ZoomSample::at(node, phase, f(&mut d, 150.0), f(&mut d, 200.0));
                    if phase != PanPhase::Began { s.dx = f(&mut d, 80.0); s.dy = f(&mut d, 80.0); s.scale_by = 1.0 + f(&mut d, 0.9); s.turn_by = f(&mut d, 100.0); s.vx = f(&mut d, 4000.0); s.vy = f(&mut d, 4000.0); }
                    if d.roll(25) == 0 { s.dx = f32::NAN; }
                    if absurd && d.roll(25) == 0 { s.scale_by = [0.0, f32::INFINITY, 1e-12, 1e12][d.roll(4)]; }
                    e.apply_zoom_input(ZoomInput::Moved(s), &c, size);
                }
            }
            if d.roll(2) == 0 { let _ = e.step(1.0 / 60.0); }
        }
        e.apply_zoom_input(ZoomInput::Moved(ZoomSample::at(node, PanPhase::Began, 0.0, 0.0)), &c, size);
        e.apply_zoom_input(ZoomInput::Moved(ZoomSample::at(node, PanPhase::Ended, 0.0, 0.0)), &c, size);
        let mut n = 0; while !e.is_idle() && n < 3000 { let _ = e.step(1.0 / 60.0); n += 1; }
        let p = *e.pose(node).unwrap();
        let shows = if aspect > 0.0 { (size.0.min(size.1 * aspect), size.1.min(size.0 / aspect)) } else { size };
        let (sin, cos) = p.rotate_deg.to_radians().sin_cos(); let (sin, cos) = (sin.abs(), cos.abs());
        let half = |shown: f32, place: f32| if p.scale_x <= 1.01 { 0.0 } else { ((shown * p.scale_x - place) / 2.0).max(0.0) };
        let (rx, ry) = (half(shows.0 * cos + shows.1 * sin, size.0), half(shows.0 * sin + shows.1 * cos, size.1));
        let ok = [p.translate_x, p.translate_y, p.scale_x, p.rotate_deg].iter().all(|v| v.is_finite()) && (0.999..=4.001).contains(&p.scale_x)
            && p.scale_x == p.scale_y && p.translate_x.abs() <= rx + 0.6 && p.translate_y.abs() <= ry + 0.6 && n < 3000 && (p.rotate_deg / 90.0 - (p.rotate_deg / 90.0).round()).abs() < 0.01;
        if !ok { bad.push(format!("seed {seed}: size {size:?} aspect {aspect} pose ({}, {}) x{} {}deg, may be ({rx}, {ry}), {n} steps", p.translate_x, p.translate_y, p.scale_x, p.rotate_deg)); }
    }
    assert!(bad.is_empty(), "absurd factors: {absurd}, {} rest outside of their bounds: {:#?}", bad.len(), &bad[..bad.len().min(5)]);
}
