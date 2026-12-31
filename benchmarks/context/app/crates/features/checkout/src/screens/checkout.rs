use scion::prelude::*;

/// What `quantity` of `each_cents` costs.
#[must_use]
pub fn total(each_cents: i64, quantity: u8) -> Option<i64> {
    each_cents.checked_mul(i64::from(quantity))
}

/// A day, a quantity, the total. `today` is the first day that can be picked.
pub fn checkout_screen<'a>(
    cx: &'a mut UiContext<'_>,
    each_cents: i64,
    today: CalendarDate,
    theme: Theme,
    on_order: impl Fn(CalendarDate, u8) + 'static,
) -> NodeBuilder<'a> {
    let day = cx.use_state(today.add_days(1));
    let quantity = cx.use_state(1u8);
    cx.vstack(move |cx| {
        app_bar(cx, "Checkout", theme);
        native_date_picker(cx, "Delivery", day, today..=today.add_days(60), theme);
        native_stepper(cx, "Quantity", quantity, 1, 99, theme).test_id("quantity");
        cx.reactive_text(move || match total(each_cents, quantity.get()) {
            Some(cents) => format!("Total ${}.{:02}", cents / 100, cents % 100),
            None => "This is more than we can sell at once.".into(),
        })
        .test_id("total")
        .text_style(TextStyle::title(theme).tabular());
        button(cx, "Order", ButtonVariant::Primary, theme)
            .test_id("order")
            .on_tap(move || on_order(day.get_untracked(), quantity.get_untracked()));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
