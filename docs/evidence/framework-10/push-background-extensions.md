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
stand-ins for Android. **No phone has seen any of it.** What an emulator has seen is
[further down](#on-an-android-emulator-1-january-2027). The reading of 1 January, further down, found C5 and M1 corrected only in part, and that M7 had brought a new fault.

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
| m5 | "Up to ten minutes late" | the guide names no limit. Measured in six runs: up to 2 seconds awake, and 1 to 13 in the deep sleep | emulator |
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

## After the second reading of 1 January 2027

The reader found one critical, eight major and eight minor faults in the corrected work. All 17 are corrected. The question behind 1 and 2
was who decides whose phone it is. It is not `on_launch`: the framework keeps the name, `signed_in` sets it, `signed_out` takes it away.

"Seen to fail" means: the old runner was run against the test, or the fault was put back into the code, and the test failed, and it passes
without the fault. A first round of this had not asked for the second half, and counted a test that failed for a reason of its own.
For point 2 the test had seen the fault in one run and not in the next, because two threads raced. It was changed, and found it six times of six.
The last column is the best that has seen the corrected code. **No phone has seen any of it.**

| | Fault | Held by | Seen to fail | Tier |
|---|---|---|---|---|
| 1 | Android: after a start by the icon the phone was the last person's again | `what_is_said_before_the_app_is_up_never_takes_the_place_of_who_is_kept`, over real process starts; the notification harness, for the folder; `there_is_one_door_into_rust_and_no_bare_thread` | yes | emulator |
| 2 | Another name at a start took the place of the one kept, and got their answers | the same test over process starts | yes, six times of six | headless |
| 3 | A number in `scion_for` was for everybody | the test of a push for somebody else, in `whom.rs` | yes | headless |
| 4 | What `carry_on` carries went on after the sign-out | `a_sign_out_stops_what_carries_on_also_before_it_has_begun` | yes | headless |
| 5 | Android: a `POST` was sent twice | "the server got it once" | yes | emulator; **one that had never left was dropped**, see [the fifth reading](#after-the-fifth-reading-of-1-january-2027) |
| 6 | Android: a transfer without end | "five times and no more"; the file in its place is found on the disk by the next run | yes, four faults | emulator |
| 7 | Android: 500 waiting notifications ended the app at every start | a limit of 64, and Android's own refusal is caught | yes, two faults | emulator |
| 8 | Android: in a closed app one module did not find the other | `push_is_the_last_to_be_installed` compares source text; part `closed` of the script | no | emulator |
| 9 | Android: other apps could fill the phone | limits for all of it, for the number, and for what comes at once | yes, three faults | JVM |
| 10 | Android: a full disk brought reminders back, and nobody said so | "everything goes with the file" and the lines before it | yes | JVM |
| 11 | Android: nobody looked for an unfinished answer after a restart | "the system looks after it" | yes | JVM |
| 12 | Android: a double tap could be given twice | nothing | no | code-read |
| 13 | A late "unregistered" was taken for the next person's | the test of a registration that could not end, in `push.rs` | yes | headless |
| 14 | iOS: after a panic `running()` named the transfer for ever | `what_has_ended_is_written_down_before_the_handler_runs` | yes | headless |
| 15 | iOS: another library's background session was kept as ours | nothing | no | code-read |
| 16 | `Debug` printed what was typed | `no_log_has_what_was_typed_or_what_a_push_said` | yes | headless |
| 17 | `scion check` did not notice handlers that are registered too late, or not at all | SCION035: `a_handler_is_there_before_a_screen_on_both_phones`, `a_handler_that_a_screen_registers_is_too_late` | yes | headless |

**From the reading of saved state** (its finding C6) comes one more of the same kind. A push or a task starts the app, the handler finds the
session over and calls `signed_out()`, and the next start was given the last person's drafts, because their mark was only looked after once
a screen was built. It is now one of the things that are there before the first handler, on both systems. Looking for other ways in found
one more: a host app that embeds a screen and passes on a push, which found nothing in place. `push_is_the_last_to_be_installed`,
`push_and_background_work_are_ready_before_the_launch_is_over` and `a_push_that_a_host_app_passes_on_finds_everything_in_place` compare
source text, so this rests on reading; each was seen to fail with
its line taken away. Tier: code-read, compiled.

**Breaking**, for an app that puts Scion into its own activity: `ScionHost.loadNativeLibrary` now takes a `Context`. SCION035 names a host
app that still loads the library by itself.

**The script for the emulator passed what it had not looked at.** Against an `adb` that answers nothing, 20 checks and 3 measurements of the
old one passed. A read that comes back empty is now a failure, and `nothing_passes_when_nothing_can_be_read` holds it: all of them fail.
It also built the example under another package name, because it was started from the root of the repository.

**A test that failed on a busy machine**, `notifications_jvm_tests` with "wanted given up, got message", had an order wrong and not a time limit: it
threw away what the system had heard before that had come, and took it for the end of the next push. With the end made to come late the old
test fails in that way and the new one passes, an event that never comes still fails, and all 13 faults put back into the runner are found.
Through `cargo test`: passed. **Under real load, which is where it failed: *not executed*.** What is shown is that it passes with the late end that makes
the old test fail. Every whole gate runs it under load, and the next one that has the repair in it settles that. Runs that failed since then
with the same words had a base without it: the line of the repair is not in the program that ran.

## After the third reading of 1 January 2027

The reader looked at the corrections of the 17 points and at nothing else: no critical fault, **four major ones**, ten minor. They put 28
faults back and 26 were found; the two others are points 12 and 15, which rested on reading. **The worst of it was new, and made by the
correction of point 9.**

| | Fault | Held by | State |
|---|---|---|---|
| M1 | Android: one share that hangs lost every share after it until the process ended. The copy was made under the lock. The runner before did not do that | `shared.txt`: ten shares arrive beside one that hangs, eight that give nothing lose their places to one that does, half a file of a dead process takes no room | passed, JVM. The runner before these corrections fails it |
| M2 | A name said in `on_launch` signed the last person out, left what a screen names with `cx.forgets`, and the log said that it was cleared | the log, the guide and the next `signed_in` say what is left. **In part**: see below. Its first correction was wrong: see [F0](#after-the-fourth-reading-of-1-january-2027) | passed, headless |
| M3 | A sign-out that was tried again named nothing while the work of `carry_on` still wrote | `a_sign_out_stops_what_carries_on_also_before_it_has_begun`: named until its thread has ended, also after it said that it is done | passed, headless |
| M4 | A host app on Android was not told where to load the library, and lost silent pushes while it was closed | both guides say `Application.onCreate`, with the lines. Loading it in `attachBaseContext` no longer throws | the loading passed, JVM; the guides are words |
| 5 to 7 | Transfers: one that was nearly there was given up, one went on for seven days, and one whose file is gone too | `transfers.txt`, with the servers of the reader | passed, JVM; **two could write one file**, see [the fifth reading](#after-the-fifth-reading-of-1-january-2027) |
| 8 | An old answer lost its time when something else had woken the app | `who_asks_second_waits_for_the_answer_that_is_being_given_again` | passed, headless |
| 9 | A button pressed twice was given twice | `notifications.txt` | passed, JVM |
| 10 | The phone registered by itself after everybody had signed out | `a_registration_that_could_not_end_is_ended_by_a_later_start` | passed, headless |
| 11, 12 | `push::person()` is `None` in `on_launch` for everybody; the guide threw an answer away | the log and the guide say it; the line of the guide looks at the answer | words |
| 13 | SCION035 warned about a right app and missed wrong ones | `how_it_is_written_makes_no_difference` | passed, headless |
| 14 | `{:?}` of a launch reason and of a notification had their words | `no_log_has_what_was_typed_or_what_a_push_said` | passed, headless |
| point 12 | no test | `a_second_tap_leaves_no_answer_behind`, which compares source text | passed, source text |
| point 15 | no test | `mac_push`: the delegate is given the session of another library | passed, catalyst |

Each of these tests was seen to fail with its fault put back, and to pass without it: 32 faults in Java and 43 in Rust, the author's own, over all four readings.
The one in which two threads race was put back six times and found six times.

**Major 2, part B** was *not begun* when this was written, and is [below](#what-a-sign-out-without-a-screen-owes). Every sign-out without a screen skips what a screen named, also one that a silent push calls; `left` names "the
screens" then. Until the app says while it runs who is signed in, or if the process ends before, that stays on the phone. A note on the
disk that a sign-out is owed, which the host makes up for when a screen is built, is designed and *not begun*: it goes into the file that
holds whose screens are kept. The guide names the gap.

**Two things that were said in answer to a question of the reader's were wrong**, and are corrected here. When a push starts a host app that has
only the fragment, the framework cannot load the library: it does not know its name. And who is signed in can be affected: an `on_launch` that
falls back to a default name and passes it to `signed_in` signs the real person out, at each such start.

**What a test costs that asserts on wording.** `whose_phone_tests` looked for "nobody is signed in until" in the log and failed when the sentence
was made truer. It is no defect, but it is the price: what the log says is asserted there because it is the only thing that the developer gets,
and the same test holds the behaviour by who is signed in and what was given to whom.

**A test that prints no count looks like one that never ran.** The script that puts the faults back asks that a test passes without its fault,
and took the count of the test runner for it. `mac_push` needs the main thread and has no runner, so it passed and was taken for empty. What
is counted has to be something that the test itself says at its end.

**The example taught the fault it was made to show.** `examples/notifications` read an error of the storage, and nothing at all, as "signed
in", and wrote a list that it could not read over with one line. Nobody is signed in there now until somebody has signed in, and an error is no
yes.

## On an Android emulator, 1 January 2027

Google's own image without Play, Android 16 (API 36), three buttons for the navigation. **Tier: emulator.** The run that counts has the package
**`74a45c28ed177a7a…`** (SHA-256), built from `44c9c091` on `529b88a5` with the runner of the same sources. What came after it in this series is
the command line tool and this record, and neither is in the package. **It counts for a head with this runner and with these Rust sources, and
for no other**: the digests in `scion.lock` answer for the runner alone. Four runs before it had earlier packages and say nothing about this
one. One of them failed two checks: the shade had not opened, and the script took a notification that was there for one that had not come.
Why it stayed closed was not found; the script looks now.

`scripts/android-notifications.sh`, all fifteen parts: **86 checks, 0 failed.** What a hand does and an eye reads went through the device
tools, also the starts with extras; `adb` installed, set the clock, restarted, ended processes and read files.

| Part | What was seen | State |
|---|---|---|
| `answers` | A typed answer arrives with the app closed, and one that opens the app has its text. A handler of twelve seconds ends and is not called unresponsive. An answer whose process was ended is given again after 114 seconds, and its handler comes to its end | passed |
| `whose` | After a start by the icon it is still the next person's phone; a push for the one before is dropped and opens nothing | passed |
| `transfers` | A `POST` whose job was stopped and whose process was killed reached the server once; an upload no job is long enough for ended after five beginnings | passed |
| `many` | The 65th reminder is refused. Android has 64 alarms, none after a force stop, and 64 again after the next start | passed |
| `closed` | A typed answer starts a download and its end shows a notification, with no screen in between | passed |
| `strangers` | Another app may say where to go. Android refuses it the receiver: "Permission Denial" | passed |
| `shared` | A text is taken, and a path of the app's own files is not | passed |
| `accounts` | After a sign-out nothing is shown and nothing waits, also after the next start | passed |
| `reminders` | It comes at its time, its button is heard, and it comes again tomorrow | passed |
| `clock` | What a set clock went past is shown; half past eight is another moment in another time zone | passed |
| `stop` | The alarm is gone after a force stop and is back after the next start | passed |
| `taps` | Warm, cold, and behind the sign-in | passed |
| `leave` | An export of twelve seconds ends with the app out of sight | passed |
| `restart` | The reminder is set again, the requested work is still requested, and it runs with no screen | passed |
| `late` | With the process ended: 2 seconds late awake, and 6 in the deep sleep | passed |

Nothing crashed. No part needs Google Play services.

**Found in the first round: Android froze the app in the middle of an answer that was given again.** Android waits for a receiver, and ten
seconds after it stopped waiting it freezes the process: no thread runs, and nothing is told. An answer whose process ended is given again
after a minute, by an alarm. The backend began with it as soon as it was installed, and the receiver then asked a second time, found nothing
left and said that it was done. So a handler of twelve seconds stood still after ten: the process started at 05:21:26.6 and was frozen at
05:21:37.1. The app saw the handler begin and never end. Nothing was lost, the answer stays on the disk, and the work goes on whenever
something wakes the process. No test on a desktop could show it: a JVM freezes nobody. Now everybody who asks waits until the last answer is
dealt with, up to 50 seconds. `who_asks_second_waits_for_the_answer_that_is_being_given_again`, with the fault put back, fails
with "the system must wait while the handler is at work"; and the second round saw the answer come to its end.

**How long carried work goes on**, measured there: an app that was left for the home screen is frozen after about 70 seconds, and about ten
seconds after two other apps were opened. The guide said "while the process lives", and has these numbers now.

**Open design item: carried work on Android.** Really carrying such work on needs a job of the system's. That is `JobScheduler`, which is in
the platform's SDK: it needs no androidx, and the runner can have it. Not begun.

**The script had faults of its own in the first round**, told apart by what the system had written: it counted alarms that were taken back,
typed before the field had the focus, did not unfold a silent notification, restarted before Android had written its jobs down, and looked for
the refusal of a stranger in the wrong list.

## An app with Live Activities on a Mac

`scion verify --native` could not build one: Apple has no ActivityKit for a Mac, and the adapter of the plugin did not compile there. It now
answers there that a Mac shows none. With it the example's screens passed the native check, in one look of eleven. Tier: catalyst.

## After the fourth reading of 1 January 2027

Somebody read the corrections of the third reading alone. Its question was whether the correction of M1 had brought another fault. **It had, a
small one, and the correction of M2 had brought a major one.**

| | Fault | Size | Held by | State |
|---|---|---|---|---|
| F0 | **New, major**: after a name said in `on_launch`, the next `signed_in` signed out again, and what the new person had saved by then was deleted. From a thread without a screen it did so every time, and lost the name while it answered `Ok` | needs an app that names somebody else in `on_launch`, which the guide forbids and once advised, and that saves the new session before it calls `signed_in` | `what_a_screen_named_is_told_and_nothing_of_the_next_person_is_lost`: the three cases of the reader | corrected; passed, headless |
| F1 | New: a file that opened after its share had lost its place was never closed | one open file each time, until the garbage collector takes it | `shared.txt`, "what opens too late is closed" | corrected; passed, JVM |
| F2 | A share that had stalled kept its room, also after the minute in which it would lose its place. What came after it and did not fit was lost | needs shares that stall, and what waits for the app, to come within one more of **2 GB**. Shown with a limit of 100,000 bytes | twenty photos after one that stalls | the count: passed, JVM. **The room on the disk: failed**, see [the fifth reading](#after-the-fifth-reading-of-1-january-2027) |
| beside F2 | An app that gives a byte now and then was never silent, and bytes were counted before the limit was looked at, so that one could take another along | small | the same with one that drips; two that fit alone and not together | corrected; passed, JVM |
| F4 | An old answer whose handler never returns made every later silent push late, 25.0 seconds each time. That it is new was read from the diff | nothing is lost; until the process ends. Measured with the limit of iOS; 17 seconds on Android and 8 for a button are read | `an_old_answer_that_hangs_holds_the_others_up_for_its_own_time_and_no_longer` | corrected; passed, headless |
| F5 | Work of `carry_on` that the system had never begun was named at every sign-out, and "can still write" was said of it | shown with a carrier that never begins it; whether iOS leaves work like that: *not executed* | `a_sign_out_stops_what_carries_on_also_before_it_has_begun` | corrected; passed, headless |
| F6 | SCION035 warned about six right apps, two of them ordinary: `on_launch` that calls a helper. And it missed four wrong ones | a warning, and one at a right app teaches to pass over it | `a_right_app_is_left_alone_and_a_wrong_one_is_found_through_its_helpers`. It follows who calls whom now, and what `main` has run before the app does. Where two functions have one name or somebody unknown calls one, it says nothing | corrected in two steps: the first version let a start through that comes too late, which its own tests found; passed |
| F7 | The example could leave somebody half signed in, when one of two writes failed | read | `enter` in `examples/notifications` signs out then | read |
| N4 | No test reached a job service without an application | a planted fault that was not found | `runner_jvm_tests.rs` | corrected; the fault is found as it was planted, JVM |

**A claim of the author's about the size was wrong.** The limit is also half of what is free on the phone, and it was said from reading that line
that one video is enough on a phone with 400 MB free. It was said to be read and not run, and was passed on by the coordinator as a
correction of what had been measured. The reader ran it: each share measures again, and what is on its way is added to
that half, so photos of ordinary size arrive there. Only the 2 GB are reached in this way.

A first correction had the shares wait for each other's room. It passed, and was taken out again: that is a lot of new machinery for a small
fault, in the one file where a correction had brought a new fault twice. **Open:** a share for which there is no room is taken and then lost.
The log says so; neither the app nor the user hears it. That needs a call of its own. And 32 shares of apps that hang while
they open a file still keep everybody else out for as long as they hang: it takes an app that means harm.

**F0 was corrected by going back.** `signed_in` clears nothing any more for somebody who is gone already; it says what was left, once. What
was made in the correction of M2 to clear it was the third correction in this area that took something from somebody. What has to be cleared
late is part B, with a note on the disk, and only for what the screens had named.

**What held none of it.** The reader put 45 faults into the code that was handed in: 30 were found by a test that names them, 2 by one that only
ended in an exception, and **13 were not found**. The code was right at those places and nothing would have noticed if it had stopped to be.
Six are in the runner (J5, J7, J8, J9, J11, J13): all six are found now, two as they were planted (J8, J11) and four adapted to the lines as
they are, which is not the same evidence. N4 is found as it was planted. C3, P7, P8, E2 and E3 are found too, by tests of the author and with faults that say the same as the reader's. What P3 was about is gone.

**One fault had stopped being found, and the author had written that all were.** All 32 in Java were put back once more before this was handed
in, and "what came further counts as waste" passed: since a download that goes on costs nothing, the test of it did not reach that line any
more. A server that begins again each time reaches it, and is in `transfers.txt` now; the fault is found there. The code was right.

`examples/notifications/tests/unreadable.rs` holds what the example's commit was named after, and had no test for.

The test had a fault of its own: the files of its stand-in were in a map that threads read while it was written, and a ninth share came in
where eight are the limit. It was seen because a planted fault was "found" for a reason that had nothing to do with it.

## After the fifth reading of 1 January 2027

[The reading](fifth-reading.md) is beside this page, with its probes. Four of its findings are in the runner's share of this package, and the
code confirms all four.

| | Fault | Held by | On the Java before | Now |
|---|---|---|---|---|
| 1 | **A download could reach the app as complete with half of its bytes zero.** A job that had waited in vain took the name of the run that still lived out of the map, so the next one found nobody, and two threads wrote one file | `transfers.txt`: one is held while it connects, four jobs come after it, and the server is asked once | failed, JVM | passed, JVM |
| 2 | **A `POST` that had never connected ended as "may have arrived", and was dropped.** Made by the correction of point 5: "sending" was written down without a look at whether the job had been taken back | the same file: one is held while it connects, and one before its first byte, eight times | failed, JVM, with the reader's probe | passed, JVM |
| 6 | A share that was given up had no name on the disk any more and kept its room there, because its thread still had the file open | `shared.txt` has the file open as that thread has, and looks at its length | failed, JVM | passed, JVM |
| 10 | A transfer that the system refused left its file behind, with its headers | `transfers.txt`, with the two exceptions that Android throws | found by reading; the fault put back is found, JVM | passed, JVM |

**States that were wrong here.** Points 5 and 6 of the second reading, points 5 to 7 of the third and F2 of the fourth were "passed, JVM" or
better. What their tests ask for did pass, and the sentences beside them said more than that.

**Why the two harnesses saw none of it.** Their server answered at once, so each job was stopped after bytes had moved and never while it was
still looking for its server; the wait for the run before was never in vain. The room was counted from the names in the folder, and a file
that is deleted and open has none. The harness can hold a connection before and after it is there now, and has the file open itself. Ten
faults were put into the repaired Java, and each is found. The reader's two probes give the right answers over it: no wrong byte, no `POST`
lost, and nothing held by the 19 deleted files that are still open.

A `POST` whose process ends between the note on the disk and its first byte still ends as "may have arrived". That is the side to be wrong on.
**Open, by reading:** a transfer that the app gives up in the instant before its file is made can leave that file behind, without a name for it.
How often a phone gets to 1 or 2: *not executed*. Findings 3 to 5 and 7 to 9 are not of this package.

## What a sign-out without a screen owes

Part B of major 2 of the third reading. `crates/scion-platform/src/storage/owed.rs`, and `scion_core::finish_sign_out`, which is of another
workstream.

1. A sign-out without a screen writes a note before it clears anything, because its process can end in the middle.
2. The first start that builds the app takes the note away, then clears what the app names with `cx.forgets`, and the app starts over. That
   is at the beginning of the first frame, before any event of it. If the note cannot be taken away nothing is cleared.
3. If everything went, nothing stays. If not, a mark stays, and **no later start tries it again**. `may_hold_former_data()` tells the app.
4. A later sign-out that leaves nothing takes the mark away.

**Who is signed in before the builder runs decides, and not who is named by it.** An app that finds the last person's session still there may
say her name while it is built; that is what is cleared, and no new sign-in. And **the sign-out that `push::signed_in` does by itself owes
nothing**: an app that names somebody else in `on_launch` may have that person's session on the disk already. To clear it then was fault F0.

| | Held by |
|---|---|
| The next start clears, and the one after it nothing | `owed_sign_out_tests.rs`, each step a process of its own |
| A part that fails once is not tried again when it would work, with the next person's session in its place | the same |
| A note that cannot be taken away clears nothing, now or later | the same, over a disk that refuses |
| A process that ends in the middle of the sign-out has left the note | the same |
| A sign-out on a thread while the app is open is finished in the next frame, and a second one only noted | the same |
| Nothing goes for somebody who is signed in, and a name of the builder is not somebody | `whose_phone_tests.rs` |
| What `signed_in` in `on_launch` signed out is not made up for | `whose_phone_tests.rs`, in the test of F0 |

**What ran, on 2 January 2027.** The tests of the table: passed, headless. Fifteen faults put into this part are each found. Both hosts
call it at the place that `runner_contract_tests.rs` reads in the source. In the iOS host it has not run: *not executed*.

On the emulator (Android 16), in the package `dcd4d1ca9c7cb80d…` from `1d874573`, with the repaired transfers and shares in it:

| Run | Checks | State |
|---|---|---|
| All sixteen parts | 96 | 94 passed. 2 in the new part `owed` were printed as failed and are *inconclusive* by themselves: one was read from the notification shade, which was still open over the app; the other asked two things at once |
| The part `owed` again, with the script corrected and the same package | 14 | passed |

`owed` signs Mia out from a typed answer with the app closed. The order that her screen had named is still there then, and noted. The next
start has nobody signed in, the order is gone and no note is left. What Ben looks at afterwards stays over the starts that follow. These runs
count for that package, and not for a head with other Rust in it. That a stopped run and the next one meet on a phone, as in finding 1 of the
fifth reading, was not brought about there: *not executed*.

**Limits:** the note and the mark are files of the app, so a phone that loses its power in the instant after the
note is taken away can find it again. What a sign-out could tell its caller is not in the mark. In a browser there is no sign-out without a
screen.

## Between these sources and the compiled runner

The commits that change Java do not carry the compiled runner. Until the next commit that rebuilds it, **an Android package is made from an
older `classes.dex`, builds, and behaves wrongly**: the Rust here relies on what the new Java does, such as saying where the app's files are
before the library is loaded, and nothing in the build notices that it does not. Not every such stretch is silent: where new Java of a plugin
is compiled against the runner, as for picking a contact, the same gap fails the build and says why. When you bisect, skip Android here or run
`scripts/build-android-runner.sh` first.

An emulator run is evidence for the runner that it ran on. The build gives the same three digests from the same sources in another folder, time
zone, language and at another time (shown on one computer with one JDK, and not on another computer, system or JDK), so the digest in
`scion.lock` says whether a head has that runner.

## Not done, and why

- **The whole gate** on the head that was handed in: *not executed*. `scion verify --native`: one look of eleven.

- **Delivery by Apple** and a token: *blocked*. The owner's step: an App ID with Push Notifications, a profile made after that, and
  a push key for the server.
- **Delivery by Google**: *blocked*. The owner's step: a Firebase project and its `google-services.json`.
- **On a phone**: *not executed*. Background tasks, throttling, and `carry_on` as iOS 26 shows it, can only be seen there.

## What running it found

- **An app with an extension could not be built for the Simulator from Xcode.** The generated `Info.plist` always named the iPhone's
  platform, and Xcode refused every extension in it.
- iOS has the tree built twice when an app is left, for its pictures in light and dark. A question that a screen had asked was
  asked again. It has to be over once it is answered; the example does it, and the guide says so.
- In the list on the Lock Screen a tap on an entry of an open group only hints: a swipe to the right opens it.
