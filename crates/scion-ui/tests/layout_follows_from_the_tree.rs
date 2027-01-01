//! What is shown follows from the tree and the window, and not from what was shown before: a layout engine that has been through
//! turns, keyboards, languages, lists and words says the same as a new one.
//!
//! A second reader wrote this to break rows that give way, and two of its 12,000 trees did. Those two are always built, and 60 more
//! of each kind; `SCION_SEQUENCES=1500` builds as many as you ask for.
use scion_core::{
    Align, ContainerKind, Dimension, ImageSource, Insets, Justify, KeyboardBehavior, LayoutDirection, NodeBuilder, NodeId, Runtime,
    ScrollAxis, Signal, Size, UiContext, Viewport, EventKind, EventPayload,
};
use scion_layout::{LayoutEngine, MockTextMeasurer, TextMeasurer, TextTraits};
use scion_ui::virtualize::virtual_list;

struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }
    fn yes(&mut self, of: usize) -> bool { self.roll(of) == 0 }
}

/// Breaks at words as a phone does, and is as wide as its widest line.
struct Words;
impl TextMeasurer for Words {
    fn measure(&mut self, text: &str, size: f32, weight: u16, max: Option<f32>) -> (f32, f32) {
        self.measure_with_traits(text, size, weight, TextTraits::default(), max)
    }
    fn measure_with_traits(&mut self, text: &str, size: f32, weight: u16, t: TextTraits, max: Option<f32>) -> (f32, f32) {
        let c = size * (if weight >= 600 { 0.62 } else { 0.55 } + t.letter_spacing);
        let line_h = size * t.line_height.unwrap_or(1.2);
        let max = max.unwrap_or(f32::INFINITY);
        let (mut lines, mut at, mut widest) = (1usize, 0.0f32, 0.0f32);
        for (i, word) in text.split(' ').enumerate() {
            let w = word.chars().count() as f32 * c;
            let gap = if i == 0 || at == 0.0 { 0.0 } else { c };
            if at > 0.0 && at + gap + w > max + 0.001 { widest = widest.max(at); lines += 1; at = 0.0; }
            else { at += gap; }
            if w > max + 0.001 && max >= 0.0 {
                let per = (max / c).floor().max(1.0);
                let n = (word.chars().count() as f32 / per).ceil();
                lines += n as usize - 1;
                widest = widest.max(per * c);
                at = (word.chars().count() as f32 - (n - 1.0) * per) * c;
            } else { at += w; }
        }
        widest = widest.max(at);
        if t.max_lines > 0 { lines = lines.min(t.max_lines as usize); }
        (widest, lines as f32 * line_h)
    }
}

const WORDS: [&str; 12] = [
    "Go", "Remove", "Tomatoes", "Tea for two", "Entertainment and more of it", "$1,284.00", "Internationalization", "a", "",
    "example.com/a/very/long/path/to/a/page", "Notifications and privacy settings for everybody at home", "1h\u{a0}30m",
];

#[derive(Clone)]
struct Vals { words: Vec<usize>, flags: Vec<bool>, lists: Vec<Vec<u32>>, typed: Vec<String>, scroll: f32 }
#[derive(Clone, Copy)]
struct Sig { words: [Signal<usize>; 6], flags: [Signal<bool>; 5], lists: [Signal<Vec<u32>>; 2], typed: [Signal<String>; 2] }

fn signals(rt: &Runtime, v: &Vals) -> Sig {
    Sig {
        words: std::array::from_fn(|i| rt.create_signal(v.words[i])),
        flags: std::array::from_fn(|i| rt.create_signal(v.flags[i])),
        lists: std::array::from_fn(|i| rt.create_signal(v.lists[i].clone())),
        typed: std::array::from_fn(|i| rt.create_signal(v.typed[i].clone())),
    }
}

#[derive(Clone, Copy)]
struct On { never: bool, list: bool, aspect: bool, structure: bool }

fn grow(cx: &mut UiContext<'_>, d: &mut Dice, s: Sig, depth: usize, on: On) {
    for _ in 0..1 + d.roll(3) { let _ = one(cx, d, s, depth, on); }
}

