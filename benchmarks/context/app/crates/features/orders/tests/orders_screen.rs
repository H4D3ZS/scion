//! The list opens an order, and a price is never cut.

use feature_orders::{Order, order_row, orders_screen};
use scion::prelude::*;

fn sample() -> Vec<Order> {
    vec![
        Order { id: 1, title: "Two pairs of sneakers and a very long description of both".into(), total_cents: 129_900 },
        Order { id: 2, title: "Mug".into(), total_cents: 950 },
    ]
}

fn settle(rt: &mut Runtime) {
    rt.flush_mutations();
    LayoutEngine::new().compute(rt, &mut MockTextMeasurer::new());
}

fn with_text(rt: &Runtime, text: &str) -> NodeId {
    rt.nodes().find(|(_, node)| node.text.as_deref() == Some(text)).map(|(id, _)| id).unwrap_or_else(|| panic!("no `{text}`"))
}

#[test]
fn a_tap_opens_the_order() {
    let mut rt = Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() });
    let theme = Theme::for_mode(false);
    let opened = rt.create_signal(None::<u32>);
    let orders = rt.create_signal(sample());
    rt.build(move |cx| {
        cx.screen(move |cx| {
            orders_screen(cx, orders, theme, move |id| opened.set(Some(id)));
        });
    });
    settle(&mut rt);
    let mut at = Some(with_text(&rt, "Mug"));
    while let Some(id) = at {
        if rt.tap(id) {
            break;
        }
        at = rt.get_node(id).and_then(|node| node.parent);
    }
    settle(&mut rt);
    assert_eq!(rt.enter(|| opened.get_untracked()), Some(2));
}

#[test]
fn the_price_is_whole_on_a_small_phone_with_large_type() {
    let mut rt = Runtime::with_viewport(Viewport { width: 320.0, height: 568.0, font_scale: 2.0, ..Viewport::default() });
    let theme = Theme::for_mode(false);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            order_row(cx, || sample().into_iter().next(), theme);
        });
    });
    settle(&mut rt);
    let price = rt.get_node(with_text(&rt, "$1299.00")).and_then(|node| node.frame).expect("laid out");
    assert!(price.x + price.width <= 320.0, "{price:?}");
    assert!(price.width >= 100.0, "{price:?}");
}
