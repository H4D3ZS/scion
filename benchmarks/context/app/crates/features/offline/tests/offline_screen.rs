//! Every state of the list, and the retry.

use std::cell::Cell;
use std::rc::Rc;

use feature_offline::offline_screen;
use feature_orders::Order;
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

fn hidden(rt: &Runtime, test_id: &str) -> bool {
    rt.get_node(find(rt, test_id)).is_some_and(|node| node.visibility.hidden)
}

#[test]
fn an_error_offers_a_retry_that_loads() {
    let mut rt = Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() });
    let theme = Theme::for_mode(false);
    let tries = Rc::new(Cell::new(0));
    rt.build(move |cx| {
        cx.screen(move |cx| {
            offline_screen(cx, theme, move || {
                tries.set(tries.get() + 1);
                let works = tries.get() > 1;
                async move {
                    if works { Ok(vec![Order { id: 7, title: "Mug".into(), total_cents: 950 }]) } else { Err(Failure::Failed("no network".into())) }
                }
            });
        });
    });
    settle(&mut rt);
    assert!(!hidden(&rt, "error"));
    let retry = find(&rt, "retry");
    assert!(rt.tap(retry));
    settle(&mut rt);
    assert!(hidden(&rt, "error"));
    assert!(rt.nodes().any(|(_, node)| node.text.as_deref() == Some("Mug")));
}
