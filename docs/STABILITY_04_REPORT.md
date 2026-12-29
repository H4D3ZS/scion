# SCION-STABILITY-04 and SCION-RUNTIME-INTEGRITY-01 — consolidated report

2026-12-25, branch `feat/scion-stability-04`. Nothing has been pushed, merged to `main` or published; the commit
that adds this report changes no code.

**Framework stability verdict:** stable for development on simulator, emulator and browser (section 17). **Production-readiness verdict: no-go** (section 18).

This continues [STABILITY_03_1_REPORT.md](STABILITY_03_1_REPORT.md) and closes two briefs at once:
STABILITY-04.2 (final acceptance and sustainable build storage) and RUNTIME-INTEGRITY-01/01.1 (native event
re-entry and transaction safety). Labels: **simulator**, **emulator** and **browser** mean the app ran there;
**host** means tests on the Mac; **compile-only** means it built and was not run. Sizes are in GiB and MiB
(2^30 and 2^20 bytes); a file with several names counts once. Where a result was measured on an earlier
candidate and carried to the final head, the section says so and why that is sound.

## 1. Final branch and HEAD

Branch `feat/scion-stability-04`. Final head `9238127` (81 commits since `9df2be0`, the close of 03.3; the report commit makes 82), every
one authored and committed by H4D3ZS, no attribution trailers. The last commit of **code** is `5696051`; the
regression gate ran on `8795ed2`; `9238127` after it fixes the two test-side failures of that gate (section 7); the device acceptance ran on the release apps of
`61ed51c`, whose binaries are byte-identical to the final head's (section 8). The report commit follows.


## 2. Complete commit summary

`git log --reverse 9df2be0..9238127`, 81 commits:

| Area | Commits | What changed |
| --- | --- | --- |
| Dependency security | `1afae62` `924840a` `ded9c03` `8000382` `778aa1c` `3df24d2` `6f149b5` | 13 of 14 ignored advisories fixed through a patched signing crate; one expiring exception |
| OTA security | `c2151ac` `4834eca` `0ebe2de` `29bdcfd` `6a36956` | New signed format, atomic install, power-cut model, 52 controls each tied to its assertion |
| Packages and signing | `7a6fc9c` `973dade` `d9bb907` `f003e36` `f0612ac` `50664f7` `cfe8f42` | Audited `.aab`, what signed each package, a JDK that starts |
| Native input | `76baa0d` `4966eca` `4a3b3a8` `d4e19db` `13fc9ec` `660d138` `9db4e07` `23dc9d1` `6258dd2` `18c14f0` `16824e1` `ced5c40` | An app that reports what its native views did, driven from outside; two Android scrolling defects fixed |
| Runtime | `ce0e333` `4d0c05b` `f084055` `e477f0a` `e43da8f` `a68f6f4` `a7c8876` `a563ffe` `ced9823` `61ed51c` | Taps before a rebuild are delivered; layout algorithms compiled once; iOS keeps a dark mode change that lands during a flush; Android no longer aborts when a scroll from code reaches a scroll handler inside the flush; iOS tells a scroll handler where a scroll from code settled; one ingress for native callbacks during a flush, its diagnostics, the lifecycle entry point a dangling cfg had gated, the web shell's environment |
| Storage | `270c1b8` `cf3231f` `0f11879` `b3c0de1` `db4ec15` | Who builds where, one harness directory, superseded units removed, honest sizes, a preflight that fails |
| Dev loop | `20cb098` | `scion dev` starts without a network |
| Knowledge and guides | `532caa5` to `9589911`, `9d57c8a`, `8b7f5ad`, `cc8df16`, `28e50b7`, `dd7171c`, `2a72358`, `f084055` | Incidents, receipts, judged proposals; `scion docs --task` |
| Agent benchmark | `e4c7818` `36362ad` `d249452` `52ad252` | Ten harder tasks; two checks that refused correct apps |

`dd7171c` alone fails one test, which pins the text of knowledge entry 0001. `2a72358` corrects the pin.

### The RUNTIME-INTEGRITY commits, in order

| Commit | What |
| --- | --- |
| `f084055` | iOS: dark mode change during a flush (first, targeted fix) |
| `e477f0a` | Android scroll re-entry deferred; iOS viewport/keyboard retries; scenario 22; 0029 |
| `e43da8f` | iOS reports a scroll from code to the handler; 0030 |
| `a68f6f4` | `scion_core::ingress`; both hosts rewritten around it; 0031 |
| `a7c8876` | debug-only logger guard; density fault patch refreshed |
| `a563ffe` | diagnostics (`applying` label, `framework.reentry` in `scion diagnose`), `docs/EVENT_DISPATCH.md`, debug first-responder fix |
| `ced9823` | the dangling cfg; SCION024 export audit; packaging sentinel check; 0032 |
| `61ed51c` | web: colour scheme, *Fit* preset, pixel ratio, keyboard |
| `e89de8f`, `50436fd`, `eb7ee59` | five planted faults (`stale-viewport`, `scroll-callback`, `nested-borrow`, `dropped-event`, `jni-export`), the `android.jni-export-missing` diagnosis, the ingress cost measurement |
| `5696051` | `scion dev` falls back to `--offline` when the registry is out of reach |
| `8795ed2` | knowledge entry 0033 |


## 3. Framework defects discovered and resolved

Every verified framework defect of this cycle, with what an agent needs to tell it from an application defect
without reading the repository (`scion diagnose`, `scion knowledge show <id>`):

| Knowledge | Diagnostic id (`scion diagnose`) | Subsystem | Class | Platform, profile | Reproduction evidence | Fix | Regression test |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0028 | — (no log text) | iOS viewport | framework internals | iOS 26.3 Simulator, release and debug | real-input scenario *dark mode comes and goes without a trace*: 16 pass, 2 fail before; traced: the view still named the old appearance inside the flush | `f084055`, then the ingress | `benchmarks/native-input/drive.py` (the scenario), planted fault `stale-viewport` |
| 0029 | `framework.reentry` | Android input | framework internals | Android 16 emulator, **release** (`panic = "abort"`) and debug | scratch app: one tap aborted the process, `Abort message: 'RefCell already borrowed'`; after: three taps, three events | `e477f0a`, then the ingress | scenario 22, planted faults `nested-borrow`, `dropped-event`; `scion_core::ingress` tests |
| 0030 | — | iOS scroll delegate | framework internals | iOS Simulator | scenario 22: moved 400 pt, tap counted, handler told 0 | `e43da8f` | scenario 22, planted fault `scroll-callback` |
| 0031 | — | both hosts | architecture | iOS, Android | the audit of 19 + 43 entry points and the two defects above | `a68f6f4` (`scion_core::ingress`) | 9 ingress tests, the device runs |
| 0032 | `android.jni-export-missing` | Android packaging | native platform integration | Android, every profile without `ota` | `UnsatisfiedLinkError: No implementation found for … nativeOnLifecycle` at the first layout; `llvm-nm` on the libraries | `ced9823` (the attribute), SCION024, the packaging sentinel | `release_audit` tests, planted fault `jni-export` |
| 0033 | — | `scion dev` | CLI | host, no network | the session log: `cargo metadata failed: unable to update registry` | `5696051` | `hot_dev::tests::cargo_runs_again_offline_when_the_registry_is_out_of_reach`, the sandboxed session |
| 0023–0027 (04.2, earlier) | `build.gc-sweep` and others | build, storage, OTA | — | sections 10 and 14 | `4d0c05b` and the storage commits | listed in each entry |

