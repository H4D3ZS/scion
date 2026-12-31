//! Asks, deletes, and takes it back.

use feature_wishlist::wishlist_screen;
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
fn a_deleted_item_can_come_back() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            wishlist_screen(cx, theme);
        });
    });
    settle(&mut rt);
    let press = |rt: &mut Runtime, text: &str| {
        let mut at = rt.nodes().filter(|(_, node)| node.text.as_deref() == Some(text)).map(|(id, _)| id).last();
        while let Some(id) = at {
            if rt.tap(id) {
                break;
            }
            at = rt.get_node(id).and_then(|node| node.parent);
        }
        settle(rt);
    };
    let count = |rt: &Runtime| ["Sneakers", "Mug", "Lamp"].iter().filter(|name| shows(rt, name)).count();
    press(&mut rt, "Delete");
    assert_eq!(count(&rt), 3, "it asks first");
    press(&mut rt, "Delete it");
    let _ = (find, tap);
    assert_eq!(count(&rt), 2);
    press(&mut rt, "Undo");
    assert_eq!(count(&rt), 3);
}
