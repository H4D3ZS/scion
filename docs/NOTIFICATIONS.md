# Notifications, work in the background, widgets

> **For development only, 31 December 2026.** An independent reading found that on Android another app on the phone can press the buttons
> of your notifications, that a button ends a repeating reminder for good, and that a typed answer or a push can be lost. On both phones
> what waits for one account reaches the next one after a sign-out. It is being corrected, and this note goes when a second reader has said yes.

What an app does with notifications is `scion::sdk::push`, on both phones. `examples/notifications` is an app that uses
all of it. What was seen to work, and where, is in [the record](evidence/framework-10/push-background-extensions.md).

```sh
scion add notifications        # what the phone shows by itself: now, later, every day, with buttons. No entitlement
scion add push                 # and what comes from a server. It brings `notifications` along
scion add background-push      # pushes that show nothing and start the app
scion add background-tasks     # a refresh, a clean-up, work that goes on after the user leaves
scion add transfers            # downloads and uploads that go on with the app closed
```

Both are `sdk::push` in Rust; `sdk::notifications` is the first half of it by its own name. An app with `notifications` alone needs no provisioning profile with push, and `device_token` says
*blocked* there. An app without either has none of it: no entitlement, no permission, no receiver, and none of the methods that Apple asks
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
- A handler runs on a thread of its own and is done when it returns. The system waits 25 seconds for it on iOS and 8 on Android (17
  for a silent push). One that is later goes on, and the system may end the process at any moment.
- **An answer is not lost, and can come twice.** What the user did is on disk before the handler runs and until it has returned. If the
  process ended in between, the next one gets it again, with `response.given_before` and the same `response.key`: send the key along,
  so that the server takes it once. Android starts the app for it after one, ten and sixty minutes; iOS waits for the next start.
- One that ends the app each time is given five times and no more. It stays in `push::unfinished()`, for you to show or to send another
  way, until `push::settle(&key)`.
- **A handler that panics ends a shipped app.** Release builds have `panic = "abort"`, so nobody can tell the system then:

| | iOS | Android |
|---|---|---|
| A button or a typed answer | The app ends, and is started for the next event as usual. The answer is given again at the next start | The same, and after a minute the system starts the app to give it again |
| A silent push | It is over, and iOS counts it: an app that does this is started less often. Fetch what is new at the next start | It is over. Firebase does not bring it again |
| `transfers::on_event` | The event is over. The file of a download is in its place | |

  In a debug build the panic is caught and written to the log, and the system is told that it failed.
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
- The phone keeps the time, also while the app is closed and after a restart. While the app is closed, Android
  puts one off to save the battery and names no limit, an hour or so on a phone that sleeps, unless the app may set exact alarms
  (`SCHEDULE_EXACT_ALARM`, for clocks and calendars). A user who stops the app by force ends that too, until the app is opened.
- `After` and `Every` count time that goes by, whatever the clock says; `At` is a moment; `Daily` and `Weekly` follow the user's clock and
  time zone. One that came due while the phone was off, or that a set clock went past, is shown at once.
- A button takes away what is shown. A reminder that repeats comes again.
- The small picture in the status bar of Android is made from the app's icon: what stands out in it, in one colour.
- iOS keeps 64 that wait. The 65th is a failure here, where iOS would drop it without a word.

## A tap opens the right screen

Set `link`. The router opens it as any deep link: cold, warm, and behind a sign-in, where it waits. A server uses the same
key, beside `aps`. **A link only navigates.** Anybody can send one: it must never pay, delete or sign in.

`push::on_tap` and `on_response` hear of it too, and must not navigate as well. Not on Android for a push that Firebase showed while
the app was closed: any app on the phone could send the same intent, so only its link is followed.

## From a server

| | iOS | Android |
|---|---|---|
| Service | Apple's, part of the system | Firebase, with `plugins/fcm`: `scion_plugin_fcm::install()` in `on_launch` |
| Set up | Push Notifications on for the app ID, and a profile made after that | `[android] google_services = "google-services.json"` and `[plugins.fcm] path = "<scion>/plugins/fcm"` in `scion.toml`, and `scion plugin lock` once: it is a Maven library |
| Token | `push::device_token().await` | the same |

