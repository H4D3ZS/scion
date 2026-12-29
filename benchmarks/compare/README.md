# Scion vs Flutter (vs React Native)

Like-for-like measurements of Scion against the other cross-platform UI frameworks.
`flutter_bench/` and `rn_bench/` are Flutter and React Native twins of `scion bench`
(`crates/scion-ui/src/bench.rs`): the same four scenarios. Frame times come from **one instrument
in all three apps**: a main-run-loop `CADisplayLink` started at `didFinishLaunching`
(`ios_probe/ScionFrameProbe.swift` in the Flutter and React Native apps, its line-for-line Rust
port `crates/scion-ios/src/frame_probe.rs` in Scion), recording vsync-to-vsync intervals for the
measured seconds after a 2 s warm-up and printing `SCION_FRAMES {json}`. Statistics are
nearest-rank P50 / P95 / P99 / P99.9; every row says whether it came from a device, an emulator or a
simulator, and one table never mixes them; a frame is dropped when its interval exceeds the median frame
budget by 15%. Each app's own `SCION_COMPARE {json}` line adds work per frame and memory, and its
own frame count is kept as "app drop" (`tools/merge_frames.py`, `tools/table.py`).

**What the probe can and cannot see.** It runs on each app's main thread and counts display-link
callbacks that came late there. "0 dropped" means the main thread missed no interval. It does not
mean that every frame reached the display on time: the probe cannot see Flutter's raster thread,
React Native's JS thread, the iOS render server, or rows that are still blank.

Earlier versions of this file compared each framework's own counter: React Native's JS-thread
`requestAnimationFrame` (blind to UI-thread drops) and Scion's telemetry ring, which only reported
the last 300 frames (5 s at 60 Hz) of a 10 s window. Both biased the result; the numbers below
replace them.

| Scenario | Work per frame |
|---|---|
| `virtual_list_1000` | 1,000-row recycled list scrolled at 2,000pt/s, every frame |
| `theme_rebuild` | product page (title + responsive grid of 24 cards) rebuilt in the next of seven themes every 400ms |
| `hero_morph` | photo hero flight open / close every 700ms |
| `glass_shader_scroll` | 400 blurred cards with a live aurora shader, scrolled like `virtual_list_1000` |

## App size (measured 2026-12-10, release, arm64 iPhone, Rust 1.98.1, Flutter 3.47.9)

| App | Installed | Compressed (`zip -9`) |
|---|---|---|
| Scion `hello-lippie` (counter + auto grid) | 1.4 MB | 0.6 MB |
| Scion `scion-gallery` (every component, five flagship screens, seven presets) | 1.8 MB | 0.8 MB |
| Flutter `flutter_bench` (the four scenarios above) | 13.7 MB | 5.8 MB |

Flutter's engine alone (`Flutter.framework`) is 10.0 MB; Scion links only system frameworks.

## Business logic (measured 2026-12-10, M1 MacBook Air)

The same cart logic (add / remove / coupon / clear, totals) written as a Scion `Bloc`
(`logic/scion_cart`, depends only on `scion-core`) and as a pure-Dart model
(`flutter_bench/lib/cart.dart`, no Flutter import). Both run the same deterministic session and
agree on its result (400 units, 318,350 cents after 9,500 events).

| | Scion | Flutter / Dart |
|---|---|---|
| 1M events through the state container with a bound listener (best of 5, AOT) | 84.6 ns / event | 163 ns / event |
| Edit the logic file, rerun its tests (`cargo test` / `flutter test`, warm) | 0.26-0.31 s | 1.31-1.37 s |

Scion's store does more per event (selector and signal-graph updates) and is still 1.9x faster;
the logic test loop is about 5x shorter because no VM or test harness has to start.

## Frame times on the iOS Simulator (measured 2026-12-11, iPhone 16 Pro sim, M1, 60 Hz, 10 s each)

`benchmarks/compare/run_simulator.sh` (`FRAMEWORKS=`, `SCENARIOS=` to narrow it). **Caveat:**
Flutter only supports debug (JIT) builds on the Simulator, so its column is not comparable; use the
device table for Flutter. Scion runs its release build with `devtools`, React Native its Release
build (Hermes).

| Scenario | Scion p99 / dropped | React Native p99 / dropped | Flutter (debug) p99 / dropped | Scion work p99 | Scion memory |
|---|---|---|---|---|---|
| `virtual_list_1000` | 16.67 ms / 0 | 16.67 ms / 0 | 16.67 ms / 0 | 4.50 ms | 25.9 MB |
| `theme_rebuild` | 16.67 ms / 4 (see below) | 36.79 ms / 23 | 36.19 ms / 11 | 11.2 ms | 29.6 MB |
| `hero_morph` | 16.67 ms / 0 | 16.67 ms / 0 | 16.67 ms / 0 | 0.57 ms | 24.7 MB |
| `glass_shader_scroll` | 16.67 ms / 0 | n/a (empty screen) | 16.67 ms / 1 | 1.85 ms | 26.8 MB |

