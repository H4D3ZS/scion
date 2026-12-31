//! A row that says nothing about wrapping keeps its words whole by itself, and is otherwise as it was written.

use scion_core::{
    Align, Dimension, Insets, LayoutDirection, NodeBuilder, NodeId, Runtime, ScrollAxis, Signal, UiContext, Viewport,
};
use scion_layout::{LayoutEngine, MockTextMeasurer, TextMeasurer};

/// Counts the measurements that reach it.
#[derive(Default)]
struct Counting(usize);

impl TextMeasurer for Counting {
    fn measure(&mut self, text: &str, size: f32, weight: u16, max: Option<f32>) -> (f32, f32) {
        self.0 += 1;
        MockTextMeasurer::new().measure(text, size, weight, max)
    }
}

fn window(width: f32, font_scale: f32) -> Viewport {
    Viewport { width, height: 900.0, font_scale, safe_insets: Insets::ZERO, ..Viewport::default() }
}

type Box4 = (f32, f32, f32, f32);

/// Where the nodes that `scene` names end up: x, y, width, height.
fn laid_out(vp: Viewport, scene: impl FnOnce(&mut UiContext<'_>, &mut Vec<NodeId>)) -> Vec<Box4> {
    let mut rt = Runtime::with_viewport(vp);
    let mut ids = Vec::new();
    rt.build(|cx| {
        cx.vstack(|cx| scene(cx, &mut ids)).width(Dimension::Percent(100.0));
    });
    frames(&mut LayoutEngine::new(), &mut rt, &ids)
}

fn frames(engine: &mut LayoutEngine, rt: &mut Runtime, ids: &[NodeId]) -> Vec<Box4> {
    let _ = engine.compute(rt, &mut MockTextMeasurer::new());
    ids.iter().map(|&id| engine.frame(id).map_or((0.0, 0.0, 0.0, 0.0), |f| (f.x, f.y, f.width, f.height))).collect()
}

/// A text that grows and a button beside it, as every app has them. A character is 12 points wide and a line 25 high.
fn text_and_button<'a>(cx: &'a mut UiContext<'_>, ids: &mut Vec<NodeId>, text: &str, button: &str) -> NodeBuilder<'a> {
    cx.hstack(|cx| {
        ids.push(cx.text(text).font_size(20.0).flex_grow(1.0).min_width(Dimension::Px(0.0)).id());
        ids.push(cx.button(button).font_size(20.0).padding(Insets::symmetric(5.0, 10.0)).id());
    })
    .gap(8.0)
    .width(Dimension::Percent(100.0))
}

#[test]
fn a_long_text_takes_two_lines_and_the_button_stays_beside_it() {
    let at = |width| laid_out(window(width, 1.0), |cx, ids| { text_and_button(cx, ids, "Tomatoes from the market", "Remove"); });
    // "Remove" is 72 points and has 20 of padding; "Tomatoes" is 96. With the gap that is 196.
    let row = at(200.0);
    assert_eq!((row[1].1, row[1].2), (0.0, 92.0), "{row:?}");
    assert_eq!((row[0].2, row[0].3), (100.0, 75.0), "three lines of its own: {row:?}");
}

#[test]
fn a_row_wraps_only_where_the_words_do_not_fit_beside_each_other() {
    let at = |width| laid_out(window(width, 1.0), |cx, ids| { text_and_button(cx, ids, "Tomatoes from the market", "Remove"); });
    assert_eq!(at(196.0)[1].1, 0.0, "{:?}", at(196.0));
    let row = at(190.0);
    assert_eq!(row[0].2, 190.0, "a line of its own, and all of it: {row:?}");
    assert!(row[1].1 >= row[0].3 && row[1].2 >= 92.0, "{row:?}");
}

#[test]
fn a_row_in_which_every_word_is_whole_is_not_touched_and_costs_nothing() {
    let count = |never: bool| {
        let mut rt = Runtime::with_viewport(window(390.0, 1.0));
        rt.build(|cx| {
            cx.vstack(|cx| {
                for text in ["Bread", "Tomatoes from the market, and whatever else there is to be had on a Sunday", "A lamp"] {
                    let mut ids = Vec::new();
                    let row = text_and_button(cx, &mut ids, text, "Remove");
                    if never {
                        let _ = row.flex_wrap(false);
                    }
                }
            })
            .width(Dimension::Percent(100.0));
        });
        let (mut engine, mut counting) = (LayoutEngine::new(), Counting::default());
        let ops = engine.compute(&mut rt, &mut counting);
        (counting.0, ops)
    };
    assert_eq!(count(false), count(true));
}

#[test]
fn a_row_that_says_so_and_one_of_a_fixed_height_stay_as_they_are() {
    type Change = fn(NodeBuilder<'_>) -> NodeBuilder<'_>;
    let cases: [(&str, Change); 4] = [
        ("one line", |row| row.flex_wrap(false)),
        ("one line where it is narrow", |row| row.on_compact(|s| s.wrap(false))),
        ("a height", |row| row.height(Dimension::Px(30.0))),
        ("a greatest height", |row| row.max_height(Dimension::Px(30.0))),
    ];
    for (name, change) in cases {
        let row = laid_out(window(150.0, 1.0), |cx, ids| {
            change(text_and_button(cx, ids, "Tomatoes", "Remove"));
        });
        assert!(row[1].1 == 0.0 && row[0].2 < 96.0, "{name}: {row:?}");
    }
    let in_a_card = laid_out(window(150.0, 1.0), |cx, ids| {
        cx.vstack(|cx| { text_and_button(cx, ids, "Tomatoes", "Remove"); }).height(Dimension::Px(40.0));
    });
    assert_eq!(in_a_card[1].1, 0.0, "a second line would lie on what is below the card: {in_a_card:?}");
}

#[test]
fn a_name_may_be_cut_and_an_amount_may_not() {
    let at = |text: &str| {
        laid_out(window(160.0, 1.0), |cx, ids| {
            cx.hstack(|cx| {
                ids.push(cx.text(text).font_size(20.0).max_lines(1).flex_grow(1.0).min_width(Dimension::Px(0.0)).id());
                ids.push(cx.button("Pay").font_size(20.0).padding(Insets::symmetric(5.0, 20.0)).flex_shrink(0.0).id());
            })
            .width(Dimension::Percent(100.0));
        })
    };
    assert_eq!(at("Bartholomew")[1].1, 0.0, "{:?}", at("Bartholomew"));
    assert!(at("$12,840.00")[1].1 > 0.0, "{:?}", at("$12,840.00"));
}

#[test]
fn equal_columns_stay_equal_until_a_word_needs_more() {
    let at = |width| {
        laid_out(window(width, 1.0), |cx, ids| {
            cx.hstack(|cx| {
                for label in ["Cash", "Checking", "Investments"] {
                    let button = cx.button(label).font_size(20.0).padding(Insets::symmetric(1.0, 4.0));
                    ids.push(button.flex_grow(1.0).min_width(Dimension::Px(0.0)).id());
                }
            })
            .width(Dimension::Percent(100.0));
        })
    };
    assert!(at(600.0).iter().all(|f| f.2 == 200.0));
    // 56, 104 and 140 points at least.
    let tight = at(310.0);
    assert!(tight.iter().all(|f| f.1 == 0.0) && tight[2].2 >= 140.0, "{tight:?}");
    let narrow = at(200.0);
    assert!(narrow[2].1 > 0.0 && narrow[2].2 == 200.0, "{narrow:?}");
}

/// Four seats beside each other, and two of them say that they are taken. The room for that must not come from the others until
/// no finger can hit them: the row wraps before that.
#[test]
fn a_button_that_makes_room_for_a_word_can_still_be_hit() {
    let mut wrapped = 0;
    for width in 180..400 {
        let seats = laid_out(window(width as f32, 1.0), |cx, ids| {
            cx.hstack(|cx| {
                for label in ["B1", "Taken", "Taken", "B4"] {
                    let button = cx.button(label).font_size(16.0).padding(Insets::symmetric(4.0, 4.0));
                    ids.push(button.flex_grow(1.0).min_width(Dimension::Px(0.0)).id());
                }
            })
            .gap(8.0)
            .width(Dimension::Percent(100.0));
        });
        assert!(seats.iter().all(|seat| seat.2 >= 43.9), "{width}: {seats:?}");
        assert!(seats[1].2 >= 55.9 && seats[2].2 >= 55.9, "{width}: {seats:?}");
        wrapped += usize::from(seats[3].1 > 0.0);
    }
    assert!(wrapped > 0 && wrapped < 100, "{wrapped}");
}

/// A symbol and its label, in a row with a button: the button goes below, and the symbol stays where it is.
#[test]
fn a_symbol_is_not_parted_from_its_label_while_another_row_can_give_way() {
    let row = laid_out(window(180.0, 1.0), |cx, ids| {
        cx.hstack(|cx| {
            cx.hstack(|cx| {
                ids.push(cx.view(|_| {}).width(Dimension::Px(24.0)).height(Dimension::Px(24.0)).flex_shrink(0.0).id());
                ids.push(cx.text("Tomatoes").font_size(20.0).flex_grow(1.0).id());
            })
            .gap(8.0)
            .flex_grow(1.0);
            ids.push(cx.button("Remove").font_size(20.0).padding(Insets::symmetric(5.0, 10.0)).id());
        })
        .width(Dimension::Percent(100.0));
    });
    assert_eq!((row[0].1, row[1].1), (0.0, 0.0), "{row:?}");
    assert!(row[1].2 >= 96.0 && row[2].1 > 0.0, "{row:?}");
}

/// Two cards beside each other with a row in each. The rows give way, and the cards stay beside each other.
#[test]
fn the_row_with_the_words_gives_way_before_the_one_around_it() {
    let cards = laid_out(window(320.0, 1.0), |cx, ids| {
        cx.hstack(|cx| {
            for text in ["Tomatoes", "Cucumber"] {
                cx.vstack(|cx| { text_and_button(cx, ids, text, "Remove"); }).flex_grow(1.0).min_width(Dimension::Px(0.0));
            }
        })
        .width(Dimension::Percent(100.0));
    });
    assert_eq!((cards[0].0, cards[2].0, cards[0].1, cards[2].1), (0.0, 160.0, 0.0, 0.0), "{cards:?}");
    assert!(cards[1].1 > 0.0 && cards[3].1 > 0.0 && cards[0].2 >= 96.0, "{cards:?}");
}

#[test]
fn a_word_wider_than_the_window_does_not_push_the_row_out() {
    let row = laid_out(window(80.0, 1.0), |cx, ids| { text_and_button(cx, ids, "Entertainment", "Buy"); });
    assert!(row.iter().all(|f| f.0 >= 0.0 && f.0 + f.2 <= 80.5), "{row:?}");
}

/// A row that wraps, in a column, beside a button. The width kept for its longest word was the least the outer row could have
/// too, and the button stood outside the window.
#[test]
fn the_words_of_a_row_that_wraps_do_not_push_out_what_stands_beside_it() {
    let beside_a_button = |word: &'static str| {
        laid_out(window(320.0, 1.0), move |cx, ids| {
            cx.hstack(|cx| {
                cx.vstack(|cx| {
                    cx.hstack(|cx| ids.push(cx.text(word).font_size(20.0).id())).flex_wrap(true);
                });
                ids.push(cx.button("Go").font_size(20.0).width(Dimension::Px(60.0)).flex_shrink(0.0).id());
            })
            .width(Dimension::Percent(100.0));
        })
    };
    // 46 characters are 552 points: it breaks wherever it stands, so it breaks beside the button.
    let url = beside_a_button("https://example.com/a/very/long/path/to/a/page");
    assert_eq!((url[0].2, url[1].0, url[1].1), (260.0, 260.0, 0.0), "{url:?}");
    // 25 are 300: it is whole on a line of its own, and the button goes below.
    let long = beside_a_button("Donaudampfschifffahrtsges");
    assert_eq!(long[0].2, 300.0, "{long:?}");
    assert!(long[1].1 > 0.0 && long[1].0 + long[1].2 <= 320.0, "{long:?}");
}

/// A small generator, so that a failure comes back.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }
}

