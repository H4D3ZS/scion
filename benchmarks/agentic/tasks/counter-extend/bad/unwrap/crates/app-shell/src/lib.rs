//! The shell of `app`: the page scaffold and tab dock that compose the feature
//! crates' screens. Add a feature by adding a crate under `crates/features/` and a tab here.

#![deny(unsafe_code)]

use scion::prelude::*;

/// Constructs the root UI tree: `PageScaffold` + `TabDock` around the feature screens.
pub fn build_app(rt: &mut Runtime) {
    let theme = design_tokens::theme(rt.viewport().dark_mode);
    rt.build(move |cx| {
        let active_tab = cx.use_state(0usize);
        let filter_tab = cx.use_state(0usize);
        let query = cx.use_state(String::new());
        let alerts_enabled = cx.use_state(true);
        let lifetime = cx.use_state(0u32);
        PageScaffold::new(theme).mount_with_footer(
            cx,
            move |cx| {
                // Tab 0: the `home` feature crate.
                feature_home::home_screen(cx, theme, lifetime)
                    .reactive(move |patch| patch.set_hidden(active_tab.get() != 0));

                // Tab 1: Responsive catalog / explore view.
                cx.vstack(move |cx| {
                    app_bar(cx, "Explore", theme);
                    search_field(cx, "Search items...", query, theme);
                    segmented_control(cx, &["All", "Featured", "New"], filter_tab, theme);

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
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(active_tab.get() != 1));

                // Tab 2: Settings / profile view.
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
                    cx.reactive_text(move || format!("Lifetime taps: {}", lifetime.get()))
                        .test_id("lifetime")
                        .text_style(TextStyle::body(theme));
                    list_row(cx, "book.fill", "Documentation", theme).on_tap(|| {});
                })
                .gap(theme.m)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(active_tab.get() != 2));
            },
            move |cx| {
                tab_dock(
                    cx,
                    &[
                        ("house.fill", "Home"),
                        ("square.grid.2x2.fill", "Explore"),
                        ("person.fill", "Profile"),
                    ],
                    theme,
                    move |i| active_tab.get() == i,
                    move |i| active_tab.set(i),
                );
            },
        );
    });
}