**Scion's `theme_rebuild` here was taken with a recorder that worked on the main thread when a frame dropped.**
Until `c09b04b`, `devtools` wrote up to 400 ops out as text for each dropped frame, which the other two apps have
no equivalent of. Measured afterwards on an M1, release, with today's version of the scenario, that cost 0.15 ms
of CPU at P95 and 0.18 ms at worst, and at most about 0.4 ms for a full 400 ops. A frame counts as dropped
2.5 ms past its budget, so the recorder is an unlikely cause of the 4; it was not in the work figure at all. The row was withdrawn
for a few hours on 2026-12-29 and is back with this note. It has not been measured again. Rows with 0 dropped
frames never ran that code. (`benchmarks/perf/app/examples/recorder_cost.rs`)

Work is Scion's Rust state + layout + native mount on the main thread (Core Animation's render
server is not included). Memory is Scion's `phys_footprint`; Flutter's debug RSS (280-340 MB) is
inflated by the JIT and React Native reports none.

## Hot reload (measured 2026-12-10, iPhone 16 Pro Simulator, both in debug)

Hot reload is a debug feature in both frameworks, so this Simulator comparison is like-for-like.
Each run edits one visible string and times request to applied frame: Flutter through
`flutter run --machine` `app.restart` (`tools/flutter_reload.py`, the bench app), Scion through
`scion dev --keys r` (`hello-lippie`, state preserved).

| | Scion | Flutter |
|---|---|---|
| Hot reload (3 edits) | 164 / 174 / 183 ms | 310 / 221 / 194 ms |
| Hot restart | 166 ms | 297 ms |

Scion's reload: ~130ms incremental `wasm32` compile, ~2ms transfer of a 1.7MB guest, ~35ms
to swap the `wasmi` guest, restore state and patch the native views in place.

## Frame times on a device (measured 2026-12-11, iPhone XR, A12, iOS, 60 Hz, 10 s each)

All three apps are release builds signed with one iOS development profile and installed under its
bundle id, one after the other (an app already installed with that id is replaced): Scion release
with `devtools`, Flutter release (AOT), React Native Release (Hermes bytecode).

```sh
SCION_BENCH_PROFILE=path/to/dev.mobileprovision \
SCION_BENCH_IDENTITY="Apple Development: ..." \
[SCION_BENCH_KEYCHAIN=path.keychain-db] [FRAMEWORKS="scion flutter react-native"] [SCENARIOS=...] \
benchmarks/compare/run_device.sh 10
```

`SCION_BENCH_PREPARE_ONLY=1` builds and signs all three without touching the device. Results are
printed as a table and kept in `$TMPDIR/scion-compare/results.jsonl`. `theme_rebuild` was run
three times.

| Scenario | Scion p99 / dropped | Flutter p99 / dropped | React Native p99 / dropped | Scion work p99 | Flutter work p99 | Scion memory | Flutter memory |
|---|---|---|---|---|---|---|---|
| `virtual_list_1000` | 16.67 ms / 0 | 16.67 ms / 0 | 16.67 ms / 0 | 9.83 ms | 3.16 ms | 11.7 MB | 94.9 MB |
| `theme_rebuild` | 16.67 ms / 0, 0, 0 | 16.67 ms / 0, 0, 0 | 16.67-33.78 ms / 2, 7, 5 | 10.3-22.6 ms | 3.2-3.4 ms | 13.5-15.0 MB | 95.0-95.1 MB |
| `hero_morph` | 16.67 ms / 0 | 16.67 ms / 0 | 16.67 ms / 0 | 1.23 ms | 3.44 ms | 10.0 MB | 95.4 MB |
| `glass_shader_scroll` | 16.67 ms / 0 | 16.67 ms / 0 | n/a (empty screen) | 6.61 ms | 3.59 ms | 68.0 MB | 95.4 MB |

