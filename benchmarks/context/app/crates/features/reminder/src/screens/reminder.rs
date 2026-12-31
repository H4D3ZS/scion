use scion::prelude::*;
use scion::sdk::push::{self, Ask, Authorization, Notification, Trigger};

/// Reminds of a delivery an hour before it. `at_ms` is its time in milliseconds since 1970.
pub async fn remind(order: u32, at_ms: i64) -> Result<Authorization, Failure> {
    let allowed = push::authorize(Ask::default()).await?;
    if allowed == Authorization::Denied {
        return Ok(allowed);
    }
    push::schedule(
        &Notification::new(format!("delivery-{order}"), "Your delivery is near", format!("Order {order} arrives in an hour."))
            .when(Trigger::At(at_ms - 3_600_000))
            .link(format!("shop://order/{order}")),
    )
    .await?;
    Ok(allowed)
}

/// A button that sets the reminder, and what came of it.
pub fn reminder_screen<'a>(cx: &'a mut UiContext<'_>, order: u32, at_ms: i64, theme: Theme) -> NodeBuilder<'a> {
    let asked = cx.use_query::<Authorization>();
    cx.vstack(move |cx| {
        app_bar(cx, "Delivery", theme);
        cx.reactive_text(move || match asked.state() {
            QueryState::Idle | QueryState::Loading => String::new(),
            QueryState::Ready(Authorization::Denied) | QueryState::Stale(Authorization::Denied) => "Notifications are off. You can allow them in Settings.".into(),
            QueryState::Ready(_) | QueryState::Stale(_) => "We remind you an hour before.".into(),
            QueryState::Error(why) => format!("No reminder: {why}"),
        })
        .test_id("note")
        .text_style(TextStyle::body(theme));
        button(cx, "Remind me", ButtonVariant::Primary, theme).test_id("remind").on_tap(move || asked.reload(move || remind(order, at_ms)));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
