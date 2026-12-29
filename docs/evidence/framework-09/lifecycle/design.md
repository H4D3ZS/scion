# Application lifecycle: design

A7, 2026-12-29. Companion of [audit.md](audit.md). The code is built and tested on the
host and compiled for both platforms. **Nothing here has run on a phone, a simulator or an emulator**; §7 has the results.
`[Apple]` and `[Google]` are their documentation as A11 and A13 cite it. `[general]` is general knowledge, not looked up.

## 1. Two kinds of news

| | `LifecycleEvent` | `LaunchReason` |
|---|---|---|
| Says | which state the app is in | where the user, or the system, wants it to go |
| Carries | nothing | a link, a notification and its payload, a task |
| A repeat | is dropped | counts: the user did it twice |
| The app hears of it with | `on_lifecycle` | `launch_reason()` while it is built, `on_launch` afterwards |

`LaunchReason` is `User`, `Link`, `Notification`, `BackgroundTask` or `Restored`, and can grow (`#[non_exhaustive]`). Every variant has a
producer in a host. A silent push is not in it, because no host receives one yet.

## 2. One way in

```
UIKit scene options ─┐                                        ┌─► on_launch handlers
UIKit open URL ──────┤                                        │
universal link ──────┼─► Arrivals ─► runtime is up? ─ yes ─► dispatch_launch
notification delegate┤   (claims      │ no: waits            │
Android intent ──────┘    each tap)   └─ read by the builder  └─► its link ─► OPEN_URL / NEW_INTENT ─► router
                                         as launch_reason()                                    (behind the sign-in gate)
```

- **A tap becomes a link.** The router keeps the one subscription it had, so a notification passes the sign-in gate, waits while it is
  closed, and needs no code in the router. The payload names the link in one key, `link`, on both platforms and for local and remote
  notifications.
- **A tap counts once.** iOS reports a cold tap to the notification delegate and in the scene's options. The claim is the notification's
  identifier and the moment it was delivered, so tomorrow's tap on the same reminder is a new one. Swiping a notification away is no
  opening.
- **The input is not trusted.** The Android activity is exported, so any app can send any intent. A link only navigates. An intent whose
  extras cannot be read still delivers its URI.
- **A host app keeps what is its own.** Scion sets the notification delegate only when there is none, and an embedded screen gets its
  links from the host (`brownfield::open_url`, `scion_embed_open_url`).

**For A17:** a cold launch now builds the tree with `launch_reason()` set, and the router gets the link after the first flush, through the
subscription it has. `every_route()` can therefore reach a cold-launch route by firing the link into a built router; the hosts do the same.

## 3. State machines

### iOS

```
process ─► willFinishLaunching: notification delegate, background task handlers (once per process, no runtime)
             │
             ├─ started for a background task ─► its handler runs ─► suspended. No scene, no runtime.
             ▼
        scene connects ─► openings read ─► runtime built (User | Link | Notification | Restored) ─► openings delivered
             │
             ▼
   ┌─► active ◄──► inactive ◄──► background ─► snapshot saved ─► suspended ─┬─► scene connects again: Restored
   │   Foreground    Inactive      Background                               ├─► scene disconnected: runtime ends
   └──────────────────────────────────────────────────────────────────────  └─► process ended, without a word
```

### Android

```
process ─► activity created ─► library loaded ─► opening left for Rust ─► first layout ─► nativeInit: runtime built ─► delivered
             │                 (Restored when there is saved state)
             ▼
   resumed ◄──► paused ◄──► stopped ─► snapshot saved ─┬─► activity destroyed ─► nativeOnDestroy: runtime ends
   Foreground   Inactive    Background                 └─► process ended, without a word
```

A new activity can be up before the old one is destroyed, so `nativeOnDestroy` ends a runtime only if it drew into that host, and an
opening that the new activity brings is held (`Arrivals::hold`) until its own runtime is built. Without that the old tree got the link and
the new one opened as `User`.
**This changes something:** finishing the activity with Back ends the tasks it had. Before, they ran on with nobody to tell. Work that has
to finish belongs in a background task.

### An embedded screen

One runtime per process, for the controller on screen.

| It finds | It |
|---|---|
| no runtime | boots one |
| the runtime of a controller that is gone, or is not in a window | ends that one and boots its own |
| the runtime of a controller on screen, or the app's own | waits, and looks again when it has appeared |

Going back to a screen that lost the runtime builds it again from its props; its state is gone. Two at a time needs two runtimes and is
A2's. The runtime also ends when its controller is released, and it follows the host app to the background.

### Screen and component

A routed screen is a `keyed` child. When it is closed: its nodes and effects go, what was given to `cx.own` is dropped (while the signals of
the screen still exist), then tasks, timers, lifecycle and launch handlers, stores and signals. A frame loop ends at its next tick.

## 4. What is left to the system

Killing the process, showing notifications, choosing when a background task runs, asking for permission, giving permission back, holding
timers while the app is suspended. Scion does none of these again.

## 5. Background work