fn one<'a>(cx: &'a mut UiContext<'_>, d: &mut Dice, s: Sig, depth: usize, on: On) -> NodeBuilder<'a> {
    let (word, flag, flag2) = (s.words[d.roll(6)], s.flags[d.roll(5)], s.flags[d.roll(5)]);
    let kind = d.roll(if depth == 0 { 7 } else { 17 });
    let kind = if !on.aspect && kind == 2 { 0 } else { kind };
    let kind = if !on.structure && (kind == 14 || kind == 15) { 9 } else { kind };
    let mut row = false;
    let node = match kind {
        0 => cx.reactive_text(move || WORDS[word.get()].to_owned()).font_size(16.0),
        1 => cx.button("x").font_size(16.0).reactive(move |p| p.set_text(WORDS[word.get()])),
        2 => cx.image(ImageSource::Asset("a.png".into())).aspect_ratio([1.0, 1.6, 0.5][d.roll(3)]),
        3 => cx.text_input(s.typed[d.roll(2)]).font_size(16.0),
        4 => cx.switch(flag),
        5 => cx.view(|_| {}).width(Dimension::Px(24.0)).height(Dimension::Px(24.0)),
        6 => cx.button("x").font_size(16.0).width(Dimension::Percent(100.0)).reactive(move |p| p.set_text(WORDS[word.get()])),
        7 => cx.vstack(|cx| grow(cx, d, s, depth - 1, on)),
        8 => cx.zstack(|cx| grow(cx, d, s, depth - 1, on)),
        9 | 10 => { row = true; cx.hstack(|cx| grow(cx, d, s, depth - 1, on)).gap(8.0) }
        11 => { row = true; let at = [300.0, 500.0][d.roll(2)]; cx.adaptive_stack(at, |cx| grow(cx, d, s, depth - 1, on)).gap(6.0) }
        12 => { let min = [80.0, 140.0][d.roll(2)]; cx.auto_grid(min, |cx| grow(cx, d, s, depth - 1, on)).gap(4.0) }
        13 => { let axis = [ScrollAxis::Vertical, ScrollAxis::Horizontal][d.roll(2)]; cx.scroll_view(axis, |cx| grow(cx, d, s, depth - 1, on)) }
        14 | 15 => {
            row = kind == 14;
            let (list, seed) = (s.lists[d.roll(2)], d.roll(1 << 20) as u64);
            let c = if row { ContainerKind::HStack } else { ContainerKind::VStack };
            cx.keyed(c, move || list.get(), move |cx, key: &u32| {
                let mut d = Dice(seed * 31 + u64::from(*key) * 977 + 5);
                one(cx, &mut d, s, depth.saturating_sub(2), on)
            }).gap(5.0)
        }
        _ if on.list && depth > 1 => {
            virtual_list(cx, || 40, 60.0, 4.0, 200.0, move |cx, row| {
                cx.hstack(|cx| {
                    cx.reactive_text(move || WORDS[(row.get() + word.get()) % WORDS.len()].to_owned()).font_size(16.0).flex_grow(1.0);
                    cx.button("x").font_size(16.0).reactive(move |p| p.set_text(WORDS[row.get() * 5 % WORDS.len()]));
                }).gap(8.0).width(Dimension::Percent(100.0));
            })
        }
        _ => { row = true; cx.hstack(|cx| grow(cx, d, s, depth - 1, on)).flex_grow(1.0) }
    };
    let own = kind == 5 || kind == 4;
    let mut n = node;
    if d.yes(2) && !own { n = n.flex_grow(1.0); }
    if d.yes(4) { n = n.min_width(Dimension::Px(0.0)); }
    if !own { n = match d.roll(14) {
        0 => n.width(Dimension::Percent(50.0)),
        1 => n.width(Dimension::Px(120.0)),
        2 => n.max_width(Dimension::Percent(70.0)),
        3 => n.min_width(Dimension::Percent(40.0)),
        4 => n.min_width(Dimension::Px(90.0)),
        5 => n.width(Dimension::Percent(100.0)),
        _ => n,
    }; }
    if on.aspect { n = match d.roll(12) {
        0 => n.height(Dimension::Percent(50.0)),
        1 => n.height(Dimension::Percent(100.0)),
        2 if kind > 6 => n.min_height(Dimension::Px(44.0)),
        3 if kind > 6 => n.aspect_ratio(1.5),
        _ => n,
    }; }
    n = match d.roll(8) {
        0 => n.align_items(Align::Start),
        1 => n.align_items(Align::Center),
        2 => n.align_self(Align::Center),
        3 => n.justify_content(Justify::SpaceBetween),
        4 => n.justify_content(Justify::End),
        _ => n,
    };
    if d.yes(5) { n = n.margin_start(7.0); }
    if d.yes(6) { n = n.padding(Insets::symmetric(6.0, 12.0)); }
    if d.yes(9) { n = n.fluid_padding(4.0, 3.0, 20.0); }
    if row {
        if on.never { n = n.flex_wrap(false); }
        else { n = match d.roll(8) {
            0 => n.flex_wrap(true), 1 => n.flex_wrap(false), 2 => n.on_compact(|s| s.wrap(false)), 3 => n.on_landscape(|s| s.wrap(true)), _ => n } }
    } else if d.yes(10) { n = n.on_landscape(|s| s.width(Dimension::Percent(45.0))); }
    if kind < 2 { n = match d.roll(9) { 0 => n.max_lines(1), 1 => n.max_lines(2), 2 => n.letter_spacing(0.08), 3 => n.font_weight(700), 4 => n.fluid_font(12.0, 5.0, 30.0), _ => n }; }
    n = match d.roll(16) {
        0 => n.reactive(move |p| p.set_hidden(!flag.get())),
        1 => n.reactive(move |p| p.set_max_height(if flag.get() { Dimension::Px(60.0) } else { Dimension::Auto })),
        2 => n.reactive(move |p| p.set_max_width(if flag.get() { Dimension::Px(140.0) } else { Dimension::Auto })),
        3 => n.reactive(move |p| p.set_min_width(if flag.get() { Dimension::Px(110.0) } else { Dimension::Px(0.0) })),
        4 => n.reactive(move |p| p.set_padding(if flag.get() { Insets::symmetric(10.0, 2.0) } else { Insets::symmetric(2.0, 20.0) })),
        5 => n.reactive(move |p| p.set_font_size(if flag.get() { 16.0 } else { 26.0 })),
        6 => n.reactive(move |p| p.set_padding(if flag.get() { Insets { top: 40.0, ..Insets::ZERO } } else { Insets::ZERO })),
        7 if on.aspect => n.reactive(move |p| p.set_aspect_ratio(if flag.get() { Some(2.0) } else { None })),
        8 if on.aspect => n.reactive(move |p| p.set_height_pct(if flag.get() { Some(60.0) } else { None })),
        9 => n.reactive(move |p| p.set_width_pct(if flag2.get() { Some(35.0) } else { None })),
        10 => n.reactive(move |p| p.set_min_height(if flag2.get() { Dimension::Px(130.0) } else { Dimension::Auto })),
        _ => n,
    };
    n
}

