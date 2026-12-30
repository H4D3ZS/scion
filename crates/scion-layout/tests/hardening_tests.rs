//! Glyph-run caching, right-to-left mirroring, and multi-line input sizing.

use scion_core::{
    Align, Dimension, Insets, KeyboardBehavior, LayoutDirection, MutationOp, NodeId, Runtime, ScrollAxis, Signal,
    UiContext, Viewport,
};
use scion_layout::{ABOVE_BAR_TAG, GlyphRunCache, LayoutEngine, MockTextMeasurer, SAFE_BOTTOM_TAG, TextMeasurer};

/// Counts the measurements that reach it.
#[derive(Default)]
struct CountingMeasurer {
    calls: usize,
}

impl TextMeasurer for CountingMeasurer {
    fn measure(&mut self, text: &str, size: f32, weight: u16, max: Option<f32>) -> (f32, f32) {
        self.calls += 1;
        MockTextMeasurer::new().measure(text, size, weight, max)
    }
}

fn viewport(direction: LayoutDirection) -> Viewport {
    Viewport {
        width: 400.0,
        height: 800.0,
        scale_factor: 2.0,
        safe_insets: Insets::ZERO,
        direction,
        ..Viewport::default()
    }
}

// ---- Glyph-run cache ----

#[test]
fn cache_answers_repeats_with_the_measured_size() {
    let mut cache = GlyphRunCache::new(8);
    let mut inner = CountingMeasurer::default();
    let first = cache.wrap(&mut inner).measure("Hello", 16.0, 400, Some(80.0));
    let again = cache.wrap(&mut inner).measure("Hello", 16.0, 400, Some(80.0));
    assert_eq!(first, again);
    assert_eq!((inner.calls, cache.hits(), cache.misses()), (1, 1, 1));
}

/// A row asks how wide a text wants to be, and then for its size in the room it got. The platform is asked once.
#[test]
fn a_text_that_fits_its_room_is_measured_once() {
    let mut cache = GlyphRunCache::new(8);
    let mut inner = CountingMeasurer::default();
    let free = cache.wrap(&mut inner).measure("Hello", 16.0, 400, None);
    for room in [200.0, 73.25, free.0] {
        assert_eq!(cache.wrap(&mut inner).measure("Hello", 16.0, 400, Some(room)), free, "in {room}");
    }
    assert_eq!((inner.calls, cache.hits(), cache.len()), (1, 3, 1));
    let tight = cache.wrap(&mut inner).measure("Hello", 16.0, 400, Some(free.0 - 1.0));
    assert_eq!((inner.calls, tight), (2, MockTextMeasurer::new().measure("Hello", 16.0, 400, Some(free.0 - 1.0))));
    // Not taken from another size or weight.
    let _ = cache.wrap(&mut inner).measure("Hello", 16.0, 700, Some(200.0));
    assert_eq!(inner.calls, 3);
}

#[test]
fn cache_separates_everything_that_changes_a_size() {
    let mut cache = GlyphRunCache::new(8);
    let mut inner = CountingMeasurer::default();
    for (text, size, weight, max) in [
        ("Hello", 16.0, 400, None),
        ("Hello!", 16.0, 400, None),
        ("Hello", 17.0, 400, None),
        ("Hello", 16.0, 700, None),
        ("Hello", 16.0, 400, Some(20.0)),
    ] {
        let cached = cache.wrap(&mut inner).measure(text, size, weight, max);
        assert_eq!(cached, MockTextMeasurer::new().measure(text, size, weight, max));
    }
    assert_eq!((inner.calls, cache.len()), (5, 5));
}

