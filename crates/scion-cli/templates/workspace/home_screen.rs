use scion::prelude::*;

/// The Home tab: a status banner, a responsive stat grid and a counter card. Returns the
/// screen's root so the shell can show or hide it.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let count = cx.use_state(0i32);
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
                .text_style(TextStyle::title(theme).tabular());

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
}
