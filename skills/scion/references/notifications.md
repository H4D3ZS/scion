### Notifications: remind the user, and open the right screen

`scion add notifications` for what the phone shows by itself, on iOS and Android; no server and no entitlement. `scion add push` adds those from a
server. Both are `sdk::push` in Rust. The phone keeps the time, also while the app is closed. A widget, a Live Activity or a share extension: `widgets.md`.

> For development only until a second reading has passed: on Android another app can press the buttons of your notifications, and what waits for one
> account reaches the next one after a sign-out.

```rust,ignore
use scion::prelude::*;
use scion::sdk::push::{self, Ask, Authorization, Notification, Trigger};

/// Reminds of a delivery an hour before it. `at_ms` is its time in milliseconds since 1970.
pub async fn remind(order: u32, at_ms: i64) -> Result<Authorization, Failure> {
    // The system asks once. Asked again, it answers what the user said then, and a refusal is `Ok(Denied)`.
    let allowed = push::authorize(Ask::default()).await?;
    if allowed != Authorization::Denied {
        let note = Notification::new(format!("delivery-{order}"), "Your delivery is near", format!("Order {order} arrives in an hour."))
            .when(Trigger::At(at_ms - 3_600_000)) // or `After(seconds)`, `Now`, `Daily`, `Weekly`
            .link(format!("shop://order/{order}")); // a tap opens it in the router by itself
        push::schedule(&note).await?;
    }
    Ok(allowed)
}

/// A button that sets the reminder, and what came of it.
pub fn reminder(cx: &mut UiContext<'_>, order: u32, at_ms: i64, theme: Theme) {
    let asked = cx.use_query::<Authorization>();
    button(cx, "Remind me", ButtonVariant::Primary, theme).test_id("remind").on_tap(move || asked.reload(move || remind(order, at_ms)));
    cx.reactive_text(move || match asked.state() {
        QueryState::Idle | QueryState::Loading => String::new(),
        QueryState::Ready(Authorization::Denied) | QueryState::Stale(Authorization::Denied) => "Allow notifications in Settings.".into(),
        QueryState::Ready(_) | QueryState::Stale(_) => "We remind you an hour before.".into(),
        QueryState::Error(why) => format!("No reminder: {why}"),
    })
    .test_id("reminder")
    .text_style(TextStyle::body(theme));
}
```

- `push::cancel("delivery-42")` takes one back, `push::cancel_all()` all of them; `push::pending().await` lists those that wait. iOS keeps 64, and the 65th is a failure.
- **A link only navigates.** Anybody can send one: it must never pay, delete or sign in.
- Buttons, a typed answer and Android's channels: `push::categories(..)`, `push::channels(..)` and `push::on_response(..)` go into one
  function that runs before the app is built, `scion::android_entry!(build_app, launch = on_launch)`, and first in `main.rs`.
- **From a server:** `push::device_token().await` at every launch, and send it with its `service`. On iOS it needs Push Notifications on for
  the app ID and a profile made after that; on Android `scion plugin add fcm` and a `google-services.json`.
