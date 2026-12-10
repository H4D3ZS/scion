# Scion vs Flutter (vs React Native)

Like-for-like measurements of Scion against the other cross-platform UI frameworks.
`flutter_bench/` is a Flutter twin of `scion bench` (`crates/scion-ui/src/bench.rs`): the same
four scenarios, the same frame statistics (nearest-rank P50 / P95 / P99 / P99.9 of vsync-to-vsync
intervals, a frame dropped when its interval exceeds the budget by 15%), printed as the same
`SCION_COMPARE {json}` line.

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

## Frame times on the iOS Simulator (measured 2026-12-10, iPhone 16 Pro sim, M1, 60Hz, 10s each)

`benchmarks/compare/run_simulator.sh`. **Caveat:** Flutter only supports debug (JIT) builds on
the Simulator, so its numbers below are worse than its release numbers on a phone. Scion runs
its release build with `devtools`. This is not a like-for-like result; run_device.sh is.

| Scenario | Scion p99 / dropped | Flutter (debug) p99 / dropped | Scion work p99 | Flutter work p99 | Scion memory | Flutter memory |
|---|---|---|---|---|---|---|
| `virtual_list_1000` | 16.67 ms / 1 | 18.38 ms / 1 | 3.55 ms | 3.03 ms | 27.3 MB | 296 MB |
| `theme_rebuild` | 33.33 ms / 5 | 51.92 ms / 45 | 15.94 ms | 37.44 ms | 31.1 MB | 356 MB |
| `hero_morph` | 16.67 ms / 0 | 20.19 ms / 13 | 0.41 ms | 5.11 ms | 24.5 MB | 341 MB |
| `glass_shader_scroll` | 16.67 ms / 0 | 19.59 ms / 22 | 0.93 ms | 9.48 ms | 28.0 MB | 276 MB |

Work is Scion's Rust state + layout + native mount (Core Animation's render server is not
included) and Flutter's build + raster. Memory is Scion's `phys_footprint` and Flutter's RSS,
which debug JIT inflates.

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

## Frame times on a device

Flutter only runs in debug (JIT) mode on the iOS Simulator, so frame times are compared on a
physical iPhone. Both apps are signed with an iOS development profile and installed under its
bundle id, one after the other (an app already installed with that id is replaced):

```sh
SCION_BENCH_PROFILE=path/to/dev.mobileprovision \
SCION_BENCH_IDENTITY="Apple Development: ..." \
benchmarks/compare/run_device.sh 10
```

`SCION_BENCH_PREPARE_ONLY=1` builds and signs both apps without touching the device. Results are
printed as a table and kept in `$TMPDIR/scion-compare/results.jsonl`.

Scion runs as a release build with the `devtools` feature (its telemetry); Flutter as a release
build (its `FrameTiming` callbacks). "Work" is Scion's Rust state + layout + native mount time
and Flutter's build + raster time per frame. Memory is Scion's `phys_footprint` and Flutter's
RSS; they are not the same measure.

## React Native (measured 2026-12-10, RN 0.89 / React 19.3 / Hermes)

`rn_bench/` (template app + `App.tsx`), release build on the iPhone 16 Pro Simulator
(`tools/rn_simulator.sh`). React Native measures `requestAnimationFrame` on the JS thread, so it
cannot see frames the UI thread drops; Scion measures the display link. Core React Native has no
blur or custom shaders, so `glass_shader_scroll` needs third-party native modules.

| Scenario | Scion p99 / dropped | React Native p99 / dropped |
|---|---|---|
| `virtual_list_1000` | 16.67 ms / 1 | 35.79 ms / 20 |
| `theme_rebuild` | 33.33 ms / 5 | 17.64 ms / 2 |
| `hero_morph` | 16.67 ms / 0 | 18.22 ms / 2 |
| `glass_shader_scroll` | 16.67 ms / 0 | not possible in core RN |

| | Scion | React Native |
|---|---|---|
| Release app size (arm64, installed / zipped) | 1.8 / 0.8 MB | 17.8 / 5.1 MB |
| Cart logic, 1M events through the store | 84.6 ns/event | 178 ns/event (Node JIT; Hermes is slower) |
| Edit + rerun logic tests | 0.26-0.31 s (`cargo test`) | 0.85-0.88 s (`jest`); 0.10-0.13 s (`node --test`) |

Scion loses `theme_rebuild` (a full rebuild costs up to 15.9 ms of Scion work, at the edge of the
frame budget) and to plain `node --test` on the test loop.
