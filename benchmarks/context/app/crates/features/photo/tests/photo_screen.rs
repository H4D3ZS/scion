//! A refusal is said, and a cancelled choice is not an error.

use feature_photo::{Picked, photo_screen, picked};
use scion::sdk::SdkError;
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
fn every_answer_of_the_picker_has_its_words() {
    assert_eq!(picked(Err(SdkError::Denied("no".into()))), Picked::Denied);
    assert_eq!(picked(Err(SdkError::Cancelled)), Picked::Nothing);
    assert_eq!(picked(Ok(Vec::new())), Picked::Nothing);
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            photo_screen(cx, theme);
        });
    });
    settle(&mut rt);
    tap(&mut rt, "choose");
    // This host has no picker, and says so from the callback.
    rt.drain_inbox();
    settle(&mut rt);
    let note = rt.get_node(find(&rt, "note")).and_then(|node| node.text.clone()).unwrap_or_default();
    assert!(note.starts_with("The photo could not be used"), "{note:?}");
}
