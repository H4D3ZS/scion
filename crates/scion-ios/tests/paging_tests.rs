//! Where a paged scroller comes to rest.

use scion_core::{Dimension, LayoutDirection, NodeId, Runtime, ScrollAxis, Viewport};
use scion_ios::EventQueue;
use scion_ios::common::flush_frame_cycle;
use scion_ios::paging::{rest, stops};
use scion_layout::{LayoutEngine, MockTextMeasurer};

/// Three cards `width` wide, `gap` apart, in a scroller of 360 points with `side` at both ends.
fn cards(width: f32, gap: f32, side: f32, direction: LayoutDirection) -> Vec<f32> {
    let mut rt = Runtime::with_viewport(Viewport { width: 360.0, height: 800.0, direction, ..Viewport::default() });
    let mut id = NodeId::default();
    rt.build(|cx| {
        cx.screen(|cx| {
            id = cx
                .scroll_view(ScrollAxis::Horizontal, |cx| {
                    for _ in 0..3 {
                        cx.view(|_| {}).width(width).height(100.0).flex_shrink(0.0);
                    }
                })
                .tag("scion:paged")
                .gap(gap)
                .padding(scion_core::Insets::symmetric(0.0, side))
                .width(Dimension::Percent(100.0))
                .height(100.0)
                .id();
        })
        .ignore_safe_area();
    });
    let (mut layout, mut measurer, mut events) = (LayoutEngine::new(), MockTextMeasurer::new(), EventQueue::new());
    flush_frame_cycle(&mut rt, &mut layout, &mut measurer, &mut events);
    stops(&rt, id)
}

/// It turned by the width of the window: after one swipe the second card was cut at both sides.
#[test]
fn a_carousel_stops_at_its_cards_and_not_at_the_width_of_the_window() {
    assert_eq!(cards(300.0, 12.0, 20.0, LayoutDirection::Ltr), [0.0, 312.0, 604.0], "the last one ends where the row ends");
    assert!(cards(360.0, 0.0, 0.0, LayoutDirection::Ltr).is_empty(), "those are UIKit's own pages");
    assert_eq!(cards(360.0, 12.0, 0.0, LayoutDirection::Ltr), [0.0, 372.0, 744.0]);
}

#[test]
fn from_right_to_left_the_first_card_is_the_last_stop() {
    assert_eq!(cards(300.0, 12.0, 20.0, LayoutDirection::Rtl), [0.0, 292.0, 604.0]);
}

#[test]
fn one_swipe_turns_one_card() {
    let stops = [0.0, 312.0, 604.0];
    assert_eq!(rest(&stops, 0.0, 40.0, 1.4), 312.0);
    assert_eq!(rest(&stops, 0.0, 330.0, 3.0), 312.0, "however far it was flung");
    assert_eq!(rest(&stops, 312.0, 250.0, -0.9), 0.0);
    assert_eq!(rest(&stops, 604.0, 620.0, 1.0), 604.0, "there is no further");
    assert_eq!((rest(&stops, 0.0, 170.0, 0.0), rest(&stops, 0.0, 120.0, 0.1)), (312.0, 0.0), "let go still, the nearest");
}