#[test]
fn cache_evicts_the_least_recently_used_run() {
    let mut cache = GlyphRunCache::new(2);
    let mut inner = CountingMeasurer::default();
    let mut measure = |cache: &mut GlyphRunCache, text: &str| {
        cache.wrap(&mut inner).measure(text, 16.0, 400, None);
    };
    measure(&mut cache, "a");
    measure(&mut cache, "b");
    measure(&mut cache, "a"); // Now "b" is the oldest.
    measure(&mut cache, "c");
    assert_eq!((cache.len(), cache.misses()), (2, 3));
    measure(&mut cache, "a");
    assert_eq!(cache.misses(), 3, "kept");
    measure(&mut cache, "b");
    assert_eq!(cache.misses(), 4, "evicted");
    assert_eq!(cache.len(), 2);
}

#[test]
fn cache_does_not_hoard_long_text() {
    let mut cache = GlyphRunCache::new(8);
    let mut inner = CountingMeasurer::default();
    let document = "x".repeat(GlyphRunCache::MAX_TEXT_LEN + 1);
    for _ in 0..2 {
        let size = cache.wrap(&mut inner).measure(&document, 16.0, 400, Some(300.0));
        assert_eq!(size, MockTextMeasurer::new().measure(&document, 16.0, 400, Some(300.0)));
    }
    assert_eq!(inner.calls, 2);
    assert!(cache.is_empty());
}

#[test]
fn dynamic_type_change_remeasures_at_the_new_size() {
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Ltr));
    let label = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| id = cx.text("Dynamic").id());
        id
    });
    let mut layout = LayoutEngine::new();
    let mut cache = GlyphRunCache::default();
    let mut inner = CountingMeasurer::default();

    layout.compute(&mut rt, &mut cache.wrap(&mut inner));
    let small = layout.frame(label).unwrap().height;
    let calls = inner.calls;
    LayoutEngine::new().compute(&mut rt, &mut cache.wrap(&mut inner));
    assert_eq!(inner.calls, calls, "a second layout is free");

    let mut larger = rt.viewport();
    larger.font_scale = 2.0;
    rt.set_viewport(larger);
    cache.set_font_scale(larger.font_scale);
    assert!(cache.is_empty());
    layout.compute(&mut rt, &mut cache.wrap(&mut inner));
    assert_eq!(layout.frame(label).unwrap().height, small * 2.0);

    let runs = cache.len();
    cache.set_font_scale(larger.font_scale);
    assert_eq!(cache.len(), runs, "unchanged scale keeps the cache");
}

// ---- Right-to-left ----

