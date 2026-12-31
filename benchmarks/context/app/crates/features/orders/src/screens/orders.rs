use scion::prelude::*;

/// One order; money in integer cents.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Order {
    /// Its number.
    pub id: u32,
    /// What is in it.
    pub title: String,
    /// Its total.
    pub total_cents: i64,
}

/// `1234` as `$12.34`.
#[must_use]
pub fn price(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// The list of orders. A tap hands the order's number to `on_open`.
pub fn orders_screen<'a>(
    cx: &'a mut UiContext<'_>,
    orders: Signal<Vec<Order>>,
    theme: Theme,
    on_open: impl Fn(u32) + Clone + 'static,
) -> NodeBuilder<'a> {
    cx.vstack(move |cx| {
        app_bar(cx, "Orders", theme);
        VirtualList::builder(move || orders.with(Vec::len), 64.0).build(cx, move |cx, index| {
            let order = move || orders.with(|list| list.get(index.get()).cloned());
            let on_open = on_open.clone();
            order_row(cx, order, theme).on_tap(move || {
                if let Some(order) = order() {
                    on_open(order.id);
                }
            });
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

/// A title that gives way and a price that never does.
pub fn order_row<'a>(cx: &'a mut UiContext<'_>, order: impl Fn() -> Option<Order> + Copy + 'static, theme: Theme) -> NodeBuilder<'a> {
    cx.hstack(move |cx| {
        cx.reactive_text(move || order().map(|o| o.title).unwrap_or_default())
            .text_style(TextStyle::body(theme))
            .max_lines(1)
            .flex_grow(1.0)
            .flex_shrink(1.0)
            .min_width(0.0);
        cx.reactive_text(move || order().map(|o| price(o.total_cents)).unwrap_or_default())
            .test_id("price")
            .text_style(TextStyle::body(theme).tabular())
            .flex_shrink(0.0);
    })
    .gap(theme.s)
    .align_items(Align::Center)
    .min_height(theme.min_hit)
    .width(Dimension::Percent(100.0))
    .reactive(move |patch| patch.set_a11y_label(order().map(|o| format!("{}, {}", o.title, price(o.total_cents))).unwrap_or_default()))
}

/// One order, with a way back.
pub fn order_screen<'a>(cx: &'a mut UiContext<'_>, order: &Order, theme: Theme, on_back: impl Fn() + 'static) -> NodeBuilder<'a> {
    let order = order.clone();
    cx.vstack(move |cx| {
        app_bar_with_back(cx, format!("Order {}", order.id), theme, on_back);
        cx.text(order.title).text_style(TextStyle::title(theme));
        cx.text(price(order.total_cents)).text_style(TextStyle::body(theme));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
