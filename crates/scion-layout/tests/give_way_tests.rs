//! A row that says nothing about wrapping keeps its words whole by itself, and is otherwise as it was written.

use scion_core::{Align, Dimension, Insets, NodeBuilder, NodeId, Runtime, Signal, UiContext, Viewport};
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

const WORDS: [&str; 9] =
    ["Go", "Remove", "Tomatoes", "Tea for two", "Entertainment and more", "$1,284.00", "Investments", "a", "example.com/a/very/long/path/to/a/page"];

/// A tree of rows, columns and texts whose texts, gaps and visibility hang on signals.
fn grow(cx: &mut UiContext<'_>, dice: &mut Dice, ids: &mut Vec<NodeId>, words: &[Signal<usize>], shown: &[Signal<bool>], depth: usize) {
    for _ in 0..1 + dice.roll(3) {
        let (word, show) = (words[dice.roll(words.len())], shown[dice.roll(shown.len())]);
        let (grows, equal, turn) = (dice.roll(2) == 0, dice.roll(3) == 0, dice.roll(6));
        let node = match dice.roll(if depth == 0 { 2 } else { 5 }) {
            0 => cx.reactive_text(move || WORDS[word.get()].to_owned()).font_size(16.0),
            1 => cx.button("x").font_size(16.0).reactive(move |patch| patch.set_text(WORDS[word.get()])),
            2 => cx.vstack(|cx| grow(cx, dice, ids, words, shown, depth - 1)),
            _ => cx.hstack(|cx| grow(cx, dice, ids, words, shown, depth - 1)).gap(8.0),
        };
        let node = if grows { node.flex_grow(1.0) } else { node };
        let node = if equal { node.min_width(Dimension::Px(0.0)) } else { node };
        let node = if turn == 0 { node.align_items(Align::Start) } else { node };
        let node = if turn == 2 { node.flex_wrap(true) } else { node };
        let node = if turn == 1 { node.reactive(move |patch| patch.set_hidden(!show.get())) } else { node };
        ids.push(node.id());
    }
}

/// What a row became must not depend on what was on the screen before: an app that was turned, scrolled and typed into shows the
/// same as one that was just opened.
#[test]
fn what_gave_way_before_leaves_no_trace() {
    let (mut gave_way, mut compared) = (0, 0);
    for seed in 0..400 {
        let mut dice = Dice(seed * 7919 + 1);
        let mut rt = Runtime::with_viewport(window(320.0, 1.5));
        let words: Vec<_> = (0..6).map(|i| rt.create_signal(i % WORDS.len())).collect();
        let shown: Vec<_> = (0..3).map(|_| rt.create_signal(true)).collect();
        let mut ids = Vec::new();
        rt.build(|cx| {
            cx.vstack(|cx| grow(cx, &mut dice, &mut ids, &words, &shown, 3)).width(Dimension::Percent(100.0));
        });
        let mut engine = LayoutEngine::new();
        for step in 0..12 {
            match dice.roll(8) {
                0 => rt.set_viewport(window([240.0, 320.0, 390.0, 700.0][dice.roll(4)], [1.0, 1.5, 2.0][dice.roll(3)])),
                1 => { let i = dice.roll(3); let on = shown[i].get_untracked(); shown[i].set(!on); }
                _ => words[dice.roll(6)].set(dice.roll(WORDS.len())),
            }
            let _ = rt.flush_mutations();
            let kept = frames(&mut engine, &mut rt, &ids);
            let fresh = frames(&mut LayoutEngine::new(), &mut rt, &ids);
            // What is hidden keeps the frame it had, and nobody sees it.
            let is_seen = |id: &NodeId| {
                std::iter::successors(rt.get_node(*id), |node| rt.get_node(node.parent?)).all(|node| !node.visibility.hidden)
            };
            for (id, (kept, fresh)) in ids.iter().zip(kept.iter().zip(&fresh)).filter(|(id, _)| is_seen(id)) {
                assert_eq!(kept, fresh, "seed {seed}, step {step}, {id:?}");
            }
            compared += 1;
            gave_way += usize::from(engine.rows_that_gave_way() > 0);
        }
    }
    assert!(gave_way * 4 > compared, "the trees are too easy: {gave_way} of {compared}");
}
