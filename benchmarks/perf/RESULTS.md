# Results, 2026-12-29

One host report and two Android Emulator reports. **No number here comes from a phone or from iOS**, so nothing here
says whether Scion holds 60, 90 or 120 fps. `perf.py report results/<file>` prints any of them in full.

| Report | Built from | Runs |
|---|---|---|
| `host-m1.json` | `809d8ea` | 423: 47 cases, 9 rounds, 6 s of steps each. M1, 8 GB, on a quiet machine for once |
| `emulator-api36.json` | `ec885f2`, runner dex `09d359fe` | 150: 30 cases, 5 rounds, 8 s each |
| `emulator-start-api36.json` | the same APK | 10 cold and 10 warm starts |

The emulator had 4 cores of a Mac that was compiling other things in all 150 runs, and drew with SwiftShader, on
those same cores. Its frame intervals mostly measure that. Range over runs is in brackets.

## Native against custom

A difference is only named where no run of one arm overlaps a run of the other. Several hundred metrics were
compared, and with five runs a side about 1 in 125 separates by chance, so trust a pattern and not a single line.

**What it costs Scion (host).** CPU time of one update, median, in microseconds:

| Component | Custom | Native | Nodes, custom to native |
|---|---|---|---|
| Switch (Android / iOS) | 71 / 64 | 18 / 16 | 43 to 27 |
| Progress (Android / iOS) | 64 / 60 | 29 / 28 | 51 to 43 |
| Select | 205 | 93 | 243 to 75 |
| Time | 118 | 13 | 69 to 15 |
| Calendar | 152 | 7 | 157 to 6 |
| Alert, action sheet, menu | 20 to 21 | 15 to 16 | 18-22 to 17-18 |
| Tab bar (iOS) | 21 | 11 | 27 to 16 |
| Sheet, app bar (iOS) | 23, 38 | 22, 38: no difference shown | about equal |

This is less work for Scion and not less work: what the platform does in its place is not in it.

**What it costs the UI thread (emulator).** CPU milliseconds per second of the same activity, which includes the
platform's measure, layout and draw:

| Component | Custom | Native | |
|---|---|---|---|
| Time | 22.7 [21.7..59.7] | 18.5 [13.2..19.5] | lower |
| Alert | 26.3 [18.1..26.8] | 37.3 [26.8..77.5] | higher |
| Menu | 27.7 [22.9..30.8] | 44.5 [31.3..50.6] | higher |
| Action sheet | 24.1 [9.0..32.0] | 38.0 [27.0..40.8] | no difference shown; its P95 per frame is higher, 0.9 to 5.3 ms |
| Switch, progress, select, calendar | | | no difference shown |

- **In-place controls:** the native ones cost Scion less than half, down to a twentieth. On the UI thread one was
  cheaper and for the rest no difference could be shown.
- **What opens over the page:** the native ones cost the UI thread more. Each opening makes a window and inflates a
  dialog, and Scion's are views it keeps. Seen on screen, the custom action sheet also appears without an
  animation where the native one has one, so those two do not do the same work.
- **Memory:** native select, alert, action sheet and menu took 4 to 6 MB more, and the calendar 3.5 MB less. The
  dialogs' heap grew 2.4 to 2.9 MB in 8 s of opening and closing. Whether it is ever given back was not
  measured. That needs a longer run before anyone calls it a leak or rules one out.
- A native request sends all of itself at each change, so select, alert, action sheet and menu put 1.5 to 2.4 times
  the bytes on the wire. That is about 200 to 260 bytes a change for a dialog and 2 kB for eight select rows.

None of this is a reason to choose one over the other on a phone. It is what to look at first on one.

## Found on the way

- **`ImageSource::Bytes` is packed in full each time a cell is reused** (`crates/scion-android/src/pack.rs`, `SetImage`):
  1.7 ms of CPU for an update of about three 77 kB pictures on an M1, 1.3 ms of it encoding base64 that is then
  dropped, because the string has been sent before. Every other workload is under 0.4 ms. Not fixed here.
- **DevTools made late frames later**; fixed in `c09b04b`. With pictures in memory it took the UI thread from 509
  [338..531] to 131 [122..138] ms per second, both release, five runs each. (The first of those is from a session that
  was thrown away for this reason.) Without pictures it was small: 0.21 ms at worst (`recorder_cost`),
  under a tenth of the 2.5 ms that makes a 60 Hz frame late. That is a measured ceiling for an M1. It is not one for a
  phone, which would have to be about 12 times slower for one write to use the margin up. The old recorder was
  therefore not run against the new one on the emulator without pictures: a difference of 0.2 ms could not be seen
  there, where one workload's own runs differ by tens of ms.
- What is left of it copies up to 400 ops a frame, text included, on the UI thread, in every `devtools` build and so
  in every number here. It came to 15 microseconds at worst on the M1.
- **Layout costs about as much as mounting** in the workloads that scroll or change text: P95 7 to 11 ms on the
  emulator, against 6 to 15 ms. On `host`, where text is not really measured, the whole update is under 0.3 ms, so most
  of it is probably measuring text through JNI. That is an inference; nothing here times it by itself.

## What cannot be measured on this Mac

| Not measured | Why not here | What would close it |
|---|---|---|
| 60 fps held, for any workload | No phone | Any Android phone and any iPhone, `perf.py android` and `run_ios.sh` |
| 90 and 120 Hz | The emulator offers 60 Hz | A Pixel 8 or similar at 120 Hz; an iPhone Pro (13 or later) with ProMotion |
| Liquid Glass and iOS blur | No iOS device, and no Simulator may be run here. On Android 16 `glass_*` measures Scion's Android material | An iPhone on iOS 26 or later, with Instruments' Animation Hitches: the render server draws it, and the app cannot see that |
| iOS: every frame, mount and memory number | As above. The iOS build compiles, and `run_ios.sh` has never met a phone | The same iPhone, a signing identity and a provisioning profile |
| Native against custom for the sheet, tab bar and app bar | Only iOS mounts them | The same iPhone |
| GPU time | The emulator draws on the CPU | An Android phone, API 31 or later (`hwui.gpu_ms`); Instruments' Metal trace on iOS |
| Thermal behaviour | The emulator always reports 0 | A phone and 10 minutes or more of one workload; `run` lengths here are seconds |
| Touch to photon | The app sees the middle of it: event in Rust to the next vsync | A high-speed camera, or a phone with a tool that reads present times (Perfetto on Android) |
| iPhone keyboard and interrupted swipes | `run_ios.sh` cannot touch a phone | Someone to do it by hand, or an XCUITest driver |
| Cold start with a cold disk | Clearing the page cache needs root, and the emulator's disk is a Mac's | A restarted phone, one start per restart |
| Memory over time | Runs last 8 s | A phone or the emulator, 30 minutes of opening and closing |

An old phone is worth more than a new one for the first four rows: the iPhone XR of `benchmarks/compare` is still
the slowest one with published numbers.

The brief named "native navigation transitions". There are none on either platform: Scion moves screens in its own
view tree and the platform's navigation controller is not used, by decision (component-contracts.md, section 1).
`navigation` measures Scion's.