Found and **not** a framework defect, recorded as such: the first browser failure of the `kept inside` check
(driver geometry, `f8d4712`), the scroll counter in the came-back check (`60b7858`), the emulator's frame
starvation under host load (section 8), the linker theory behind 0032 (wrong, withdrawn in the entry itself).

- Each entry point borrowed the shared cell on its own terms (knowledge 0031).
- iOS read the appearance from the view while the controller already had the new traits (0028).
- Android held the state across `applyFrame` while `View.scrollTo` told its listener (0029).
- iOS forwarded a scroll offset only when a finger's scroll settled (0030).
- A refactor left a `#[cfg(feature = "ota")]` dangling above `nativeOnLifecycle` (0032) — a regression of
  this very work, caught by the debug reproduction and now by SCION024 before any package ships.

## 4. JNI packaging guarantees

- Every `native` method `ScionHost.java` declares (42) has a Rust implementation in `jni_bridge.rs` (43; `nativeDispatchPan` is implemented and no longer declared — dead, harmless). Eight are behind SDK features and seven behind debug/`devtools`; the other 27 are unconditional. The audit table with their presence in each library is `accept/final/reentry/jni-audit.md`: the release acceptance APKs carry 28 exports, the debug library and the scratch app's debug library 35, every unconditional one in all of them.
- `scion ship` refuses an app library that lacks a runner native that no feature gates (**SCION024**, `release_audit.rs`; the names come from the bundled `ScionHost.java`, minus a listed optional set that a test keeps aligned). Verified with the planted `jni-export` fault: `scion ship` exits 1 naming `nativeOnLifecycle`.
- `scripts/package-android-apk.sh` checks four sentinel exports (`nativeInit`, `nativeOnLifecycle`, `nativeOnViewportChanged`, `nativeOnVsync`) with `llvm-nm` after every build, debug or release; the planted fault fails the build there too.
- `scion diagnose` names `UnsatisfiedLinkError` on a runner native as `android.jni-export-missing`, verified, with knowledge 0032.
- Runtime, not only symbols: the debug reproduction app launched and ran its lifecycle on the emulator after the fix (it died at the first layout before); the release acceptance apps and the final bundle's APK set started and ran (section 11).
- What is not guaranteed: a native the runner gains must be classified (required or optional) or it is required of every app, which fails safe.


## 5. Native event transaction guarantees

`scion_core::ingress`: `HostCell<S>` owns the state; `with` runs a closure and then delivers the `Ingress`
round by round (four at most), `ingress` is reachable from anywhere, `read` for reads. Kinds: ordered
(events, lifecycle), latest-wins (keyboard, font scale, reduced motion, viewport), flags (traits, display),
samples. Overflow keeps the newest 1024 events and counts the rest. Web keeps its separation (the guest lets
go of its state before `applyOps`). Full contract: `docs/EVENT_DISPATCH.md`.

Stated in `docs/EVENT_DISPATCH.md` and tested in `scion_core::ingress` (9 tests): events and lifecycle in
order; latest-wins for replaceable state; a rotation's announced size kept when it is the latest request;
four rounds then the next frame; overflow at 1024 with a count; input for a replaced tree forgotten.

Structural: the host state is a `HostCell`; its `RefCell` is private to `scion_core::ingress`, so no
callback can write a second mutable borrow (it does not compile). `scion ship` refuses a library missing a
runner native (SCION024). `scion diagnose` names `already borrowed` as `framework.reentry`. Documented
exceptions: `read` for the acceptance probe and devtools (a read is skipped when busy, never queued).

The invariant, in `docs/EVENT_DISPATCH.md`: *no native callback borrows the app state while a flush holds it; no
required state transition is lost because of that; no delivery runs a flush from inside a flush.* The confirmed
and the inferred cases are kept apart there (section 8 of this report has the trace table).


## 6. Platform capability matrix

Every entry point of both native hosts was listed with what it carries and what it did when the app state
was borrowed (iOS 19, Android 43 JNI functions; the web guest has no re-entry by construction). The audit
(a read-only review pass, then verified by hand) found three category-C paths — reached from inside a flush
and losing or crashing on the input — and the inconsistent answers of the rest. The table is
`docs/EVENT_DISPATCH.md`, section *Every entry point, by platform*.

The real-input scenarios by platform are the table in `docs/MOTION_ACCEPTANCE.md` (22 scenarios; Android runs 21,
iOS 19, the browser 14 plus one synthetic; the rest are `not_run` with the reason, never a pass). The web shell now
observes the system colour scheme, the window (*Fit* preset: size, pixel ratio, the on-screen keyboard through
`visualViewport`), reduced motion and the page's visibility; it cannot observe the system's text size or
safe-area insets, and `scroll_to` does nothing there yet (section 16).


## 7. Full regression results

`~/.scion-gate/a4-gate.sh final-8795ed2`: `cargo clean` of the workspace and of the verify harness (89,641 files,
16.0 GiB, and 7,369 files, 1.3 GiB), then the 46 steps of `full-gate.sh` from that cold state (clippy on every
platform and feature set, the workspace tests, the slow ignored tests, upstream Cargo in its own directory,
the devenv, motion and native-input harness tests, advisories, the signing recorder against upstream,
`cargo audit`, `cargo deny`, the native-input acceptance tests, two iOS release builds, `scion check --strict
--require-tools`, `scion verify`, `sdk verify`, `knowledge validate`, `docs --write`, a clean tree), 20:15–20:28.
Log `gate/final-8795ed2.log`.

| | Previous candidate `28e50b7` | Final `8795ed2` |
| --- | ---: | ---: |
| Steps with exit 0 | 46 of 46 | 44 of 46 at first; the two failures were a source-contract test that looked for the tap haptic where the ingress had moved it, and the upstream-signing check tripping on a git-ignored lockfile a test crate had written. Both are test-side defects, fixed in the final head and rerun green there (`gate/gate-fixes.log`); no code under test changed |
| Workspace tests found / run / passed | 1,345 / 1,337 / 1,337 | 1,376 / 1,367 / 1,366 (the one failure is the contract test above; 39 of 39 pass after the fix) |
| Ignored by default, run on their own if slow | 8 | 9 (the ingress cost measurement is the ninth) |

Both began with an empty Scion build directory. The steps are clippy with warnings as errors for the workspace,
iOS device and simulator with each feature set, Android and WebAssembly; every test; the slow tests; upstream
Cargo; the agent benchmark's self-test; advisories, `cargo audit` and `cargo deny`; the signing crate against
upstream; two iOS release builds; `scion check --strict --require-tools`, `verify`, `sdk verify`, `knowledge
validate` and `docs`; and an unchanged checkout at the end. `cargo fmt` is recorded, not required
([TESTING.md](TESTING.md)).

## 8. Motion and real-input acceptance

Release builds of `61ed51c`, whose binaries are those of the final head (section 1).

