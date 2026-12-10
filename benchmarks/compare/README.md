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

## React Native

Not included yet: the React Native twin needs its npm and CocoaPods dependencies downloaded.