fn build(seed: u64, v: &Vals, vp: Viewport, on: On) -> (Runtime, Sig) {
    let mut rt = Runtime::with_viewport(vp);
    let s = signals(&rt, v);
    let mut d = Dice(seed * 7919 + 13);
    let screen = d.yes(2);
    rt.build(|cx| {
        if screen { cx.screen(|cx| grow(cx, &mut d, s, 3, on)).avoid_keyboard(KeyboardBehavior::PadBottom); }
        else { cx.vstack(|cx| grow(cx, &mut d, s, 3, on)).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0)); }
    });
    let _ = rt.flush_mutations();
    if v.scroll > 0.0 { scroll(&mut rt, v.scroll); }
    (rt, s)
}

fn scroll(rt: &mut Runtime, y: f32) {
    let handlers: Vec<_> = rt.nodes().filter(|(_, n)| n.event_handlers.contains_key(&EventKind::Scroll)).map(|(_, n)| n.event_handlers[&EventKind::Scroll]).collect();
    for h in handlers { rt.dispatch_event(h, EventPayload::Scroll { x: 0.0, y }); }
    let _ = rt.flush_mutations();
}

/// Every node in the order of the tree that somebody sees.
fn seen(rt: &Runtime) -> Vec<NodeId> {
    let (vp, mut out, mut open) = (rt.viewport(), Vec::new(), vec![rt.root().unwrap()]);
    while let Some(id) = open.pop() {
        let n = rt.get_node(id).unwrap();
        if n.resolved_visibility(&vp).hidden { continue; }
        out.push(id);
        open.extend(n.children.iter().rev());
    }
    out
}