| Platform | Motion, 18 scenarios | Native input, 22 scenarios | Planted faults found |
| --- | --- | --- | --- |
| iOS 26.3, simulator | 18 of 18, 3 of 3 runs | 19 pass, 0 fail, 3 not_run (display size, window size, fold) | 2 of 2 |
| Android 16, emulator | 18 of 18, 3 of 3 runs (on a quiet host; see Part B6) | 21 pass, 0 fail, 1 not_run (fold) | 4 of 4 |
| Chrome 159, headless | 18 of 18, 3 of 3 runs | 14 pass, 0 fail, 7 not_run, plus 1 synthetic (leaving the page) | - |
| iPhone XR | **Not run** | **Not run** | - |
| Android phone | **Not run** | **Not run** | - |

The motion scenarios inject their gestures behind the system's recognizers, so they say nothing about how the
system routes a touch. The native-input scenarios do: a tool outside the app presses and drags on the screen and
the app reports what its native views did.

Planted faults: the same app is built with one defect, and the scenario meant for it has to fail. Every one did,
and on both platforms the failing scenarios were the ones named in `docs/MOTION_ACCEPTANCE.md`.

The first iOS run of the native-input driver failed two scenarios (16 pass, 2 fail): the app kept the old
appearance when dark mode changed while a flush ran. That is a real runtime defect, fixed in `f084055` and
rerun; it is the reason the iOS apps were built again. The first browser run failed one scenario through a
defect of the driver, not the page: its screenshots hold the app alone while the app's rects are page
coordinates, so the rows judged were wrong (`f8d4712`; the screenshots are kept in the evidence). The reports in
`benchmarks/motion/` are the runs of 2026-12-25 (`109da4b`).

