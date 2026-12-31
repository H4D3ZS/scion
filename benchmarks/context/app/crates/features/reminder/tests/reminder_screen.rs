//! It says what came of the question.

use feature_reminder::reminder_screen;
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

fn phone() -> Runtime {
    Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() })
}


#[test]
fn where_nothing_can_remind_the_screen_says_so() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            reminder_screen(cx, 42, 1_800_000_000_000, theme);
        });
    });
    settle(&mut rt);
    tap(&mut rt, "remind");
    let note = rt.get_node(find(&rt, "note")).and_then(|node| node.text.clone()).unwrap_or_default();
    assert!(note.starts_with("No reminder: "), "{note:?}");
}
