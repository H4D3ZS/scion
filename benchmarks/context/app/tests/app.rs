//! Behaviour tests: the app runs headless, and events go to nodes by `tag`.

use shop::build_app;
use scion::prelude::*;

fn settle(rt: &mut Runtime) {
    rt.flush_mutations();
    LayoutEngine::new().compute(rt, &mut MockTextMeasurer::new());
}

fn tap(rt: &mut Runtime, tag: &str) {
    let node = rt.nodes().find(|(_, node)| node.tag.as_deref() == Some(tag)).map(|(id, _)| id);
    assert!(node.is_some_and(|id| rt.tap(id)), "no tappable node tagged `{tag}`");
    settle(rt);
}

fn shows(rt: &Runtime, text: &str) -> bool {
    rt.nodes().any(|(_, node)| node.text.as_deref() == Some(text))
}

#[test]
fn the_home_counter_counts() {
    let mut rt = Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() });
    // Nobody is in before they have signed in.
    feature_account::keep_session(&Redacted::new("token".to_string())).expect("a mock on this host");
    build_app(&mut rt);
    settle(&mut rt);
    assert!(shows(&rt, "Taps: 0"));
    tap(&mut rt, "increment");
    assert!(shows(&rt, "Taps: 1"));
}
