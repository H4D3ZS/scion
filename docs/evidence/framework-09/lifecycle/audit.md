# Application lifecycle: what each host does

A7, 2026-12-29. The code was read at `502a1a0`, before any change of mine. Paths are shortened: `app.rs` is
`crates/scion-ios/src/app.rs`, `jni_bridge.rs` is `crates/scion-android/src/jni_bridge.rs`, `Host` and `Activity` are
`ScionHost.java` and `ScionActivity.java` of `templates/android-runner`, `runtime.rs` is `crates/scion-core/src/runtime.rs`.

**Classes.** *Verified*: a committed run or test shows it. *Partial*: some of it works. *Defective*: it does something wrong.
*Missing*: nothing is there. *Delegated*: the OS does it and Scion rightly does not. *Unsupported*: refused on purpose.

**Tier.** Unless a row says otherwise it was **code-read**. The last column says what this work changed. "Written" means that the code
exists; what was compiled and what was run is in [design.md](design.md) §7.

## Summary

- **The four lifecycle events are sound.** Foreground, inactive, background and low memory reach Rust on both platforms, in order and
  once. The faults are around them.
- **Neither host could say why it was opened.** A tapped notification reached no router on either platform.
- **An app ended nothing on Android.** `onDestroy` never told Rust, so the runtime of a finished activity went on with its tasks,
  its timers and a reference to the dead activity until another one started.
- **An embedded screen had most of the defects**: one opening per process on iOS, no background event when the user leaves the host app,
  the lifecycle of its neighbour, and on Android the wrong tree after a theme switch.
- **Background work does not exist** on either platform.
- **P2's keyboard finding does not show a wrong inset** (§4).

## 1. States

| Part | iOS | Android | Changed here |
|---|---|---|---|
| Foreground, inactive, background | **verified** (Simulator and emulator at `61ed51c`, by the capability matrix). `app.rs:1237-1252` | **verified**. `Host:281-309`, `jni_bridge.rs:688` | no |
| The same, for an embedded screen | **defective**. Only the controller's own appearance is followed (`brownfield.rs:137`, `:146`). The user goes to the home screen, the runtime hears nothing, and no snapshot is saved. A controller also reported *its* events to a runtime another one was showing | partial. `ScionFragment` forwards resume, pause and stop | written |
| Low memory | partial. `observers.rs:85`. Clears glyphs and images | partial. `Host:337`. From Android 14 the only levels left are "hidden" and "background", so this fires on most trips to the background and not only when memory is short [general] | no |
| Launch: process | partial. Nothing runs before the first scene except `didFinishLaunching`, which does nothing for push (`app.rs:1286`) | partial. The library is loaded by the activity (`Activity:65`), so a process started for anything else has no Rust | iOS written |
| Scene or activity goes away | **missing**. No `sceneDidDisconnect:`. The runtime, its views and its tasks stay until a new scene replaces them (`app.rs:1372`) | **defective**. `Host:313` releases the views and does not tell Rust. `initialized` stays true, so a finished task still flushes into the released mounter (`Host:852`) | written |
| Scene or activity comes back | partial. A new runtime is built (`app.rs:1372-1376`) | partial. `nativeInit` builds a new one (`jni_bridge.rs:1168`) | reason reported |
| Termination by the system | delegated. There is no event on either platform for an app that is already in the background. The snapshot is written on the way there (`runtime.rs:314-331`) | same | no |
| Termination by a panic | **missing**. A release build aborts, so nothing after the panic runs: no lifecycle event, no snapshot. What was saved is what the last trip to the background saved. The panic hook does run | same. Android 11 and later can say so at the next start (`getHistoricalProcessExitReasons`); not used | design §6 |

## 2. Openings

| Part | iOS | Android | Changed here |
|---|---|---|---|
| Deep link, cold | **verified** by A11 (code-read of the whole path; `app.rs:1233`) | partial. `Activity:72-78` | one path |
| Deep link, running | partial. `app.rs:1254` | partial. `Host:866-873`. Of two that came before Rust was up, the first was lost (`Host:868`) | one path |
| Universal link | **missing**. No `scene:continueUserActivity:`, and `userActivities` of a cold launch is not read | delegated: an app link is an ordinary `VIEW` intent | iOS written |
| Notification tap, cold | **defective**. The delegate is set by `boot_state` (`app.rs:1412`), after the launch is over, and the scene's `notificationResponse` is not read | **defective**. The intent has no `ACTION_VIEW`, so it is ignored (`Activity:74`) | written |
| Notification tap, running | **defective**. Goes to `push::on_tap`, not to the router | **defective**. `Host:871` reads a data URI that is not there and sends an empty text | written |
| Scion's own notification | carries nothing | carries nothing (`Host:1000`) | written: `push::schedule_local_link` |
| Host app's notification delegate | **defective**. An embedded screen replaces it (`sdk/push.rs:124`) | not applicable | written |
| Link handlers across a rebuild | **defective**. The hook bus only grows (`hook_bus.rs:52`, Android `:44`). Every theme switch adds the new router's handler to the old ones, and each of those keeps its tree's inbox and waker, on Android with the activity behind it | same | written |
| Reopened from the recents | delegated | verified by reading: the history flag is checked (`Activity:76`) | kept |
| Restoration | partial. `Router::nav_state` and `persist_store` exist (`scion-router/src/lib.rs:1188`, `runtime.rs:340`). An app has to connect them, and no host tells it that this is a restoration | same. `onSaveInstanceState` is not used | the reason is written; the rest is the app's |

## 3. Changes around the app

