use std::rc::Rc;

use app_core::Counters;
use app_core::goals::GoalSource;
use scion::prelude::*;

use crate::state::HomeState;

/// The Home tab: a counter and its goal. Returns the screen's root so the shell can show or hide it.
///
/// It draws what [`HomeState`] says, and tells it what was tapped.
pub fn home_screen<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    counters: &Counters,
    goals: &Rc<dyn GoalSource>,
) -> NodeBuilder<'a> {
    let home = HomeState::open(cx, counters, goals);
    cx.vstack(move |cx| {
        app_bar(cx, "__SCION_APP_NAME__", theme);

        card(cx, theme, move |cx| {
            let (taps, status) = (home.clone(), home.clone());
            cx.reactive_text(move || taps.taps())
                .tag("counter")
                .text_style(TextStyle::title(theme).tabular());
            cx.reactive_text(move || status.status())
                .tag("status")
                .text_style(TextStyle::body(theme));

            cx.hstack(move |cx| {
                let (tapped, cleared) = (home.clone(), home.clone());
                button(cx, "Increment (+1)", ButtonVariant::Primary, theme)
                    .tag("increment")
                    .width(Dimension::Auto)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .on_tap(move || tapped.increment());

                button(cx, "Reset", ButtonVariant::Secondary, theme)
                    .tag("reset")
                    .width(Dimension::Auto)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .on_tap(move || cleared.reset());
            })
            .flex_wrap(true)
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
