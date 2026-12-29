# Motion, animation and gestures: what is there, and how it is known

A4, 2026-12-29. Code on branch `wip/a4-motion`, worktree `~/.scion-gate/wt/a4-motion`, from `9046d75`. Line numbers are of that branch.
Sections 1 to 8 were written before anything was compiled, with line numbers of that branch. **§9 says what was built and run on 2026-12-30, and it wins where they differ.**
Every test named *new* has run and passed since.

## Summary

- **The brief is wrong about what is missing.** Keyframes, sequences, parallel groups, stagger, layout animations and scroll-linked movement
  exist since framework-07, on the one engine, with tests that ran. Reduced motion does too, with fades. I built none of them again.
- **They had defects, and I fixed those.** Five are in code the brief calls missing (§2, 1 to 5).
- **One primitive was missing:** a view that moves along with another view's motion. That is `.follows(..)` now, for gesture-driven transitions.
- **Android half-ignores reduced motion.** The engine hears about it. The route changes, the effects and the parallax do not. The fix is one line
  in Rust and one in Java, in files of A7 and A3: [host-steppers.patch](patches/host-steppers.patch).
- `.shared_element` and `.keyboard_docked` are **deleted**.
- No frame rate is claimed. No device was attached.

## 1. How to read the table

| Status | Means |
|---|---|
| verified | it works by a test or a run that is on record |
| partial | part of it works; the row says which |
| defective | it is there and does the wrong thing |
| missing | nothing does it |
| delegated | the platform's own animation does it; the row names it |
| unsupported | the platform has no such thing, or the framework decided against it |

| Tier | Means |
|---|---|
| headless | a test on the virtual clock, run before this work |
| **new** | such a test, written here, **not run** |
| screen | the 18 acceptance scenarios on the iOS 26.3 Simulator, the Android 16 emulator and Chrome 159 on 2026-12-25, with injected gestures (`docs/MOTION_PARITY.md`) |
| code-read | I read it; nobody has seen it |

Short names: `core` is `crates/scion-core/src`, `ui` is `crates/scion-ui/src`, `ios` is `crates/scion-ios/src`, `java` is `templates/android-runner/…/ScionViewMounter.java`,
`web` is `crates/scion-wasm-abi/src/guest/tactile.rs`.

## 2. Defects found

| # | Defect | Hosts | Evidence | State |
|---|---|---|---|---|
| 1 | A part of a `sequence`, `parallel` or `stagger` **lost its `.repeat(..)`, its `.auto_reverse()` and its `.on_complete(..)`**. It played once and the callback never ran | all | `shifted_tracks` at `9046d75` read the delay and nothing else | fixed, `ui/motion_compose.rs:687`; new tests |
| 2 | **A repeated sequence that moves one property twice played its first step once.** Every later pass had only the last step, because the second track ends the first as it begins | all | `core/motion/play.rs`, `begin` | fixed: one track for each property, `ui/motion_compose.rs:783`; new test |
| 3 | A later part that **says where it starts** took the property at time zero and ended the earlier parts | all | `start_track` at `9046d75` | fixed in the engine, `core/motion/play.rs`; new test |
| 4 | **A scroll container drove one target.** The last `.on_scroll_motion(..)` replaced the others without a word. The web's own code says so in a comment | all | three maps of one binding: `motion_host.rs`, `ios/mounter.rs:1488`, `pack.rs:1897` | fixed for all three hosts without touching them: `drain_requests` hands over one binding with every target; new tests |
| 5 | Keyframes whose last stop comes before the end **shortened the pass** of a repeat | all | `keyframes` at `9046d75` | fixed; new test |
| 6 | Under reduced motion a parallax header was dropped whole, **and the title of the screen never appeared**: the bar is built with no opacity and only the scroll offset shows it | iOS; Android once its flag is set | `scion_layout::motion::reduce` | fixed, `crates/scion-layout/src/motion.rs:707`; new test |
| 7 | **Android never told `scion_layout::motion` about reduced motion.** `RouterHost` keeps a leaving screen for a transition that takes no time, transitions from a spring keep their length, the parallax still moves | Android | `set_reduced_motion` has no caller in `scion-android` | patch |
| 8 | A drag or a scroll does not stop a platform effect that is playing on the same view. `core/motion/owner.rs` asks hosts to, and `MotionHost` does | iOS, Android | `app.rs:484`, `jni_bridge.rs:540` | patch |
| 9 | The iOS skeleton **sweeps for ever under Reduce Motion** | iOS | `ios/mounter.rs:121` has no check | [ios-shimmer.patch](patches/ios-shimmer.patch), for A2 |
| 10 | What the page animates by itself (switch, op transitions, the device frame) ignores `prefers-reduced-motion` | web | `crates/scion-web/src/shell.rs:84-139` | [web-css.patch](patches/web-css.patch), for A15 |
| 11 | Documentation: `background(..)` said it mixes in Oklab, and it mixes in linear light. `.on_pan` was said to hear only the end of a drag, and it hears all of it. The Android skeleton was said to stand still, and it pulses. The web hero was said not to exist | — | `runtime.rs:1451`; `java:1369`; `tactile_tests.rs:192` | fixed in the sources |

