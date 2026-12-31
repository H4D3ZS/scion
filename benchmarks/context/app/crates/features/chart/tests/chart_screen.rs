//! A bar for each month.

use feature_chart::chart_screen;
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
fn every_month_has_its_label() {
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            chart_screen(cx, &[("Nov", 210_000), ("Dec", 260_000)], theme);
        });
    });
    settle(&mut rt);
    assert!(shows(&rt, "Nov") && shows(&rt, "Dec"));
}
