//! One after the other on a phone, side by side on a tablet.

use feature_catalog::catalog_screen;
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
fn a_tablet_shows_both() {
    for (width, both) in [(375.0, false), (1024.0, true)] {
        let mut rt = Runtime::with_viewport(Viewport { width, height: 900.0, ..Viewport::default() });
        let theme = Theme::for_mode(false);
        rt.build(move |cx| {
            cx.screen(move |cx| {
                catalog_screen(cx, &[("Mug", "Holds a pint.")], theme);
            });
        });
        settle(&mut rt);
        tap(&mut rt, "product-0");
        assert!(shows(&rt, "Holds a pint."));
        let list = find(&rt, "list");
        assert_eq!(rt.get_node(list).is_some_and(|node| !node.visibility.hidden), both);
    }
    let _ = phone;
}