type At = (f32, f32, f32, f32, Option<Size>);
fn look(e: &LayoutEngine, ids: &[NodeId]) -> Vec<At> {
    ids.iter().map(|&id| { let f = e.frame(id).unwrap_or_default_frame(); (f.0, f.1, f.2, f.3, e.content_size(id)) }).collect()
}
trait Def { fn unwrap_or_default_frame(self) -> (f32, f32, f32, f32); }
impl Def for Option<scion_core::Frame> { fn unwrap_or_default_frame(self) -> (f32, f32, f32, f32) { self.map_or((0.0, 0.0, 0.0, 0.0), |f| (f.x, f.y, f.width, f.height)) } }

fn differs(a: &At, b: &At) -> bool {
    let off = |x: f32, y: f32| (x - y).abs() > 0.01;
    off(a.0, b.0) || off(a.1, b.1) || off(a.2, b.2) || off(a.3, b.3)
        || a.4.zip(b.4).is_some_and(|(a, b)| off(a.width, b.width) || off(a.height, b.height))
}

#[derive(Default)]
struct Tally { gave: usize, trees: usize, bad_engine: Vec<String>, bad_fresh: Vec<String> }

/// `found`: a tree that was wrong once. Where the app flips nothing, it is also compared with one that is started now: a patch
/// such as `set_width_pct(None)` leaves `Auto` and not the width that the builder wrote, in any row.
fn run(name: &str, on: On, mock: bool, flips: bool, found: &[u64]) {
    let mut t = Tally::default();
    let trees = std::env::var("SCION_SEQUENCES").ok().and_then(|many| many.parse().ok()).unwrap_or(60);
    for seed in (0..trees).chain(found.iter().copied()) {
        one_tree(seed, on, mock, flips, &mut t);
    }
    assert!(t.gave > 0 || on.never, "{name}: no row gave way, so this showed nothing");
    assert!(t.bad_engine.is_empty(), "{name}: {} of {} trees differ from a new engine: {:#?}", t.bad_engine.len(), t.trees, t.bad_engine);
    assert!(t.bad_fresh.is_empty(), "{name}: {} of {} trees differ from an app started now: {:#?}", t.bad_fresh.len(), t.trees, t.bad_fresh);
}

