//! Behaviour of the __TITLE__ screen, headless. `tests/app.rs` of the app shows how to tap.

use __FEATURE_LIB__::__SCREEN___screen;
use scion::prelude::*;

#[test]
fn it_shows_its_title() {
    let mut rt = Runtime::with_viewport(Viewport {
        width: 375.0,
        height: 812.0,
        ..Viewport::default()
    });
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            __SCREEN___screen(cx, theme);
        });
    });
    rt.flush_mutations();
    LayoutEngine::new().compute(&mut rt, &mut MockTextMeasurer::new());
    assert!(
        rt.nodes()
            .any(|(_, node)| node.text.as_deref() == Some("__TITLE__"))
    );
}