| Part | iOS | Android | Changed here |
|---|---|---|---|
| Rotation, size, text size, dark mode | verified in earlier milestones | verified in earlier milestones, for the changes in `configChanges` (`AndroidManifest.xml:23`) | no |
| Language, layout direction, bold text | the app is restarted by iOS [general] | **partial**. Not in `configChanges`, so the activity is built again and every signal is lost | no |
| Dark mode in an app that does not watch it | **defective**, found by A6: the tree is built again on a fresh runtime, and UIKit flips the traits while it takes its switcher pictures | same rebuild, without that trigger | A6 |
| Theme switch in an embedded screen | sound: the state keeps its builder (`app.rs:121`) | **defective**. The rebuild always took the app's root builder: an embedded screen turned into the app, or nothing happened when there was none (`jni_bridge.rs:818`) | written |
| Low power | verified by reading: `observers.rs:68` | verified by reading: `Host`, `registerDisplayObservers` | no |
| Thermal state | partial: can be read, no event (`sdk/device.rs:69`) | partial, the same (`Host:1218`) | no |
| Connectivity | partial: `sdk::network::on_change`. The subscription ends when it is dropped, and nothing tied it to a screen | same | written: `cx.own` |
| Permission changed in the settings | delegated. iOS ends the app for privacy permissions [general]; the app asks again when it comes to the front | delegated, as iOS, when one is taken away [general]. The answer to a dialog goes to the hook bus and nobody listens (`hook_bus.rs:17`) | no |
| Audio interruption, headphones pulled out | **missing**. A recording sets the session (`sdk/audio.rs:164`) and nobody listens for its end | **missing**. Audio focus is never asked for | no |
| Notch when the phone lies on its side | sound: safe area insets | **defective**. Only the system bars were read (`Host:686`), so from Android 15, where an app draws under the cutout, content went under the camera | written |
| Keyboard before Android 11 | not applicable | **defective**. Reported as 0, and its height was added to the safe area instead (`Host:693-698`), which lifted screens that never asked to be | written |
| Keyboard from Android 11 | not applicable | see §4 | no change |

## 4. The keyboard inset P2 reported

P2 measured on `scion_accept_api36`: the system's keyboard is 912 px, the probe's root ends 482 px above the bottom edge, so the host
"pads 482 px instead of 912". **The second does not follow from the first.**

- Every child of the probe's column has a fixed height. In P2's own committed view tree
  ([keyboard-view-tree.json](../../framework-08/android-runtime/keyboard-view-tree.json)) the last one ends at 1711 px. With the column's
  4 dp of padding (11 px) that is 1722 px, exactly the height the root had with the keyboard open.
- So the root was at its minimum. A flex child does not shrink below its content. 2340 − 136 − 1722 = **482**. Every inset from
  482 px up gives that frame, 912 px too.
- With the keyboard closed the root is 2072 px, so it did shrink by 350 px, as far as it could.

The number shows that the inset was **at least** 482 px. It does not show that it was wrong. The two causes P2 offered (`adjustResize`, the
layout listener) explain a difference nobody has seen yet.

What is wrong for the user is real, but it is the probe's: content that cannot shrink and cannot scroll is behind the keyboard. In an app
the page is a scroll view.

**Status: inconclusive until `kb=` is read on the emulator.** The probe that is installed can show it: it prints the viewport when its
tree is built, and its `push` button builds it again. A host test shows the ambiguity
(`the_root_cannot_measure_a_keyboard_taller_than_the_room_it_can_give`, written).

P2's second finding stands: `cx.viewport()` in a builder does not follow the keyboard, and `scion-ui/src/composer.rs:44` relies on it.
It belongs to A6's work on what a builder tracks.

## 5. What ends with a screen

The scope of a routed screen (`scope.rs`) already took its signals, stores, tasks, effects, frame loops and `on_lifecycle` handlers with it, and
`tests/keyed_tests.rs` shows it. **Verified (unit test).** The gaps:

| Started by a screen | At `502a1a0` | Changed here |
|---|---|---|
| `after_ms`, and `sleep_ms` in a task | Did not run, but stayed on the clock until it was due (`runtime.rs:2461`). A pending timer keeps the display link at full rate (`app.rs`, `demand`), so a closed screen could keep the phone awake | written: cancelled |
| `on_play_end` | **defective**. Ran after the screen was closed (`runtime.rs:2523`) | written |
| Device subscriptions | Nothing to give them to. `NodeBuilder::on_dispose` works, on a node | written: `cx.own` |
| A store given to `persist_store` | The snapshot would read a disposed store and panic (`store.rs:875`). Low: `persist_store` is on `Runtime`, so a screen cannot call it, and an app has to pass the store out | written |
| `Runtime::schedule_after`, `schedule_interval`, `schedule_debounce` | Not scoped. They are on `Runtime`, for the app | documented |
| `cx.ui_poster()` | Not scoped, and it should not be: an upload that ends after its screen may still have to tell the app | no |

## 6. Background facilities

| Facility | iOS | Android |
|---|---|---|
| Short refresh, long processing | **missing**. Written here over `BGTaskScheduler` | **missing**. Designed for `JobScheduler`; blocked on the manifest generator |
| Transfers that outlive the app | **missing**. One default session (`net.rs:117`) | **missing** |
| Finishing work after the user leaves | **missing**. No `beginBackgroundTask`. The snapshot does not need it: it is written inside the callback | delegated: the process goes on for a while [general] |
| Silent push | **missing**. Five catalogue plugins ask for the mode and no method receives it | **missing** |
| Timers in the background | Unsupported, on purpose. `sleep_ms` and `after_ms` follow frames, and a step is at most 100 ms (`display.rs:127`), so time in the background does not count. A one-hour `sleep_ms` that is interrupted ends an hour of *looking at the app* later | same |

The catalogue entry `background-tasks` puts `com.example.app.refresh` in an app's `Info.plist` with nothing behind it
(`catalog.toml:3800`). It should go; that file is not mine.
