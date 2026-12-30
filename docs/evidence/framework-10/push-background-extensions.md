# Notifications, work in the background, extensions

31 December 2026, on a Mac with Xcode 26.3 (iOS 26.2 SDK), the Simulator (iPhone 17 Pro, iOS 26.3.1), JDK 21 and Android's platform 37.
How to use it is in [NOTIFICATIONS.md](../../NOTIFICATIONS.md). `examples/notifications` is the app that was used: it writes
down what it is told, and the lines below are from there. Nothing was sent to Apple or Google, and no account was used.

"Simulator" is no iPhone. `simctl push` hands an app a payload the way the system does, and no push service is part of it.

## The thirteen defects of push on iOS

| | Defect | State | How it is held |
|---|---|---|---|
| P1 | The delegate came too late for a cold tap | was closed | the order of the calls in the source; cold tap on the Simulator |
| P2 | A tap never reached the router | was closed | cold, warm and behind a sign-in on the Simulator |
| P3 | A failed registration disappeared | closed | `a_registration_that_fails_later_is_heard_by_who_waits_and_who_listens`; on the Simulator, in a build that is not signed for push: iOS refused, and the listener and the waiting call both heard why |
| P4 | An installed transport was never started | closed | `an_installed_transport_is_started_and_may_answer_at_once` |
| P5 | The push service was written by hand | closed | read from the profile, in the build and in the app; a profile without push stops `scion ship` before it compiles |
| P6 | A notification that was not allowed was reported as scheduled | closed | `a_notification_that_is_not_allowed_is_not_ok` |
| P7 | Two switches, one silent | was closed | SCION021 |
| P8 | The first status was wrong | closed in code | **not executed** by itself: the app reads the answer iOS gives, `Authorized` was seen |
| P9 | A host app lost its delegate | closed | the look before the take in the source; `a_host_that_keeps_the_token_is_named`. In a host app: **not executed** |
| P10 | A start in the background found no handler | closed | a button's answer with no screen, on the Simulator |
| P11 | Taps were lost, or replayed late | closed | `a_tap_waits_for_the_handler_once_and_only_the_newest`, and the same for the hook bus |
| P12 | A button was a tap, and the presentation was fixed | closed | "Mute" on the Simulator: heard, and it opened nothing later |
| P13 | Plugins asked for a background mode with no receiver | closed | five entries of the catalogue no longer do; `background-push` brings mode and receiver together |

One more was found on the way: a process that iOS started without a scene had **neither the network nor the Keychain**, which a
handler is promised. Both are installed before the launch is over now.

## On the Simulator

Seen in builds made before this work was put on top of the plugin and store changes of `cd06caa2`, and not repeated after it.

| Asked | Seen | State |
|---|---|---|
| The question for the permission | `allow: Authorized`, the user's real answer | passed |
| A push while the app is open | heard once; it stays in the list | passed |
| **A tap, cold** (no process) | the order's screen, heard once, by banner and from the list | passed |
| **A tap, warm** | the order's screen, heard once | passed |
| **A tap behind a sign-in, cold** | the sign-in; after it, the order | passed |
| A typed answer, app closed | `button answer ... with "On my way"`, no screen | passed |
| A button that opens nothing, app closed | heard; opening the app later shows its first screen | passed |
| A button that opens the app, cold | the order's screen | passed |
| Two pushes of one order | one group in the list | passed |
| A local notification in five seconds; one every day | shown; `waiting: tip` | passed |
| A picture in a local notification | iOS took the file into its store and the banner showed none | inconclusive |
| A silent push | iOS started the closed app and handed it a "background fetch" without the payload: it gives that only to an app with a token | inconclusive; the way from the system's entry to the handler and back passed on a Mac (`mac_push`, catalyst) |
| A Live Activity | the Dynamic Island, the Lock Screen card and the opened island show the Rust struct | passed |
| The widget on the Home Screen | found in the gallery and placed; it shows the Rust struct the app wrote, and a tap opens the order, cold | passed |
| The share sheet | the app is in Safari's sheet; the link arrived in `app_group::received()`, once. Pictures and files | passed; pictures and files not executed |
| The Siri shortcut | in the Shortcuts app with its symbol; it asks for the number and opens that order. By voice | passed; by voice not executed |
| `carry_on` | iOS 26 refuses its long task on a Simulator; the half minute took over, and all twelve steps ended after the app was left | passed for the fallback; the long task not executed |
| A background task | iOS refuses the request on a Simulator, and the app is told so | unsupported there |
| A transfer in the background | | not executed |

## Without a device

| Asked | State | Tier |
|---|---|---|
| Every decision about notifications, answers and deadlines | passed | headless |
| A token, a refusal and a silent push, handed to the delegate's own methods; answered once, also when the handler panics | passed | catalyst |
| Android: due times, restart, clock changes, buttons, the question, channels; a job kept over a restart (JVM, stand-ins for Android) | passed | headless |
| Firebase 26.0.3: a push, one with a text, the id, what was lost, an app without a project (JVM, Google's own classes) | passed | headless |
| Xcode builds a widget, a Live Activity, a share extension and a notification service for a phone, unsigned | passed | compiled |
| Apple's compiler reads the App Intents out of the app | passed | compiled |
| The payloads, keys and answers of both push services, for a server | passed | headless |

## Not done, and why

- **Delivery by Apple** and a token: *blocked*. The owner's step: an App ID with Push Notifications, a profile made after that, and
  a push key for the server.
- **Delivery by Google**: *blocked*. The owner's step: a Firebase project and its `google-services.json`.
- **Android on an emulator**: *not executed*, it is not installed. `scripts/android-notifications.sh <serial>` runs it in one go; the
  script itself has not run either.
- **On a phone**: *not executed*. Background tasks, throttling, and `carry_on` as iOS 26 shows it, can only be seen there.

## What running it found

- **An app with an extension could not be built for the Simulator from Xcode.** The generated `Info.plist` always named the iPhone's
  platform, and Xcode refused every extension in it.
- iOS has the tree built twice when an app is left, for its pictures in light and dark. A question that a screen had asked was
  asked again. It has to be over once it is answered; the example does it, and the guide says so.
- In the list on the Lock Screen a tap on an entry of an open group only hints: a swipe to the right opens it.