| Platform | Motion, 18 scenarios | Native input, 22 scenarios | Planted faults | Host during the run |
| --- | --- | --- | --- | --- |
| Android 16 emulator (release APKs) | 18 of 18 in 3 of 3 runs at 17:07 (load 3–7); an earlier pass at load 12–14 failed frame-timing checks in all 3 runs (`android/loaded-host/`) | 21 pass, 0 fail, 1 not_run (fold) at font scale 1.0; the first pass, at 0.94, gave the same | 4 of 4 | load 4–7 |
| iOS 26.3 Simulator (release) | 18 of 18 in 3 of 3 runs (after a warm-up of the device runner; a first pass without it had run 1 at 17 pass, 1 not_run because the runner's first `home` press after a reboot did not reach the app, `ios-a7c8876/`) | 19 pass, 0 fail, 3 not_run (display size, window size, fold) | 2 of 2 | load 2–3 |
| Chrome 159 (release wasm) | 18 of 18 in 3 of 3 runs | 14 pass, 0 fail, 7 not_run, plus 1 synthetic | – | load 2–3 |

The release acceptance apps carry the ingress; scenario 22 (*a scroll from code reaches the scroll handler*)
is the re-entry case on real input: it aborted the Android host of `109da4b` and passes on every platform
that scrolls from code.

Instrumented debug builds of a scratch app (`accept/final/reentry/`), driven with `agent-device`; the host
logs `<what> arrived during a flush (applying <mutation>)`.

| Case | Platform | Result |
| --- | --- | --- |
| 1. keyboard during programmatic focus | iOS Simulator | **not a re-entry**: `keyboard height 345 (busy: false)` after the flush |
| 2. keyboard during programmatic dismissal (the focused input destroyed by a rebuild) | iOS Simulator | **confirmed**: `keyboard height 0 (busy: true)` during the flush applying `DestroyView`; delivered after it; keyboard gone, inset 0 |
| 3. viewport / safe-area during native mutation | iOS Simulator | **confirmed** in the flush that delivered the keyboard height (two viewport changes, next round); a router sheet and a rotation did **not** re-enter |
| 4. synchronous scroll callback during non-animated `ScrollTo` | Android emulator, release | **confirmed**: `Abort message: 'RefCell already borrowed'` on `109da4b`; with the ingress `an event arrived during a flush (applying applyFrame)` and the app lives |
| 5. scroll-motion and parallax re-entry | Android emulator, debug | **confirmed**: `a scroll sample arrived during a flush (applying applyFrame)` on every jump with a scroll-linked binding and a parallax listener |
| 6. brownfield lifecycle | — | **not reproduced**: no host application available; same `handle_lifecycle` path, inference only |

Debug and release were both exercised on Android (release aborts, `panic = "abort"`; debug reports through the
FFI firewall and loses the event) — no panic-catching is relied on.

Release builds are what ran everywhere: the scratch app built against the `109da4b` host in release aborted at one tap (`reentry/emulator-repro.log`, `Fatal signal 6 (SIGABRT)`, `Abort message: 'RefCell already borrowed'`); the same app against the fixed host survived three taps with three scroll events; the release acceptance APKs of the final head ran all 21 real-input scenarios including the scroll from code on the emulator, and the final bundle's APK set started and ran (section 11). The planted `nested-borrow` fault in a release APK reproduces the abort on demand and is caught (section 9). No panic-catching is relied on: Android release builds are `panic = "abort"`.

## 9. Fault-injection results

Nine planted faults, each put back with `with-fault.sh` and caught by the check written for it:

| Fault | Intended assertion | Caught |
| --- | --- | --- |
| `touch`, `font-scale`, `density`, `nested` (the old defects) | the real-input scenarios named in `docs/MOTION_ACCEPTANCE.md` | iOS 2 of 2, Android 4 of 4 on the sweep candidate |
| `nested-borrow` (the host state borrowed a second time) | `scion_core::ingress` tests | 5 of 10 fail with `RefCell already borrowed` (`reentry/fault-nested-borrow.log`) |
| `dropped-event` (what a callback left during a flush is lost) | `scion_core::ingress` tests | 4 of 10 fail (`reentry/fault-dropped-event.log`) |
| `jni-export` (the lifecycle entry point gated out) | `scripts/package-android-apk.sh` sentinel check; `scion ship` SCION024 | the script refuses the library; `scion ship` exits 1 with `SCION024: libnative_input.so: the runner's nativeOnLifecycle has no implementation` (`reentry/fault-jni-export*.log`) |
| `stale-viewport` (the app deaf to trait changes) | *dark mode comes and goes without a trace* on iOS | caught (18 pass, 1 fail). A first form that dropped only what arrived *during a flush* was not caught in its one run: that re-entry is timing-dependent (0028 reproduced on 5 of 8 toggles on one page, 0 of 10 on another), so the fault was made deterministic |
| `scroll-callback` (a scroll from code tells no handler) | *a scroll from code reaches the scroll handler* on iOS | caught (18 pass, 1 fail) |
| `nested-borrow` on the emulator (release APK) | *a scroll from code reaches the scroll handler*: the app dies | caught: the app aborted at that scenario (`Silent` after report 112, 39 crash-log lines), 15 scenarios after it fail for want of an app (`android/fault-nested-borrow.log`) |
| `dropped-event` on the emulator (release APK) | *a scroll from code reaches the scroll handler*: the handler is not told | caught: 20 pass, 1 fail (that scenario: *the scroll handler was told* got 0), 1 not_run, no crash (`android/fault-dropped-event.log`) |

Not planted: a recursive flush. The recursion guard in `HostCell::drain` is unreachable by construction (a
delivery runs with the state borrowed, so a nested `with` is `Busy` before it could drain), and the bound on
rounds is covered by the storm test; a fault removing the bound would hang the test rather than fail it.

## 10. Security and OTA verification

### OTA security acceptance

38 criteria in [OTA_SECURITY.md](OTA_SECURITY.md#acceptance-criteria): 35 met by automated tests, one (31) by
hand, **two not met**: 32, a real power cut, and 33, the same on an iPhone and an Android phone. Every status is
from a Mac.

Criterion 38 replays the disk writes of an install and checks every state the POSIX rules allow after a power
cut, 174 of them. That is a model. It says nothing about a phone's flash controller.

What it does not solve is listed in [the same document](OTA_SECURITY.md#not-solved). Passing these criteria does
not make an update mechanism acceptable to a store.

### The 52 controls

`scripts/ota-controls.py` changes one line of production code at a time, builds, and expects the test named for
that control to fail by its own assertion. A crash, a timeout, a killed process, a panic outside the test or
another failing test does not count.

**52 of 52 on `eb7ee59`, each noticed by its own assertion (`ota/controls-final.log`, exit 0; 45 minutes); the same on `109da4b` earlier in the day (`ota/109da4b/`).** Earlier runs were weaker than they looked:

| Run | Result | What was wrong |
| --- | --- | --- |
| 1 | 49 of 52 | Two controls that no test covered, and one process killed for lack of memory. Both gaps now have a test |
| 2 | 52 of 52 reported | The killed process had been counted as noticed |
| 3 | 51 by the intended assertion | "One copy of the state" was noticed by an `unwrap`. The test now asserts it |

| # | Control switched off | In | Assertion that failed | Other tests |
| ---: | --- | --- | --- | ---: |
| 1 | signature not checked | `crypto.rs` | `a_patch_signed_by_an_unknown_key_is_refused`, `tests/attack_tests.rs:565` | 4 |
| 2 | weak keys and signatures accepted | `crypto.rs` | `rejects_a_small_order_key`, `tests/ed25519_vectors.rs:46` | 0 |
| 3 | no domain in the signed message | `crypto.rs` | `a_signature_over_the_message_without_its_domain_is_refused`, `tests/attack_tests.rs:283` | 0 |
| 4 | strings signed without their length | `crypto.rs` | `text_cannot_move_from_one_signed_field_to_the_next`, `tests/attack_tests.rs:271` | 0 |
| 5 | channel not signed | `crypto.rs` | `altering_any_field_is_detected`, `tests/attack_tests.rs:250` | 0 |
| 6 | size not signed | `crypto.rs` | `altering_any_field_is_detected`, `tests/attack_tests.rs:250` | 0 |
| 7 | unsigned fields accepted | `crypto.rs` | `a_field_that_is_not_signed_cannot_be_added`, `tests/attack_tests.rs:259` | 0 |
| 8 | any manifest format parsed | `crypto.rs` | `a_format_1_patch_is_refused`, `tests/attack_tests.rs:306` | 0 |
| 9 | unknown key falls back to the first | `crypto.rs` | `a_patch_signed_by_an_unknown_key_is_refused`, `tests/attack_tests.rs:559` | 3 |
| 10 | revocation ignored | `crypto.rs` | `a_revoked_key_loses_its_patches_and_cannot_block_the_next_key`, `tests/attack_tests.rs:601` | 0 |
| 11 | incomplete app identity accepted | `crypto.rs` | `an_app_that_does_not_say_what_it_is_accepts_nothing`, `tests/attack_tests.rs:218` | 0 |
| 12 | app id not compared | `crypto.rs` | `a_patch_for_another_app_is_refused`, `tests/attack_tests.rs:154` | 0 |
| 13 | channel not compared | `crypto.rs` | `a_patch_for_another_channel_is_refused`, `tests/attack_tests.rs:166` | 1 |
| 14 | ABI version not compared | `crypto.rs` | `a_patch_for_another_abi_is_refused`, `tests/attack_tests.rs:192` | 1 |
| 15 | ABI fingerprint not compared | `crypto.rs` | `a_patch_for_another_abi_is_refused`, `tests/attack_tests.rs:201` | 1 |
| 16 | minimum native version not compared | `crypto.rs` | `a_patch_for_a_newer_native_app_is_refused`, `tests/attack_tests.rs:179` | 0 |
| 17 | validity length not checked | `crypto.rs` | `a_patch_from_the_future_or_valid_for_too_long_is_refused`, `tests/attack_tests.rs:543` | 0 |
| 18 | issue time not checked | `crypto.rs` | `a_patch_from_the_future_or_valid_for_too_long_is_refused`, `tests/attack_tests.rs:537` | 0 |
| 19 | expiry not checked | `crypto.rs` | `an_expired_patch_is_refused_and_an_installed_one_stops`, `tests/attack_tests.rs:468` | 2 |
| 20 | latest time not used | `manager.rs` | `moving_the_clock_back_does_not_revive_an_expired_patch`, `tests/attack_tests.rs:496` | 1 |
| 21 | time kept after a native upgrade | `manager.rs` | `a_new_native_app_recovers_from_a_clock_that_was_far_ahead`, `tests/attack_tests.rs:517` | 0 |
| 22 | size not compared | `crypto.rs` | `a_payload_that_is_not_the_signed_one_is_refused`, `tests/attack_tests.rs:327` | 0 |
| 23 | hash not compared | `crypto.rs` | `a_payload_that_is_not_the_signed_one_is_refused`, `tests/attack_tests.rs:338` | 1 |
| 24 | files read past the limit | `install.rs` | `install::tests::a_large_file_is_not_read_past_the_limit`, `src/install.rs:174` | 0 |
| 25 | large files accepted | `install.rs` | `oversized_files_are_refused`, `tests/attack_tests.rs:362` | 1 |
| 26 | native version is no floor | `manager.rs` | `a_patch_no_newer_than_the_native_app_is_refused`, `tests/attack_tests.rs:400` | 4 |
| 27 | another major version accepted | `manager.rs` | `a_patch_for_another_major_version_is_refused`, `tests/attack_tests.rs:413` | 0 |
| 28 | seen versions not compared | `manager.rs` | `an_older_version_is_refused_after_a_restart`, `tests/attack_tests.rs:375` | 14 |
| 29 | same version accepted with any bytes | `manager.rs` | `the_same_version_with_other_bytes_is_refused`, `tests/attack_tests.rs:390` | 1 |
| 30 | versions of a revoked key still count | `manager.rs` | `a_revoked_key_loses_its_patches_and_cannot_block_the_next_key`, `tests/attack_tests.rs:605` | 0 |
| 31 | one floor for all channels | `manager.rs` | `a_staging_patch_does_not_block_production`, `tests/attack_tests.rs:449` | 0 |
| 32 | version not recorded before it runs | `manager.rs` | `anti_downgrade_rejects_patches_at_or_below_the_floor_even_when_validly_signed`, `tests/ota_tests.rs:485` | 3 |
| 33 | damaged state read as a fresh install | `state.rs` | `a_torn_state_file_never_lets_an_older_patch_back_in`, `tests/pentest_tests.rs:263` | 2 |
| 34 | state digest not checked | `state.rs` | `a_damaged_state_file_is_replaced_from_its_copy`, `tests/attack_tests.rs:649` | 1 |
| 35 | one copy of the state | `state.rs` | `a_damaged_state_file_is_replaced_from_its_copy`, `tests/attack_tests.rs:619` | 1 |
| 36 | older copy of the state wins | `state.rs` | `an_older_state_copy_does_not_lower_the_floor`, `tests/attack_tests.rs:667` | 0 |
| 37 | quarantine ignored | `manager.rs` | `a_patch_that_fails_to_start_rolls_back_to_the_built_in_ui`, `tests/attack_tests.rs:743` | 3 |
| 38 | unfinished start not noted | `manager.rs` | `power_cut_tests::a_start_cut_short_once_is_tried_again_and_twice_is_not`, `src/power_cut_tests.rs:319` | 0 |
| 39 | unfinished starts never counted | `manager.rs` | `power_cut_tests::a_start_cut_short_once_is_tried_again_and_twice_is_not`, `src/power_cut_tests.rs:326` | 0 |
| 40 | quarantined after one unfinished start | `manager.rs` | `power_cut_tests::a_start_cut_short_once_is_tried_again_and_twice_is_not`, `src/power_cut_tests.rs:323` | 2 |
| 41 | patch not checked again at each start | `manager.rs` | `a_damaged_installed_patch_does_not_run_and_is_replaced_by_a_good_one`, `tests/attack_tests.rs:708` | 15 |
| 42 | no lock | `manager.rs` | `power_cut_tests::another_process_cannot_install_at_the_same_time`, `src/power_cut_tests.rs:297` | 0 |
| 43 | files not synced | `disk.rs` | `power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one`, `src/power_cut_tests.rs:168` | 0 |
| 44 | directory not synced after a rename | `disk.rs` | `power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one`, `src/power_cut_tests.rs:149` | 0 |
| 45 | directory not synced after a removal | `disk.rs` | `power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one`, `src/power_cut_tests.rs:467` | 0 |
| 46 | staging directory not synced | `install.rs` | `power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one`, `src/power_cut_tests.rs:149` | 0 |
| 47 | patches directory not synced | `install.rs` | `power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one`, `src/power_cut_tests.rs:149` | 0 |
| 48 | cache directory not synced | `install.rs` | `power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one`, `src/power_cut_tests.rs:149` | 0 |
| 49 | state replaced in place | `disk.rs` | `power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one`, `src/power_cut_tests.rs:168` | 1 |
| 50 | pointer switched before the patch is in place | `install.rs` | `power_cut_tests::a_power_cut_at_any_point_leaves_the_old_patch_or_the_new_one`, `src/power_cut_tests.rs:149` | 1 |
| 51 | interrupted record not completed | `install.rs` | `an_installed_patch_counts_even_if_its_record_was_cut_short`, `tests/attack_tests.rs:685` | 0 |
| 52 | a bridge tag left out of the fingerprint | `scion-wasm-abi/fingerprint.rs` | `the_abi_fingerprint_covers_every_tag_of_the_network_bridge`, `tests/net_tests.rs:200` | 0 |

### Dependency security

| Check | Result |
| --- | --- |
| `cargo audit` | exit 0, one ignored advisory (the chrono exception, expiring 2027-06-30) |
| `cargo deny check` | exit 0: advisories, bans, licences, sources |
| Accepted | [RUSTSEC-2026-0543](DEPENDENCY_ADVISORIES.md), `chrono` is unmaintained. It is only in the CLI and the iOS signing tools, not in an app |
| Expiry | `scripts/check-advisories.py` passes on 2027-06-30 and fails on 2027-07-01. Tested with the real files and four dates |
| Scope of the exception | `cargo deny` fails without the entry, and fails if the entry names another `chrono` advisory |

`cargo deny` does not know the date; the script does, and CI runs it. The workflow has not run on GitHub yet.
`scion-codesign` is `apple-codesign` 0.29.0 with patched dependencies. Its recordings match the original byte
for byte, and `scripts/check-codesign-upstream.py` says when upstream makes it unnecessary.

## 11. Distribution artifacts and checksums

### Android packages

Built by `scion ship` on `eb7ee59`, the final head, with zero Gradle (`dist/final-eb7ee59/` in the evidence; log `a4-dist.log`). The same run on `109da4b` earlier in the day gave the same 37 checks ok (`dist/final-109da4b/`).
Tools: rustc 1.98.1, huacnlee/cargo 0.103.0-5, OpenJDK 21.0.13 (x86_64), aapt2 2.20, bundletool 1.18.3.

| Check | Result |
| --- | --- |
| `scion-gallery.aab` | 947,084 bytes, **release-signed** with a key made for this run and deleted afterwards (`CN=Throwaway Test Key`) |
| Built twice | The second build recompiled the app crate (`cargo clean -p` first; the fork otherwise reuses the unit). The two bundles differ only in `META-INF/UPLOAD.RSA`, which holds the signing time; the unsigned bundle has one SHA-256 (`945ee133…`) |
| `bundletool validate`, `build-apks` | ok; not debuggable, not test-only |
| 16 KB page alignment | every APK of the set and both APKs: ok; every `LOAD` segment of `libscion_gallery.so` aligned to `0x4000` |
| Signatures | `apksigner verify` ok on every APK of the set and both APKs |
| Imports of the library | no `dlopen`, `android_dlopen_ext`, `socket`, `bind`, `listen`, `accept`; one import of `dlsym`, which the audit allows because it loads nothing. Its origin is now confirmed: no dependency source calls it, Rust's standard library does (`std/src/sys/env/unix.rs`, the `environ` lookup) |
| `scion-gallery.apk` | 954,894 bytes, release-signed with the same throwaway key |
| `scion-gallery-debug.apk` | 954,898 bytes, **debug-signed** (`Scion Debug`) |
| Installed on the emulator | the bundle's APK set installed with bundletool on the Android 16 emulator: started cold in 1,069 ms, alive and in front for 17 s, no crash in the log, and the library and dex on the device have the audited checksums (`install-check-emulator.log`); the same check passed for the `109da4b` bundle (905 ms) |
| `scion check --strict --require-tools` | pass; `release_binary_audit` audited the two iOS binaries |

What every Android package still lacks: a launcher icon. What is unproven and cannot be proven here: that the key
is the upload key Play Console holds, that the store listing is complete, that Play has not seen version code 1.
**None of the three is store-ready.** A debug-signed package, a locally release-signed one and a store-ready one are
three different things; this milestone produced the first two.

### iOS packages

| Check | Result |
| --- | --- |
| `scion-gallery.ipa` | 907,806 bytes, **ad-hoc-signed** (`scion ship --platform ios --ad-hoc`) |
| `codesign --verify --strict` | ok |
| Linked libraries | system frameworks only |
| Imports | no `dlopen`, `dlsym` or sockets; no interpreter, DevTools or hot-reload symbols |
| `PrivacyInfo.xcprivacy` | present; `LC_BUILD_VERSION` minos 15.0, SDK 26.2 |

Missing for the App Store: an Apple Distribution signature, a provisioning profile, the `application-identifier`
and `team-identifier` entitlements, an app icon. Unproven: that Apple accepts a build without Xcode's `DT*`
keys, that its validation accepts the app, that App Store Connect has a record. **Not store-ready**, and no
credential was fabricated to pretend otherwise.

### Checksums

`dist/final-eb7ee59/SHA256SUMS`, and `evidence.json` ties each package to the SHA-256 of the binaries inside it.

```
29a7a5f700e6afce7750b89ca5e4bba8b70d938c43ca2dfb5c2ec08c0c21cc37  scion-gallery.aab
2862296f25b7499dcec6265044a5ffe21d6a3e4721719a4f0b998270a5a10652  scion-gallery-debug.apk
602e7d46eb24fca6bad7073b4e862be35b3668f1a55b7b26d83acab12365330b  scion-gallery.apk
ce4db9d9e52e5eff050e86e245272b9f071f608e4e7a58b088d7ccd2d17dd6b2  scion-gallery.ipa
24c835e7fa8d2244246916d5d4d5bec61433af41e38f3826007e4b1a5b0f9b19  default.apks
da9d538ee4bf73a0dcfc5ce788b8b746e568b847fe3b121ba55ed9122922ddcc  evidence.json
```

Binaries inside: `libscion_gallery.so` `ce41f68c064f9377d063f2f3575c9f41b03c0e6f7fdb40705e447f63e324de22`,
`classes.dex` `75500a3948b5a04c4c348c2baeb166482395692c9d2d1ac14190977afd54c7c8` (the same in all three Android
packages), `scion-gallery` (iOS) `a1655c585098e75d16ad4c2dc9a9bd7d8dac4c7151b0849a6918f985ad99b965`.

## 12. Agentic and local model results

### Agent benchmark (Sonnet 5.5)

`claude-sonnet-5-5`, 16 tasks, 5 kinds of guidance, one run each: 80 runs.

| Guidance | Accepted | Tokens per accepted app | Cost per accepted app | Failed builds | Median time, s |
| --- | ---: | ---: | ---: | ---: | ---: |
| None | 15 of 16 | 362,853 | $0.180 | 17 | 62 |
| Full guide | 16 | 309,711 | $0.225 | 10 | 42 |
| **Compact guide** | 16 | 226,512 | $0.153 | 33 | 44 |
| Selective | 15 | 297,470 | $0.168 | 17 | 51 |
| Selective, corrected | 16 | 273,764 | $0.151 | 17 | 48 |

- The question set in advance: does selective guidance need fewer input tokens than the full guide? 35,854 fewer
  per task, **not significant** (p = 0.10, 16 pairs).
- The compact guide used the fewest tokens. That comparison was not planned, so it is an observation. It stays
  the default.
- Two of the acceptance checks refused correct apps, once in the first plan and once after it. Correcting them
  raised four of the five rows by one. The numbers above are the corrected ones; the originals are 14, 15, 15, 15
  and 15.
- One run per cell. In 13 of 16 runs the agent without guidance found `scion docs --task` through the CLI's own
  help, so "none" is not a true zero.
- No arm used `scion diagnose` or `scion knowledge`.

### Local model

Qwen2.5-Coder 7B, Q3_K_M (3.5 GB), `llama.cpp`, on the 8 GB M1. 24 tasks, 7 of which need a Cargo build.

Qwen2.5-Coder-7B-Instruct, Q3_K_M (3.81 GB), `llama-server` b12977, context 17,408 tokens, one slot, M1 8 GB. 24
items in 8 categories, 7 of them judged by a real compiler; a second turn only when a real tool rejected the first
answer. The grader's two defects found before any run (names from the app's own modules and ordinary `std`
methods counted as invented Scion API) were fixed first.

| Condition | Guidance in the prompt | Passed of 24 (95 % CI) | Median prompt / completion tokens | Prompt / generation tokens per s | Wall time of the run | Peak RSS of the server | Peak wired / swap |
| --- | --- | --- | --- | --- | --- | --- | --- |
| none | nothing | 6 (0.12–0.45) | 160 / 40 | 73.0 / 8.6 | 435 s | 584 MB | 6.0 GB / 3.2 GB |
| compact | the compact guide (2,936 tokens) | 8 (0.18–0.53) | 3,097 / 39 | 50.8 / 6.5 | 504 s | 4.17 GB | 6.0 / 3.4 |
| retrieval | selective context from `scion docs --task` | 9 (0.21–0.57) | 1,874 / 40 | 52.4 / 6.5 | 1,166 s | 4.29 GB | 6.3 / 3.6 |
| full | the full guide (13,994 tokens) | 9 (0.21–0.57) | 14,154 / 42 | 34.4 / 4.8 | 911 s | 4.21 GB | 6.4 / 3.7 |

Every pass was a first-turn pass: the model never repaired an answer a tool had rejected (debugging iterations
0 of 24 in each condition). By category, none of the conditions produced a buildable application
(`application_generation` 0/3 everywhere); the guide and the retrieval lift component discovery (0 → 2/3) and
API correctness (0 → 1–2/3); test generation stays at 0–1/3. The 95 % intervals of all four conditions overlap:
with 24 items this run separates *no guidance* from *guidance* (6 vs 8–9) but not the three kinds of guidance
from each other. Retrieval reaches the full guide's score with 13 % of its prompt tokens and 1.9× its generation
speed. A repeat of six items under `compact` and `retrieval` gave the same verdict on all 12 repeated items (compact 2 of 6, retrieval 3 of 6, both times; `model/bench/results/qwen7b-q3-17k-again/`), so the scores above are repeatable for this model and prompt, not only its first answer.

Memory: the server's RSS rises from 0.6 to 4.2 GB once the long prompts are cached; wired memory peaks at
6.0–6.4 GB of 8 and swap at 3.2–3.7 GB. The host is at the edge for a 7B model at this quantisation; a
larger model is not advisable on it, and no other model was downloaded (the brief's rule).

What the benchmark is not: a statement about any other model, or about these tasks with a cloud model (section
11 covers that with Sonnet 5.5).

## 13. Offline development verification

The farm kit (crates, toolchains, NDK, emulator image, simulator runtime, the model) was proven with the network
blocked: 15 of 15 build and test steps from a clean state (`storage-04.2/offline-proof.log`). The one thing
that did not work offline was `scion dev` itself, twice: it asked for every platform's crates and kept a stale
lockfile (`20cb098`), and then a fresh app, which has no lockfile, made Cargo ask the registry (`5696051`).
After both, one whole session ran in a sandbox that denies every outbound connection, without
`CARGO_NET_OFFLINE`: `scion new`, session start in 58 s with two Cargo runs falling back to `--offline`, three
edits delivered to the stub device in 0.59–0.63 s each, exit 0 (`storage-04.2/dev-offline-after-fix.log`,
`dev-offline-session.log`). Not covered: a crate never fetched (it cannot appear), and Flutter or Python
environments of other projects.


## 14. Storage and performance measurements

### Storage accounting

### Where 51 GB went

Two units were mixed in the earlier message: 51 was in GB, 36 and 12 were in GiB.

| What was deleted | GiB |
| --- | ---: |
| Build output of the main checkout | 33 |
| Harnesses, plugin fixtures, signing recording | 2.4 |
| Dependencies shared by every workspace on the Mac (`shared-deps`) | 12 |
| Other | 0.4 |
| **Sum** | **47.8** |
| Free space gained, measured | 47.4 |

### What one clean regression writes

`28e50b7`, everything built from nothing: **21.1 GiB**. Adding files by name would give 27.7 GiB, because units
share 6.6 GiB of hard links. While the directories grew by 5.88 GB in the part we sampled, free space fell by
5.91 GB, so no copy-on-write clones distort these figures.

| Kind | GiB |
| --- | ---: |
| Incremental state | 9.3 |
| - this workspace, host | 6.7 |
| - this workspace, iOS, WebAssembly and Android | 1.4 |
| - `scion verify` harness | 0.8 |
| - apps the agent benchmark's self-test generates | 0.4 |
| Finished units of those generated apps, 61 variants of one crate | 4.0 |
| Shared dependencies, all targets | 3.7 |
| Finished units of this workspace, host | 3.0 |
| Finished units of this workspace, iOS, WebAssembly and Android | 0.8 |
| Finished units of the harness and the test fixtures | 0.3 |
| **Sum** | **21.1** |

Cuts across the same bytes:

- **Debug information: 7.8 GiB** of the 13.4 GiB that can hold it, with line tables only.
- **Names containing `taffy`: 6.8 GiB.** The layout engine was generic over the closure that measures text, so
  every crate and every test program compiled all of the layout algorithms again, with names up to 44 KB long.
- Clippy metadata: 0.07 GiB. Native build scripts: 0.08 GiB.
- Worktrees of the workstreams: 70 to 205 MiB each, mostly links to files that exist anyway.
- Extra copies of a dependency beyond version and feature differences: none.

### Why it kept growing

The Cargo fork names a unit's directory after the content of its sources. Every edit therefore leaves a complete
new set of libraries and test programs beside the old one. Upstream Cargo overwrites them. A one-line edit
left 1.3 GiB in the layout crate and 0.18 GiB in the CLI; with the layout change it is 0.9 and 0.13. Incremental
state does not grow this way.

### Final measurement

After the final clean regression (`storage-04.2/final-8795ed2.txt`, each file once): 16,877 MiB (16.5 GiB) under
`~/.cargo/targets` and `target`, of which Scion's own directories hold about 8,190 MiB — host incremental 3,582,
host units 1,770, the verify harness 958, iOS Simulator 783, wasm 748, iOS device 272, Android 73 — `shared-deps`
7,224 MiB across every target, and the rest is the scratch apps of this cycle (the re-entry reproduction 835 MiB,
the offline-session apps 367, a plugin fixture 122). Free space: 34.93 GiB before the clean, 52.30 after it,
43.92 when the regression ended: the run wrote **8.4 GiB** where the `28e50b7` run had written 21.1 GiB on the
same steps (the layout engine compiled once, and the superseded units no longer kept). The lowest free space the
sampler saw during the run was 43.85 GiB; the 10 GiB reserve was never near.

### Storage from now on

The build manager Scion already had does all of this. The largest gain is not a cleanup: the layout algorithms are
compiled once (`4d0c05b`), and a clean build of every test went from 4.9 to 2.9 GiB.

| Asked for | What there is |
| --- | --- |
| Cleanup when a build completes | At most hourly, the command that holds the build lock removes units that a newer one replaced (`0f11879`). `scion storage clean --build` does it at once |
| Retention per target | A unit replaces another only for the same target, profile, features and flags |
| Incremental state | Removed by age, one crate at a time, and only while Cargo's own lock is free |
| Worktrees | A unit records the checkout that built it. Units of different checkouts never replace each other |
| Dependencies in frequent use | `shared-deps` is never touched, because other projects use it too. Under the ceiling, the least recently used units go first |
| Obsolete feature combinations | Only by age or under the ceiling. Nothing says which combination is still wanted |
| Duplicates | `scion storage duplicates` lists identical models and deletes nothing. A regression leaves no duplicate dependency beyond versions and features |
| Benchmark output | The self-test deletes what it built (`d249452`): 4.4 GiB. `scion verify` reuses one harness directory (`cf3231f`) instead of one per project, which had grown to 1.7 GiB |
| Budgets | `scion storage budget`: cache 8 GiB, one build directory 20 GiB, reserve 10 GiB |
| Prediction | `scion storage preflight` says 3.1 GiB for this workspace (5.1 before `b3c0de1`); a clean build of every test wrote 2.9. It fails if that would not leave the reserve free (`db4ec15`) |
| Deleted projects | `scion storage reclaim` lists their build roots, and removes them only with `--apply` |

No command deletes signing files, release output, an active build, or anything whose owner is unknown.

| Budget | Target | Measured | Realistic |
| --- | ---: | ---: | --- |
| Normal development | 5 to 10 GiB | 5.4 GiB (host incremental + units after one clean regression) | 8 GiB ceiling, configurable (`scion storage budget --build-gb`) |
| Everything, all platforms | 10 to 20 GiB | 8.4 GiB written by the full regression; 16.5 GiB on disk with shared deps and scratch apps | 20 GiB ceiling, configurable |
| Reserve | 10 GiB | lowest free space during the run 43.85 GiB | 10 GiB. `scion storage` warns and the preflight fails; `scion dev`, `deploy` and `ship` do not ask |

**No slower.** With the old and the new engine in alternating blocks, a rebuild after an edit in the layout crate
took 23.8 s before and 16.3 s after (median of three each), one in the CLI 2.6 and 2.1 s, one in an app 0.56 and
0.39 s. The new engine won every neighbouring pair of blocks.
A command within the hour spends 0.05 s on the clean-up, and one per hour up to 0.7 s.

**What it costs.** One indirect call per measured text: a full layout pass over 1,500 nodes takes 1.15 ms instead
of 1.11 with a measurer that does nothing. Shipped sizes change by -1.6 % (iOS), +0.1 % (Android) and -0.1 % (web).

Settings we measured and did not change: without incremental state a clean build is 1.4 GiB, but an edit takes
twice as long. Without debug information it is 2.4 GiB and backtraces lose their line numbers.

### Performance

Ingress micro-cost (host, `cargo test -p scion-core ingress::cost -- --ignored --nocapture`, M1): `with` on an
empty ingress 51 ns (the fast path of every vsync and handler); one event left during a flush and delivered after
it 203 ns; a keyboard height 162 ns; 47 ns per event at 32 events per flush. No allocation on the motion hot path:
samples go to the hosts' own buffers, and the ingress's buffers are reused (`swap` with a scratch, `clear` keeps
capacity).

Scenario 18 (20 s of injected drags with a layout change every fourth), run 1 of 3, release builds:

| Run | Scenario 18 |
| --- | --- |
| iOS Simulator, 109da4b (before the ingress) | 1232 frames, interval p50 16.7 / p95 16.7 / p99 16.7 ms, 0 dropped, step+apply p95 0.38 ms, peak 39.7 MB |
| iOS Simulator, sweep candidate | 1232 frames, interval p50 16.7 / p95 16.7 / p99 16.7 ms, 0 dropped, step+apply p95 0.31 ms, peak 39.6 MB |
| Chrome 159, 109da4b | 1220 frames, interval p50 16.7 / p95 16.8 / p99 16.8 ms, 0 dropped, step+apply p95 0.30 ms, peak 1.8 MB |
| Chrome 159, sweep candidate | 1215 frames, interval p50 16.7 / p95 16.7 / p99 16.8 ms, 0 dropped, step+apply p95 0.20 ms, peak 1.6 MB |
| Android emulator, 109da4b (quiet host) | 802 frames, interval p50 16.7 / p95 33.3 / p99 50.0 ms, 388 dropped, step+apply p95 0.77 ms, peak 151.6 MB |
| Android emulator, sweep candidate (quiet host, 17:07) | 703 frames, interval p50 33.3 / p95 50.0 / p99 66.7 ms, 418 dropped, step+apply p95 1.49 ms, peak 154.9 MB |

The Simulator's intervals repeat the Mac's display link; the emulator's depend on the host's load (B6). Nothing in
these numbers separates the ingress from noise, which is what a 51 ns fast path predicts.

Release package sizes, `109da4b` → `eb7ee59`: AAB 941,741 → 947,084 bytes (+0.57 %), release APK 950,798 →
954,894 (+0.43 %), ad-hoc IPA 903,287 → 907,806 (+0.50 %). The growth is the ingress, the op names for the
diagnostics and the export audit's share of the runner; the Android acceptance APKs did not change size class.

## 15. RSI knowledge additions

Entries 0023–0027 (04.2: build GC incident notes, the controls that were weaker than they looked, the recorder
that never ran, false refusals of the agent benchmark, superseded units, the layout engine compiled in every
program) and 0028–0033 (this cycle: 0028 iOS dark mode missed during a flush; 0029 input inside a flush (Android abort); 0030 iOS scroll from
code unreported; 0031 one ingress for native callbacks; 0032 dangling cfg dropped a JNI export.; 0033 `scion dev` without a network). All validated by `scion knowledge validate`;
each names its regression test or the driver scenario, its incorrect initial assumptions and its known
limitations; 0032 keeps the wrong linker theory on record. `scion diagnose` gained `framework.reentry` and
`android.jni-export-missing`.


## 16. Remaining limitations

### Fixed since 03.1

| Defect | Correction |
| --- | --- |
| `scion dev` failed without a network | It asked Cargo for the crates of every platform, and its guest kept the lockfile of its first session (`20cb098`). A whole session without a network then still died at `cargo metadata` for a fresh app, which has no lockfile: Cargo asks the registry first. The dev loop now runs Cargo again with `--offline` when the registry is out of reach (`5696051`); the whole session was run in a sandbox that allows no outbound connection: a new app, session start in 58 s, three edits delivered in 0.6 s each (`storage-04.2/dev-offline-after-fix.log`) |
| The acceptance app left out the system's scrolling, text size and display size | The native-input app, section 9 |
| Android: a vertical scroller inside a scrolling page did not scroll | `4a3b3a8` |
| Android: scrolled content showed outside its scroll view | `9db4e07` |
| A tap just before a rebuild was lost | `ce0e333` |
| Android aborted (`RefCell already borrowed`, SIGABRT in release) when `scroll_to(.., false)` reached a scroll view that has a scroll handler or scroll-linked motion: `View.scrollTo` calls the listener from inside `applyFrame`, which still held the app state | Found by a read-only audit of every place a host drops an OS event when the state is borrowed, then reproduced with a release app on the emulator (one tap aborted; after the fix three taps delivered three scroll events). The input now waits for the end of that flush (`e477f0a`, knowledge 0029). The native-input app and driver gained a scenario for it |
| iOS: `scroll_to` moved a scroll view without its `EventKind::Scroll` handler hearing of it (Android reported it) | The new scenario found it on the first run; the delegate now implements `scrollViewDidEndScrollingAnimation:` and a scroll without animation emits the settled offset (`e43da8f`, knowledge 0030) |
| iOS kept light while the system went dark, when the change landed during a flush | Found by the first run of the native-input driver on the Simulator (16 pass, 2 fail before; 18 pass, 0 fail after). The controller's traits are read, and the change is retried after the flush (`f084055`, knowledge 0028) |
| The OTA signature did not name the app, the channel or the oldest version allowed | `4834eca` |

The rest of the [03.1 list](STABILITY_03_1_REPORT.md#13-known-defects) still stands. This milestone did not touch it.

### New

**Can affect users**

- Text without a colour is almost black (`#111111`) in dark mode too, where it cannot be read.
- `[ship] guest` signs the embedded patch with the app's own version, and a device refuses it as no newer than
  itself. Publish it with `scion ota publish` instead.
- OTA has the limits listed in [OTA_SECURITY.md](OTA_SECURITY.md#not-solved).

**Stops a store submission**

- Android packages have no launcher icon. An IPA made without `--stage` has no icon and none of the `DT*` keys.
  `scion ship` reports both as missing.

**Affects developers**

- `scion dev --qr` and `scion go` do not rebuild on edits. With `scion dev` an edit shows after 0.56 s; the goal
  is 0.3 s.
- `scion-ota` does not build for WebAssembly.
- The agent benchmark ran into small gaps in the API: `test_id` refuses a `&&str`, `kv` is missing from the
  prelude, and `VirtualList` has no `template_id`.
- `scripts/ota-controls.py` takes about 50 minutes on this Mac.

**This Mac, not Scion**

- Both ARM64 Java runtimes crash here when they start (0 of 20 runs). An x86-64 one works (20 of 20), and Scion now skips
  a runtime that does not start. System Integrity Protection is off and two boot arguments relax code signing.
  That may be the cause; it is not proven.
- The Cargo fork replaces itself about once a day and ignores `CARGO_TARGET_DIR`.

### Not verified

A phone of either kind; a real power cut; the fold scenario; Safari and Firefox; the signing crate on Linux and
Windows; the GitHub workflows, which have never run; a real Apple identity; an OTA patch on a device.

### Benchmarks that were wrong

The agent benchmark refused two kinds of correct apps (section 11). The model benchmark counted names from the
app's own modules, and ordinary methods of the standard library, as invented Scion API. That was found before its
first run.

### From RUNTIME-INTEGRITY

- No physical device (unchanged).
- Brownfield host lifecycle not reproduced (no host app).
- The web host does not scroll from code (`scroll_to` is a no-op there).
- The font scale is not observable on the web.
- Android still applies the frame with the state borrowed; the ingress makes the borrow harmless, not absent.

## 17. Framework stability verdict

**Stable for development on the simulator, the emulator and the browser, with the native event path now
governed by one tested rule.** What supports it: 1,366 of 1,367 workspace tests and 44 of 46 gate steps green on
a clean build, the two exceptions being test-side and green after their fix; 52 of 52 OTA controls noticed by
their own assertions; motion 18 of 18 in 3 of 3 runs on each of the three platforms; real input 21 pass / 0 fail
on Android, 19 / 0 on iOS, 14 / 0 (+1 synthetic) in Chrome; nine planted faults each caught by the check written
for it; the release-mode abort of the old Android host reproduced on demand and gone; a clean regression that
writes 8.4 GiB instead of 21.1. What limits it: no physical phone has run any of this, three of the five
re-entry cases of the brief are confirmed at runtime and two are inference, the emulator's frame numbers depend
on the host's load, and the web host neither scrolls from code nor sees the system's text size.

## 18. Production-readiness verdict

**No-go.** Still required:

1. The motion and native-input scenarios and the manual checklist on a physical iPhone and a physical Android phone.
2. A distribution-signed IPA and AAB, accepted by TestFlight and by Play internal testing. That needs the launcher
   icon first.
3. Release frame timings from a physical Android phone.
4. For apps that use OTA: criteria 32 and 33, a real power cut and an update on both phones.

Done since 03.1: the app, channel and oldest version are in the OTA signature; the advisories are decided; the
first `.aab` passes `bundletool`.

**Needed from outside:** an unlocked iPhone that accepts the developer disk image, an Android phone, and store
signing credentials.

