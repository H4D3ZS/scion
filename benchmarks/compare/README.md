# Scion vs Flutter (vs React Native)

Like-for-like measurements of Scion against the other cross-platform UI frameworks.
`flutter_bench/` and `rn_bench/` are Flutter and React Native twins of `scion bench`
(`crates/scion-ui/src/bench.rs`): the same four scenarios. Frame times come from **one instrument
in all three apps**: a main-run-loop `CADisplayLink` started at `didFinishLaunching`
(`ios_probe/ScionFrameProbe.swift` in the Flutter and React Native apps, its line-for-line Rust
port `crates/scion-ios/src/frame_probe.rs` in Scion), recording vsync-to-vsync intervals for the
measured seconds after a 2 s warm-up and printing `SCION_FRAMES {json}`. Statistics are
nearest-rank P50 / P95 / P99 / P99.9; a frame is dropped when its interval exceeds the median frame
budget by 15%. Each app's own `SCION_COMPARE {json}` line adds work per frame and memory, and its
own frame count is kept as "app drop" (`tools/merge_frames.py`, `tools/table.py`).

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

## Frame times on the iOS Simulator (measured 2026-12-10, iPhone 16 Pro sim, M1, 60 Hz, 10 s each)

`benchmarks/compare/run_simulator.sh` (`FRAMEWORKS=`, `SCENARIOS=` to narrow it). **Caveat:**
Flutter only supports debug (JIT) builds on the Simulator, so its column is not comparable; use the
device table for Flutter. Scion runs its release build with `devtools`, React Native its Release
build (Hermes). `theme_rebuild` and `glass_shader_scroll` were run three times; the dropped column
shows every run.

| Scenario | Scion p99 / dropped | React Native p99 / dropped | Flutter (debug) p99 / dropped | Scion work p99 | Scion memory |
|---|---|---|---|---|---|
| `virtual_list_1000` | 16.67 ms / 0 | 16.67 ms / 0 | 16.67 ms / 1 | 2.06 ms | 27.4 MB |
| `theme_rebuild` | 16.67 ms / 3, 6, 6 | 16.67 ms / 1, 9, 6 | 43.97 ms / 39, 41, 36 | 13.6 ms | 31.4 MB |
| `hero_morph` | 16.67 ms / 0 | 16.67 ms / 0 | 16.67 ms / 0 | 0.63 ms | 24.6 MB |
| `glass_shader_scroll` | 16.67 ms / 2, 0, 0 | n/a (empty screen) | 16.67 ms / 0, 0, 0 | 0.98 ms | 28.8 MB |

Work is Scion's Rust state + layout + native mount on the main thread (Core Animation's render
server is not included). Memory is Scion's `phys_footprint`; Flutter's debug RSS (300-344 MB) is
inflated by the JIT and React Native reports none. On the Simulator Scion and React Native are
level: neither drops frames on the list or the hero flight, and `theme_rebuild` overlaps run to
run.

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

## Frame times on a device (measured 2026-12-10, iPhone XR "HADES", A12, iOS, 60 Hz, 10 s each)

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
| `virtual_list_1000` | 16.67 ms / 0 | 16.67 ms / 0 | 16.67 ms / 0 | 7.27 ms | 3.65 ms | 13.1 MB | 98.1 MB |
| `theme_rebuild` | 36.99 ms / 16, 32, 23 | 16.67 ms / 0, 0, 0 | 16.67 ms / 4, 6, 7 | 34.7 ms | 3.55 ms | 16.2 MB | 95.3 MB |
| `hero_morph` | 16.67 ms / 0 | 16.67 ms / 0 | 16.67 ms / 0 | 1.05 ms | 3.56 ms | 10.0 MB | 95.7 MB |
| `glass_shader_scroll` | 16.67 ms / 0 | 16.67 ms / 0 | n/a (empty screen) | 3.55 ms | 3.14 ms | 65.6 MB | 95.1 MB |

"Work" is Scion's Rust state + layout + native mount and Flutter's build + raster time per frame.
Memory is Scion's `phys_footprint` and Flutter's RSS; they are not the same measure, and React
Native reports neither work nor memory on a device (its own report goes to the Mac's loopback).

**Scion loses `theme_rebuild` on a phone, clearly.** Its Rust side is cheap (state p99 1.5 ms,
layout p99 2.9 ms); the cost is the native mount (p99 31.8-34.0 ms across runs). Every 400 ms the
product page switches to the next of seven presets, and five of the seven switches change the
type scale used on the page (preset titles range 24-28 pt, body 15-16 pt): 24-48 of its 49
`UILabel`s get a new font, so UIKit lays out and re-renders each one on the A12's main thread
in a single frame. Flutter repaints the same page on its raster thread in about 3.5 ms; React
Native drops 4-7.

An experiment on this branch drew labels into GPU-tinted glyph images so recolors skip the CPU
entirely; it rendered pixel-identical text, but because most switches change the font it still
re-rasterized, made `theme_rebuild` worse (8 dropped on the Simulator against 3-6) and was dropped.
The fix has to spread font changes across frames or move text rendering off the main thread, not
recolor faster.

Elsewhere they tie on dropped frames: 0 each on the list and the hero flight, and 0 for Scion and
Flutter on the glass scroll. Scion uses 6-10x less memory than Flutter on the list, theme and hero
scenarios and 1.4x less on the glass scroll (65.6 MB against 95.1 MB).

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
against 20; with the shared display-link probe both drop 0. Scion loses `theme_rebuild` on the
phone (16-32 dropped against 4-7) and loses to plain `node --test` on the test loop.
