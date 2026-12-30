use scion::prelude::*;

/// Constructs the root UI tree for `__SCION_APP_NAME__` using `Theme`, `PageScaffold`, `TabDock`, and
/// responsive first-party components.
pub fn build_app(rt: &mut Runtime) {
    let vp = rt.viewport();
    let theme = Theme::for_mode(vp.dark_mode);
    let count = rt.create_signal(0i32);
    let active_tab = rt.create_signal(0usize);
    let filter_tab = rt.create_signal(0usize);
    let query = rt.create_signal(String::new());
    let alerts_enabled = rt.create_signal(true);

    rt.build(move |cx| {
        PageScaffold::new(theme).mount_with_footer(
            cx,
            move |cx| {
                // Tab 0: Home dashboard.
                cx.vstack(move |cx| {
                    app_bar(cx, "__SCION_APP_NAME__", theme);

                    StatusBanner::info("Running on authentic OS primitives via scion-ui.", theme)
                        .title("Ready")
                        .mount(cx);

                    ResponsiveGrid::columns(1, 2, 3).gap(theme.m).mount_items(
                        cx,
                        &[
                            ("Status", "Online", "Healthy"),
                            ("Layout", cx.responsive("Compact", "Medium", "Expanded"), "Responsive"),
                        ],
                        |cx, _, (label, value, caption)| {
                            StatTile::new(*label, *value, theme)
                                .caption(*caption)
                                .mount(cx);
                        },
                    );

                    card(cx, theme, move |cx| {
                        cx.reactive_text(move || format!("Taps: {}", count.get()))
                            .tag("counter")
                            .font_size(theme.title)
                            .font_weight(700)
                            .text_color(theme.ink);

                        cx.hstack(move |cx| {
                            button(cx, "Increment (+1)", ButtonVariant::Primary, theme)
                                .tag("increment")
                                .width(Dimension::Auto)
                                .flex_grow(1.0)
                                .min_width(Dimension::Px(0.0))
                                .on_tap(move || count.update(|n| *n += 1));

                            button(cx, "Reset", ButtonVariant::Secondary, theme)
                                .width(Dimension::Auto)
                                .flex_grow(1.0)
                                .min_width(Dimension::Px(0.0))
                                .on_tap(move || count.set(0));
                        })
                        .flex_wrap(true)
                        .gap(theme.s)
                        .width(Dimension::Percent(100.0));
                    });
                })
                .gap(theme.m)
                .width(Dimension::Percent(100.0))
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
                                cx.text("Scion Developer")
                                    .font_size(theme.body)
                                    .font_weight(700)
                                    .text_color(theme.ink);
                                cx.text("100% Safe Rust")
                                    .font_size(theme.meta)
                                    .text_color(theme.ink_secondary);
                            })
                            .gap(theme.xs)
                            .flex_grow(1.0);
                        })
                        .align_items(Align::Center)
                        .flex_wrap(true)
                        .gap(theme.m)
                        .width(Dimension::Percent(100.0));

                        divider(cx, theme);
                        toggle_switch(cx, "Push notifications", alerts_enabled, theme);
                    });
                    list_row(cx, "book.fill", "Documentation", theme).on_tap(|| {});
                })
                .gap(theme.m)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(active_tab.get() != 2));
            },
            move |cx| {
                TabDock::new(
                    &[
                        ("house.fill", "Home"),
                        ("square.grid.2x2.fill", "Explore"),
                        ("person.fill", "Profile"),
                    ],
                    theme,
                )
                .mount(
                    cx,
                    move |i| active_tab.get() == i,
                    move |i| active_tab.set(i),
                );
            },
        );
    });
}
