//! The paywall opens with its title.

use feature_paywall::paywall_screen;
use scion_plugin_store::Store;
use scion::prelude::*;

fn settle(rt: &mut Runtime) {
    for _ in 0..3 {
        rt.flush_mutations();
    }
    LayoutEngine::new().compute(rt, &mut MockTextMeasurer::new());
}

fn shows(rt: &Runtime, text: &str) -> bool {
    rt.nodes().any(|(_, node)| node.text.as_deref() == Some(text))
}

fn phone() -> Runtime {
    Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() })
}


#[test]
fn it_shows_what_it_sells() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        let store = Store::selling(cx, include_str!("../../../../scion.toml"));
        cx.screen(move |cx| {
            paywall_screen(cx, &store, theme);
        });
    });
    settle(&mut rt);
    assert!(shows(&rt, "Free delivery on every order"));
}
