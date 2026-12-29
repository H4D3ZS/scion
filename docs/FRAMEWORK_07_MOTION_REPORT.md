# FRAMEWORK-07.1 — motion, navigation and native performance

Running record of the 07.1 workstreams. Every number here was produced by a command in this
repository on the 8 GB M1 host or on an Android emulator attached to it; nothing is estimated.
**No part of 07.1 has been seen on a physical phone**, so production readiness stays **NO-GO**
(see *Verification gaps*).

## P0 — integration closure

Confirmed candidate: **`b764840`** (the integrated state the 07.1 work started from), with the
accessibility, motion, router and P2 kit work already in:

| Commit | What it closed |
|---|---|
| `6831636` | typography, surfaces and elevation, system symbols on every host |
| `744dac0` | native slider, switch and spinner; `A11yState` (opcodes 38, 39) |
| `4203f55`, `669576f`, `19606e5` | hidden-subtree frames, `inert`, `cx.keyed` |
| `6f2d861` | instant motion placement, above-bar insets, interactive stack back |
| `566a343` | `RouterHost` screen host, Android conditional predictive back, async `Query` retries |
| `a1d3cef` | the P2 UI kit (buttons, sheets, carousels, charts, long lists) |
| `b764840` | capability matrix brought up to date |

Gate on that candidate (`~/.scion-gate/f7-full.sh`, `f7-targets.sh`):

| Check | Command | Result |
|---|---|---|
| Host lint | `cargo clippy -p scion-core … -p scion-cli --all-targets -- -D warnings` | exit 0 |
| Library regression | `cargo test -p scion-core -p scion-layout -p scion-ui -p scion-web -p scion-ota -p scion-wasm-abi -p scion-android` | **705 passed, 0 failed, 5 ignored** |
| CLI regression (baseline preserved) | `cargo test -p scion-cli` | **562 passed, 0 failed, 2 ignored** |
| iOS device target | `cargo clippy -p scion-ios --target aarch64-apple-ios --all-targets` | exit 0 |
| iOS with `hot-reload,ota` | same, `--features hot-reload,ota` | exit 0 |
| Android device target | `cargo clippy -p scion-android --target aarch64-linux-android --all-targets` | exit 0 |
| Android with `ota` | same, `--features ota` | exit 0 |
| Wasm | `cargo clippy -p scion-core -p scion-layout -p scion-wasm-abi -p scion-web -p hello-lippie-wasm --target wasm32-unknown-unknown` | exit 0 |
| Android runner artifacts | `scripts/build-android-runner.sh`, then compare with the committed ones | `classes.dex` byte-identical; `ScionActivity.aar` differs only in zip timestamps — every `.class` inside is byte-identical |
| Generated documentation | `scion docs --write` | `scion docs: up to date` |

Behaviour the brief asks to confirm, with the tests that hold it (all in the run above):

| Area | Tests |
|---|---|
| Accessibility opcode compatibility | `pack::opcode_contract_tests::java_mounter_opcodes_match_rust`, `…::mutation_opcodes_are_unique_strictly_ordered_and_below_motion`, `java_knows_every_opcode_rust_sends`, `a11y_tree_codes_roundtrip`, `a11y_flags_carry_every_combination`, `codec::adversarial_tests::unknown_opcode_tag_is_rejected` |
| Motion property ownership | `motion::owner::tests::ownership_refuses_platform_effects_while_engine_or_finger_owns_property`, `…::take_back_halts_platform_effect_and_springs_half_pressed_view_home`, `…::reconcile_keeps_on_screen_value_and_retargets_engine_on_style_change`, `…::reconcile_hiding_a_view_stops_opacity_flight_and_keeps_drag_value` |
| Animation cancellation and interruption | `motion::play::tests::cancelling_leaves_a_view_where_it_is_and_finishing_puts_it_at_the_end`, `…::a_play_that_is_interrupted_says_so`, `motion::tests::stop_channel_interrupts_midflight_preserving_position` |
| Gesture cancellation | `motion::tests::a_cancelled_drag_goes_back_instead_of_flicking`, `…::a_cancelled_momentum_drag_stays_put` |
| Reduced motion | `motion::play::tests::reduced_motion_jumps_and_fades_instead`, `motion::tests::reduced_motion_rests_where_the_motion_would_have_ended`, `…::forcing_reduced_motion_lands_what_is_already_moving`, `…::reduced_motion_drops_hero_morph_and_parallax`, `…::an_instant_placement_stays_one_under_reduced_motion`, `router_host::tests::reduced_motion_skips_exit_hold_and_disposes_immediately`, `exit::tests::reduced_motion_removes_at_once`, `motion_compose::tests::keyframes_repeat_cancel_finish_and_reduced_motion_work` |