- **Send the token to the server at every launch**, with its `service`: Apple has two, and a token is good for one.
- Nobody writes down which. It is read from the provisioning profile, in the build and in the app. A profile without push
  stops `scion ship` before it compiles.
- Without a profile there is no token, and `device_token` says *blocked*.
- `push::unregister().await` ends it. With Firebase that takes a connection; without one it is tried again at every start.

`plugins/push-server` is the server's half in Rust: typed payloads, the keys, and what each answer means. The one that costs
most: `BadDeviceToken` is **not** a reason to delete a token. A build that was signed for the other service gives it for
every user.

## Whom a push is for

A phone changes hands, and a push for the last person can still be on its way. The server names the person, and the app says who is there:

```rust
push::signed_in("user-7")?;                       // after a sign-in, and in `on_launch` while somebody is signed in
Push::alert(id, environment, alert).only_for("user-7")   // on the server; `fcm::Message` has it, too. Without this crate: "scion_for"
```

- A push that names somebody else opens nothing, is not shown while the app is open, and reaches no handler. `push::on_misdirected` hears the
  name, and nothing else of it: tell the server that this phone is no longer theirs.
- `signed_out()` forgets the name. `signed_in` with another name is refused before that.
- The name is in the payload, where Apple and Google can read it: an id, and no address.
- **A push without a name is for whoever has the phone**, and so is every push of an app that never calls `signed_in`.
- **While the app is closed the system shows it before the app can look**, on both phones. So nothing private belongs into the text. The tap
  opens the app at its first screen.

## An app that embeds a Scion screen

It keeps its delegates, and passes on what is Scion's: `scion_embed_forwards_tokens`, `scion_embed_device_token`,
`scion_embed_registration_failed`, `scion_embed_notification_response`, `scion_embed_will_present`, and, with `background-push`,
`scion_embed_background_push`. Without the first, `device_token` is *blocked* and says so.

## When somebody signs out

`signed_out()`, once, as [STATE.md](STATE.md#somebody-signs-out) has it. What this guide is about is named there already.

## Work in the background

| What | Call | iOS | Android |
|---|---|---|---|
| A short update, or a long clean-up | `background_tasks::handle` and `request` | `BGTaskScheduler`: when and whether is iOS's to say | `JobScheduler`; kept over a restart |
| Work the user started | `carry_on`, with `progress` | iOS 26 shows it and lets it run; before, half a minute | while the process lives |
| Files | `transfers::start` | carried on, also after the app has ended | a job whenever there is a network, some minutes at a time |

iOS wants every identifier in `[sdk.usage] BGTaskSchedulerPermittedIdentifiers`, and for `carry_on` with `.*` at its end.

## What other apps share with yours

```sh
scion add app-group
scion open ios --new-extension share --kind share        # iOS: an extension takes it
```
```toml
[android]
share = ["text/plain", "image/*"]                        # Android: the app is in the sheet for these
```

`app_group::on_received(|| ...)` in `on_launch` says that there is something, and `app_group::received()` is what: a text, an address, or
copies of files. **It is from outside**: show it and ask, and never act on it. It stays until `remove()`. On iOS the app hears of it when
it comes to the front.

## Widgets, Live Activities, the share sheet, Siri

These are programs of their own that iOS starts, so only a build with Xcode has them (`scion open ios`, or
`scion ship --stage` with `[ios] team_id`). Any other build refuses the app, or says that it leaves them out.

```sh
scion open ios --new-extension glance --kind widget           # also: live-activity, share, notification-service
```

- **What a widget shows is one Rust struct** (`state = "src/glance.rs::Glance"`). Scion writes the Swift type from it each
  time, and what Swift could not read the same way is an error with its line. The SwiftUI file is yours.
- `app_group::show("glance", &state)` gives it to the widget. `scion plugin add home-widgets` can ask iOS to draw it, and
  `app_group::redraw_with(|widget| Ok(HomeWidgetsPlugin::linked()?.reload(widget).wait()?))` in `on_launch` has it asked each time.
- `scion plugin add live-activities` starts, changes and ends a Live Activity.
- Siri and Shortcuts need no Swift at all:

```toml
[ios.intents.track]
title = "Track an order"
link = "shop://orders/{number:int}"
phrases = ["Track an order in {app}"]
```
