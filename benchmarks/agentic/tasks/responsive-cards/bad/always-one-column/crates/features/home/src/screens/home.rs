use scion::prelude::*;

const PLANS: [&str; 6] = ["Free", "Solo", "Team", "Studio", "Company", "Campus"];

/// Plan cards, reflowing with the width.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    cx.vstack(move |cx| {
        app_bar(cx, "Plans", theme);
        ResponsiveGrid::columns(1, 1, 1).gap(theme.m).mount_items(cx, &PLANS, |cx, i, plan| {
            let plan = *plan;
            card(cx, theme, move |cx| {
                cx.text(plan).text_style(TextStyle::title(theme));
            })
            .test_id(format!("card-{}", i + 1));
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