## P1 — router and navigation

Landed in **`259df68`**, on top of the P0 candidate.

- **Swipe-to-dismiss.** A route shown with `present` takes `MotionKind::DismissGesture` on iOS: the
  card follows the finger down (`sheet_dismiss`, rubber-banded upward), the screen behind grows
  from `MODAL_BEHIND_SCALE` back to its own size, and a release past `MODAL_DISMISS_COMMIT` (a
  third of the height) or a downward fling dismisses it. A scroll view under the finger that can
  still scroll up keeps the drag, as UIKit does.
- **Accessibility focus restoration.** New `MutationOp::AnnounceScreen` (opcode 41, guest tag 41,
  in the ABI fingerprint) and `scion_core::announce_screen`. `RouterHost` calls it on every push,
  pop, present and dismiss. iOS posts `UIAccessibilityScreenChangedNotification` with the arriving
  screen, Android sends `TYPE_WINDOW_STATE_CHANGED` and takes accessibility focus, the web host
  focuses the screen element.
- **Navigation state restoration.** `Router::nav_state()` and `Router::restore_nav_state(rt, saved)`
  save and rebuild every tab's stack and the open tab. Restoration replays the router's own events,
  so an installed `gate` still decides what may be shown, and a saved route id this build cannot
  rebuild is named in the error while the rest is restored.
- **Rapid interaction.** `rapid_navigation_leaves_one_screen_one_gesture_and_nothing_stale` drives
  six pushes, presents, dismisses and pops without letting a transition settle and asserts that at
  most one back/dismiss gesture is armed per frame and that no screen is stranded afterwards.

Gate on `259df68`: workspace clippy `-D warnings` exit 0; **1282 host tests passed, 0 failed**
(`scion-core`, `scion-layout`, `scion-ui`, `scion-web`, `scion-ota`, `scion-wasm-abi`,
`scion-android`, `scion-router`, `scion-cli`); iOS, Android and wasm cross-target clippy exit 0;
`scion docs --write` clean; Android runner rebuilt from source.

Already in place before 07.1 and unchanged: nested navigation (per-tab stacks), bottom tabs with
lazy mounting, modal routes, interactive back (iOS edge drag, Android predictive back), animated
push/pop/present/dismiss, shared-element transitions on iOS and Android, deep links (cold launch and
while running), safe-area and keyboard insets, Android system back, and the auth gate across every
tab.

### Known platform differences

| Behaviour | iOS | Android | Web |
|---|---|---|---|
| Dismiss a modal route by gesture | drag the card down | system back gesture (Material has no drag-to-dismiss for a full-screen destination) | browser back |
| Back gesture | leading-edge drag, screen follows the finger | predictive back, screen shrinks | browser back |
| Screen change announcement | `UIAccessibilityScreenChangedNotification` | `TYPE_WINDOW_STATE_CHANGED` + accessibility focus | focus moves to the screen element |
| Shared elements | yes | yes | not implemented |
| Glass and blur | yes | not implemented | not implemented |

## P5 — motions by name

Landed in **`f88b7af`**. `scion_ui::motion_recipes` puts the common animations one call away —
`fade_in`, `fade_out`, `slide_in`, `slide_out`, `scale_in`, `scale_out`, `spring_entrance`,
`stagger_entrance`, `press_down`, `press_up`, `bounce`, `shake`, `expand`, `collapse`, `sheet_in`,
`sheet_out`, `push_in`, `push_under`, `pop_out`, `pop_back` — each returning the same `Motion` the
composable builder returns, so `.delay_ms`, `.repeat`, `.on_complete` and direct `animate(..)` use
keep working unchanged. Nothing about frame scheduling or property ownership is exposed; the
recipes are built *on* the existing engine, not beside it.

## P2 — the motion gallery

