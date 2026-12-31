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
| A picture in a local notification | iOS took the file and asked for a small one, which this Simulator cannot make (below) | unsupported there |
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

## After the independent reading of 31 December

A reviewer found 7 critical, 8 major and 7 minor faults, most of them on Android. "JVM" is the runner's own Java on a desktop JVM over
stand-ins for Android. **No emulator and no phone has seen any of it**: `scripts/android-notifications.sh` goes through the critical ones
in one go, and has not run.

| | Fault | Held by | Tier |
|---|---|---|---|
| C1 | Any Android app could press a button of a notification | `Harness` "a stranger only says where to go"; `launch_jvm_tests` | JVM |
| C2 | A button ended a reminder that repeats | "the reminder stays" | JVM |
| C3 | The text of a button that opens the app was lost | "it has the text" | JVM |
| C4 | A slow handler could cost the app its life, and the answer | `an_answer_is_on_disk_until_the_handler_has_returned_and_is_given_again_if_it_has_not`; `a_phone_is_told_before_it_loses_its_patience`; "given again" | headless, JVM |
| C5 | The next account got the last one's things | `ben_finds_nothing_of_mias` (`examples/notifications/tests/sign_out.rs`): the real app, a reminder, a shown order, an order behind the sign-in, a typed answer, a widget, a shared file, a transfer that ends after the sign-out, a restored screen, and a push that comes too late, on a phone that the test plays | headless |
| C6 | Two pushes of the same length became one | `two_messages_are_two_notifications_and_keep_their_channel` | headless |
| C7 | A set clock swallowed what was due | "overdue is shown after", for each of five reasons | JVM |
| M1 | "The system is told either way" was not true of a panic | the guide says what happens on each system | code-read |
| M2 | A replaced transfer was told as ended | `only_what_the_app_means_is_heard_also_by_a_later_run` | headless |
| M3 | iOS might never hear that transfers were dealt with | `ios_is_told_whatever_comes_first` | headless |
| M4 | `authorize` could wait for ever | `a_question_that_was_never_shown_is_answered_too` | code-read |
| M5 | Local notifications needed a push profile | `what_the_phone_shows_by_itself_needs_no_entitlement` | headless |
| M6 | Tokens without end | `a_hundred_refusals_make_one_new_token_and_a_fresh_one_that_is_refused_ends_it` | headless |
| M7 | A force stop lost the reminders | "set again"; `every_start_of_the_app_sets_its_alarms` | JVM, code-read |
| M8 | Firebase handlers had less time than they were told | the limits in `a_phone_is_told_before_it_loses_its_patience`; both methods wait in `FcmTest` | headless, JVM |
| m1 | An `Rc` counted from threads of the system | `Arc`, and the compiler asks for it | compiled |
| m2 | Tokens in `Debug` | in the tests of `push-server` and of the generator | headless |
| m3 | Line breaks in headers | `what_apple_would_refuse_is_refused_here` | headless |
| m4 | A push while the app is open lost its channel and tag | with C6 | headless, JVM |
| m5 | "Up to ten minutes late" | the guide names no limit; the script measures it | not executed |
| m6 | An embedding app could not pass on silent pushes | `scion_embed_background_push`, `scion_embed_will_present` | compiled |
| m7 | A share that failed left its files | the extension deletes them; `received` deletes what is older than an hour | compiled, headless |

Ten faults of the runner, of this list and beside it, were put back into a copy of it one at a time, and the harness found each.

Found beside them, and corrected: any app could end the activity with an extra of a class that is not there; two notifications whose ids have
one hash code shared an alarm and a tap; `After` and `Every` followed a clock that was set; a push while the app is open took away the
reminder of the same id.

**New on Android**, each on the JVM: transfers against a real server (broken off, gone on, changed on the server, stopped by the system, an
upload whose answer was lost), and the share sheet both ways, with what a hostile sender could try: a path of this app, a path for a name, a
file without an end.

**The picture of a notification**: iOS takes it, stores it and asks for a small one, and this Simulator answers "No extension found for
com.apple.private.quicklook.notification". What draws it is not part of that runtime. On a phone: *not executed*.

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
