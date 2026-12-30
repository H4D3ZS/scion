use domain::{Counter, Goal, RuleError};
use scion::prelude::*;

/// The Home tab: a counter and its goal. Returns the screen's root so the shell can show or hide it.
///
/// It keeps what is on screen and asks `domain` for everything else.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let counter = cx.use_state(Counter::default());
    let refused = cx.use_state(None::<RuleError>);
    cx.vstack(move |cx| {
        app_bar(cx, "__SCION_APP_NAME__", theme);

        card(cx, theme, move |cx| {
            cx.reactive_text(move || format!("Taps: {}", counter.get().taps()))
                .tag("counter")
                .text_style(TextStyle::title(theme).tabular());
            cx.reactive_text(move || status(counter.get(), refused.get()))
                .tag("status")
                .text_style(TextStyle::body(theme));

            cx.hstack(move |cx| {
                button(cx, "Increment (+1)", ButtonVariant::Primary, theme)
                    .tag("increment")
                    .width(Dimension::Auto)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .on_tap(move || match counter.get().increment() {
                        Ok(next) => counter.set(next),
                        Err(why) => refused.set(Some(why)),
                    });

                button(cx, "Reset", ButtonVariant::Secondary, theme)
                    .tag("reset")
                    .width(Dimension::Auto)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .on_tap(move || {
                        counter.set(Counter::default());
                        refused.set(None);
                    });
            })
            .flex_wrap(true)
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}

fn status(counter: Counter, refused: Option<RuleError>) -> String {
    match refused {
        Some(why) => why.to_string(),
        None if Goal::DAILY.is_met_by(counter) => "Goal reached".to_string(),
        None => format!("Goal: {}", Goal::DAILY.taps()),
    }
}