fn one_tree(seed: u64, on: On, mock: bool, flips: bool, t: &mut Tally) {
    let mut d = Dice(seed * 104_729 + 3);
    let mut v = Vals {
        words: (0..6).map(|_| d.roll(12)).collect(), flags: (0..5).map(|_| d.yes(2)).collect(),
        lists: vec![vec![1, 2], vec![3]], typed: vec!["".into(), "typed text".into()], scroll: 0.0,
    };
    let vp = Viewport { width: 320.0, height: 640.0, font_scale: 1.5, scale_factor: 2.0, ..Viewport::default() };
    let (mut rt, s) = build(seed, &v, vp, on);
    let mut engine = LayoutEngine::new();
    let compute = |e: &mut LayoutEngine, rt: &mut Runtime| { if mock { let _ = e.compute(rt, &mut MockTextMeasurer::new()); } else { let _ = e.compute(rt, &mut Words); } };
    compute(&mut engine, &mut rt);
    t.trees += 1;
    for step in 0..14 {
        let what = d.roll(12);
        for _ in 0..1 + d.roll(2) { match what {
            0 => { let now = rt.viewport(); rt.set_viewport(Viewport { width: now.height, height: now.width, ..now }); }
            1 => { let now = rt.viewport(); rt.set_viewport(Viewport { keyboard_height: [0.0, 250.0, 330.0][d.roll(3)], ..now }); }
            2 => { let now = rt.viewport(); rt.set_viewport(Viewport { width: [240.0, 320.0, 390.0, 612.0, 1024.0][d.roll(5)], ..now }); }
            3 => { let now = rt.viewport(); rt.set_viewport(Viewport { height: [320.0, 568.0, 900.0][d.roll(3)], ..now }); }
            4 => { let now = rt.viewport(); rt.set_viewport(Viewport { direction: [LayoutDirection::Ltr, LayoutDirection::Rtl][d.roll(2)], font_scale: [1.0, 1.5, 2.0][d.roll(3)], scale_factor: [2.0, 3.0][d.roll(2)], ..now }); }
            5 => { let now = rt.viewport(); rt.set_viewport(Viewport { safe_insets: Insets { top: [0.0, 59.0][d.roll(2)], bottom: [0.0, 34.0][d.roll(2)], left: [0.0, 44.0][d.roll(2)], right: 0.0 }, ..now }); }
            6 | 7 if flips => { let i = d.roll(5); v.flags[i] = !v.flags[i]; rt.enter(|| s.flags[i].set(v.flags[i])); }
            8 => {
                let i = d.roll(2);
                match d.roll(3) {
                    0 => { let k = d.roll(6) as u32 + 10 * (i as u32 + 1); if !v.lists[i].contains(&k) { let at = d.roll(v.lists[i].len() + 1); v.lists[i].insert(at, k); } }
                    1 => { if !v.lists[i].is_empty() { let at = d.roll(v.lists[i].len()); v.lists[i].remove(at); } }
                    _ => v.lists[i].reverse(),
                }
                rt.enter(|| s.lists[i].set(v.lists[i].clone()));
            }
            9 => { let i = d.roll(2); v.typed[i] = ["", "a", "a longer thing somebody typed here"][d.roll(3)].into(); rt.enter(|| s.typed[i].set(v.typed[i].clone())); }
            10 if on.list => { v.scroll = d.roll(2000) as f32; scroll(&mut rt, v.scroll); }
            _ => { let i = d.roll(6); v.words[i] = d.roll(12); rt.enter(|| s.words[i].set(v.words[i])); }
        } }
        let _ = rt.flush_mutations();
        compute(&mut engine, &mut rt);
        t.gave += usize::from(engine.rows_that_gave_way() > 0);
        let ids = seen(&rt);
        let kept = look(&engine, &ids);
        // The same tree in a new engine.
        let mut fresh = LayoutEngine::new();
        compute(&mut fresh, &mut rt);
        let anew = look(&fresh, &ids);
        if let Some(i) = kept.iter().zip(&anew).position(|(a, b)| differs(a, b)) {
            t.bad_engine.push(format!("seed {seed} step {step} (change {what}) {:?}: kept {:?}, new {:?}; rows given {} and {}", rt.get_node(ids[i]).unwrap().kind, kept[i], anew[i], engine.rows_that_gave_way(), fresh.rows_that_gave_way()));
            break;
        }
        // The same app started now, with other ids.
        if !flips {
            let (mut rt2, _s2) = build(seed, &v, rt.viewport(), on);
            let mut e2 = LayoutEngine::new();
            compute(&mut e2, &mut rt2);
            let ids2 = seen(&rt2);
            // A recycled list has its slots in another order, so those are compared by the test of the list.
            if ids2.len() == ids.len() && v.scroll == 0.0 {
                let anew = look(&e2, &ids2);
                if let Some(i) = kept.iter().zip(&anew).position(|(a, b)| differs(a, b)) {
                    t.bad_fresh.push(format!("seed {seed} step {step} (change {what}) {:?}: kept {:?}, started {:?}", rt.get_node(ids[i]).unwrap().kind, kept[i], anew[i]));
                    break;
                }
            } else if ids2.len() != ids.len() { t.bad_fresh.push(format!("seed {seed} step {step}: {} nodes and {}", ids.len(), ids2.len())); break; }
        }
    }
}

const PLAIN: On = On { never: false, list: false, aspect: false, structure: false };

const EVERYTHING: On = On { aspect: true, structure: true, list: true, never: false };

#[test]
fn containers_controls_and_percentages() {
    run("as it is", PLAIN, false, true, &[]);
    run("nothing flipped", PLAIN, false, false, &[]);
}

#[test]
fn children_that_come_go_and_turn_round() {
    run("children", On { structure: true, ..PLAIN }, false, true, &[]);
}

/// Tree 888: a rule for a turned phone has a row wrap that had given way.
#[test]
fn a_recycled_list() {
    run("a list", On { list: true, ..PLAIN }, false, true, &[888]);
    run("nothing flipped", On { list: true, ..PLAIN }, false, false, &[]);
}

/// Tree 747: the same.
#[test]
fn aspect_ratios_and_percentage_heights() {
    run("aspect ratios", On { aspect: true, ..PLAIN }, false, true, &[747]);
}

#[test]
fn everything_together() {
    run("words", EVERYTHING, false, true, &[]);
    run("letters", EVERYTHING, true, true, &[]);
}

/// The control: where no row may give way, this finds nothing either.
#[test]
fn rows_that_never_give_way() {
    run("control", On { never: true, ..EVERYTHING }, false, true, &[]);
}

