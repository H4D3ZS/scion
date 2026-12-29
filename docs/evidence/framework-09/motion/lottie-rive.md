# Lottie and Rive

A4, 2026-12-29. A design. **Nothing was built or run.** It uses the bridge of A14 ([design](../plugin-bridge/design.md)), which has not compiled yet either.

## Decision

- **The vendors' native players, mounted with `cx.platform_view`.** Scion does not get a player of its own. Neither is bundled: an app that adds the plugin pays for it.
- **Lottie first.** It is small, and plays a file. Rive is an interactive runtime with its own renderer, and costs an Android app about 3 MB of download for the processor and 1.6 MB of classes.
- **For most things neither is needed.** `keyframe_track`, `sequence` and `.follows(..)` cover what an app does with its own views. A plugin is for a designer's file.

## The two

Read on 2026-12-29 from GitHub, Maven Central and the packages themselves.

| | Lottie | Rive |
|---|---|---|
| Licence | Apache-2.0 | MIT, for the runtimes. The editor that makes the files is a commercial service |
| iOS, latest | 4.6.1, 13 June 2026 | 6.32.1, 21 December 2026 |
| iOS archive | 55.2 MB dynamic, 30.6 MB static | 158.5 MB |
| iOS, lowest | 13 | 14 |
| Android, latest | 6.7.1, 31 October 2025 | 11.17.2, 5 December 2026 |
| Android library alone | 0.43 MB, no native code | 14.0 MB: 1.6 MB of classes and, for each processor type, 3.0 to 3.3 MB compressed (7.8 MB unpacked on arm64) |
| Android with all it pulls in | 7.5 MB, 44 files | 24.4 MB, 43 files, Compose runtime among them |
| Android, lowest | 16 | 21. The runner needs 24 anyway |
| Archived? Last commit | no. iOS today; Android 15 February 2026 | no. Today, on both |
| Open issues | 47 iOS, 97 Android | 66 iOS, 109 Android |
| Privacy manifest | yes | not looked up |
| Reduced motion | plays the marker named *reduced motion*, if the file has one | not looked up. The app has to decide |

The sizes are downloads, **not what an app grows by**. The archives for iOS hold every platform. Lottie for Android is the quiet one: no release for 14 months.
The catalogue pinned Lottie 6.6.0 and Rive 9.11.0, which is two major versions behind.

## The table

The catalogue lines, in the grammar of the bridge. It was [a patch for `wip/a14-bridge`](patches/lottie-rive-catalogue.patch); the catalogue has it since 2026-12-30, without the defect `no-view` and with a note on Rive.

```toml
# lottie
operations = [
  "animation view",
  "play call main deadline=none player:text from_progress:float? to_progress:float? times:int? speed:float? -> finished:bool",
  "pause call main player:text -> progress:float",
  "seek call main player:text progress:float -> nothing",
]
# rive
operations = [
  "canvas view",
  "set_input call main player:text input:text value:json -> nothing",
  "fire_trigger call main player:text input:text -> nothing",
  "watch_events stream main ordered player:text -> event:text properties:json",
]
```

| Question | Answer |
|---|---|
| Which view does a call mean? | The one mounted with `"player": "<name>"` in its parameters. The bridge has no way to name a view, so the adapter keeps a table. An unknown name is *not executed*, `no_player` |
| What replaces `load`? | The view's parameters: `asset`, and for Rive `state_machine`. A file that cannot be read is an adapter error, never an empty rectangle |
| When does `play` end? | With the animation: `finished` is false when something interrupted it. That is why it has no deadline. Dropping the call stops the player |
| Two calls of `play`? | The second ends the first, with `finished: false` |
| Which Rive API? | Inputs, triggers and events are its *legacy* API: `RiveAnimationView` and `RiveViewModel` are deprecated in 11.17.2 and 6.32.1 in favour of data binding, and are to be removed. The entry has a note. Whoever writes the adapter looks at data binding first |
| `value:json` for a Rive input? | It is a number or a yes and no. Anything else is *failed*, `bad_input` |
| Why is the Rive stream *ordered*? | An event can be a tap on a button inside the drawing. Losing one is worse than being late |

## What the adapters mount

| | iOS | Android |
|---|---|---|
| Lottie | `LottieAnimationView`, from the `lottie-spm` package: the main repository is over 300 MB | `LottieAnimationView` |
| Rive | `RiveViewModel` and its view | `RiveAnimationView`, after `Rive.init` |

The names were checked on 2026-12-30 in the vendors' sources at the versions above: `play(fromProgress:toProgress:loopMode:completion:)`, `setMinAndMaxProgress`, `setRepeatCount`, `setSpeed`, `setBooleanState`, `setNumberState`, `fireState`, `addEventListener`.

## Rules

- **Do not drive a player from the engine frame by frame.** Each `seek` is a message in JSON to the main thread. A scroll-linked Lottie would send one for every frame. Let the app `seek` on settled offsets, or do it inside the adapter.
- **The view itself moves with the engine** like any other: `.follows(..)`, entrances and exits work on the slot.
- **Reduced motion.** The Lottie adapter leaves the vendor's default on. The Rive adapter should start paused when `scion::motion::reduced_motion()` is on, unless the app says that the movement is the content.
- **Ending.** The view stops its player when it is unmounted (`PlatformViewHandlers::unmount`), and a pending `play` ends as interrupted.

## States today

| What | State | Needs |
|---|---|---|
| The table in the catalogue | not executed | the bridge to compile |
| Adapters with bodies | missing | the bridge, then a device |
| A player inside an app | **unsupported** | the build path of [design.md](../plugin-bridge/design.md) §11: neither Xcode nor Gradle is given the package yet |
| Web | **unsupported**: `platforms` has only the phones. Both vendors have a player for browsers | a decision |
| Frame cost of either | blocked | a phone |
