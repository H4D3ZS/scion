use scion::prelude::*;

use crate::league::{Goals, MATCHES, Scores, TEAMS, goals};

fn goals_input(cx: &mut UiContext<'_>, team: &str, id: String, text: Signal<String>, theme: Theme) {
    cx.text_input(text)
        .placeholder("Goals")
        .placeholder_color(theme.ink_secondary)
        .a11y_label(format!("Goals of {team}"))
        .test_id(id)
        .text_style(TextStyle::body(theme))
        .background(theme.surface_elevated)
        .border(theme.hairline_width, theme.hairline)
        .corner_radius(theme.radius_card)
        .padding(Theme::inset(theme.m))
        .min_height(theme.min_hit)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
}

/// The Results tab: two inputs for each match.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme, scores: Scores) -> NodeBuilder<'a> {
    cx.vstack(move |cx| {
        app_bar(cx, "Results", theme);
        for (i, ((home, away), texts)) in MATCHES.into_iter().zip(scores).enumerate() {
            card(cx, theme, move |cx| {
                cx.text(format!("{} v {}", TEAMS[home], TEAMS[away])).text_style(TextStyle::title(theme));
                cx.hstack(move |cx| {
                    goals_input(cx, TEAMS[home], format!("f{}-home", i + 1), texts[0], theme);
                    goals_input(cx, TEAMS[away], format!("f{}-away", i + 1), texts[1], theme);
                })
                .gap(theme.m)
                .width(Dimension::Percent(100.0));
                cx.text("Use whole numbers")
                    .test_id(format!("error-{}", i + 1))
                    .text_style(TextStyle::body(theme))
                    .reactive(move |patch| {
                        let read = texts.map(|text| text.with(|t| goals(t)));
                        patch.set_hidden(!read.contains(&Goals::Wrong));
                    });
            });
        }
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
