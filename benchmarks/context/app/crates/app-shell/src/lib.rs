//! The shell of `shop`: the routed screen host and its tabs, which compose the feature
//! crates' screens. `scion new feature <name>` adds a crate under `crates/features/` and a tab here.

#![deny(unsafe_code)]

use feature_orders::Order;
use scion::prelude::*;
use scion_plugin_store::Store;

/// Symbol and label of each tab, in the order of the bar.
const TABS: &[(&str, &str)] = &[
    ("house.fill", "Home"),
    ("square.grid.2x2.fill", "Explore"),
    ("person.fill", "Profile"),
    ("star.fill", "Wishlist"),
];

/// Who draws the tabs: the platform where it has a bar of its own, and Scion everywhere else.
/// `TabBarStyle::Docked` is Scion's on every platform, and `Floating` lets the page show through it.
const TAB_BAR: TabBarStyle = TabBarStyle::Native;

/// Routes of `shop`. Add detail or modal variants here and push them with
/// `Router::<AppRoute>::from_context(cx).push(...)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppRoute {
    /// Root screen of a tab (by its label in `TABS`).
    Tab(&'static str),
    /// The sign in screen, over everything until there is a session.
    SignIn,
    /// Sign up.
    SignUp,
    /// The orders, and one of them.
    Orders,
    /// One order.
    Order(u32),
    /// The orders from the server.
    Offline,
    /// The subscription.
    Paywall,
    /// The sales.
    Chart,
    /// The settings.
    Settings,
    /// Search.
    Search,
    /// Filters in a sheet.
    Filters,
    /// The profile picture.
    Photo,
    /// The reminder.
    Reminder,
    /// The checkout.
    Checkout,
    /// A card that opens.
    Expand,
    /// The products beside the details.
    Catalog,
    /// One product.
    Product(u32),
}

/// The routes without a number, by their ids.
const NAMED: [(&str, AppRoute); 14] = [
    ("sign-in", AppRoute::SignIn),
    ("sign-up", AppRoute::SignUp),
    ("orders", AppRoute::Orders),
    ("offline", AppRoute::Offline),
    ("paywall", AppRoute::Paywall),
    ("chart", AppRoute::Chart),
    ("settings", AppRoute::Settings),
    ("search", AppRoute::Search),
    ("filters", AppRoute::Filters),
    ("photo", AppRoute::Photo),
    ("reminder", AppRoute::Reminder),
    ("checkout", AppRoute::Checkout),
    ("expand", AppRoute::Expand),
    ("catalog", AppRoute::Catalog),
];

impl Route for AppRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Tab(label) => label.to_ascii_lowercase().replace(' ', "-"),
            Self::Order(id) => format!("order/{id}"),
            Self::Product(id) => format!("product/{id}"),
            other => NAMED.iter().find(|(_, route)| route == other).map(|(id, _)| (*id).to_string()).unwrap_or_default(),
        }
    }

    fn every_route() -> Vec<RouteFixture<Self>> {
        let mut all: Vec<RouteFixture<Self>> = TABS.iter().map(|(_, label)| Self::Tab(label).into()).collect();
        all.extend(NAMED.iter().map(|(id, route)| {
            let fixture = RouteFixture::new(route.clone());
            if *id == "sign-in" { fixture.signed_out() } else { fixture }
        }));
        all.push(Self::Order(1).into());
        all.push(RouteFixture::new(Self::Product(42)).deep_link("shop://product/42"));
        all
    }

    fn parse_deep_link(url: &str) -> Option<Self> {
        Self::from_route_id(url.strip_prefix("shop://")?)
    }

    fn from_route_id(id: &str) -> Option<Self> {
        if let Some(number) = id.strip_prefix("product/") {
            return number.parse().ok().map(Self::Product);
        }
        if let Some(number) = id.strip_prefix("order/") {
            return number.parse().ok().map(Self::Order);
        }
        if let Some((_, route)) = NAMED.iter().find(|(name, _)| *name == id) {
            return Some(route.clone());
        }
        TABS.iter()
            .find(|(_, label)| label.to_ascii_lowercase().replace(' ', "-") == id)
            .map(|(_, label)| Self::Tab(label))
    }
}

