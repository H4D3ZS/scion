//! What was chosen is there after a restart.

use feature_settings::{Settings, settings_screen};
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

fn phone() -> Runtime {
    Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() })
}


#[test]
fn a_choice_survives_a_restart() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    let before = Settings::load().notifications;
    rt.build(move |cx| {
        cx.screen(move |cx| {
            settings_screen(cx, theme);
        });
    });
    settle(&mut rt);
    let mut at = Some(find(&rt, "notifications"));
    let toggled = rt.nodes().filter(|(_, node)| node.kind == WidgetKind::Switch).map(|(id, _)| id).next();
    if let Some(id) = toggled {
        at = Some(id);
    }
    assert!(at.is_some_and(|id| rt.tap(id)));
    settle(&mut rt);
    assert_eq!(Settings::load().notifications, !before);
}