/// Lays out `build` in both directions and returns each node's `(x, width)` in both.
fn both_directions(build: impl Fn(&mut UiContext<'_>) -> Vec<NodeId>) -> Vec<[(f32, f32); 2]> {
    let run = |direction| {
        let mut rt = Runtime::with_viewport(viewport(direction));
        let ids = rt.build(|cx| build(cx));
        let mut layout = LayoutEngine::new();
        layout.compute(&mut rt, &mut MockTextMeasurer::new());
        ids.iter()
            .map(|&id| {
                let frame = layout.frame(id).unwrap();
                (frame.x, frame.width)
            })
            .collect::<Vec<_>>()
    };
    run(LayoutDirection::Ltr)
        .into_iter()
        .zip(run(LayoutDirection::Rtl))
        .map(|(ltr, rtl)| [ltr, rtl])
        .collect()
}

/// Asserts every node is its left-to-right self reflected about the middle of a 400pt screen.
fn assert_mirrored(frames: &[[(f32, f32); 2]]) {
    for [(ltr_x, ltr_width), (rtl_x, rtl_width)] in frames {
        assert_eq!(ltr_width, rtl_width);
        assert_eq!(*rtl_x, 400.0 - ltr_x - ltr_width, "{frames:?}");
    }
    assert!(frames.iter().any(|[ltr, rtl]| ltr != rtl), "nothing moved");
}

#[test]
fn rows_grids_and_cross_axis_alignment_mirror() {
    assert_mirrored(&both_directions(|cx| {
        let mut ids = Vec::new();
        cx.screen(|cx| {
            cx.hstack(|cx| {
                ids.push(cx.view(|_| {}).width(50.0).height(20.0).id());
                ids.push(cx.view(|_| {}).width(90.0).height(20.0).id());
                ids.push(cx.view(|_| {}).flex_grow(1.0).height(20.0).id());
            })
            .gap(10.0);
            cx.vstack(|cx| {
                ids.push(cx.view(|_| {}).width(60.0).height(20.0).id());
                ids.push(cx.view(|_| {}).width(60.0).height(20.0).align_self(Align::End).id());
            })
            .align_items(Align::Start);
            cx.auto_grid(100.0, |cx| {
                // Four columns divide 400pt evenly, so pixel snapping moves nothing.
                for _ in 0..4 {
                    ids.push(cx.view(|_| {}).height(20.0).id());
                }
            });
        });
        ids
    }));
}

#[test]
fn logical_padding_and_margin_mirror() {
    assert_mirrored(&both_directions(|cx| {
        let mut ids = Vec::new();
        cx.screen(|cx| {
            cx.vstack(|cx| ids.push(cx.view(|_| {}).height(20.0).id()))
                .padding_start(40.0)
                .padding_end(8.0);
            cx.vstack(|cx| {
                ids.push(
                    cx.view(|_| {})
                        .height(20.0)
                        .margin_start(30.0)
                        .margin_end(6.0)
                        .id(),
                );
            });
        });
        ids
    }));
}

#[test]
fn physical_padding_and_safe_areas_do_not_mirror() {
    let mut rt = Runtime::with_viewport(Viewport {
        safe_insets: Insets {
            left: 59.0,
            ..Insets::ZERO
        },
        ..viewport(LayoutDirection::Rtl)
    });
    let (padded, child) = rt.build(|cx| {
        let mut ids = (NodeId::default(), NodeId::default());
        cx.screen(|cx| {
            ids.0 = cx
                .vstack(|cx| ids.1 = cx.view(|_| {}).height(20.0).id())
                .padding(Insets {
                    left: 10.0,
                    ..Insets::ZERO
                })
                .id();
        });
        ids
    });
    let mut layout = LayoutEngine::new();
    layout.compute(&mut rt, &mut MockTextMeasurer::new());
    assert_eq!(layout.frame(padded).unwrap().x, 59.0);
    assert_eq!(layout.frame(child).unwrap().x, 69.0);
}

#[test]
fn logical_edges_override_only_their_own_side() {
    let edges = scion_core::LogicalInsets {
        start: Some(12.0),
        end: None,
    };
    let base = Insets::all(4.0);
    let ltr = edges.resolve(base, LayoutDirection::Ltr);
    let rtl = edges.resolve(base, LayoutDirection::Rtl);
    assert_eq!((ltr.left, ltr.right, ltr.top), (12.0, 4.0, 4.0));
    assert_eq!((rtl.left, rtl.right, rtl.top), (4.0, 12.0, 4.0));
}

#[test]
fn rtl_carousel_content_stays_reachable() {
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Rtl));
    let (carousel, cards) = rt.build(|cx| {
        let (mut carousel, mut cards) = (NodeId::default(), Vec::new());
        cx.screen(|cx| {
            carousel = cx
                .scroll_view(ScrollAxis::Horizontal, |cx| {
                    for _ in 0..5 {
                        cards.push(cx.view(|_| {}).width(150.0).height(80.0).id());
                    }
                })
                .padding_all(10.0)
                .id();
        });
        (carousel, cards)
    });
    let mut layout = LayoutEngine::new();
    layout.compute(&mut rt, &mut MockTextMeasurer::new());

    let content = layout.content_size(carousel).unwrap().width;
    assert_eq!(content, 5.0 * 150.0 + 20.0);
    let xs: Vec<f32> = cards.iter().map(|&id| layout.frame(id).unwrap().x).collect();
    // The first card is rightmost, and the last starts just inside the content's left padding.
    assert_eq!(xs, [610.0, 460.0, 310.0, 160.0, 10.0]);
}

