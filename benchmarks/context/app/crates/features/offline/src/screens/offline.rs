use feature_orders::{Order, order_row};
use scion::prelude::*;

const KEY: &str = "orders.v1";

/// Fetches the orders and keeps them for the next time without a network.
pub async fn fetch_orders(api: net::Client) -> Result<Vec<Order>, Failure> {
    let orders: Vec<Order> = api.json(api.get("/orders")).await?;
    if let Err(why) = storage::kv().set(KEY, &orders) {
        eprintln!("orders not saved: {why}");
    }
    Ok(orders)
}

/// The orders in every state. `fetch` is what a retry runs again.
pub fn offline_screen<'a, F, Fut>(cx: &'a mut UiContext<'_>, theme: Theme, fetch: F) -> NodeBuilder<'a>
where
    F: Fn() -> Fut + Clone + 'static,
    Fut: Future<Output = Result<Vec<Order>, Failure>> + 'static,
{
    let orders = cx.use_query::<Vec<Order>>();
    if let Ok(Some(saved)) = storage::kv().get::<Vec<Order>>(KEY) {
        orders.resolve(saved);
    }
    let first = fetch.clone();
    orders.load(cx, first);
    let list = cx.use_derived(move || orders.state().value().cloned().unwrap_or_default());
    cx.vstack(move |cx| {
        app_bar(cx, "Orders", theme);
        cx.vstack(move |cx| {
            for _ in 0..3 {
                skeleton(cx, Dimension::Percent(100.0), 56.0, theme);
            }
        })
        .test_id("loading")
        .gap(theme.s)
        .reactive(move |patch| patch.set_hidden(!matches!(orders.state(), QueryState::Idle | QueryState::Loading)));
        cx.vstack(move |cx| {
            empty_state(cx, "bag", "No orders yet", "What you buy is listed here.", theme, |_| {});
        })
        .test_id("empty")
        .reactive(move |patch| patch.set_hidden(!matches!(orders.state(), QueryState::Ready(list) if list.is_empty())));
        cx.vstack(move |cx| {
            empty_state(cx, "wifi.slash", "Orders did not load", "Check the connection and try again.", theme, move |cx| {
                let fetch = fetch.clone();
                button(cx, "Try again", ButtonVariant::Primary, theme)
                    .test_id("retry")
                    .on_tap(move || orders.reload(fetch.clone()));
            });
        })
        .test_id("error")
        .reactive(move |patch| patch.set_hidden(!matches!(orders.state(), QueryState::Error(_))));
        VirtualList::builder(move || list.with(Vec::len), 64.0).build(cx, move |cx, index| {
            order_row(cx, move || list.with(|all| all.get(index.get()).cloned()), theme);
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
