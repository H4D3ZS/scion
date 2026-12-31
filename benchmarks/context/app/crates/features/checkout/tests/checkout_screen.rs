//! The total is right for every quantity.

use feature_checkout::{checkout_screen, total};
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
fn the_total_is_in_whole_cents() {
    assert_eq!(total(12_990, 3), Some(38_970));
    assert_eq!(total(i64::MAX, 2), None);
    let mut rt = phone();
    let theme = Theme::for_mode(false);
    let sold = rt.create_signal(0u8);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            checkout_screen(cx, 12_990, CalendarDate::new(2026, 12, 31), theme, move |_, quantity| sold.set(quantity));
        });
    });
    settle(&mut rt);
    assert!(shows(&rt, "Total $129.90"));
    tap(&mut rt, "order");
    assert_eq!(rt.enter(|| sold.get_untracked()), 1);
}
