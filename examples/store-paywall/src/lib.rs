//! `store-paywall`: a subscription, a purchase for good and coins, over the App Store and Google Play.
//!
//! [`shop_screen`] is what an app needs. The rest shows the paywall in each of its states over the fake store, so that
//! `scion verify --dir examples/store-paywall --all-screens` can open them. A release has none of them, and no fake store.

#![deny(unsafe_code)]
#![warn(missing_docs)]

use scion::prelude::*;
use scion_plugin_store::{Catalog, Paywall, Setup, Store, paywall};

#[cfg(debug_assertions)]
mod drive;
mod routes;
#[cfg(debug_assertions)]
pub mod states;

pub use routes::Route;

/// What is sold: `[store.products]` of `scion.toml`.
///
/// # Panics
/// When a line of it means nothing. `scion check` says so before, with the line, and a test here does too.
#[must_use]
pub fn catalog() -> Catalog {
    match Catalog::read(include_str!("../scion.toml")) {
        Ok(catalog) => catalog,
        Err(why) => panic!("{why}"),
    }
}

/// Has the native half of the store checked when the app starts.
pub fn on_launch() {
    scion_plugin_store::declare();
}

/// The app's root.
pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        #[cfg(debug_assertions)]
        {
            let store = build(cx, drive::with_book(setup()));
            drive::run(cx, &store);
        }
        #[cfg(not(debug_assertions))]
        let _ = build(cx, setup());
    });
}

/// The store of the platform. On a desktop there is none, so a debug build plays with the fake one there.
fn setup() -> Setup {
    #[cfg(all(debug_assertions, not(any(target_os = "ios", target_os = "android"))))]
    let setup = states::playing();
    #[cfg(not(all(debug_assertions, not(any(target_os = "ios", target_os = "android")))))]
    let setup = Setup::default();
    setup
}

/// Builds the app over a store, and hands it back for a test.
pub fn build(cx: &mut UiContext<'_>, setup: Setup) -> Store {
    // Before any screen: a purchase of yesterday arrives when the app opens, not when a paywall does.
    let store = Store::open_with(cx, catalog(), setup);
    let router = Router::create(cx, Route::Shop);
    let kept = store.clone();
    RouterHost::new(router).mount(cx, move |cx, route: &Route| match route {
        Route::Shop => shop_screen(cx, &store),
        #[cfg(debug_assertions)]
        Route::State(state) => state.screen(cx),
    });
    kept
}

/// What is open, the paywall for it, and the coins.
fn shop_screen(cx: &mut UiContext<'_>, store: &Store) {
    let theme = Preset::Shadcn.resolve(cx);
    let store = store.clone();
    PageScaffold::new(theme).mount(cx, move |cx| {
        app_bar(cx, "Paywall", theme);
        Paywall::new("pro", theme)
            .title("Everything in Pro")
            .feature("Unlimited projects")
            .feature("Works on all your devices")
            .link("Terms of use", || {})
            .link("Privacy policy", || {})
            .mount(cx, &store);
        let coins = store.clone();
        cx.reactive_text(move || format!("You have {} coins", coins.balance("coins"))).text_style(TextStyle::title(theme)).test_id("coins");
        paywall(cx, &store, "coins", theme);
    });
}

scion::android_entry!(build_app, launch = on_launch);