Known and left:

- **A pulse that is running when reduced motion is turned on goes on** on iOS. New ones are dropped. `ios/mounter/motion.rs:463`. The engine lands its own.
- **An iOS theme switch that changes nothing on screen** leaves the links of the new tree in the queue until the next flush. They are the same links, so nothing shows.
- `.spring(..)` on a node builder is as dead as the two I deleted. It was not in the brief.

## 3. Capabilities

### Motion

| Capability | Where | iOS | Android | Web |
|---|---|---|---|---|
| Springs, timing curves, decay | `core/motion.rs:174-365` | verified · screen | verified · screen | verified · screen |
| Keyframes, one curve | `ui/motion_compose.rs:365` | verified · headless | the same | the same |
| Keyframes, a curve or spring each; colours | `:398`, `:416` | **new** | **new** | **new** |
| Sequence, parallel, stagger | `:859`, `:870`, `:876` | verified · headless | the same | the same |
| … of parts that repeat | `:783` | was defective · **new** | the same | the same |
| Interruption, keeping the speed | `core/motion/play.rs` | verified · screen | verified · screen | verified · screen |
| A curve replacing a moving value | `core/motion.rs`, `step_leaf` | partial: it starts at rest. Only springs carry speed | the same | the same |
| Layout animation (FLIP) | `core/motion_host.rs`, `start_layout_transitions` | verified · screen; partial: content is stretched while its box changes size | the same | the same |
| Entrances and exits | `core/motion/owner.rs:264`, `core/exit.rs` | verified · screen | verified · screen | verified · screen |
| Scroll-linked, one target | `core/motion.rs:2433` | verified · screen | verified · screen | verified · screen |
| Scroll-linked, several targets | `core/motion.rs:2170`, `:2528` | was defective · **new** | the same | the same |
| Following another view | `core/motion/link.rs:75` | **new** | **new** | **new** |
| Shared element (`hero`) | `ui/hero.rs` | delegated: `CASpringAnimation`, `ios/mounter/hero.rs:142` · code-read | delegated: `ValueAnimator`, `java:1770` · code-read | partial: the engine flies place and scale, not the radius · headless |
| Parallax header | `ui/motion.rs`, `ParallaxHeader` | native, in the scroll delegate, `ios/mounter.rs:488` · code-read | native, `java:1594`; no stretch: Android has no pull past the top · code-read | partial: **new**. It lags; it stretches only where the browser reports a negative offset, as I know Safari to **[inferred]** |
| Rolling numbers | `ui/motion.rs`, `animated_counter` | delegated: `CATransition` push, `ios/mounter/motion.rs:446` · code-read | delegated: `ViewPropertyAnimator`, `java:1514` · code-read | **new**: what Android does. On both, the old digits vanish instead of rolling out |
| Pop, shake, pulse, arc | `ui/motion.rs` | delegated: `CAKeyframeAnimation`, `CABasicAnimation` | delegated: `ObjectAnimator`, `ValueAnimator` | verified · headless, on the engine |
| `transition(..)` on a style | `TransitionSpec` | delegated: `UIViewPropertyAnimator`, `ios/mounter.rs:1879` | delegated: `ViewPropertyAnimator` | delegated: CSS transitions, an ease and never a spring |
| Frame rate request | `core/display.rs` | `CADisplayLink` range; never seen on 120 Hz | frame-rate vote; never seen on 120 Hz | unsupported |

### Gestures

| Capability | iOS | Android | Web |
|---|---|---|---|
| Drag with resistance, detents, release speed (`core/motion.rs:2397`) | verified · screen, injected | verified · screen, injected | verified · screen, injected |
| `.on_pan` | hears every phase of the drag of a node with `.on_pan_motion`, `core/runtime.rs:1451` · code-read | the same | the same · headless |
| Back gesture of a stack | the screen follows the finger, `ios/mounter/motion.rs:607` · code-read | system predictive back, `ScionActivity.java:80` · code-read | **unsupported**, and said: `HostAction::Unplayed`. The browser owns it |
| Dragging a modal down | `ios/mounter/motion.rs:614` · code-read | unsupported by design: back dismisses it | **unsupported**, and said |
| Press feedback, swipe rows, pull to refresh | native · code-read | native · code-read | press and swipe rows · headless. Pull to refresh: missing |
| Pinch, rotation with two fingers | missing | missing | missing |
| Haptics | `UIImpactFeedbackGenerator`, `ios/mounter.rs:242` · code-read | `HapticFeedbackConstants` · code-read | unsupported: `PerformHaptic` is decoded and dropped |

