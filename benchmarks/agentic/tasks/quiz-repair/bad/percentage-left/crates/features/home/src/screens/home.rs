use scion::prelude::*;

use crate::quiz::Quiz;

/// A short quiz.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let quiz = cx.use_state(Quiz::default());
    cx.vstack(move |cx| {
        app_bar(cx, "Quick quiz", theme);
        cx.vstack(move |cx| {
            cx.reactive_text(move || quiz.get().progress()).test_id("progress").text_style(TextStyle::caption(theme));
            cx.reactive_text(move || quiz.get().question().map(|q| q.text.to_string()).unwrap_or_default())
                .text_style(TextStyle::title(theme));
            for option in 0..3 {
                button(cx, "Option", ButtonVariant::Secondary, theme)
                    .test_id(format!("option-{}", option + 1))
                    .reactive(move |patch| {
                        if let Some(question) = quiz.get().question() {
                            patch.set_text(question.options[option]);
                        }
                    })
                    .on_tap(move || quiz.update(|q| q.answer(option)));
            }
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(quiz.get().finished()));
        cx.reactive_text(move || quiz.get().result())
            .test_id("result")
            .text_style(TextStyle::title(theme))
            .reactive(move |patch| patch.set_hidden(!quiz.get().finished()));
        button(cx, "Try again", ButtonVariant::Primary, theme)
            .test_id("restart")
            .reactive(move |patch| patch.set_hidden(!quiz.get().finished()))
            .on_tap(move || quiz.update(Quiz::restart));
        cx.reactive_text(move || format!("Best: {}%", quiz.get().best()))
            .test_id("best")
            .text_style(TextStyle::body(theme));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
