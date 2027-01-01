# Performance: workloads, capture, and what a number may be used for

`scion bench` compares Scion with itself over time and `benchmarks/compare` compares it with Flutter and
React Native. This directory answers two other questions: **does a representative screen hold the display's
refresh rate**, and **does the platform's own component cost less than the one Scion draws**.

The first has one kind of answer, a measurement on a phone. Until there is one, there is no answer.

What was measured so far, and what cannot be measured without a phone: [RESULTS.md](RESULTS.md).

## Four classes of evidence

| Class | What it is | May be used to say | May not be used to say |
|---|---|---|---|
| `host` | Rust in a desktop process. No display, no native views, mock text | How many ops, nodes and bytes a screen costs; which of two trees costs the Rust side less | Any frame time, frame rate or dropped frame |
| `emulator` | Android Emulator on a Mac | That a workload runs on Android; a large A against B in one report | How fast a phone is. Whether 60 fps is held |
| `simulator` | iOS Simulator on a Mac | The same, for iOS | The same |
| `device` | A phone or a tablet | Whether that model, on that OS, holds its refresh rate | The same about another model |

Compiling for a platform is none of these.

What keeps them apart:

- **Nobody chooses the class.** The app derives it from its compile target or the system's properties
  (`app/src/evidence.rs`), `perf.py` derives it again, and there is no option for it. An Android system that
  does not look like a phone is `unknown`, and that is refused.
- **It is in every name.** The file is `emulator-….json` and each metric is `emulator.interval_ms.p95`, so a
  row pasted into a report still says it.
- **`perf.py verify` recomputes everything** from the raw frames, which are kept beside the report. It refuses
  a changed label, a number that does not follow from the frames, a host report with a frame rate, and fewer
  than five runs. `test_perf.py` runs it on every report in `results/`.
- **The targets are only assessed for `device`.** Any other report prints `NOT ASSESSED`.

This guards against mistakes, not against someone who forges the raw frames as well.

## Running it

```sh
python3 -m unittest discover -s benchmarks/perf              # the arithmetic and the refusals
benchmarks/perf/perf.py host --out benchmarks/perf/results/NAME.json

benchmarks/perf/build_android.sh /tmp/scion-perf.apk          # needs JAVA_HOME (JDK 21) and the NDK
benchmarks/perf/perf.py android --apk /tmp/scion-perf.apk --out benchmarks/perf/results/NAME.json [--serial S]
benchmarks/perf/perf.py startup --apk /tmp/scion-perf.apk --out benchmarks/perf/results/start-NAME.json [--serial S]

benchmarks/perf/run_ios.sh /tmp/logs                          # an iPhone; never run yet, see its header
benchmarks/perf/perf.py ios --out benchmarks/perf/results/NAME.json --model iPhone17,1 --os 26.2 /tmp/logs/*.log
```

The class goes in front of `NAME` by itself. `--agent-device "<command>"` sends launches and touches through
that driver instead of `adb`.

## Method

**Build.** The workspace's release profile and the `devtools` feature, whose telemetry is what is read. The
`idle` workload is the cost of that and of the capture: compare against it, not against zero.

**One run** is a fresh process, 3 s that are thrown away, then 8 s that are kept. The app stores raw frames in
memory and prints them only after the window has ended. The window ends on the first frame after its 8 s,
so a stall at the end is in it. A run is refused if a frame is missing, if the display stopped, if it is a debug build, if
another app or a system dialog was in front, or if a workload that waits for a finger never got one.

**What did not happen is said.** A counter the platform lacks, or a percentile with too few samples, is listed
as `UNMEASURED` with the number of runs that had it; it is never a zero and never just absent. A case that was
asked for and did not run is under `refused` with the reason, and `verify` fails a report that lost one.

**The source.** The build puts the commit into the binary, with any changed files after a `+`, and the report quotes
the binary. Several people may be committing to one checkout, so where `HEAD` is when a report is written says
nothing about what was measured. A build during which the checkout changes fails.

