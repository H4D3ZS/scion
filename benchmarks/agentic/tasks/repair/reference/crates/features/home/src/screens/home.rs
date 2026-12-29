use scion::prelude::*;

/// Score counter.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let score = cx.use_state(0i32);
    let best = cx.use_state(0i32);
    cx.vstack(move |cx| {
        app_bar(cx, "Score", theme);
        cx.reactive_text(move || format!("Score {}", score.get()))
            .test_id("score")
            .text_style(TextStyle::title(theme));
        cx.reactive_text(move || format!("Best {}", best.get()))
            .test_id("best")
            .text_style(TextStyle::body(theme));
        button(cx, "Win", ButtonVariant::Primary, theme).test_id("win").on_tap(move || {
            score.update(|n| *n += 10);
            best.set(best.get_untracked().max(score.get_untracked()));
        });
        button(cx, "Lose", ButtonVariant::Secondary, theme)
            .test_id("lose")
            .on_tap(move || score.set(0));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