const WORDS: [&str; 10] = [
    "Go", "Remove", "Tomatoes", "Tea for two", "Entertainment and more", "$1,284.00", "Internationalization", "a", "",
    "example.com/a/very/long/path/to/a/page",
];

/// What may be in a random tree besides rows, columns and texts whose words and visibility change.
#[derive(Clone, Copy, Default)]
struct Shapes {
    /// Heights that are fixed and let go.
    heights: bool,
    /// Widths in points and parts, and such that come and go.
    widths: bool,
    scrolls: bool,
    padding: bool,
    /// Texts of one line.
    one_line: bool,
    /// A row that is told not to wrap, and is let wrap again.
    never: bool,
}

const EVERY: Shapes = Shapes { heights: true, widths: true, scrolls: true, padding: true, one_line: true, never: true };

/// A tree of rows, columns and texts that hang on signals.
fn grow(
    cx: &mut UiContext<'_>,
    dice: &mut Dice,
    ids: &mut Vec<NodeId>,
    words: &[Signal<usize>],
    flags: &[Signal<bool>],
    depth: usize,
    on: Shapes,
) {
    for _ in 0..1 + dice.roll(3) {
        let (word, flag) = (words[dice.roll(words.len())], flags[dice.roll(flags.len())]);
        let kind = dice.roll(if depth == 0 { 2 } else { 6 });
        let (grows, zero, turn, height, width) = (dice.roll(2) == 0, dice.roll(3) == 0, dice.roll(7), dice.roll(5), dice.roll(6));
        let (pad, line) = (dice.roll(4) == 0, dice.roll(5) == 0);
        let node = match kind {
            0 => cx.reactive_text(move || WORDS[word.get()].to_owned()).font_size(16.0),
            1 => cx.button("x").font_size(16.0).reactive(move |patch| patch.set_text(WORDS[word.get()])),
            2 => cx.vstack(|cx| grow(cx, dice, ids, words, flags, depth - 1, on)),
            3 if on.scrolls => {
                let axis = if height % 2 == 0 { ScrollAxis::Horizontal } else { ScrollAxis::Vertical };
                cx.scroll_view(axis, |cx| grow(cx, dice, ids, words, flags, depth - 1, on))
            }
            _ => cx.hstack(|cx| grow(cx, dice, ids, words, flags, depth - 1, on)).gap(8.0),
        };
        let mut node = if grows { node.flex_grow(1.0) } else { node };
        if zero {
            node = node.min_width(Dimension::Px(0.0));
        }
        node = match turn {
            0 => node.align_items(Align::Start),
            1 => node.reactive(move |patch| patch.set_hidden(!flag.get())),
            2 => node.flex_wrap(true),
            3 if on.never && kind > 1 => node.flex_wrap(false),
            _ => node,
        };
        if on.heights && height == 0 && kind > 1 {
            node = node.reactive(move |patch| patch.set_max_height(if flag.get() { Dimension::Px(60.0) } else { Dimension::Auto }));
        }
        if on.widths {
            node = match width {
                0 => node.width(Dimension::Percent(50.0)),
                1 => node.width(Dimension::Px(120.0)),
                2 => node.reactive(move |patch| patch.set_max_width(if flag.get() { Dimension::Px(140.0) } else { Dimension::Auto })),
                3 => node.min_width(Dimension::Px(90.0)),
                _ => node,
            };
        }
        if on.padding && pad {
            node = node.padding(Insets::symmetric(6.0, 12.0));
        }
        if on.one_line && line && kind < 2 {
            node = node.max_lines(1);
        }
        ids.push(node.id());
    }
}