**The runner.** Views on Android are mounted by the Java in `templates/android-runner`, so a report names it by the
hashes of `scion.lock`. The hash of `classes.dex` is read from the APK that ran, and the run is refused if the lock
has another one. Two reports with different runners compare the runners as well.

**A measurement** is at least five runs. Every case runs once per round and the rounds alternate direction,
so neither arm is always the one that meets a warm device. Reports give the median and the range over runs.
**Two ranges that overlap are "no difference shown"**, whatever their medians are. A percentile is left out
when fewer than one sample lies beyond it.

**Clocks.** App timers run on Scion's `VirtualClock`, which a host advances by the real time between frames;
the motion engine is stepped separately by the same interval. On `host` both are stepped 1/60 s at a time,
as fast as the Mac can, which is why a host report has no rate.

**Two clocks.** A frame on a screen is timed by the **wall clock**, and it has to be: 3 ms of CPU spread over
20 ms of wall time is a frame someone saw drop, and a CPU clock would hide it. A cost, meaning what a piece of
work takes, is timed by the **thread's CPU clock**, and it has to be: wall time there is the work plus whatever
the scheduler did, so a check on it fails because the machine was busy. `host` and `run_frame_budget` in
`crates/scion-cli/src/verify.rs` ask about cost; `emulator`, `simulator` and `device` ask about frames. Neither
may copy the other, and where they disagree they are both right. A frame report carries `ui_cpu_ms` beside
`interval_ms` because the pair says more than either: an interval P99 far above the CPU P99 is waiting (for a
core, for the render thread, for a hot phone to slow down) and not the framework's work.

**Load.** Each run waits for the 1-minute load to fall below half the cores, up to two minutes, then goes
ahead and records the load. A report says how many of its runs shared the machine. Every run has its own date,
so that a window in which the machine was known to be doing something else can be found and thrown away.

### What is recorded

| Metric | From | Limits |
|---|---|---|
| `refresh_hz`, `_min`, `_max` | The display's rate at each frame | A panel that changes rate shows it here |
| `interval_ms.p50/p95/p99` | Consecutive `Choreographer` / `CADisplayLink` callbacks | The main thread. A slow render thread or render server does not show |
| `missed_vsyncs`, `missed_pct` | `round(interval / budget) - 1` for each frame, at that frame's budget | A frame that spans four vsyncs missed three. `dropped` in `scion bench` counts it once |
| `work_ms`, and `state`, `layout`, `encode`, `mount`, `motion` | The framework's own timers, over frames that did work | `mount` is applying ops. The platform's measure, layout and draw come later |
| `ui_cpu_ms`, `ui_cpu_ms_per_s` | The UI thread's CPU clock between two of its frames | Scion's work and the platform's own measure, layout and draw, in every window. Not the render thread. **Compare arms by `_per_s`**: fewer frames put the same work into each. In an emulator a guest CPU that the Mac holds back still counts |
| `ui_waited_ms` | `/proc/self/schedstat` over the window | Android: time the UI thread was ready and had no core |
| `window_frame_ms` | `FrameMetrics.TOTAL_DURATION` | Android, main window only. A native dialog has its own window |
| `hwui.*` | `dumpsys gfxinfo`, reset at the start of the window | Android, every window of the process. **Use this for alerts, menus and sheets.** Whole ms at best |
| `hwui.gpu_ms` | The same | Left out where the CPU draws, as in an emulator without the host's GPU |
| `input_to_vsync_ms` | An event reaching Rust to the next vsync | Not touch to photon: neither what comes before Rust nor what comes after the vsync is in it |
| `cpu_pct_of_core` | Process CPU time over the window | 10 ms ticks on Android, so only the mean means anything |
| `encode_us` (`host`) | Packing ops for Android's wire | Android only. iOS applies ops as they are, so the `ios` profile has no packing in any of its numbers and no `wire_bytes` |
| `cpu_us`, `wall_us` (`host`) | The two clocks around one step's Rust work | `cpu_us` is the result; `wall_us` far above it means the Mac was busy |
| `heap_growth_mb` | Median of the last tenth of the window less that of the first | Native and Java heap on Android, footprint on iOS. Seconds, not a leak test |
| `thermal_status` | `dumpsys thermalservice` before and after | Android. On iOS watch it in Instruments |
| `startup_ms` | The framework's entry to its first frame | Not in it: the zygote, dyld, the splash window. `image_grid` also makes its photographs in it |
| `total_ms` (`startup`) | `am start -W` | Cold means a new process. The page cache stays warm; clearing it needs root |

