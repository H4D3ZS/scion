# Motion: what runs where, and what has actually been seen running

> **New on 31 December 2026, and for development only:** `ReorderableList`, `zoomable_image`, boxes whose content keeps its shape while they grow,
> and rows that give way by themselves. An independent reading found that a list which gets shorter during a drag ends the app, that rows can stay
> in the wrong place on iOS after a drag to the edge, that what is in a growing card can lose its place, and that a zoomed photo can vanish when the
> phone is turned. All of it is corrected, and this note goes when a second reader has said yes.
>
> Where it was seen, and it was on no phone:
>
> - a row with a button in it is lifted by the button too: **emulator** (Android, API 36); by the button it was not tried on iOS;
> - one tap on a picture that zooms is told once: **simulator** (iOS), **emulator** (Android);
> - a quick drag of an enlarged picture was told as a tap on Android, and is not any more: **emulator**;
> - a page opened from a card was not seen on Android until its flight was over, and is now seen growing: **emulator**. On iOS: **simulator**.
>
> [What was done and what was not](evidence/framework-10/motion-performance.md).

Scion has exactly one motion implementation. `scion_core::motion` integrates the physics,
`scion_core::motion_host` holds the bookkeeping around it, and `scion_core::motion_wire` serialises
one frame of it into a single buffer. Every platform encodes that same buffer and applies the
channels whose bit is set. Nothing on any platform decides when something animates, how far it
travels, or where a flick lands.

This document says which pieces are wired on each platform and — separately — which have been
observed running on real hardware or in a real browser. Those are not the same claim, and the
difference is the point of this file.

## The shared layer

| Piece | Where | What it owns |
| --- | --- | --- |
| `MotionEngine` | `scion-core/src/motion.rs` | Springs, timing curves, decay, sequences, repeats, exit ghosts, the per-frame channel batch, reduced-motion collapse. |
| `apply_pan_sample` / `apply_scroll_offset` | same | The whole gesture reduction: rubber-band resistance, snap-detent selection, release physics, catching an in-flight track on touch-down. |
| `MotionHost` | `scion-core/src/motion_host.rs` | Created-this-flush tracking, exit ghost ownership, FLIP inversion from a moved rectangle, gesture bind queueing, sample buffering, suspend. |
| `ExitPool` | `scion-core/src/exit.rs` | What a rebuild does to motion: matching old content to new, handing departing views to ghost ids, placing them back, freeing them. |
| `motion_wire` | `scion-core/src/motion_wire.rs` | The fixed-stride frame buffer, the gesture-input batch, and the bind list. |

A host supplies three things and nothing else: the frame's mutation ops, the samples its
recognizers reported, and a per-frame tick carrying the frame's own timestamp.

## Platform wiring

| Capability | iOS | Android | Web |
| --- | --- | --- | --- |
| Frame clock | `CADisplayLink`, paced by `Demand` | `Choreographer`, one authoritative loop in `ScionHost` | `requestAnimationFrame` |
| Idle shutdown | display link is paused | pump stops posting callbacks | loop stops requesting frames |
| Property application | direct `CALayer` / `UIView` mutation | `applyMotion(ByteBuffer, int)`, one JNI call per frame | inline `transform` / `opacity` / `border-radius` / `background-color` |
| Entrances | yes | yes | yes |
| Exits and ghost pool | yes | yes | yes |
| FLIP layout transitions | yes | yes | yes |
| Pan gestures | `UIPanGestureRecognizer` | `MotionPanTracker` (touch slop + `ScionVelocity`) | pointer events + a velocity measured over `VELOCITY_HORIZON_S` |
| A drag that starts with a long press | `UILongPressGestureRecognizer` | `MotionPanTracker` with the system's long press time | **no**: it does not start, and the page scrolls |
| Pinch, turn, double tap, drag while zoomed | `UIPinch`, `UIRotation`, `UITap` and `UIPanGestureRecognizer`, one report | `ScionZoom` | **unsupported**, and said: the page itself is what two fingers zoom |
| Zoom for whoever cannot pinch | two actions of VoiceOver | two actions of TalkBack | the browser's own |
| Content that keeps its shape in a box that changes size | in the engine; each host says what is in the box | the same | the same |
| Scroll-linked motion | scroll delegate | scroll-change listener | `scroll` listener |
| Links (`.follows(..)`) | in the engine, no host code | the same | the same |
| Reduced motion, engine | `UIAccessibility`, with a notification | `ANIMATOR_DURATION_SCALE == 0`, watched while the activity is in front | `prefers-reduced-motion: reduce`, with a change subscription |
| Reduced motion, `scion_layout::motion` (route changes, effects, transitions from a spring) | yes | yes, before the first screen is built | yes |
| An exit under reduced motion | a fade in place over 150 ms, played by the engine | the same | the same |
| `.entrance_stagger(..)` under reduced motion | a fade, played by UIKit | a fade, played by the engine: the setting makes the system's own animators take no time | a fade, played by the engine |
| Lifecycle re-base | yes | yes | `visibilitychange` → `scion_on_lifecycle` |

