//! A wrong form does not pass, a right one does.

use feature_signup::signup_screen;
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
fn only_a_valid_form_passes() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    let done = rt.create_signal(None::<String>);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            signup_screen(cx, theme, move |email| done.set(Some(email)));
        });
    });
    settle(&mut rt);
    tap(&mut rt, "submit");
    assert!(shows(&rt, "Enter your name"));
    for (field, text) in [("name", "Ada"), ("email", "ada@example.com"), ("password", "long enough")] {
        let id = find(&rt, field);
        assert!(rt.enter_text(id, text), "{field}");
    }
    settle(&mut rt);
    tap(&mut rt, "submit");
    assert_eq!(rt.enter(|| done.get_untracked()).as_deref(), Some("ada@example.com"));
}