No finger has touched any of this since rebuilds went through `ExitPool`. The recognizers are not covered by any test.

### Lists and images

| Capability | iOS | Android | Web |
|---|---|---|---|
| Virtualized lists: a ring of cells, `ui/virtualize.rs` | verified · headless; the scroll view is native | the same | the same, on the page's `scroll` event, `shell.rs:1079` · code-read |
| `cx.lazy_list` | unsupported on every host, and says so (A3) | | |
| Decoding off the main thread to the size of the frame | `ios/images.rs` · code-read | `java:3985` · code-read | the browser |
| Image cache | 48 MB in memory, 128 MB on disk, `ios/images.rs:34` · code-read | at most 48 MB in memory, and a disk cache, `java:4040` · code-read | the browser |
| Loading images only when they come near | partial: a virtual list does it by having no cell. A plain scroll view loads all | the same | the same: no `loading="lazy"` |

## 4. Reduced motion

| | iOS | Android | Web |
|---|---|---|---|
| Where it is read | `UIAccessibilityIsReduceMotionEnabled` and its notification | `ANIMATOR_DURATION_SCALE == 0`, on resume. **Not while the activity is in front** (patch) | `prefers-reduced-motion`, with a listener |
| The engine | verified · screen, with the setting injected | the same | the same |
| Route changes, effects, transitions | yes · code-read | **defective** (patch) | yes · headless |
| Effects the platform plays | dropped before they are queued | not dropped, but the system makes its animators take no time | dropped |
| Endless animations | shaders stand still; the skeleton sweeps on (patch) | shaders stand still, `java:2441`; what `ObjectAnimator` does with an endless one at scale 0 was not looked up | the spinner goes on turning |
| Has the real switch been flipped with the app running? | **no** | **no** | **no** |

What the engine does with it (`core/motion/play.rs:451`): whatever travels is at its end in one step. The opacity and colour of an `animate(..)` fade over 150 ms.
An endless repeat rests where it began. A drag still follows the finger, and its release lands on the detent.