#[test]
fn rtl_carousel_keeps_trailing_margins_and_centered_overflow() {
    let run = |margin: f32, justify: scion_core::Justify| {
        let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Rtl));
        let (carousel, cards) = rt.build(|cx| {
            let (mut carousel, mut cards) = (NodeId::default(), Vec::new());
            cx.screen(|cx| {
                carousel = cx
                    .scroll_view(ScrollAxis::Horizontal, |cx| {
                        for _ in 0..4 {
                            let card = cx.view(|_| {}).width(200.0).height(80.0);
                            cards.push(card.margin_end(margin).id());
                        }
                    })
                    .justify_content(justify)
                    .id();
            });
            (carousel, cards)
        });
        let mut layout = LayoutEngine::new();
        layout.compute(&mut rt, &mut MockTextMeasurer::new());
        let xs: Vec<f32> = cards.iter().map(|&id| layout.frame(id).unwrap().x).collect();
        (layout.content_size(carousel).unwrap().width, xs)
    };
    let (width, xs) = run(16.0, scion_core::Justify::Start);
    assert_eq!((width, xs[3]), (4.0 * 216.0, 16.0));
    let (width, xs) = run(0.0, scion_core::Justify::Center);
    assert_eq!(xs[3], 0.0);
    assert!(width >= xs[0] + 200.0, "{width} {xs:?}");
}

#[test]
fn switching_direction_relays_out_the_same_tree() {
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Ltr));
    let first = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| {
            cx.hstack(|cx| {
                id = cx.view(|_| {}).width(50.0).height(20.0).id();
                cx.view(|_| {}).width(50.0).height(20.0);
            });
        });
        id
    });
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    layout.compute(&mut rt, &mut measurer);
    assert_eq!(layout.frame(first).unwrap().x, 0.0);
    rt.set_viewport(viewport(LayoutDirection::Rtl));
    layout.compute(&mut rt, &mut measurer);
    assert_eq!(layout.frame(first).unwrap().x, 350.0);
}

// ---- Rich text input ----

#[test]
fn rich_text_input_shows_its_minimum_lines_then_grows() {
    let height = |text: &str, lines: u16, font_scale: f32| {
        let mut rt = Runtime::with_viewport(Viewport {
            font_scale,
            ..viewport(LayoutDirection::Ltr)
        });
        let binding: Signal<String> = rt.create_signal(text.to_string());
        let editor = rt.build(|cx| {
            let mut id = NodeId::default();
            cx.screen(|cx| {
                id = cx.rich_text_input(binding).min_lines(lines).font_size(16.0).id();
            });
            id
        });
        let mut layout = LayoutEngine::new();
        layout.compute(&mut rt, &mut MockTextMeasurer::new());
        layout.frame(editor).unwrap().height
    };
    // 20pt lines, plus 8pt above and below.
    assert_eq!(height("", 3, 1.0), 76.0);
    assert_eq!(height("one\ntwo", 3, 1.0), 76.0);
    assert_eq!(height("1\n2\n3\n4\n5", 3, 1.0), 116.0);
    assert_eq!(height("", 3, 2.0), 136.0);
    // 384pt of text width holds 40 characters of 9.6pt.
    assert_eq!(height(&"x".repeat(41), 1, 1.0), 56.0);
}

#[test]
fn a_fluid_font_change_remeasures() {
    use scion_core::FluidValue;
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Ltr));
    let big = rt.create_signal(false);
    let label = rt.build(|cx| {
        let mut id = NodeId::default();
        cx.screen(|cx| {
            id = cx
                .text("Fluid")
                .reactive(move |p| {
                    let size = if big.get() { 32.0 } else { 16.0 };
                    p.set_fluid_font_size(Some(FluidValue::new(size, 0.0, size)));
                })
                .id();
        });
        id
    });
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let _ = rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut measurer);
    let small = layout.frame(label).unwrap().height;
    big.set(true);
    let _ = rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut measurer);
    assert_eq!(layout.frame(label).unwrap().height, small * 2.0);
}