"Work" is Scion's Rust state + layout + native mount and Flutter's build + raster time per frame:
different work, so the two columns are not a direct comparison.
Memory is Scion's `phys_footprint` and Flutter's peak RSS; they are not the same measure, and React
Native reports neither work nor memory on a device (its own report goes to the Mac's loopback).

**`theme_rebuild` is the same workload in all three apps.** Every 400 ms the product page (a title
and a grid of 24 cards) switches to the next of Scion's seven presets: colors, card and button
radii, and on five of the seven switches the type scale (display 31-36 pt, title 20-22 pt, body
15-16 pt). The Flutter and React Native twins carry the same per-preset values, exported from
`Preset::light()`. (Until 2026-12-11 the twins only swapped three colors with fixed fonts, so the
earlier device result, Scion 16-32 dropped against 0 and 4-7, compared unequal work.)

**Scion now ties Flutter on `theme_rebuild` on the phone: 0 dropped main-thread intervals in three runs, like
Flutter, against React Native's 2 / 7 / 5** (measured 2026-12-11; before this, Scion dropped
9 / 5 / 6). The path there, profiled per font-changing switch on the A12:
`UILabel` used to spend 4.3 ms re-laying out its text in `setFont` / `setTextColor` alone, and up to
15 ms more drawing it in the Core Animation commit. Text nodes are now `ScionTextView`s
(`crates/scion-ios/src/mounter/async_text.rs`): a style or size change only records the values, and
CoreText lays out and rasterizes the text off the main thread (pixel-identical to `UILabel`,
checked screen by screen, with the same VoiceOver labels and traits). That cut the setters to
0.06 ms and the same-workload drops from 29 to 9-15; skipping corner, shadow and background
property sets that re-apply unchanged values brought them to 5-9 (mount p99 23-25 ms). The last
two steps: buttons are `ScionButton`s (`mounter/button.rs`), real `UIButton`s whose title is a
`ScionTextView` placed where `UIButton` puts its `titleLabel`. That removed the title relayout
(`titleLabel.setFont` 1.1-3.2 ms plus 2.7-5.7 ms of layout before the commit, for 10 buttons, down
to 0.04-0.16 ms and about 0.4 ms). Pixels and VoiceOver elements are unchanged. And each view is
framed once per pass: a parent's move used to re-frame every child before the child's own frame
update, so the grid's 24 cards, 49 texts and 24 buttons were each set twice. The worst
font-switch mount went from 15.7-24 ms to 12.6 ms in a profiled run.

Scion's measured work per frame is higher than Flutter's for this: its work p99 is 10.3-22.6 ms
against Flutter's 3.2-3.4 ms. The cards still change size and corner radius natively on the same
frame (`setFrame`, card shadows in the Core Animation commit, backgrounds about 1 ms). Its
worst frames now fit the 16.7 ms budget on the XR, but with little margin: a heavier page or a
slower phone could drop frames again.

The text view renders a change of *text* synchronously, so a recycled list row never shows the
previous item; that moves glyph drawing into Scion's measured work on the scrolling scenarios
(`virtual_list_1000` work p99 9.8-11.0 ms, was 7.3 ms) without dropping frames.

Elsewhere they tie on dropped frames too: 0 each on the list and the hero flight, and 0 for Scion
and Flutter on the glass scroll. The memory columns are different
measures (`phys_footprint` and RSS), so no ratio is given.

## React Native (measured 2026-12-10, RN 0.89 / React 19.3 / Hermes)

`rn_bench/` (template app + `App.tsx`), Release builds: on the Simulator through
`tools/rn_simulator.sh` (also run by `run_simulator.sh`), on the device through `run_device.sh`.
Frame times are in the two tables above. Core React Native has no blur or custom shaders, so
`glass_shader_scroll` renders an empty screen there and its 0 dropped frames mean nothing.

| | Scion | React Native |
|---|---|---|
| Release app size (arm64, installed / zipped) | 1.8 / 0.8 MB | 17.8 / 5.1 MB |
| Cart logic, 1M events through the store | 84.6 ns/event | 178 ns/event (Node JIT; Hermes is slower) |
| Edit + rerun logic tests | 0.26-0.31 s (`cargo test`) | 0.85-0.88 s (`jest`); 0.10-0.13 s (`node --test`) |

Measured with React Native's own JS-thread counter, the list scroll looked like 1 Scion drop
against 20; with the shared display-link probe both drop 0. On the phone Scion ties
Flutter on `theme_rebuild` (0 dropped each in three runs, though with higher measured work
per frame) and drops fewer frames than React Native (2 / 7 / 5); it loses to plain `node --test` on the
test loop.

## Android (`arm64-v8a`, batched direct-`ByteBuffer` JNI & zero-Gradle Release APK)

Android uses a single direct-`ByteBuffer` binary wire flush (`crates/scion-android/src/wire.rs` →
`templates/android-runner/src/dev/scion/runner/ScionWireDecoder.java` → `ScionViewMounter.java`)
with per-view skip caches and a shared `Choreographer` probe (`ScionFrameProbe.java` /
`android_probe/ScionFrameProbe.kt`) across Scion, Flutter, and React Native (`run_android_device.sh`).

| Metric | Scion | Flutter | React Native |
|---|---|---|---|
| Release APK (`arm64-v8a`) | **941 KB** (zero Gradle) | ~15 MB | ~18 MB |
| JNI crossings per busy frame (`virtual_list_1000` / `theme_rebuild`) | **1** (was up to 14 / 12) | n/a | n/a |
| Average wire payload (`frame_audit`, 600 frames) | **146 B/frame** (`virtual_list_1000`), **250 B/frame** (`theme_rebuild`), 0 duplicate/unchanged `SetFrame`s | n/a | n/a |
| Physical Android `Choreographer` frame timings (P50/P95/P99 & dropped frames) | **Pending physical-device capture (`v0.1.1`)** | Pending (`v0.1.1`) | Pending (`v0.1.1`) |

Physical Android hardware `Choreographer` frame-pacing captures via `benchmarks/compare/run_android_device.sh`
are explicitly scheduled for `v0.1.1`; no emulator or estimated Android frame-time numbers are reported here.