/// A row gives way on a phone that is held upright. Then the phone is turned, and a rule of the app for that has the same row wrap.
/// The row in it has to give way as in an app that is started on the turned phone. What stands in that one is never narrower than it
/// was written, so no word in it breaks and it only reaches out: where a word breaks, a row gives way for that. And the phone has to
/// be turned: in a window that only gets lower no width changes, and the rows stay as they gave way.
#[test]
fn a_row_that_gave_way_and_that_a_rule_then_has_wrap() {
    let window = |width, height| Viewport { width, height, scale_factor: 2.0, ..Viewport::default() };
    let build = |viewport| {
        let mut rt = Runtime::with_viewport(viewport);
        let mut ids = Vec::new();
        rt.build(|cx| {
            cx.vstack(|cx| {
                let outer = cx
                    .hstack(|cx| {
                        cx.text("$1,284.00").font_size(16.0);
                        cx.vstack(|cx| {
                            let inner = cx
                                .hstack(|cx| {
                                    for word in ["Remove", "Go"] {
                                        ids.push(cx.text(word).font_size(16.0).min_width(Dimension::Px(90.0)).id());
                                    }
                                })
                                .gap(8.0)
                                .id();
                            ids.push(inner);
                        })
                        .width(Dimension::Percent(100.0));
                    })
                    .max_width(Dimension::Px(140.0))
                    .on_landscape(|s| s.wrap(true))
                    .id();
                ids.push(outer);
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
        });
        let _ = rt.flush_mutations();
        (rt, ids)
    };
    let (mut rt, ids) = build(window(390.0, 640.0));
    let mut kept = LayoutEngine::new();
    let _ = kept.compute(&mut rt, &mut Words);
    assert_eq!(kept.rows_that_gave_way(), 2, "both rows give way on the upright phone");
    rt.set_viewport(window(640.0, 390.0));
    let _ = rt.flush_mutations();
    let _ = kept.compute(&mut rt, &mut Words);

    let (mut started, same) = build(window(640.0, 390.0));
    let mut new = LayoutEngine::new();
    let _ = new.compute(&mut started, &mut Words);
    assert_eq!(new.rows_that_gave_way(), 1, "the row in it gives way on the turned one, or this shows nothing");
    assert_eq!(look(&kept, &ids), look(&new, &same), "the row in it reaches out of its box");
}

/// A picture as high as the row, beside words, and the keyboard comes.
#[test]
fn keyboard_and_a_picture_beside_words() {
    let mut differ = Vec::new();
    for width in (240..=420).step_by(10) {
        for (from, to) in [(0.0, 300.0), (300.0, 0.0)] {
            let mut rt = Runtime::with_viewport(Viewport { width: width as f32, height: 568.0, font_scale: 1.5, scale_factor: 2.0, keyboard_height: from, ..Viewport::default() });
            let mut ids = Vec::new();
            rt.build(|cx| {
                cx.screen(|cx| {
                    let row = cx.hstack(|cx| {
                        ids.push(cx.image(ImageSource::Asset("a".into())).aspect_ratio(0.5).height(Dimension::Percent(100.0)).flex_shrink(0.0).id());
                        ids.push(cx.text("Tomatoes").font_size(20.0).flex_grow(1.0).id());
                    }).flex_grow(1.0).min_height(Dimension::Px(0.0)).gap(8.0).id();
                    ids.push(row);
                }).avoid_keyboard(KeyboardBehavior::PadBottom);
            });
            let _ = rt.flush_mutations();
            let mut e = LayoutEngine::new();
            let _ = e.compute(&mut rt, &mut Words);
            rt.set_viewport(Viewport { keyboard_height: to, ..rt.viewport() });
            let _ = rt.flush_mutations();
            let _ = e.compute(&mut rt, &mut Words);
            let kept = look(&e, &ids);
            let mut f = LayoutEngine::new();
            let _ = f.compute(&mut rt, &mut Words);
            let new = look(&f, &ids);
            if kept.iter().zip(&new).any(|(a, b)| differs(a, b)) { differ.push(format!("{width}, keyboard {from}->{to}: kept {kept:?}\n      new {new:?}")); }
        }
    }
    assert!(differ.is_empty(), "{} of 38 differ: {:#?}", differ.len(), &differ[..differ.len().min(3)]);
}
