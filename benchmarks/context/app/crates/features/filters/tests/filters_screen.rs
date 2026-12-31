//! The sheet filters the list.

use feature_filters::filters_screen;
use scion::prelude::*;

fn settle(rt: &mut Runtime) {
    for _ in 0..3 {
        rt.flush_mutations();
    }
    LayoutEngine::new().compute(rt, &mut MockTextMeasurer::new());
}

fn find(rt: &Runtime, test_id: &str) -> NodeId {
    rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(test_id)).map(|(id, _)| id).unwrap_or_else(|| panic!("no `{test_id}`"))
}

fn tap(rt: &mut Runtime, test_id: &str) {
    let id = find(rt, test_id);
    assert!(rt.tap(id), "`{test_id}` takes no taps");
    settle(rt);
}

fn shows(rt: &Runtime, text: &str) -> bool {
    rt.nodes().any(|(_, node)| node.text.as_deref() == Some(text))
}

fn phone() -> Runtime {
    Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() })
}


#[test]
fn the_highest_price_leaves_the_dear_ones_out() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            filters_screen(cx, &[("Sneakers", "Shoes", 129), ("Mug", "Home", 9)], theme);
        });
    });
    settle(&mut rt);
    assert!(shows(&rt, "Sneakers, $129") && shows(&rt, "Mug, $9"));
    tap(&mut rt, "filter");
    let price = find(&rt, "price");
    assert!(rt.enter_text(price, "50"));
    settle(&mut rt);
    assert!(!shows(&rt, "Sneakers, $129") && shows(&rt, "Mug, $9"));
}
