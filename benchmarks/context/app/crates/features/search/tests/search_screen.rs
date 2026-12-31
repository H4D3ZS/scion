//! The filter waits 300 ms, and says when nothing is found.

use feature_search::search_screen;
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
fn it_filters_after_the_last_key() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            search_screen(cx, &["Sneakers", "Mug"], theme);
        });
    });
    settle(&mut rt);
    let field = find(&rt, "search");
    assert!(rt.enter_text(field, "zzz"));
    settle(&mut rt);
    let nothing = find(&rt, "nothing");
    assert!(rt.get_node(nothing).is_some_and(|node| node.visibility.hidden));
    rt.advance_clock(300);
    settle(&mut rt);
    assert!(rt.get_node(nothing).is_some_and(|node| !node.visibility.hidden));
    assert!(!shows(&rt, "nothing at all"));
    let _ = tap;
}