### Targets, on a device

- **60 fps**: the display runs at 60 Hz or more, and no run misses more than 1% of its vsyncs.
- **90 / 120 Hz**: the same at the rate the panel offers. `refresh_hz` has to show that rate, or it was not
  tested.

### Controls for a device run

Release build of a clean commit. On battery above 50% and not charging, or cooled down between rounds; not in
Low Power Mode or Battery Saver, which cap the rate. Brightness fixed, auto-brightness off, aeroplane mode,
screen unlocked and kept on. The phone's fastest rate chosen in its settings. No screen mirroring or recording:
both add work, and iPhone Mirroring locks the phone. Discard a round in which `thermal_status` is above 0 and
let it cool. On iOS, also record **Instruments → Animation Hitches** over one round: it is the only one of these
that sees the render server, where blur and glass are drawn.

## More work than before?

`python3 benchmarks/perf/count_rows.py <commit before> [<commit after>]` counts the processor instructions of 1,000 and 8,000 rows in a build as an
app ships it, and ends with 1 when a step takes over 1 % more (leaving the app: 2 %), and with 2 when there is no result. It takes about
half a minute after the builds. Hold a branch to one fixed commit and not only each commit to the one before: two that are each below the
limit can be above it together. macOS only. It says nothing about time, and nothing about native views.

## Workloads

| Workload | What it stands for |
|---|---|
| `idle` | The harness itself |
| `list_scroll`, `touch_scroll` | A long recycled list, driven by the clock and by fingers that interrupt each other |
| `navigation` | Pushes and pops over a list that scrolls. Scion moves screens in its own view tree on both hosts, so this is not `UINavigationController` |
| `glass_shader`, `glass_chrome` | Glass that moves with the content, and glass that stays over it |
| `image_grid` | Photographs from memory (`ImageSource::Bytes`), swapped as cells are reused |
| `sheet`, `keyboard` | A bottom sheet, and the system keyboard |
| `motion_swarm`, `motion_retarget` | 48 springs at once, and springs interrupted every 90 ms |
| `charts` | Two charts that get new data by a rebuild |
| `state_fanout`, `scroll_motion_state` | Many bound labels changing, and that together with a scroll and motion |
| `pair_*` | One screen with the drawn component (`custom`) and with the platform's (`native`) |

Lists are `VirtualList`. `cx.lazy_list` draws no rows on any host, so a benchmark of it measures an empty view.

**Which pairs exist.** Nothing was replaced: the native components stand beside the drawn ones, which is what
makes the comparison possible. But the two hosts mount different ones, and where a host has none the call builds
the drawn one. Such a run is refused, because it would compare a component with itself.

| | Android | iOS |
|---|---|---|
| `pair_switch`, `pair_progress` | yes | yes |
| `pair_select`, `pair_time`, `pair_calendar`, `pair_alert`, `pair_action_sheet`, `pair_menu` | yes | no |
| `pair_sheet`, `pair_tab_bar`, `pair_app_bar` | no | yes |

Neither host mounts `native_stepper`, the native segmented control or the native search field, so there is nothing
to compare yet.