/// What a row became must not depend on what was on the screen before: an app that was turned, scrolled and typed into shows the
/// same as one that was just opened. `only_window`: nothing changes but the window, which is turned, widened and shortened.
fn no_trace(on: Shapes, only_window: bool) {
    let (mut gave_way, mut compared, mut bad) = (0, 0, Vec::new());
    for seed in 0..400 {
        let mut dice = Dice(seed * 7919 + 1);
        let mut rt = Runtime::with_viewport(window(320.0, 1.5));
        let words: Vec<_> = (0..6).map(|i| rt.create_signal(i % WORDS.len())).collect();
        let flags: Vec<_> = (0..3).map(|_| rt.create_signal(true)).collect();
        let mut ids = Vec::new();
        rt.build(|cx| {
            cx.vstack(|cx| grow(cx, &mut dice, &mut ids, &words, &flags, 3, on)).width(Dimension::Percent(100.0));
        });
        let mut engine = LayoutEngine::new();
        'tree: for step in 0..12 {
            match if only_window { dice.roll(3) } else { dice.roll(9) } {
                0 => {
                    let direction = [LayoutDirection::Ltr, LayoutDirection::Rtl][dice.roll(2)];
                    let scale = if only_window { 1.5 } else { [1.0, 1.5, 2.0][dice.roll(3)] };
                    rt.set_viewport(Viewport { direction, ..window([240.0, 320.0, 390.0, 700.0][dice.roll(4)], scale) });
                }
                1 => {
                    let height = [320.0, 568.0, 900.0][dice.roll(3)];
                    rt.set_viewport(Viewport { height, keyboard_height: [0.0, 300.0][dice.roll(2)], ..rt.viewport() });
                }
                // It turns.
                2 => {
                    let now = rt.viewport();
                    rt.set_viewport(Viewport { width: now.height, height: now.width, ..now });
                }
                3 | 4 => { let i = dice.roll(3); let is_on = flags[i].get_untracked(); flags[i].set(!is_on); }
                _ => words[dice.roll(6)].set(dice.roll(WORDS.len())),
            }
            let _ = rt.flush_mutations();
            let kept = frames(&mut engine, &mut rt, &ids);
            let fresh = frames(&mut LayoutEngine::new(), &mut rt, &ids);
            compared += 1;
            gave_way += usize::from(engine.rows_that_gave_way() > 0);
            // What is hidden keeps the frame it had, and nobody sees it.
            let is_seen = |id: &NodeId| {
                std::iter::successors(rt.get_node(*id), |node| rt.get_node(node.parent?)).all(|node| !node.visibility.hidden)
            };
            for (id, (kept, fresh)) in ids.iter().zip(kept.iter().zip(&fresh)).filter(|(id, _)| is_seen(id)) {
                let off = [kept.0 - fresh.0, kept.1 - fresh.1, kept.2 - fresh.2, kept.3 - fresh.3];
                if off.iter().any(|by| by.abs() > 0.01) {
                    bad.push(format!("seed {seed}, step {step}, {id:?}: {kept:?}, and just opened {fresh:?}"));
                    break 'tree;
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of 400 trees; the first: {}", bad.len(), bad[0]);
    assert!(gave_way * 5 > compared, "the trees are too easy: {gave_way} of {compared}");
}

/// One test for each shape, so that they run beside each other and a failure names its shape.
macro_rules! no_trace {
    ($($name:ident: $on:expr, $only_window:expr;)*) => { $(#[test] fn $name() { no_trace($on, $only_window); })* };
}

no_trace! {
    what_gave_way_before_leaves_no_trace: Shapes::default(), false;
    nor_does_a_window_that_was_another: Shapes::default(), true;
    nor_do_heights_that_are_fixed_and_let_go: Shapes { heights: true, ..Shapes::default() }, false;
    nor_do_widths: Shapes { widths: true, ..Shapes::default() }, false;
    nor_do_widths_in_another_window: Shapes { widths: true, ..Shapes::default() }, true;
    nor_does_what_scrolls: Shapes { scrolls: true, ..Shapes::default() }, false;
    nor_does_padding: Shapes { padding: true, ..Shapes::default() }, false;
    nor_do_texts_of_one_line: Shapes { one_line: true, ..Shapes::default() }, false;
    nor_do_rows_that_may_not_wrap: Shapes { never: true, ..Shapes::default() }, false;
    nor_does_all_of_it_together: EVERY, false;
    nor_does_all_of_it_in_another_window: EVERY, true;
}

/// Beside a button in 200 points nothing could keep the word whole, and that was remembered as "it is whole".
#[test]
fn a_word_that_had_to_break_is_asked_again_in_a_wider_window() {
    let mut rt = Runtime::with_viewport(window(200.0, 1.0));
    let mut ids = Vec::new();
    rt.build(|cx| {
        cx.vstack(|cx| { text_and_button(cx, &mut ids, "Internationalization", "Remove"); }).width(Dimension::Percent(100.0));
    });
    let mut engine = LayoutEngine::new();
    let _ = frames(&mut engine, &mut rt, &ids);
    rt.set_viewport(window(320.0, 1.0));
    let _ = rt.flush_mutations();
    let wider = frames(&mut engine, &mut rt, &ids);
    assert_eq!(wider, frames(&mut LayoutEngine::new(), &mut rt, &ids));
    assert!(wider[1].1 > 0.0, "the button is below: {wider:?}");
}

/// A card that is given a height takes the second line from the row in it, and gives it back.
#[test]
fn a_card_whose_height_is_fixed_or_let_go_is_as_one_that_always_was() {
    for fixed_first in [false, true] {
        let mut rt = Runtime::with_viewport(window(150.0, 1.0));
        let fixed = rt.create_signal(fixed_first);
        let mut ids = Vec::new();
        rt.build(|cx| {
            cx.vstack(|cx| {
                cx.vstack(|cx| { text_and_button(cx, &mut ids, "Tomatoes", "Remove"); })
                    .width(Dimension::Percent(100.0))
                    .reactive(move |patch| patch.set_max_height(if fixed.get() { Dimension::Px(40.0) } else { Dimension::Auto }));
            })
            .width(Dimension::Percent(100.0));
        });
        let mut engine = LayoutEngine::new();
        let _ = rt.flush_mutations();
        let _ = frames(&mut engine, &mut rt, &ids);
        fixed.set(!fixed_first);
        let _ = rt.flush_mutations();
        let after = frames(&mut engine, &mut rt, &ids);
        assert_eq!(after, frames(&mut LayoutEngine::new(), &mut rt, &ids), "fixed first: {fixed_first}");
        assert_eq!(after[1].1 > 0.0, fixed_first, "the button is below where there is room: {after:?}");
    }
}

/// A hundred rows, each in a row in a row, whose words do not fit.
fn rows_in_rows(rt: &mut Runtime, never: bool) {
    fn nest(cx: &mut UiContext<'_>, deep: usize, never: bool) {
        let row = cx
            .hstack(|cx| {
                if deep > 1 {
                    cx.vstack(|cx| nest(cx, deep - 1, never)).flex_grow(1.0).min_width(Dimension::Px(0.0));
                } else {
                    cx.text("Tomatoes Cucumbers").font_size(20.0).flex_grow(1.0).min_width(Dimension::Px(0.0));
                }
                cx.button("Remove").font_size(20.0).padding(Insets::symmetric(5.0, 10.0));
            })
            .width(Dimension::Percent(100.0));
        if never {
            let _ = row.flex_wrap(false);
        }
    }
    rt.build(|cx| {
        cx.vstack(|cx| (0..100).for_each(|_| nest(cx, 3, never))).width(Dimension::Percent(100.0));
    });
    let _ = rt.flush_mutations();
}

/// A counter over them had all three hundred start again at each tick: 18 ms on a machine that was busy, and under one without.
#[test]
fn a_label_that_ticks_above_rows_leaves_them_alone() {
    let mut rt = Runtime::with_viewport(window(200.0, 1.0));
    let tick = rt.create_signal(0);
    let mut ids = Vec::new();
    rt.build(|cx| {
        cx.vstack(|cx| {
            cx.reactive_text(move || format!("{} seconds", tick.get()));
            (0..20).for_each(|_| { text_and_button(cx, &mut ids, "Internationally", "Remove"); });
        })
        .width(Dimension::Percent(100.0));
    });
    let _ = rt.flush_mutations();
    let (mut engine, mut counting) = (LayoutEngine::new(), Counting::default());
    let _ = engine.compute(&mut rt, &mut counting);
    assert_eq!(engine.rows_that_gave_way(), 20);
    for second in 1..5 {
        tick.set(second);
        let _ = rt.flush_mutations();
        let before = counting.0;
        let ops = engine.compute(&mut rt, &mut counting);
        assert_eq!((counting.0 - before, ops.len()), (1, 0), "one text is measured, and nothing moves");
    }
}

/// They measured 19,306 texts, and 3,003 where no row may give way. The keyboard had every row start again.
#[test]
fn rows_in_rows_cost_little_more_and_the_keyboard_costs_nothing() {
    let mut asked = [0, 0];
    for never in [true, false] {
        let mut rt = Runtime::with_viewport(window(200.0, 1.0));
        rows_in_rows(&mut rt, never);
        let (mut engine, mut counting) = (LayoutEngine::new(), Counting::default());
        let _ = engine.compute(&mut rt, &mut counting);
        asked[usize::from(!never)] = counting.0;
        if never {
            continue;
        }
        let gave_way = engine.rows_that_gave_way();
        assert!(gave_way >= 100, "{gave_way}");
        rt.set_viewport(Viewport { keyboard_height: 300.0, ..rt.viewport() });
        let _ = engine.compute(&mut rt, &mut counting);
        rt.set_viewport(Viewport { height: 500.0, ..rt.viewport() });
        let _ = engine.compute(&mut rt, &mut counting);
        assert_eq!((counting.0, engine.rows_that_gave_way()), (asked[1], gave_way), "nothing is measured for the keyboard");
    }
    // 900 and 2,000 now: every text also says how wide its longest word is, and what it needs in two or three widths.
    assert!(asked[1] <= 3 * asked[0] && asked[1] < 3_003, "{asked:?}");
}