Platform code is a reporter in both directions. The Android recognizer and the browser's pointer
handlers forward raw translation and velocity in logical points and make no decision; a contract
test fails the build if a spring, easing curve, keyframe or view mutation appears in either.

## Verification status

All 18 scenarios of the [acceptance app](#the-acceptance-app) pass in release builds on an iOS 26.3
Simulator, an Android 16 emulator and Chrome 159. No phone has run it.

`scion api` reads this table. "Injected" means the gesture was queued by the app, not made by a finger.

| Scenario | iOS | Android | Web |
| --- | --- | --- | --- |
| Startup | simulator | emulator | browser |
| Entering | simulator | emulator | browser |
| Exiting | simulator | emulator | browser |
| FLIP | simulator | emulator | browser |
| Pan | simulator, injected | emulator, injected | browser, injected |
| Scroll-linked | simulator, injected | emulator, injected | browser, injected |
| Flick / spring release | simulator, injected | emulator, injected | browser, injected |
| Snap | simulator, injected | emulator, injected | browser, injected |
| Gesture interruption | simulator, injected | emulator, injected | browser, injected |
| Cancellation | simulator, injected | emulator, injected | browser, injected |
| Rapid mount / unmount | simulator | emulator | browser |
| Background / foreground | simulator, injected | emulator, injected | browser, injected, scripted transition |
| Reduced motion | simulator, preference injected | emulator, preference injected | browser, preference injected |
| Responsive layout change | simulator | emulator | browser |
| Ghost cleanup | simulator | emulator | browser |
| Idle shutdown | simulator, injected | emulator, injected | browser, injected |
| Interaction stress | simulator, injected | emulator, injected | browser, injected |
| Long-running | simulator, injected | emulator, injected | browser, injected |

What that leaves unproven on every platform:

- **The OS recognizers.** Gestures were injected where the recognizers queue theirs, so touch slop,
  velocity estimation and competing gestures are not covered. An iPhone XR was checked by hand
  for pan, flick and snap before rebuilds went through `ExitPool`, and not since.
- **The OS reduced-motion switch.** The preference was injected where the OS listener writes it.
- **Real display timing**, on iOS and Android.
- **A browser really stopping a hidden page.** The transition in the web run was scripted.

## Exits, and what a rebuild does to motion

`.exiting(..)` plays when a rebuild leaves a node out. A rebuild runs the root builder on a fresh
`Runtime`, which numbers its nodes from the start again, so an old id and a new one can be equal and
mean unrelated nodes. `scion_core::ExitPool` (`scion-core/src/exit.rs`) carries motion across that
boundary, once, for every host:

1. Old content is matched to new, parent by parent: same kind, same `.tag(..)`, and given its
   `.entering(..)` / `.exiting(..)` at the same place in the source, in order.
2. What left and has an exit keeps its views. `MutationOp::RetainGhost` moves each of them to an id
   from a range no arena issues, so the new tree cannot collide with it. Everything else is
   destroyed as before.
3. The new tree mounts and is laid out. The ghosts are then placed back into it, where they were on
   screen, below whatever stayed above them.
4. Tracks still running move to the id their content has now. Content that stayed does not enter
   again, and slides to its new place if it has a `.layout_transition(..)`.

A ghost takes no touches and is hidden from screen readers. Its views are freed when its exit ends.

What to know when writing one:

- **Give list items a distinct `.tag(..)` each.** Untagged items match by position, so removing the
  first one looks like removing the last.
- At most 64 exits play at once. Past that a node is removed without its exit.
- Reduced motion removes at once, and turning it on lands whatever is already moving. An entrance is the
  exception: it is in its place at once and fades in there over 150 ms.
- Only a full rebuild removes nodes. `Runtime::remove_node` exists but no app code can reach it.
- An app with no exits, entrances or layout transitions is torn down exactly as before.

## The acceptance app

`examples/motion-acceptance` runs one set of 18 scenarios on every platform and judges what the views
show; see [MOTION_ACCEPTANCE.md](MOTION_ACCEPTANCE.md). Where it has run:

| Platform | Build | Result | Report |
| --- | --- | --- | --- |
| Web, Chrome 159, 60 Hz | release wasm | 18 of 18, in 3 of 3 runs | `benchmarks/motion/web-chrome159-release.json` |
| iOS 26.3 Simulator | release | 18 of 18, in 3 of 3 runs | `benchmarks/motion/ios26-simulator-release.json` |
| Android 16 emulator | release | 18 of 18, in 3 of 3 runs | `benchmarks/motion/android16-emulator-release.json` |
| iPhone, Android phone | | not run | |

These runs are older than links, the parts of compositions that repeat, scroll bindings with several
targets, and the web's rolling numbers and parallax. Those have headless tests and have been seen on no
screen. `docs/evidence/framework-09/motion/audit.md` has every capability with its evidence.

Before these, one of three emulator runs failed the check that a reversed layout transition continues
from where the card is. The card had moved 18.8 points in a 67 ms frame, which is what its spring
covers in that time; the check had allowed 16.8 whatever the frame's length. It now allows what the
spring covers in the frame that was shown. The reports are from the runs of 2026-12-25 on the code of this
revision; the earlier runs (three on each platform, six on the emulator) had the same result.

A simulator and an emulator run the real UIKit and Android views, but not a phone's display, GPU or
CPU, so their frame times say nothing about a phone. In every run gestures were injected where the
platform's recognizers queue theirs: no finger touched a screen.

On the simulator and the emulator the app really went to the home screen and back. In the web run the
transition was scripted: the page ran in an iframe, because the automated browser pins
`document.hidden` on the top page. With a style sheet that suppresses every transform, the scenarios
fail, so a view that ignores the engine is not reported as a pass.

## Performance, and what these numbers are not

From the acceptance runs above, on the reference host (MacBook Air, Apple M1, 8 GB), release builds,
scenario 18 (20 s of injected drags with a layout change every fourth; no rebuilds):

| | Frames | Interval p50 | p95 | p99 | Dropped | Engine step and apply, p95 | Peak memory |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Web, Chrome 159 | 1220 | 16.7 ms | 16.8 ms | 16.8 ms | 0 | 0.30 ms | 1.8 MB |
| iOS 26.3 Simulator | 1232 | 16.7 ms | 16.7 ms | 16.7 ms | 0 | 0.38 ms | 39.7 MB |
| Android 16 emulator | 802 | 16.7 ms | 33.3 ms | 50.0 ms | 388 | 0.77 ms | 151.6 MB |

The simulator's intervals come from the Mac's display link and repeat its nominal 16.67 ms, so they do
not show missed presentation. The emulator renders in software and drops frames throughout: that
describes the emulator (this run had no window; with one, p95 was 83 ms and the step 4.2 ms). Memory is the process footprint on iOS and Android, and only the wasm guest's
linear memory on Web. No 120 Hz measurement and no phone measurement was taken.

## Writing motion that behaves the same everywhere

- Keep state that must survive `request_rebuild` outside the runtime. A `Signal` is re-created
  with its initial value on every rebuild; a `thread_local!` the builder reads is not.
- Register pan and scroll motion on the node that owns the gesture, not on a wrapper. The host
  attaches the recognizer to that exact view.
- Let the engine own the release. Pass the measured velocity and the detents; never compute a
  landing position in app code, because then it only lands correctly on the platform you tested.
