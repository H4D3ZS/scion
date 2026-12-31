use scion::prelude::*;

/// Navigation destinations: `(symbol, label)`.
const TABS: [(&str, &str); 4] = [
    ("house.fill", "Shop"),
    ("magnifyingglass", "Search"),
    ("bag.fill", "Bag"),
    ("person.fill", "Account"),
];

/// Constructs `__SCION_APP_NAME__`: an editorial storefront on Scion's first-party commerce
/// blocks, with adaptive navigation (bottom glass dock on phones, side rail on tablets).
///
/// **`scion verify` looks at the first tab and at no other.** A signal chooses the tab here, and only the routes of a router can be
/// opened one by one. To have every screen looked at, make them routes and list them in `Route::every_route`, as an app from
/// `scion new` without `--template` does.
pub fn build_app(rt: &mut Runtime) {
    let theme = Theme::preset(Preset::Editorial, rt.viewport().dark_mode);
    let tab = rt.create_signal(0usize);
    let bag = rt.create_signal(0u32);
    rt.build(move |cx| {
        cx.screen(move |cx| {
            adaptive_nav(
                cx,
                "__SCION_APP_NAME__",
                &TABS,
                theme,
                move |i| tab.get() == i,
                move |i| tab.set(i),
                move |cx| {
                    page(cx, 0, tab, theme, move |cx| shop(cx, theme, bag));
                    page(cx, 1, tab, theme, move |cx| search(cx, theme));
                    page(cx, 2, tab, theme, move |cx| bag_page(cx, theme, bag));
                    page(cx, 3, tab, theme, move |cx| account(cx, theme));
                },
            );
        })
        .background(theme.surface)
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    });
}

/// A tab page: a responsive `PageScaffold` (gutters, max width, scrolling) shown while its tab
/// is active. The outer screen already applies safe-area insets.
fn page(
    cx: &mut UiContext<'_>,
    index: usize,
    tab: Signal<usize>,
    theme: Theme,
    body: impl FnOnce(&mut UiContext<'_>),
) {
    PageScaffold::new(theme)
        .gap(theme.xl)
        .mount(cx, body)
        .ignore_safe_area()
        .reactive(move |patch| patch.set_hidden(tab.get() != index));
}

fn catalog() -> Vec<Listing> {
    [
        ("Runner One", "$129.00", "shoe.fill", 0x1111_11FF),
        ("Court Classic", "$95.00", "shoe.2.fill", 0x1D4E_D8FF),
        ("Shell Jacket", "$240.00", "tshirt.fill", 0x1665_34FF),
        ("City Pack", "$80.00", "backpack.fill", 0x7C2D_12FF),
    ]
    .into_iter()
    .map(|(title, price, symbol, tint)| {
        let mut l = Listing::new(title, "__SCION_APP_NAME__", price, symbol);
        l.rating = Some("4.8".into());
        l.colorways = vec![("Core".into(), tint), ("Stone".into(), 0xA8A2_9EFF)];
        l.badges = vec![("NEW".into(), Tone::Accent)];
        l
    })
    .collect()
}

fn shop(cx: &mut UiContext<'_>, theme: Theme, bag: Signal<u32>) {
    styled_text(cx, "New this week", TextStyle::display(theme));
    let slide = cx.create_signal(0usize);
    let page_width = cx.viewport().width - 32.0;
    hero_carousel(
        cx,
        &[
            HeroSlide::new("DROP 01", "The Runner One", "Shop now", 0x0F17_2AFF, "shoe.fill"),
            HeroSlide::new("MEMBERS", "Free shipping, always", "Join", 0x9A34_12FF, "shippingbox.fill"),
        ],
        slide,
        page_width,
        theme,
        |_| {},
    );
    let filter = cx.create_signal(0usize);
    filter_chip_rail(cx, &["All", "Shoes", "Apparel", "Bags"], filter, theme);
    // As many cards side by side as fit, two on a phone, and fewer in large type.
    ResponsiveGrid::with_min_width(138.0).gap(theme.m).mount(cx, move |cx| {
        for listing in catalog() {
            let fav = cx.create_signal(false);
            let color = cx.create_signal(0usize);
            listing_card(cx, &listing, fav, color, theme, || {}, move || bag.update(|n| *n += 1));
        }
    });
}

fn search(cx: &mut UiContext<'_>, theme: Theme) {
    styled_text(cx, "Search", TextStyle::display(theme));
    let query = cx.create_signal(String::new());
    search_field(cx, "Search products", query, theme);
    review_summary(
        cx,
        ReviewStats { average_tenths: 47, histogram: [420, 96, 21, 8, 5], verified_pct: 94 },
        theme,
    );
}

fn bag_page(cx: &mut UiContext<'_>, theme: Theme, bag: Signal<u32>) {
    styled_text(cx, "Your bag", TextStyle::display(theme));
    reactive_styled_text(
        cx,
        move || format!("{} items", bag.get()),
        TextStyle::label(theme).tabular(),
    );
    price_breakdown_card(
        cx,
        &[
            PriceLine::new("Subtotal", "$129.00"),
            PriceLine::new("Shipping", "Free"),
            PriceLine::new("Tax", "$10.32"),
        ],
        "Total",
        "$139.32",
        theme,
    );
    sticky_checkout_bar(cx, "Total", || "$139.32".to_string(), "Checkout", theme, || {});
}

fn account(cx: &mut UiContext<'_>, theme: Theme) {
    styled_text(cx, "Account", TextStyle::display(theme));
    order_timeline(
        cx,
        &[
            TimelineStep::new("Order placed", "#1042", "Today 09:12"),
            TimelineStep::new("Shipped", "Arriving Friday", "Today 16:40"),
            TimelineStep::new("Delivered", "", ""),
        ],
        1,
        theme,
    );
    list_row(cx, "shippingbox", "Orders & returns", theme).on_tap(|| {});
    list_row(cx, "creditcard", "Payment methods", theme).on_tap(|| {});
    list_row(cx, "gearshape", "Settings", theme).on_tap(|| {});
}
