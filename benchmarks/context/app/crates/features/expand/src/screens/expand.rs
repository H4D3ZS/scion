use scion::prelude::*;

/// A product whose description opens with a spring. Reduced motion is the engine's to respect.
pub fn expand_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let open = cx.use_state(false);
    cx.vstack(move |cx| {
        app_bar(cx, "Product", theme);
        card(cx, theme, move |cx| {
            cx.text("Sneakers").text_style(TextStyle::title(theme));
            let body = cx
                .text("Light, and made to last. Washable at 30 degrees.")
                .test_id("body")
                .text_style(TextStyle::body(theme))
                .reactive(move |patch| patch.set_hidden(!open.get()))
                .id();
            button(cx, "Details", ButtonVariant::Ghost, theme).test_id("details").on_tap(move || {
                open.update(|o| *o = !*o);
                if open.get_untracked() { expand(body).play() } else { collapse(body).play() };
            });
        })
        .layout_transition(scion::motion::SpringConfig::snappy());
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
