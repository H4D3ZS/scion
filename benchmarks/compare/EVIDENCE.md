# Benchmark evidence manifest

The comparison apps in `flutter_bench/` and `rn_bench/` keep their **source, manifests and
lockfiles** in git; their dependency trees and build outputs are regenerable and are deliberately
not retained on disk (SCION-BUILD-02 Phase 2 reclaimed 3.34 GiB of them, taking `benchmarks/compare`
from 3.4 GiB to 4.3 MiB). This file records what the measurements in `README.md` were taken against,
so the numbers stay auditable after cleanup.

## Preserved release binaries (off-repo)

Archived outside the repository so git stays small:

    ~/.scion/evidence/benchmarks-compare-2026-12/

| Artifact | Bytes | SHA-256 |
| --- | --- | --- |
| `flutter_bench-app-release.apk` | 15,588,371 | `04e0f64a9f129b328b01f6ec7594fb3afa8502c94e821c2632cd8384468c4922` |
| `rn_bench-app-release.apk` | 18,536,580 | `baad3e2c2fdfa78f332ed7ab51b7915896e567ec49380c7c8a997839a0063a74` |
| `flutter_bench-Runner.app` (Release-iphoneos) | 14,573,568 (du) | directory bundle |
| `rn_bench-RNBench.app` (Release-iphoneos) | 18,726,912 (du) | directory bundle |

These back the app-size table in `README.md`. The `.app` bundles are directories, so only their
`du` size is recorded.

## Toolchain the measurements were taken with

Read from the lockfiles and manifests, all of which remain in git:

| Component | Version | Source of truth |
| --- | --- | --- |
| React Native | 0.89.0 | `rn_bench/package.json` |
| React | 19.3.0 | `rn_bench/package.json` |
| CocoaPods | 1.16.2 | `rn_bench/ios/Podfile.lock` |
| Dart SDK | `>=3.13.7 <4.0.0` | `flutter_bench/pubspec.lock` |
| Flutter SDK | `>=3.18.0-18.0.pre.54` | `flutter_bench/pubspec.lock` |
| Flutter (as measured) | 3.47.9 | `README.md` |
| Rust (as measured) | 1.98.1 | `README.md` |

Device and environment specifications for each measurement run (dates, iPhone 16 Pro Simulator vs
device, 60 Hz, run lengths) are recorded inline per table in `README.md`.

## Reproducing the builds

Dependency trees are restored from the committed lockfiles, so builds are reproducible:

```sh
# React Native twin
cd rn_bench && npm ci                 # restores node_modules from package-lock.json
cd ios && pod install                 # restores Pods from Podfile.lock
cd .. && npx react-native run-ios --mode Release
./gradlew assembleRelease -p android  # Android release APK

# Flutter twin
cd flutter_bench && flutter pub get   # restores .dart_tool from pubspec.lock
flutter build apk --release
flutter build ios --release
```

The frame-time probes themselves are tracked source: `ios_probe/ScionFrameProbe.swift`,
`android_probe/ScionFrameProbe.kt`, and their per-app copies. Scenario definitions, run scripts and
device harnesses are tracked in `run_device.sh`, `run_simulator.sh` and `run_android_device.sh`.

## What was removed

Regenerable only — dependency trees and intermediate/compiled build outputs:

| Path | Reclaimed | Regenerate with |
| --- | --- | --- |
| `rn_bench/ios/build` | 794 MiB | Xcode build |
| `rn_bench/ios/Pods` | 485 MiB | `pod install` |
| `rn_bench/android/app/build` | 456 MiB | `./gradlew assembleRelease` |
| `rn_bench/node_modules` | 330 MiB | `npm ci` |
| `flutter_bench/build` | 957 MiB | `flutter build` |
| `flutter_bench/.dart_tool` | 362 MiB | `flutter pub get` |
| `logic/scion_cart/target` | small | `cargo build` |

Measured by `df` across the two cleanup passes: 2.98 GiB then 362 MiB, total **3.34 GiB** reclaimed;
`git status` confirmed **0 tracked files deleted**.

No benchmark source, manifest, lockfile, script, probe or historical measurement was deleted.
