use scion::prelude::*;

/// The sales of each month as bars. `sales` is `(month, cents)`.
pub fn chart_screen<'a>(cx: &'a mut UiContext<'_>, sales: &[(&str, i64)], theme: Theme) -> NodeBuilder<'a> {
    let bars: Vec<ChartBar> = sales.iter().map(|(month, cents)| ChartBar::new(*month, (cents / 100) as f32)).collect();
    cx.vstack(move |cx| {
        app_bar(cx, "Sales", theme);
        card(cx, theme, move |cx| {
            cx.text("Last six months, in dollars").text_style(TextStyle::label(theme));
            bar_chart(cx, &bars, 220.0, theme).a11y_label("Sales of the last six months");
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
