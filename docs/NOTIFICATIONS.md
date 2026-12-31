# Notifications, work in the background, widgets

> **For development only, 31 December 2026.** An independent reading found that on Android another app on the phone can press the buttons
> of your notifications, that a button ends a repeating reminder for good, and that a typed answer or a push can be lost. On both phones
> what waits for one account reaches the next one after a sign-out. It is being corrected, and this note goes when a second reader has said yes.

What an app does with notifications is `scion::sdk::push`, on both phones. `examples/notifications` is an app that uses
all of it. What was seen to work, and where, is in [the record](evidence/framework-10/push-background-extensions.md).

```sh
scion add push                 # local notifications, taps, buttons, tokens
scion add background-push      # pushes that show nothing and start the app
scion add background-tasks     # a refresh, a clean-up, work that goes on after the user leaves
scion add transfers            # downloads and uploads that iOS carries on
```

An app without `push` has none of it: no entitlement, no permission, no receiver, and none of the methods that Apple asks
about. (Every Android app has the same small runner, and with it a class that nothing starts.)

## Before there is a screen

A phone may start the app for a button, a silent push or a task, with no screen to follow. What answers them is
registered in one function, which runs before the app is built:

```rust
fn on_launch() {
    let _ = push::categories(vec![
        Category::new("order")
            .button(Button::new("track", "Track").opens_app())
            .button(Button::new("mute", "Mute this order")),
        Category::new("chat").button(Button::new("answer", "Reply").reply("Send", "Your answer")),
    ]);
    let _ = push::channels(vec![Channel::new("orders", "Orders").importance(Importance::High)]);
    push::on_response(|response| { /* a button, a typed answer, swiped away: storage and the network, no signals */ });
    push::on_background_push(|push| Fetched::Nothing);
}

scion::android_entry!(build_app, launch = on_launch);   // and call it first in main.rs
```

- **Categories and channels are the whole set each time.** Two categories, or two buttons, never have one name.
- A handler runs on a thread of its own and is done when it returns. It has 25 seconds; the system is told either way.
- On Android the user decides about a channel once it is there. Choose its importance well: it cannot be changed later.

## Ask, and schedule

```rust
cx.spawn(async move {
    if push::authorize(Ask::default()).await? == Authorization::Denied { /* show a way to Settings */ }
    push::schedule(&Notification::new("order-42", "On its way", "Arrives by 18:00")
        .when(Trigger::After(3600)).link("shop://orders/42").category("order").channel("orders")).await?;
    Ok::<(), Failure>(())
});
```

- A task that a screen starts for a tap has to be over once it is answered (`asking.set(false)`, see `act` in the example). iOS
  has the tree built again when the app is left, and a question that is still there is asked again.
- A refusal is `Ok(Denied)`: it is an answer. A `schedule` after it is `Failure::Blocked`, and never `Ok`.
- `Ask { provisional: true, .. }` asks nobody: iOS puts them into the list without a sound.
- The phone keeps the time, also while the app is closed and after a restart. Android lets one be up to ten minutes late
  while the app is closed, unless the app may set exact alarms (`SCHEDULE_EXACT_ALARM`, for clocks and calendars).
- iOS keeps 64 that wait. The 65th is a failure here, where iOS would drop it without a word.

## A tap opens the right screen

Set `link`. The router opens it as any deep link: cold, warm, and behind a sign-in, where it waits. A server uses the same
key, beside `aps`. **A link only navigates.** Anybody can send one: it must never pay, delete or sign in.

`push::on_tap` and `on_response` hear of it too, and must not navigate as well.

## From a server

| | iOS | Android |
|---|---|---|
| Service | Apple's, part of the system | Firebase, with `plugins/fcm`: `scion_plugin_fcm::install()` in `on_launch` |
| Set up | Push Notifications on for the app ID, and a profile made after that | `[android] google_services = "google-services.json"` and `[plugins.fcm] path = "<scion>/plugins/fcm"` in `scion.toml`, and `scion plugin lock` once: it is a Maven library |
| Token | `push::device_token().await` | the same |

- **Send the token to the server at every launch**, with its `service`: Apple has two, and a token is good for one.
- Nobody writes down which. It is read from the provisioning profile, in the build and in the app. A profile without push
  stops `scion ship` before it compiles.
- Without a profile there is no token, and `device_token` says *blocked*. Local notifications work without.

`plugins/push-server` is the server's half in Rust: typed payloads, the keys, and what each answer means. The one that costs
most: `BadDeviceToken` is **not** a reason to delete a token. A build that was signed for the other service gives it for
every user.

## An app that embeds a Scion screen

It keeps its delegates, and passes on what is Scion's: `scion_embed_forwards_tokens`, `scion_embed_device_token`,
`scion_embed_registration_failed` and `scion_embed_notification_response`. Without the first, `device_token` is *blocked*
and says so.

## Work in the background

| What | Call | iOS | Android |
|---|---|---|---|
| A short update, or a long clean-up | `background_tasks::handle` and `request` | `BGTaskScheduler`: when and whether is iOS's to say | `JobScheduler`; kept over a restart |
| Work the user started | `carry_on`, with `progress` | iOS 26 shows it and lets it run; before, half a minute | while the process lives |
| Files | `transfers::start` | carried on, also after the app has ended | *unsupported* |

iOS wants every identifier in `[sdk.usage] BGTaskSchedulerPermittedIdentifiers`, and for `carry_on` with `.*` at its end.

## Widgets, Live Activities, the share sheet, Siri

These are programs of their own that iOS starts, so only a build with Xcode has them (`scion open ios`, or
`scion ship --stage` with `[ios] team_id`). Any other build refuses the app, or says that it leaves them out.

```sh
scion open ios --new-extension glance --kind widget           # also: live-activity, share, notification-service
```

- **What a widget shows is one Rust struct** (`state = "src/glance.rs::Glance"`). Scion writes the Swift type from it each
  time, and what Swift could not read the same way is an error with its line. The SwiftUI file is yours.
- `app_group::show("glance", &state)` gives it to the widget; `scion plugin add home-widgets` asks iOS to draw it.
- `scion plugin add live-activities` starts, changes and ends a Live Activity.
- `app_group::received()` is what the share sheet brought. Ask when the app comes to the front.
- Siri and Shortcuts need no Swift at all:

```toml
[ios.intents.track]
title = "Track an order"
link = "shop://orders/{number:int}"
phrases = ["Track an order in {app}"]
```
