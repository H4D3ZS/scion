use scion::prelude::*;

/// The __TITLE__ screen. Returns its root, so what composes it can show or hide it.
pub fn __SCREEN___screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    cx.vstack(move |cx| {
        app_bar(cx, "__TITLE__", theme);
        card(cx, theme, move |cx| {
            cx.text("Nothing here yet")
                .text_style(TextStyle::body(theme));
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