`scion_core::background` is process scope: a handler gets storage and network, no signals, no router. Handlers are registered before
`run_app`. The registration closes when the launch does, and its list is handed out once, because **iOS ends an app that registers an
identifier twice** [Apple]. A task is finished exactly once, whoever is first: the handler, the end of its time, or a handler that returned
without a word, which counts as failed.

| Restriction | How it is kept |
|---|---|
| The system decides when and whether [Apple] | The call is `request`, not `schedule`. `Ok` means accepted |
| One refresh and ten processing requests may wait [Apple] | The system's refusal is passed on in words |
| Identifiers must be in `Info.plist` [Apple] | A missing one is named in the console of a debug build |
| About 30 s for a refresh; processing ends when the phone is picked up [Apple] | `is_expired()`. The host reports the end of the time itself |
| Nothing runs after the user swiped the app away [general] | documented |
| `submit` is deprecated in iOS 27 [Apple] | Still used. It is the call that every supported version has, and it answers at once. To be changed when the bindings know the new one |

**Android, designed and not built.** `JobScheduler` is part of the platform; WorkManager needs androidx, which the runner does not bundle. It takes:

1. `ScionJobService extends JobService` in the runner: loads the library, calls `background::run`, answers `jobFinished`. `onStopJob` is
   `Expiry::expire`.
2. This in the generated manifest, only for an app that declares a task:
   `<service android:name="dev.scion.runner.ScionJobService" android:permission="android.permission.BIND_JOB_SERVICE" android:exported="false" />`
3. A place in `android_entry!` for the app's launch function, since `JNI_OnLoad` is where a process without an activity starts.

**Written since, not run**: [native-ui/android.md](../native-ui/android.md) §1. The same service is what A13's killed-state messages need.

**Transfers that outlive the app** (background `URLSession`; `DownloadManager` or a user-initiated job on Android) belong to A9's network crate.
The launch side is the function above.

## 6. When a release build panics

`panic = "abort"`: the hook runs, then the process ends. No firewall, no lifecycle event, no destructor. So:

- The app keeps what the last trip to the background saved. Data that must survive has to be written when it changes.
- **Do not save the snapshot from the hook.** The state may be the reason for the panic, and it would be restored at every start.
- The crash report can be written there. `crash.rs` hands its report over in `guard`, after `catch_unwind`, so nothing arrives in a release
  build. Calling the sink from the hook when `cfg!(panic = "abort")` is the fix. It is the crash-reporting half and I have not touched it.
- At the next start Android can say how the last run ended (`getHistoricalProcessExitReasons`, Android 11). iOS says so a day later, through
  MetricKit [general]. Neither is used.

## 7. Outcomes

Six states: passed, failed, unsupported, not executed, blocked, inconclusive. Run on 2026-12-29 on the tree of the commit that added this
code, in a checkout of its own. "Passed" is for the tier in the row and no higher one.

### Background facilities

| Facility | iOS | Android |
|---|---|---|
| Registration, one finish, expiry (the platform-free part) | passed (unit test) | passed (unit test) |
| Refresh task | compiles and links `BackgroundTasks`; not executed. The Simulator runs none [Apple], so this needs a phone | **unsupported**: `request` says so |
| Processing task | not executed, as above | **unsupported** |
| Background transfer | **unsupported** | **unsupported** |
| Silent push | **unsupported** | **unsupported** |
| Finishing work after leaving | **unsupported** | **unsupported**: nothing asks for time |

### Everything else

| What | Tier it can reach here | Outcome |
|---|---|---|
| `LaunchReason`, claims, delivery, disposal (`scion-core/tests/lifecycle_tests.rs`) | unit test | passed |
| Task registry (`scion-core/tests/background_tests.rs`) | unit test | passed |
| Handlers of a replaced tree, waiting links (both `hook_bus.rs`) | unit test | passed |
| Which embedded screen gets the runtime (`ios_common_tests.rs`) | unit test | passed |
| Intent to reason, keyboard before Android 11 (`launch_jvm_tests.rs`) | desktop JVM | passed |
| iOS host, all features | compile, Simulator target | passed. An app with `background` and `sdk-push` links |
| Android host, runner rebuilt and pinned | compile | passed. The library exports `nativeOnLaunch` and `nativeOnDestroy`, and `classes.dex` has them |
| Tap on a local notification: closed, in the background, in front | emulator | not executed |
| Link while closed and while running | emulator | not executed |
| Back, then open again: the old runtime is gone | emulator | not executed |
| The probe's root cannot show an inset above 482 px (audit §4) | unit test | passed |
| Keyboard inset on API 36 | emulator | inconclusive: `kb=` was not read, the emulator was off to save the battery |
| Keyboard inset before Android 11; cutout in landscape on Android 15 | needs other system images | blocked: one emulator, API 36 |
| Cold tap, universal link, scene disconnect, embedded screens on iOS | needs a phone | blocked |

The tests were also run against broken code: without the lines that end a screen's launch handlers and its persisted stores, that hold an
opening and that close the registration, four of them fail.