/// Text is measured inside its padding; without this the mounter would draw it from the corner.
#[test]
fn a_texts_padding_reaches_the_mounter_resolved_and_once() {
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Rtl));
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::default();
    let mut padded = None;
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.vstack(|cx| {
                padded = Some(cx.text("Paid").padding_all(3.0).padding_start(9.0).id());
                cx.text("plain");
            });
        });
    });
    let mut insets = |rt: &mut Runtime| -> Vec<MutationOp> {
        let ops = engine.compute(rt, &mut measurer);
        ops.into_iter().filter(|op| matches!(op, MutationOp::SetTextInsets { .. })).collect()
    };
    let id = padded.expect("a text");
    let want = Insets { top: 3.0, bottom: 3.0, left: 3.0, right: 9.0 };
    assert_eq!(insets(&mut rt), [MutationOp::SetTextInsets { id, insets: want }]);
    assert!(insets(&mut rt).is_empty());
}

/// Android turns points into pixels when it applies an op, so a foldable's second screen needs them all.
#[test]
fn a_new_density_sends_unchanged_frames_again() {
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Ltr));
    let mut engine = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.text("Paid").padding_all(4.0);
        });
    });
    let first = engine.compute(&mut rt, &mut measurer);
    assert!(engine.compute(&mut rt, &mut measurer).is_empty());
    let denser = Viewport { scale_factor: rt.viewport().scale_factor * 2.0, ..rt.viewport() };
    rt.set_viewport(denser);
    assert_eq!(engine.compute(&mut rt, &mut measurer), first);
    assert!(engine.compute(&mut rt, &mut measurer).is_empty());
}

/// A platform measures in whole pixels: a width taken at the old density can wrap the text at the new.
#[test]
fn a_new_density_measures_text_again() {
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Ltr));
    let mut engine = LayoutEngine::new();
    let mut measurer = CountingMeasurer::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.text("Paid");
        });
    });
    engine.compute(&mut rt, &mut measurer);
    let before = measurer.calls;
    let denser = Viewport { scale_factor: 3.0, ..rt.viewport() };
    rt.set_viewport(denser);
    engine.compute(&mut rt, &mut measurer);
    assert!(measurer.calls > before);
}

// ---- Build size ----

/// taffy's algorithms are compiled again for each type of closure they get. With the measurer's type in
/// it, every program had a copy per measurer, and those were half of all debug information.
#[test]
#[cfg(all(unix, debug_assertions))]
fn all_measurers_share_one_copy_of_the_layout_algorithms() {
    let program = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    // Put together here, or this test would find its own text.
    let method = ["compute_layout", "with_measure"].join("_");
    let program = String::from_utf8_lossy(&program);
    let symbols = program.split('\0').filter(|name| name.starts_with('_') && name.contains(&method));
    assert_eq!(symbols.collect::<std::collections::HashSet<_>>().len(), 1);
}

// ---- Hidden subtrees ----

/// The ops of one flush and layout pass.
fn frame(rt: &mut Runtime, engine: &mut LayoutEngine) -> Vec<MutationOp> {
    let mut ops = rt.flush_mutations();
    ops.extend(engine.compute(rt, &mut MockTextMeasurer::new()));
    ops
}

