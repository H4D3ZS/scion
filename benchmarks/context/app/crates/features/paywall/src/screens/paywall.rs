use scion::prelude::*;
use scion_plugin_store::{Paywall, Store};

/// Sells `pro`: a monthly and a yearly subscription, and restore.
pub fn paywall_screen<'a>(cx: &'a mut UiContext<'_>, store: &Store, theme: Theme) -> NodeBuilder<'a> {
    let store = store.clone();
    cx.vstack(move |cx| {
        app_bar(cx, "Shop Pro", theme);
        Paywall::new("pro", theme)
            .title("Free delivery on every order")
            .link("Terms", || open("https://example.com/terms"))
            .link("Privacy", || open("https://example.com/privacy"))
            .mount(cx, &store);
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

/// Opens a page of the shop. Where no browser opens there is nothing to do about it.
fn open(url: &str) {
    if let Err(why) = scion::sdk::browser::open(url, scion::sdk::browser::BrowserOptions::default()) {
        eprintln!("{url} did not open: {why}");
    }
}
