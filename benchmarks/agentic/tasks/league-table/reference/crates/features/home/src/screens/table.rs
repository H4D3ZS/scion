use scion::prelude::*;

use crate::league::{Scores, goals, table};

/// The Table tab: the teams in order.
pub fn table_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme, scores: Scores) -> NodeBuilder<'a> {
    let lines = cx.use_derived(move || table(scores.map(|texts| texts.map(|text| text.with(|t| goals(t))))));
    cx.vstack(move |cx| {
        app_bar(cx, "Table", theme);
        card(cx, theme, move |cx| {
            for place in 0..3 {
                cx.reactive_text(move || lines.get().get(place).cloned().unwrap_or_default())
                    .test_id(format!("row-{}", place + 1))
                    .text_style(TextStyle::body(theme));
            }
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