The gallery's Lab tab has a ninth page, **Recipes**: every motion that has a name, one tile each,
with the exact call written under it in monospace, plus the compositions built on them — a
`sequence`, a `parallel`, a repeat, a keyframe path, a `stagger_entrance` replay, and a tile whose
second tap lands mid-flight to show the engine retargeting instead of restarting. Tapping a tile
plays the motion on that tile, so the page is the API and the demonstration at once.

It is covered by the gallery's own multi-viewport audit (`examples/scion-gallery/tests/multi_viewport.rs`,
18 tests): every lab page is mounted at every audited viewport in light and dark and checked for
clipped text, overlap and undersized targets. That is layout evidence, not visual evidence.

### Captured on a running Android device-class target

The gallery was built, installed and driven on the `scion_accept_api36` emulator (API 36, 1080×2340
at 440 dpi, 60 Hz, software GPU) on 2026-12-28. Everything below is a real frame buffer off a
running app, not a mock:

| Evidence | What it shows |
|---|---|
| `~/.scion/evidence/framework-07/android/recipes-light-top.png` | the Recipes page, light, from `spring_in` down to `press` |
| `…/recipes-light-bottom.png` | the rest of the named motions and the start of the compositions |
| `…/recipes-dark.png` | the same page in dark, with the dark surfaces and the monospace call lines |
| `…/recipes.mp4` | tapping named-motion tiles, each playing on its own tile |
| `…/compositions.mp4` | `sequence`, `parallel`, repeat, keyframes, `stagger_entrance` and the retarget tile |
| `…/appearance-before.png`, `…/appearance-after-live-switch.png` | the feed before and after the *system* appearance was switched under the running app — the restyle that the bug below made possible |
| `…/after-relaunch-dark.png` | the same screen after a relaunch, the only way dark used to arrive |

Two defects came out of looking at it rather than at a test (both in the RSI table): three symbols
were blank because the names were not in the symbol table, and a live system appearance switch did
not restyle an app that never reads the dark-mode signal.

An emulator is not a phone: it has no real panel, no real GPU and no thermal behaviour, so these
are visual and behavioural evidence only. No iOS screenshot exists — this host must not boot an
iOS Simulator and no iPhone has run 07.1 code.

The existing motion demos — animated counter, like burst, swipe actions, staggered entrance,
progress arc, sheets, springs, rubber-band drag, hero morph, parallax collapsing headers, momentum
carousels, skeletons — are unchanged from before 07.1; only the two recordings above were taken.

## P3 — performance instrumentation

Extends the lab that already existed (`scion bench`, `scion_ui::bench`, `scion_core::devtools`)
rather than adding a second one. New in this batch:

| Measurement | Where it comes from | Reported as |
|---|---|---|
| Animation scheduling overhead | `Stage::MotionStep` around the engine step and the native property writes (iOS `apply_motion_batch`, Android `push_motion_to_java`) | `motion_step_us` |
| Layout duration, apart from state | `taffy_layout_us` vs `rust_state_us`, which were already recorded per frame but summarized together | `state_us`, `layout_us` |
| Touch-to-render (the framework's share) | `note_input` when an input event enters Rust, stopped at the vsync that closes the frame | `input_p95_ms`, `input_max_ms` |
| CPU utilization | `clock_gettime(CLOCK_PROCESS_CPUTIME_ID)` on iOS, `/proc/self/stat` on Android, per vsync interval | `cpu_permille`, `peak_cpu_permille` (thousandths of one core) |
| Startup | `mark_process_start` at `run_ios_app` / `nativeInit` / the host loop, closed at the first committed frame | `startup_ms` |
| Memory growth | first to last footprint in the window | `rss_growth` |
| Refresh rate, frame distribution, missed frames, native mutation duration, peak memory | already in `FrameStats` | `active_hz`, `max_hz`, `p50/p95/p99/p999/max_ms`, `dropped`, `native_mount_ms`, `peak_rss` |

Four new scenarios cover what the brief asks to exercise, and they run on device as well as on the
host because they are ordinary Scion UI:

| Scenario | What runs every frame |
|---|---|
| `motion_single` | one card on its own spring, forever: the floor of animation cost |
| `motion_swarm` | 48 cards, each on its own spring, all at once |
| `scroll_motion_state` | a 600-row list scrolled at 2,000pt/s **while** 8 chips animate **and** a value changes every frame |
| `navigation_churn` | screens pushed and popped with animated transitions every 500ms, each over a 300-row list being scrolled |

### Host results, debug (`cargo build`, no optimization)

`./target/debug/scion bench --platform host --seconds 3 --json`, 360 frames per scenario, 8 GB M1,
2026-12-28. Times in milliseconds, stage means in microseconds per busy frame.

| Scenario | p50 | p95 | p99 | p99.9 | state µs | layout µs | motion µs | input p95 | growth |
|---|---|---|---|---|---|---|---|---|---|
| `virtual_list_1000` | 0.045 | 0.275 | 0.284 | 0.305 | 47.6 | 54.3 | 0.0 | 0.274 | 0 |
| `theme_rebuild` | 0.041 | 0.184 | 0.956 | 0.985 | 44.7 | 16.9 | 0.0 | — | 0 |
| `hero_morph` | 0.016 | 0.028 | 0.074 | 0.099 | 17.1 | 0.7 | 0.0 | — | 0 |
| `glass_shader_scroll` | 0.045 | 0.275 | 0.279 | 0.283 | 47.1 | 54.8 | 0.0 | 0.275 | 0 |
| `motion_single` | 0.003 | 0.003 | 0.004 | 0.013 | 3.0 | 0.0 | 0.0 | — | 0 |
| `motion_swarm` | 0.060 | 0.073 | 0.082 | 0.455 | 20.8 | 0.0 | 36.2 | — | 0 |
| `scroll_motion_state` | 0.219 | 0.301 | 0.303 | 0.313 | 48.4 | 123.4 | 4.6 | 0.299 | 0 |
| `navigation_churn` | 0.067 | 0.423 | 0.631 | 0.760 | 69.1 | 63.9 | 0.0 | 0.424 | 0 |

Startup (host loop to first frame) 2.6 ms. Peak footprint 8.7 MB, unchanged from first frame to
last in every scenario — 48 springs for three seconds allocate nothing per frame, as the engine
documents.

**What these numbers are not.** A host run has no display: `actual_dt_us` is zero, so *every*
host frame counts as on time and its `0 dropped` means nothing. The reported `120 Hz` is the
`--hz` the run was asked for, not a panel. `native_mount_ms` is `0` because no view is touched,
and `cpu_permille` is `0` because reading process CPU time needs an FFI call `scion-cli` forbids.
What a host run does measure, honestly, is the Rust work one frame costs: state, layout and
motion. Against a 120 Hz budget (8.333 ms) the worst of these scenarios uses 0.63 ms at p99 —
7.6% of the budget — which bounds the framework's own contribution but says nothing about what
UIKit, RenderThread or the compositor add.

### Host results, release (`--release`, `opt-level = "z"`, thin LTO)

Same command against `./target/release/scion`, same host and day. The shipped profile is built for
size (`opt-level = "z"`), not speed, and is still three to five times quicker than the debug build
everything else in this document was measured with.

| Scenario | p50 | p95 | p99 | p99.9 | state µs | layout µs | motion µs | input p95 | growth |
|---|---|---|---|---|---|---|---|---|---|
| `virtual_list_1000` | 0.010 | 0.067 | 0.069 | 0.110 | 10.3 | 13.2 | 0.0 | 0.067 | 0 |
| `theme_rebuild` | 0.009 | 0.045 | 0.256 | 0.286 | 10.5 | 4.1 | 0.0 | — | 0 |
| `hero_morph` | 0.003 | 0.003 | 0.018 | 0.026 | 3.1 | 0.2 | 0.0 | — | 0 |
| `glass_shader_scroll` | 0.010 | 0.070 | 0.085 | 0.276 | 11.5 | 13.9 | 0.0 | 0.070 | 0 |
| `motion_single` | 0.000 | 0.001 | 0.001 | 0.004 | 1.0 | 0.0 | 0.1 | — | 0 |
| `motion_swarm` | 0.013 | 0.016 | 0.020 | 0.134 | 4.1 | 0.0 | 8.2 | — | 0 |
| `scroll_motion_state` | 0.053 | 0.073 | 0.074 | 0.078 | 11.1 | 30.4 | 0.9 | 0.073 | 0 |
| `navigation_churn` | 0.015 | 0.106 | 0.182 | 0.224 | 16.1 | 16.5 | 0.0 | 0.107 | 0 |

Startup 0.8 ms, peak footprint 5.7 MB, no growth across any run. Forty-eight simultaneous springs
cost 8.2 µs of engine time per frame — 0.1% of a 120 Hz budget.

### What each scenario says

- **Animations do not dominate.** One spring is 0.1 µs of engine time per frame; 48 of them are
  8.2 µs. Stepping the engine is never what makes a frame late.
- **Layout is the expensive half of a scrolling frame.** `scroll_motion_state` spends 30 µs in
  `taffy` against 11 µs in state, because recycling list rows re-lays-out the visible window.
- **Navigation costs the most per frame of any scenario**, and it is state (16 µs) plus layout
  (17 µs) from building and tearing down whole screens — the transition itself is the platform's
  animation, which is why `motion_step_us` is `0` here: `RouterHost` hands push, pop, present and
  dismiss to UIKit and to the Android transition, not to the Rust engine. Only the host's view of
  it is free; what the platform charges for it has to be measured on a phone.

### Android emulator results — an emulator, not a phone

`scion bench --platform android --package scion-gallery --seconds 6`, all eight scenarios, against
the `scion_accept_api36` emulator (API 36, x86-64, software GPU, 60 Hz) running a **debug** APK, on
2026-12-28. This is the first run of the whole measurement set end to end — refresh rate, dropped
frames, native mutation time, motion scheduling, touch-to-render, CPU and startup all come from the
device side, not from the host.

| Scenario | fps | dropped | p50 | p95 | p99 | mount ms | motion µs | input p95 ms | CPU ‰ | peak ‰ | peak MB | growth MB | startup ms |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `virtual_list_1000` | 32.9 | 145 | 33.3 | 50.0 | 66.7 | 1.23 | 0.0 | 46 | 932 | 3600 | 26.8 | 5.2 | 273 |
| `theme_rebuild` | 57.2 | 9 | 16.7 | 16.7 | 50.0 | 1.26 | 0.0 | — | 944 | 2400 | 26.1 | 2.4 | 381 |
| `hero_morph` | 58.7 | 7 | 16.7 | 16.7 | 33.3 | 0.39 | 0.0 | — | 638 | 1200 | 22.4 | 0.1 | 234 |
| `glass_shader_scroll` | 14.8 | 83 | 66.7 | 116.7 | 133.3 | 2.22 | 0.0 | 117 | 1141 | 2200 | 27.5 | 5.0 | 310 |
| `motion_single` | 24.5 | 126 | 33.3 | 66.7 | 66.7 | 0.00 | 851.2 | — | 1068 | 4200 | 19.2 | 0.2 | 405 |
| `motion_swarm` | 18.2 | 109 | 50.0 | 66.7 | 83.3 | 0.00 | 9022.4 | — | 1536 | 2400 | 21.1 | 0.9 | 198 |
| `scroll_motion_state` | 21.5 | 123 | 50.0 | 66.7 | 83.3 | 3.76 | 596.7 | 61 | 1343 | 3000 | 26.6 | 5.0 | 384 |
| `navigation_churn` | 18.4 | 90 | 50.0 | 100.0 | 133.3 | 4.88 | 0.0 | 93 | 1265 | 3000 | 26.4 | 5.9 | 135 |

**None of this is a performance result, and none of it should be quoted as one.** An x86-64
emulator with a software renderer, running an unoptimized build on a laptop that was also
compiling, drops frames for reasons that have nothing to do with the framework. A second run of
the same suite minutes earlier gave `motion_swarm` 3,224 µs of engine time instead of 9,022 µs and
`motion_single` 403 µs instead of 851 µs — a 2–3× spread between runs on the same binary. Treat
the whole table as proof that *every probe reports*, and as a loose upper bound; the release host
numbers above are the real statement about the framework's own cost, and a phone is the only thing
that can say what a frame costs.

What it does establish, which no host run can:

- **The probes work on a device.** `active_hz` finds 60 from the vsync budget, `native_mount_ms`
  charges the JNI flush and the Java-side view writes, `cpu_permille` reads `/proc/self/stat`,
  `input_p95_ms` closes over a real touch, and `startup_ms` is the app's own entry-point-to-first-frame.
- **Native mutation is where device time goes.** `navigation_churn` spends 4.88 ms per busy frame
  mounting views and `scroll_motion_state` 3.76 ms — against 16 µs and 11 µs of Rust state on the
  release host. On a device the framework's Rust work is not the cost; talking to the platform is.
- **Startup is 135–405 ms** from `nativeInit` to the first committed frame, for a debug APK on an
  emulator; the first launch after an install cost 1,088 ms with the dex still cold. Process
  creation and the splash window happen before `nativeInit` and are not in that number.
- **Memory is flat enough to rule out a per-frame leak**: 0.1–6.6 MB of growth over six seconds of
  scrolling and view churn, which is the view recycler's working set, not accumulation.

### Still only measurable on hardware

Every probe has now reported at least once (on an emulator, above), so what is left is not
plumbing but hardware. A real panel's refresh rate, missed vsyncs under a real compositor, CPU and
memory behaviour on a phone's scheduler, thermal state, and the part of touch-to-render that
happens before UIKit or the Android input dispatcher hands the touch to Rust all need a device.
The iOS side has produced no number at all: its probes are implemented and lint clean on
`aarch64-apple-ios`, and no iPhone or simulator has run them. No 90 Hz or 120 Hz claim is made
anywhere in this document.

## P4 — motion correctness and stress

Most of what the brief lists was already held by tests written with the engine, and those are named
in the P0 table: interruption and cancellation, gesture cancellation, re-grab mid-flight
(`a_second_drag_continues_from_where_the_card_was_caught`, `touching_a_flying_card_catches_it_where_it_is`),
removal during an animation (`stop_node_drops_every_track_for_a_destroyed_view`,
`a_destroyed_node_leaves_no_pose_for_a_recycled_id`), ownership conflicts
(`motion::owner::tests::*`), concurrent sequences
(`parts_that_follow_each_other_on_one_property_are_not_cut_short`), reduced motion changing
mid-flight (`turning_reduce_motion_on_lands_what_is_already_moving`), backgrounding
(`suspending_drops_a_half_gesture_and_rebases_the_clock`, and the queued release and scroll offset
that survive it) and mount/unmount churn (`repeated_mount_unmount_churn_leaves_no_leak`).

What was missing is in `crates/scion-ui/tests/motion_stress_tests.rs`, five tests on the virtual
clock, whole suite 0.14 s:

| Test | What it abuses |
|---|---|
| `a_gesture_faster_than_the_frames_never_strands_the_card` | 40 grabs, reversals, cancels and flings with at most one frame between them; the card never leaves the screen and rests on a detent, not between two |
| `a_refresh_rate_that_changes_mid_flight_lands_in_the_same_place` | the same spring at 120 Hz, at 60 Hz, and at a rate that halves 20 frames in: all three land within 0.5 pt of the target |
| `a_keyboard_opening_during_a_transition_leaves_one_screen_and_no_stale_gesture` | keyboard up during one push and down during the next: never more than one back gesture live, because each push ends the one before it |
| `a_screen_torn_down_mid_animation_reports_back_exactly_once` | `stop_node` while a 600 ms ease is in the air: exactly one completion report, `finished == false`, and no pose left behind |
| `a_long_session_keeps_the_engine_flat` | eight cards restarting every 90 frames for a bounded run: track count stays a working set, nothing drifts to NaN or past its target, and the engine still settles |

The soak is bounded and resumable, as the brief asks: `SCION_SOAK_FRAMES` sets the frames one run
covers (default 30,000) and `SCION_SOAK_OFFSET` where it starts, so the machine's storage guard is
never a factor — the run allocates nothing per frame and writes nothing to disk. Evidence from this
host, 2026-12-28:

| Run | Frames | Virtual time at 120 Hz | Wall | Result |
|---|---|---|---|---|
| default | 30,000 | 4 min | 0.14 s (whole suite) | pass |
| `SCION_SOAK_FRAMES=2000000` | 2,000,000 | 4 h 38 min | 9.19 s | pass |
| `SCION_SOAK_FRAMES=2000000 SCION_SOAK_OFFSET=2000000` | 2,000,000 resumed | 4 h 38 min, second chunk | 9.19 s | pass |

No panic, no stale callback and no unbounded growth in any of them. What this cannot show is a leak
on the *platform* side — retained `UIView`s, Java references, native animator objects — which needs
Instruments or `adb shell dumpsys meminfo` against a running app.

## Gate at the head of this branch

Re-run after every batch above, on 2026-12-28:

| Check | Command | Result |
|---|---|---|
| Host lint | `cargo clippy -p scion-core … -p scion-cli --all-targets -- -D warnings` | exit 0 |
| Library regression | `cargo test -p scion-core -p scion-layout -p scion-ui -p scion-web -p scion-ota -p scion-wasm-abi -p scion-android` | **729 passed, 0 failed, 5 ignored** |
| CLI regression (baseline preserved) | `cargo test -p scion-cli` | **562 passed, 0 failed, 2 ignored** |
| Gallery and templates | `cargo test -p scion-gallery` | **24 passed, 0 failed** |
| iOS, iOS + `hot-reload,ota`, Android, Android + `ota`, wasm | `scripts`-driven cross-target clippy, `-D warnings` | exit 0 each |
| Generated documentation | `scion docs --write` | `scion docs: up to date` |

The library suite grew from the 705 of the P0 table to 729: five motion stress tests, four benchmark
scenario tests, the appearance-watch test, and the telemetry summary tests added with the new
measurements.

## Defects found and fixed (RSI)

| Defect | Fix | Regression test |
|---|---|---|
| The frame recorder reached for `Instant::now()` on an input event, which traps in a wasm guest (`unreachable`), so every OTA hot-reload test failed the moment input telemetry was added | `note_input` / `note_input_at` compile to nothing on `wasm32` | `scion-ota`'s `hot_reload_tests` and `ota_tests` (6 + 7 tests) |
| Two tests could share one temp directory when both asked within the same microsecond, so the asset suite failed intermittently (`an_app_without_assets_has_none`) | `TempDirGuard` adds a process-wide counter to the directory name | the asset suite itself, now deterministic across repeated runs |
| A card modal armed no gesture at all on iOS: `can_back` refused it and nothing replaced it | `DismissGesture` | `a_card_modal_takes_the_dismiss_gesture_and_a_pulled_card_goes_away` |
| A screen reader stayed on the screen a navigation had left | `AnnounceScreen` | `every_navigation_sends_a_screen_reader_to_the_screen_that_arrives`, `a_screen_announcement_names_a_live_node_and_only_the_last_one_asked_for` |
| Three tiles in the gallery were blank on the emulator: `tray.and.arrow.down`, `square.stack.3d.up` and `waveform.path.ecg` are not in `SYMBOL_NAMES`, and `scion check`'s SCION025 missed them because it only matches a literal written at the `Icon::system` call site, not one passed through a table. The audit added for it then found a fourth, `water.waves`, on the Coast tile of the **`scion new` social template** — shipped to every app made from it | the names corrected to symbols that exist; `Icon::system` warns once per unknown name on a debug build, where no lint can reach; and the gallery's headless audit now fails on any mounted `sf:` asset that is not a real symbol | the gallery's multi-viewport audit (18 tests) — restoring one of the three bad names makes it report 281 violations |
| Switching the *system* appearance under a running app did not restyle it — dark only arrived on the next launch — because both shells rebuild on a viewport change only when the tree subscribes to the dark-mode signal, and an app that merely reads `Theme` does not | `Runtime::watches_dark_mode`, and both shells request a rebuild on an appearance flip when nothing watches | `a_tree_says_whether_it_follows_the_system_appearance`, and the before/after screenshots above |
| `scion bench` reported `startup_ms` as `0` for every device run: the app answers `startup_us` in its `hello`, but the benchmark connects while the app is still starting, so it asked before the first frame had been committed | the startup time is taken again from a second `hello` once frames are flowing, keeping the first non-zero answer | the emulator table above, which now carries a startup figure for all eight scenarios |

## Verification gaps

- No physical iPhone or Android device has run any 07.1 code. The last device session was an
  iPhone XR on 2026-12-11, before all of it.
- iOS has run nothing at all: no iPhone, and no Simulator, because this host must not boot one.
  Every iOS claim in this document is a compile-and-lint claim.
- The Android evidence (P2 screenshots and recordings, the P3 measurement table) comes from the
  `scion_accept_api36` emulator with a software GPU, running a debug APK. It proves behaviour and
  that every probe reports; it is not a performance result, and the table's own numbers moved by
  2–3× between two runs of the same binary.
- The P4 stress runs are host-only: Rust work on an M1, not frames on a panel. They cannot see a
  leak on the platform side (retained `UIView`s, Java references, native animators).
- The reference application is no longer the gap it was when this list was written: twenty-six
  screens of it exist, and the thirteen framework defects it found have their own table in
  [the UI report](FRAMEWORK_07_UI_REPORT.md#framework-defects-the-application-found). The gaps that
  remain are the device ones above.
- No 90 Hz or 120 Hz claim is made anywhere: no such panel has been measured.

## 07.2 P4 — release builds, repeated runs, and where the variance lives

The table above was a **debug** APK measured once. 07.2 asks for release builds, repeated runs with
distributions, and an explanation for the `motion_swarm` spread. All of the following was run on
2026-12-28 against `e4789d7`, with the **release** Finance Lab APK (`SCION_APK_RELEASE=1`,
1,233,426 bytes) on the same `scion_accept_api36` emulator.

### The spread is the emulator's clock, not the engine

`motion_swarm` is deterministic: 48 springs, a fixed step, the same work every frame. If its cost
moved, the engine would be at fault. Five host runs and three device runs of the same release code:

| Where | Runs | `motion_step_us` | Spread |
|---|---|---|---|
| Release host (M1, no emulator) | 5 | 34.3, 34.0, 31.0, 32.3, 30.6 | **1.12×** |
| Release APK on the emulator | 3 | 647.5, 1187.6, 1404.5 | **2.17×** |
| Debug APK on the emulator (earlier run) | 2 | 3,224 and 9,022 | 2.80× |

The same scenario on the same release binary is stable to ±6% when nothing emulates the CPU, and
moves by more than 2× when something does. On the device the figure tracks the CPU the emulator was
getting at the time — 948‰ → 647 µs, 1,214‰ → 1,188 µs, 1,164‰ → 1,405 µs — while frame counts and
drop counts barely move. The variance is the measurement environment, and the host figure is the
engine's actual cost: **34 µs for 48 springs, about 0.7 µs per spring per frame**.

`motion_single` behaves the same way: 0.1–0.2 µs across five host runs, 179–285 µs across three
device runs.

### Release against debug, same scenarios, same emulator

| Scenario | fps (debug → release) | p95 ms | native mount ms (debug → release) | startup ms |
|---|---|---|---|---|
| `virtual_list_1000` | 32.9 → **36.6** | 50.0 | 1.23 → **0.73** | 255 |
| `theme_rebuild` | 57.2 → **57.4** | 16.7 | 1.26 → **1.25** | 354 |
| `hero_morph` | 58.7 → **59.3** | 16.7 | 0.39 → **0.52** | 202 |
| `glass_shader_scroll` | 14.8 → **17.0** | 100.0 | 2.22 → **1.96** | 341 |
| `scroll_motion_state` | 21.5 → **33.4** | 50.0 | 3.76 → **1.47** | 271 |
| `navigation_churn` | 18.4 → **31.0** | 66.7 | 4.88 → **1.63** | 73 |
| `motion_swarm` | 18.2 → **29.0 ± 1.1** | 50.0 | 0.00 | 152–184 |
| `motion_single` | 24.5 → **32.6 ± 2.5** | 50.0–66.7 | 0.00 | 96–111 |

Peak RSS 20.1–27.2 MB; growth over each run 0.04–0.81 MB, which is the recycler's working set.

**This is still not a performance result.** An x86-64 emulator with a software renderer cannot say
what a frame costs on a phone, and nothing here should be quoted as a device number. What it does
support is a narrower claim: where a release build changes the picture, it is in *native mutation*
— `navigation_churn` fell from 4.88 ms to 1.63 ms per busy frame and `scroll_motion_state` from
3.76 ms to 1.47 ms — which is consistent with the earlier finding that on a device the framework's
Rust work is not the cost, talking to the platform is.