**Entrances fade since 2026-12-30** (§9). Exits still land at once. What follows is why that was a question. Apple asks to
[reduce automatic and repetitive animation](https://developer.apple.com/design/human-interface-guidelines/accessibility), and names replacing movement by fades as one good way.
Landing at once satisfies the first and is not the second. Acceptance scenario 13 asserted it, and passed on three platforms.
On Android the setting is called *Remove animations*, and nothing at all is the literal reading.

New for apps: `scion::motion::reduced_motion()` and `ScrollMotionBinding::decorative()`. The second is opt-in, because the engine cannot tell a parallax from a bar that is held in place by moving it.

A scale between 0 and 1, or above it, is ignored by the engine and honoured by what the platform plays. A developer who sets 10x sees half of the app slow down.

## 5. The patches

All are in the tree since 2026-12-30 (§9). They are kept as they were written.

| Patch | Files | Owner | Does |
|---|---|---|---|
| [host-steppers.patch](patches/host-steppers.patch) | `app.rs`, `jni_bridge.rs`, `ScionHost.java` | A7, A3 | Defects 7 and 8. Reads the setting before `nativeInit`, because the first screen is built inside it. Watches it while the activity is in front. **The runner has to be built and pinned again** |
| [ios-shimmer.patch](patches/ios-shimmer.patch) | `mounter.rs` | A2 | Defect 9 |
| [web-css.patch](patches/web-css.patch) | `shell.rs` | A15 | Defect 10 |
| [lottie-rive-catalogue.patch](patches/lottie-rive-catalogue.patch) | `catalog.toml` on `wip/a14-bridge` | A14-bridge | [lottie-rive.md](lottie-rive.md) |

Without them everything else here still works. The only calls the hosts have to know, they know already.

## 6. Cost

`crates/scion-cli/src/motion_cost.rs` uses the clock of `run_frame_budget`, which is the CPU time of the thread, and measures 48 views at once. A test fails when a scene stood still while it was measured.
One release run on 2026-12-30, with other work on the Mac:

| 48 views | P99, µs of thread CPU |
|---|---|
| Springs | 19.3 |
| Keyframes | 12.8 |
| A sequence with repeats | 10.8 |
| Scroll-linked | 8.0 |
| Following a drag | 9.5 |
| Layout transitions, a new layout every ten frames | 263.3 |
| Springs, reduced motion | 0.2, after one frame that lands them |

Only a release build is held to the budget of 2 ms, in a step of the gate. A debug build broke it once, at 2.05 ms, in the frames where all 48 views get
a new layout: starting a layout transition looks through every running track, for each of four channels of each view.

It measures Rust stepping the engine and writing the frame down, on this Mac. **It says nothing about frames on a phone.** That is A5's, and blocked on hardware.
`crates/scion-android/tests/motion_alloc_tests.rs` now has a link in the frame that must not allocate.

## 7. Tests and faults

| Area | New tests | Fault to plant |
|---|---|---|
| Links | 8 in `core/motion/link.rs`, 1 in `ui/motion.rs` | call `move_links` before the immediate values are written: the target is a frame behind |
| Keyframes, repeats and shared properties | 8 in `ui/motion_compose.rs`, 2 in `core/motion/play.rs` | return `tracks` from `one_per_property`; pass `Some(1)` for the passes in `placed` |
| Scroll | 1 in `core/motion.rs`, 1 in `core/motion_host.rs` | return the requests unmerged; use `insert` for `absorb` |
| Reduced motion | 1 in `core/motion.rs`, 2 in `scion-layout` | return `None` for the parallax without asking for the title |
| Web | 4 in `tactile_tests.rs`, one of them in place of an older one | swap the sign of the roll; leave out `.decorative()` |
| Cost | 1 in `motion_cost.rs` | give a scene no motion |

All of them were planted on 2026-12-30, and each made its test fail (§9).

## 8. When builds are cleared

1. `pmset -g batt`. Below 20 %, stop.
2. Through the gate: `cargo test -p scion-core -p scion-layout -p scion-ui -p scion-wasm-abi`, then `scion-web`, `scion-android`, `scion-cli`.
3. Clippy for the host, `aarch64-apple-ios`, `aarch64-linux-android` and `wasm32-unknown-unknown`, once without and once with the patches.
4. The faults of §7, one at a time.
5. `scion docs --write`: `ai/SKILL.md` and `llms.txt` still name the two deleted builders.
6. `cargo test --release -p scion-cli --lib motion_cost -- --nocapture`, and the numbers go into §6.

**Merge order.** I touch `core/runtime.rs` and `core/node.rs` only to delete lines, and A6 changes both. I touch `verify.rs` in one word, `pub(crate)`, and A17 changes it.

## 9. Built, 2026-12-30

On the host. **No device has shown any of it.** The whole workspace was linted and tested again on the commit that was handed over; the integration map has those counts.

| What | State |
|---|---|
| Tests of `scion-core`, `-layout`, `-ui`, `-wasm-abi`, `-web`, `-cli`, `-android` and `motion-acceptance` | first run: 1,714 ran, 1,712 passed. One failure waits for `scion docs --write`, the other was a stale guide, made again since |
| Tests of `scion-plugin`, with the one that compiles every quickstart | 43 of 43 passed |
| The 18 scenarios on a simulated screen, also with slow frames | passed |
| `motion_alloc_tests`, with a link in the frame | passed: nothing is allocated per frame |
| The Android runner | built and pinned again with the Java of `host-steppers.patch` |
| Every row marked *screen* or *code-read* for new behaviour | not executed |

**Faults.** The 9 of §7 and 11 more, one at a time, before the work was moved onto the Android UI work. Every one made a test fail. The 11: a later part that starts at once, a decorative scroll and a scroll from code that still travel;
the entrance that lands at once, one cut short when the switch comes on, a staggered one that is not reduced, or is left to the runner; `.on_pan` not told by the guest or by a phone's host; Android not telling `scion_layout::motion`, or telling it after the first screen.

**What was decided or found while building it:**

- **An entrance fades under reduced motion** (`MotionEngine::enter`), over the 150 ms of a play, in its place from the first frame. One without a fade of its own, such as `SlideInRight`, gets one. Acceptance scenario 13 asserted that it lands at once; it now asserts that nothing travels and that each of the four fades. That is a ruling and not a repair, and the only place where one changed an acceptance check. Exits land at once as before.
- **`.entrance_stagger(..)` was not reduced on the phones.** It is read off the node and never went through `reduce`, so on iOS it rose and scaled under Reduce Motion. All hosts ask `scion_layout::motion::staggered_entrance` now. On Android the engine plays the fade, because the setting makes the system's own animators take no time.
- **`.on_pan` hears a whole drag**: began, every change, the end with its speed, and a drag the system took away as an end without one. Only a view with `.on_pan_motion(..)` is watched. A test drives it through the guest; that the two phones' hosts pass on every sample is read from their source, since they do not compile here. So the guide offers it.
- `web-css.patch` was in the tree already (`3faee54`).
- Lottie and Rive have a view and typed calls in the catalogue, which makes them *missing* and not *defective*. Rive has deprecated the API its calls are of; the entry says so.