#[test]
fn a_hidden_subtree_keeps_its_frames_and_its_scroll_size() {
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Ltr));
    let (shown, list) = rt.build(|cx| {
        let shown = cx.use_state(true);
        let mut list = NodeId::default();
        cx.screen(|cx| {
            cx.vstack(|cx| {
                list = cx
                    .scroll_view(ScrollAxis::Vertical, |cx| {
                        cx.view(|_| {}).height(3000.0);
                    })
                    .height(400.0)
                    .id();
            })
            .reactive(move |patch| patch.set_hidden(!shown.get()));
        });
        (shown, list)
    });
    let mut engine = LayoutEngine::new();
    frame(&mut rt, &mut engine);
    let (was, content) = (engine.frame(list).unwrap(), engine.content_size(list).unwrap());
    assert_eq!((was.height, content.height), (400.0, 3000.0));

    let geometry = |ops: &[MutationOp]| {
        ops.iter().filter(|op| matches!(op, MutationOp::SetFrame { .. } | MutationOp::SetContentSize { .. })).count()
    };
    for visible in [false, true] {
        shown.set(visible);
        let ops = frame(&mut rt, &mut engine);
        assert_eq!(geometry(&ops), 0, "a scroll view without a size loses its position: {ops:?}");
        assert_eq!(rt.get_node(list).unwrap().frame, Some(was));
        assert_eq!(engine.content_size(list), Some(content));
    }

    // What changed while it was hidden arrives when it is shown.
    shown.set(false);
    frame(&mut rt, &mut engine);
    rt.set_viewport(Viewport { width: 800.0, ..rt.viewport() });
    frame(&mut rt, &mut engine);
    assert_eq!(engine.frame(list).unwrap().width, 400.0);
    shown.set(true);
    frame(&mut rt, &mut engine);
    assert_eq!(engine.frame(list).unwrap().width, 800.0);
}

#[test]
fn content_that_was_never_shown_is_laid_out_when_it_is() {
    let mut rt = Runtime::with_viewport(viewport(LayoutDirection::Ltr));
    let (shown, title) = rt.build(|cx| {
        let shown = cx.use_state(false);
        let mut title = NodeId::default();
        cx.screen(|cx| {
            cx.vstack(|cx| title = cx.text("Later").id()).reactive(move |patch| patch.set_hidden(!shown.get()));
        });
        (shown, title)
    });
    let mut engine = LayoutEngine::new();
    let ops = frame(&mut rt, &mut engine);
    let framed = |ops: &[MutationOp]| ops.iter().any(|op| matches!(op, MutationOp::SetFrame { id, .. } if *id == title));
    assert!(!framed(&ops) && engine.frame(title).is_none());
    shown.set(true);
    let ops = frame(&mut rt, &mut engine);
    assert!(framed(&ops));
}

// ---- Screens above a bar ----

#[test]
fn a_screen_above_a_bar_leaves_the_bottom_edge_and_the_keyboard_to_it() {
    let mut rt = Runtime::with_viewport(Viewport {
        safe_insets: Insets { top: 50.0, bottom: 34.0, left: 0.0, right: 0.0 },
        ..viewport(LayoutDirection::Ltr)
    });
    let mut bodies = Vec::new();
    rt.build(|cx| {
        cx.vstack(|cx| {
            for tag in [ABOVE_BAR_TAG, "plain"] {
                cx.view(|cx| {
                    let mut inner = (NodeId::default(), NodeId::default());
                    cx.screen(|cx| {
                        inner.0 = cx.view(|_| {}).flex_grow(1.0).id();
                        inner.1 = cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).id();
                    })
                    .avoid_keyboard(KeyboardBehavior::PadBottom);
                    bodies.push(inner);
                })
                .tag(tag)
                .width(Dimension::Percent(100.0))
                .height(400.0);
            }
        });
    });
    let mut engine = LayoutEngine::new();
    let heights = |rt: &mut Runtime, engine: &mut LayoutEngine| {
        frame(rt, engine);
        bodies.iter().map(|(body, spacer)| [engine.frame(*body).unwrap().height, engine.frame(*spacer).unwrap().height]).collect::<Vec<_>>()
    };
    assert_eq!(heights(&mut rt, &mut engine), [[350.0, 0.0], [282.0, 34.0]]);
    rt.set_viewport(Viewport { keyboard_height: 300.0, ..rt.viewport() });
    assert_eq!(heights(&mut rt, &mut engine)[0], [350.0, 0.0]);
    assert_eq!(heights(&mut rt, &mut engine)[1][0], 16.0);
}
