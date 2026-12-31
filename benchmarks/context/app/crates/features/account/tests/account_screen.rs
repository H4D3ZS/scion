//! A sign in keeps the token, and only then lets anybody in.

use feature_account::{end_session, sign_in_screen, signed_in};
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
fn the_token_is_kept_and_opens_the_app() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    end_session().expect("a mock on this host");
    assert!(!signed_in());
    rt.build(move |cx| {
        cx.screen(move |cx| {
            let ask = |_: String, _: String| async { Ok(Redacted::new("token".to_string())) };
            sign_in_screen(cx, theme, ask, || {});
        });
    });
    settle(&mut rt);
    for (field, text) in [("email", "ada@example.com"), ("password", "secret")] {
        let id = find(&rt, field);
        assert!(rt.enter_text(id, text), "{field}");
    }
    settle(&mut rt);
    tap(&mut rt, "sign-in");
    assert!(signed_in());
}
