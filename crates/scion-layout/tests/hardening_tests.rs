//! Glyph-run caching, right-to-left mirroring, and multi-line input sizing.

use scion_core::{
    Align, Insets, LayoutDirection, NodeId, Runtime, ScrollAxis, Signal, UiContext, Viewport,
};
use scion_layout::{GlyphRunCache, LayoutEngine, MockTextMeasurer, TextMeasurer};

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