/// Constructs the root UI tree: `RouterHost` and its tabs around the feature screens.
pub fn build_app(rt: &mut Runtime) {
    rt.set_appearance(feature_settings::Settings::load().chosen());
    let theme = design_tokens::theme(rt.viewport().dark_mode);
    rt.build(move |cx| {
        let roots: Vec<AppRoute> = TABS.iter().map(|(_, label)| AppRoute::Tab(label)).collect();
        let router = Router::create_with_tabs(cx, roots);
        router.gate(feature_account::signed_in, AppRoute::SignIn);
        let store = Store::selling(cx, include_str!("../../../scion.toml"));
        let orders = cx.use_state(vec![Order { id: 1, title: "Sneakers".into(), total_cents: 12_990 }]);
        RouterHost::new(router)
            .tab_bar(TAB_BAR)
            .mount_with_tabs(cx, TABS, theme, move |cx, route| {
                let store = store.clone();
                PageScaffold::new(theme).mount(cx, move |cx| match route {
                    AppRoute::Tab("Home") => {
                        feature_home::home_screen(cx, theme);
                    }
                    AppRoute::Tab("Explore") => {
                        let filter_tab = cx.use_state(0usize);
                        let query = cx.use_state(String::new());
                        cx.vstack(move |cx| {
                            app_bar(cx, "Explore", theme);
                            SearchBar::new("Search items...", theme).show_cancel(false).mount_native(cx, query, || {});
                            SegmentedControl::new(&["All", "Featured", "New"], theme).mount_native(cx, "Filter", filter_tab);

                            ResponsiveGrid::with_min_width(150.0).gap(theme.m).mount_items(
                                cx,
                                &[("Starter Kit", "$0.00"), ("Pro Pack", "$29.00")],
                                |cx, _, (title, price)| {
                                    ProductCard::new(*title, *price, theme)
                                        .artwork_symbol("sparkles", theme.accent)
                                        .badge("SCION", theme.ink, theme.accent_ink)
                                        .mount(cx, || {}, |_| {}, |_| {});
                                },
                            );
                        })
                        .gap(theme.m)
                        .width(Dimension::Percent(100.0));
                    }
                    AppRoute::Tab("Profile") => {
                        let alerts_enabled = cx.use_state(true);
                        cx.vstack(move |cx| {
                            app_bar(cx, "Profile", theme);
                            card(cx, theme, move |cx| {
                                cx.hstack(move |cx| {
                                    avatar(cx, "S", 48.0, theme);
                                    cx.vstack(move |cx| {
                                        cx.text("Scion Developer").text_style(TextStyle::body(theme));
                                        cx.text("100% Safe Rust").text_style(TextStyle::caption(theme));
                                    })
                                    .gap(theme.xs)
                                    .flex_grow(1.0);
                                })
                                .align_items(Align::Center)
                                .gap(theme.m)
                                .width(Dimension::Percent(100.0));

                                divider(cx, theme);
                                toggle_switch(cx, "Push notifications", alerts_enabled, theme);
                            });
                            list_row(cx, "book.fill", "Documentation", theme).on_tap(|| {});
                        })
                        .gap(theme.m)
                        .width(Dimension::Percent(100.0));
                    }
                    // Wishlist: the `wishlist` feature crate.
                    AppRoute::Tab("Wishlist") => {
                        feature_wishlist::wishlist_screen(cx, theme);
                    }
                    AppRoute::SignIn => {
                        // A server answers here. This one takes everybody.
                        let ask = |_email: String, _password: String| async { Ok(Redacted::new("token".to_string())) };
                        feature_account::sign_in_screen(cx, theme, ask, move || router.refresh_gate());
                    }
                    AppRoute::SignUp => {
                        feature_signup::signup_screen(cx, theme, move |_email| router.pop());
                    }
                    AppRoute::Orders => {
                        feature_orders::orders_screen(cx, orders, theme, move |id| router.push(AppRoute::Order(id)));
                    }
                    AppRoute::Order(id) => {
                        if let Some(order) = orders.with_untracked(|all| all.iter().find(|o| o.id == *id).cloned()) {
                            feature_orders::order_screen(cx, &order, theme, move || router.pop());
                        }
                    }
                    AppRoute::Offline => {
                        let api = net::Client::new("https://api.example.com");
                        feature_offline::offline_screen(cx, theme, move || feature_offline::fetch_orders(api.clone()));
                    }
                    AppRoute::Paywall => {
                        feature_paywall::paywall_screen(cx, &store, theme);
                    }
                    AppRoute::Chart => {
                        let sales = [("Jul", 120_000), ("Aug", 98_000), ("Sep", 143_000), ("Oct", 151_000), ("Nov", 210_000), ("Dec", 260_000)];
                        feature_chart::chart_screen(cx, &sales, theme);
                    }
                    AppRoute::Settings => {
                        feature_settings::settings_screen(cx, theme);
                    }
                    AppRoute::Search => {
                        feature_search::search_screen(cx, &["Sneakers", "Mug", "Lamp"], theme);
                    }
                    AppRoute::Filters => {
                        feature_filters::filters_screen(cx, &[("Sneakers", "Shoes", 129), ("Mug", "Home", 9), ("Atlas", "Books", 45)], theme);
                    }
                    AppRoute::Photo => {
                        feature_photo::photo_screen(cx, theme);
                    }
                    AppRoute::Reminder => {
                        feature_reminder::reminder_screen(cx, 42, 1_800_000_000_000, theme);
                    }
                    AppRoute::Checkout => {
                        feature_checkout::checkout_screen(cx, 12_990, CalendarDate::new(2026, 12, 31), theme, |_, _| {});
                    }
                    AppRoute::Expand => {
                        feature_expand::expand_screen(cx, theme);
                    }
                    AppRoute::Catalog => {
                        feature_catalog::catalog_screen(cx, &[("Sneakers", "Light, and made to last."), ("Mug", "Holds a pint.")], theme);
                    }
                    AppRoute::Product(id) => {
                        app_bar_with_back(cx, format!("Product {id}"), theme, move || router.pop());
                    }
                    AppRoute::Tab(_) => {}
                });
            });
    });
}
