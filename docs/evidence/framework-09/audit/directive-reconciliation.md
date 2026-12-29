# Directive reconciliation, FRAMEWORK-07 to the comprehensive directive

Written by A1 against code at **`431a793`**.

## 1. What the directives are, and where they are not

**No directive text is in the repository.** `docs/` holds the reports only. I read the owner's messages
themselves, in the coordinator's thread and its transcript. Paraphrases below follow those texts.

| Directive | Received (UTC) | Its report |
|---|---|---|
| 07 | 28 Dec 00:02 | `FRAMEWORK_07_MATRIX.md` |
| 07.1 motion, navigation, performance | 28 Dec 05:03 | `FRAMEWORK_07_MOTION_REPORT.md` |
| 07.2 UI system, Finance Lab | 28 Dec 08:04 | `FRAMEWORK_07_UI_REPORT.md` |
| 07.3 visual quality, Travel Lab | 28 Dec 11:41 | **`FRAMEWORK_07_3_REPORT.md` was required and never written** |
| 08 v1 materials and glass | 28 Dec 13:20 | Superseded nine minutes later by v2 |
| 08 v2 native platform UI | 28 Dec 13:29 | `FRAMEWORK_08_NATIVE_UI_REPORT.md` (still says "in progress") |
| 08.1 clean architecture | 28 Dec 13:30 | `SCION_CLEAN_ARCHITECTURE_REPORT.md` (still says "in progress") |
| 08.2 workstreams | 28 Dec 13:59 | `SCION_FRAMEWORK_08_2_INTEGRATION_REPORT.md` |
| 08.3 closure | 28 Dec 21:14 | `SCION_FRAMEWORK_08_3_ACCEPTANCE_REPORT.md` |
| 08.4 completion | 29 Dec 00:56 | `SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md` (uncommitted) |
| Comprehensive, 18 sections | 29 Dec 01:02 | not started |
| Windows-first iOS addendum, W1 to W11 | 29 Dec 01:05 | not started |

**There is no FRAMEWORK-09 and no FRAMEWORK-10.** The only mention of 10 is the comprehensive directive's own
"existing FRAMEWORK-07 through FRAMEWORK-10 directives". If the owner meant two more documents, they were not
sent to that thread. Worth one line to the owner. The folder name `framework-09` is the coordinator's.

**Status words**: *done-verified* (a named test or artefact), *done-unverified* (code exists, the evidence the
directive asked for does not), *partial*, *not started*, *superseded*, *contradicted* (a later ruling went the
other way). "Verified" is bounded by the tier stated.

## 2. FRAMEWORK-07

| Item | Status | Basis |
|---|---|---|
| P0 audit | done-verified | `FRAMEWORK_07_MATRIX.md` |
| P1 competitive research | partial | A one-page decision list, and it says its sources are elsewhere. `competitive-matrix.md` here replaces it |
| P2 design system | done-verified, Android emulator | 07 UI report P1, P2. Blur is iOS only |
| P3 motion | done-verified, emulator and Simulator @`109da4b` | 18 of 18 on each |
| P4 performance lab | partial | Harness done. No thermal, sustained or phone data |
| P5 showcase of ten areas | **partial, not carried forward** | The gallery and two labs exist. Healthcare, social, productivity, commerce and media screens were never built as asked. 08.3 P7 and 08.4 P5 then forbade a third application |
| P6 developer experience | partial | Commands exist. No device-free preview |
| P7 24-hour challenge | partial | Finance: 26 screens in 3 h 17 min. **Not claimed**, because device acceptance is in the scope |
| P8 agentic | done-unverified | `compose` vocabulary added. Tokens not measured: no gateway |
| P9 RSI | done-verified, headless | Knowledge entries with regression tests |
| P10 storage | done-verified | Reserve held and enforced |
| P11 native release readiness | **not started** where it counts | No phone, no store |

## 3. FRAMEWORK-07.1, 07.2, 07.3

| Item | Status | Basis |
|---|---|---|
| 07.1 P0 integration | done-verified | Motion report |
| 07.1 P1 router | done-verified, headless and emulator | "Native navigation stacks" was later **contradicted**: one Rust back stack |
| 07.1 P2 motion gallery with iOS and Android recordings | partial | Android stills only. **No recording of anything is committed** |
| 07.1 P3 instrumentation | done-verified, emulator | The recorder later proved to cost frames; fixed `c09b04b` |
| 07.1 P4 stress | done-verified, headless | `motion_stress_tests.rs` |
| 07.1 P5 presets | done-verified | `motion_recipes.rs` |
| 07.1 P6 components | done-verified, headless | |
| 07.1 P7 agentic | done-unverified | No tokens |
| 07.1 P8 reference app | done-verified | Finance |
| 07.2 P0 to P2 | done-verified | Form validation was the one real gap; `b7fa376` |
| 07.2 P3 visual acceptance, iOS and Android | partial | 15 Android stills. iOS none. No keyboard shot |
| 07.2 P4, P5 | done-verified within emulator limits | |
| 07.2 P6 Finance Lab | done-unverified as acceptance | Built. P7 (08.3) is still judging it |
| 07.2 P7 timing | done-verified as a record | 3 h 17 min, of which 69 min was the application |
| 07.2 P8, P9 | done-verified | |
| 07.3 P0 audit Finance against its spec | partial | Done later by other hands (08.1 found 8 defects, C2 fixed them) |
| 07.3 P1 visual directions | partial | Presets exist. No acceptance |
| 07.3 P2 recordings | **not started** | None committed |
| 07.3 P3 performance | done-verified, emulator | `benchmarks/perf/` |
| 07.3 P4 Travel Lab | done-unverified | 26 routes, spec frozen `eb47f30`, built `5e61bf2`. Map is synthetic |
| 07.3 P5 cost across both labs | **not started** | No comparison of the two exists |
| 07.3 P6 which representation is cheapest | **not started** | The 1,871 against 1,491 byte question has no answer on record |
| 07.3 P7 later specs | not started | Now blocked by 08.4 P5 |
| 07.3 P8 | done-verified | |
| 07.3 P9 report | **not started** | The file does not exist. Its content is spread over 08's reports |

## 4. FRAMEWORK-08

| Item | Status | Basis |
|---|---|---|
| **v1** materials engine | superseded | By v2. Still worth knowing: v1 asked for dynamic colour, expressive shapes and web materials, and v2 dropped them silently |
| v2 P0 audit | done-verified | Six audit files, 148 rows |
| v2 P1 Liquid Glass | partial | `UIGlassEffect` and the bars are wired (`mounter/glass.rs`, `mounter/native.rs`), compiled only. **`UIGlassContainerEffect`, the glass button styles and `UIScrollEdgeElementContainerInteraction`, all named in the directive, are not used anywhere** in `scion-ios` at `431a793` |
| v2 P2 native navigation with `UITabBarController` and view controllers | **contradicted** | `component-contracts.md` §1: neither may own navigation. The system draws the bars, the router keeps the state |
| v2 P3 native alternatives | partial | 8 on Android, 4 on iOS. iOS has no native alert, menu, picker, stepper, search or segmented control (`scion-ios/src/native.rs`) |
| v2 P4 Android: evaluate Material and Compose | done, answered **no** | Same decision table. See §8, conflict C3 |
| v2 P5 convenience | partial | `.mount_native` and `native_*`. **Native is not the default**, which P5 asked for |
| v2 P6 Travel Lab upgrade | **not started** | Neither lab calls a native bar, sheet or picker |
| v2 P7 native against custom | done-verified, host and emulator | `RESULTS.md`. Mixed: in-place controls cheaper, dialogs dearer |
| v2 P8 agentic | done-verified, headless | `scion_native` tool |

## 5. FRAMEWORK-08.1

| Item | Status | Basis |
|---|---|---|
| P0 audit, P1 integrity | done-verified | 90 edges, no cycle |
| P2 profiles | done-verified | `13f5953` |
| P3 presentation and logic | partial | Generated apps split them. **In the labs, screens, store and storage share a crate** |
| P4 domain | done-verified | `finance-domain`, `travel-domain` |
| P5 data and backend | partial | No lab makes a network call, so there is no worked example |
| P6 enforcement | partial | SCION026, 027, 028. **Never built**: secret scanning, unreachable routes, unused modules, cross-feature coupling |
| P7 labs | done-verified, headless | C2, C3, P5 |
| P8 agentic | done-verified, headless | `scion_layer`, `docs --task`. No tokens |
| P9 convenience | partial | Examples exist; not all nine tasks |
| P10 report | partial | Never updated after the fixes |

## 6. FRAMEWORK-08.2 and 08.3

| Item | Status | Basis |
|---|---|---|
| 08.2 A1 glass | done-unverified | Compiled. No iOS 26 screen seen |
| 08.2 A2 navigation | done-unverified | `6ff4e51`, `c67f595` |
| 08.2 A3 Android tags | done-verified headless; runtime is P2 | `f2fc48e`. **This commit also fixed `.with_native_view`**, which 08.3 §5.4 still lists as open |
| 08.2 A4, B1, B2, B4, C1 to C4, D2 to D4 | done-verified, headless | 08.2 report §4 |
| 08.2 B3, D1 | done in 08.3 | |
| 08.2 P2 Travel before-and-after | **not started** | No captures |
| 08.2 P3 seven convenience demonstrations | partial | One, adding a component, was measured (D1) |
| 08.2 P4 gate | done-verified | Green at `f1a9256` |
| 08.3 P0 integrity | done-verified | `03b8c9e`, `400517d`, `cfd7e45`, `5a0fd36`, `c52cb84` |
| 08.3 P1 iOS | **blocked** | No Simulator, no device |
| 08.3 P2 Android runtime | running | |
| 08.3 P3 performance | done-verified, host and emulator | |
| 08.3 P4 component contract | done-verified | Target was 3 to 6 files. Reached 9, with reasons |
| 08.3 P5 architecture | done-verified, headless | |
| 08.3 P6 agentic | done-verified, headless | |
| 08.3 P7 visual acceptance | running | `every_route()` came out of it |
| 08.3 P8 development exercise | **not started** | Restated as 08.4 P9 |
| 08.3 P9 repeated gate | running, **red** | See `capability-matrix.md` §1 |

## 7. FRAMEWORK-08.4 and the comprehensive directive

08.4 was six minutes old when the next directive came. All of it is open.

| 08.4 item | Status | Carried by comprehensive § |
|---|---|---|
| P0 finish P2, P7, P9, then cut a candidate | running | 17, 18 |
| P1 `every_route()` | not started, by order | 13 |
| P2 `verify --all-screens`, `--all-flows`, `--visual` | not started | 13 |
| P3 six states | partial: `scion check` and `ship` have it; the SDK, routes and `verify` do not | 13 |
| P4 SDK behaviour | running (Android) | 8, 9 |
| P5 lab visual quality | running | 2, 15 |
| P6 comparable workloads | partial: twins from 11 Dec are not re-run | 3, 15 |
| P7 repeat the component experiment | partial | 14 |
| P8 architecture | done-verified, mostly by 08.3 P5 | 6 |
| P9 timed feature | not started | 15 |
| P10 report | started | 18 |

| Comprehensive § | Starting point today |
|---|---|
| 1 audit | this folder |
| 2 native UI | partial. SwiftUI and Compose interop: **not started** |
| 3 motion | mostly done. Pinch, Lottie and Rive: not started |
| 4 state | partial. No cache keys, transactions, optimistic update or dependency injection |
| 5 lifecycle | **mostly not started**: no background execution, no scenes, no interruption events |
| 6 architecture | mostly done |
| 7 infrastructure | partial. OpenAPI, GraphQL, sync queue, background transfer: not started |
| 8 Apple | StoreKit, notification extensions, widgets, Live Activities, passkeys: not started. Signing: partial |
| 9 Android | Billing, FCM, WorkManager, CameraX, Credential Manager: not started |
| 10 interop | partial: `platform_view`, brownfield hosts, a JSON plugin seam. No Swift Package or Maven resolution |
| 11 tooling | mostly done. Channels, `upgrade`, rollback, network and database inspectors: not started |
| 12 Agile and Waterfall | not started |
| 13 quality engine | partial |
| 14 agentic | partial. **`scion-ai` is inert on device** |
| 15 reference apps | partial |
| 16 workstreams | started |
| 17 constraints | in force |
| 18 report | not started |

W1 to W11 are not started. Relevant and present: `scion-ios-deploy`, `scion phonycode`, `sdk import-ios`.

## 8. Where the directives pull apart

The coordinator should state each of these, because a reader of only one text will pick a side.

| # | Conflict | My reading |
|---|---|---|
| **C1** | 08.4: "completing the framework rather than continually expanding its scope" and "do not begin another broad framework expansion after this milestone". The comprehensive directive, six minutes later: StoreKit, FCM, WorkManager, widgets, GraphQL, SDLC profiles | The later text wins on **scope**. It never withdraws 08.4, so 08.4's **order** still binds: close confirmed defects first. `workstream-ownership.md` says the same. I agree, with one addition: N1 to N5 and N8 are confirmed defects in areas now marked for expansion, so they come **before** new work there |
| **C2** | 08.4 P5: no third application until two reach the standard. Comprehensive §15: "complete Finance Lab and Travel Lab before expanding". 07 P5 and 07.3 P7 asked for more | No conflict between the last two. 07's showcase and 07.3 P7 are deferred, not cancelled |
| **C3** | Comprehensive §2 and §9 name Material 3 Expressive, Compose, AndroidX Lifecycle, CameraX, Media3, WorkManager and Room. The standing decision is **no AndroidX and no Material**: the runner compiles against `android.jar`, and `AGENTS.md` builds "zero Gradle" on that | **The largest one.** WorkManager, CameraX, Room and Play Billing cannot be reached without a dependency route. It needs a ruling before A3, A13 and A14 start. An optional, per-module `.aar` through the existing plugin path keeps the default app as it is. "Where beneficial" leaves room for "no" on Compose UI |
| **C4** | Comprehensive §2 and §10 want SwiftUI and Swift packages. `AGENTS.md`: "Zero Swift/Objective-C files", "100% Rust" | StoreKit 2, WidgetKit, ActivityKit and Foundation Models are Swift-only or Swift-first. `08 v2 P1` already allowed "a thin native adapter". **This is enforced, not only written:** SCION004 refuses Gradle and SwiftPM manifests and SCION005 refuses Swift, Kotlin and Objective-C sources, so an app that adds a widget extension fails `scion check` today. Read the rule as **no Swift in the user's app by default** |
| **C5** | 08 v2 P2 asked for `UITabBarController` and view controllers. The contract said no. Comprehensive §2 says "complete native navigation" | The decision stands unless the owner reopens it. The cost is real: no system large title, no iOS 26 tab bar behaviours beyond what a bare `UITabBar` gives. See `competitive-matrix.md` |
| **C6** | §13 wants every route verified. 08.4: debug fixtures must not become a way past the lock in a release | Both hold only if per-screen coverage runs in the builder, not through an environment variable. The uncommitted lab readers use the variable and are debug-only. `every_route()` should replace them |
| **C7** | §15: compare "equivalent workloads" with React Native, Flutter and native. No iOS Simulator may be made, and no phone is attached | Android emulator only, and no performance claim. The README's device numbers are from 11 Dec |
| **C8** | §18 asks for "corrected cold and warm gates". 08.4 asks P9 to finish three rounds on a candidate now known to be red | Rounds 2 and 3 can only confirm the same failure. That is a repeatability result, not acceptance. The coordinator's report says so already |
| **C9** | §16: "do not leave assigned workstreams unlaunched". Four building workstreams is the measured limit | Waves, as before |
| **C10** | Addendum W2: a Windows toolchain. `docs/IOS_DEPLOY.md:5` already presents iOS deployment from Windows and Linux as working | That claim has no Windows evidence. I found none in the repository |

## 9. What fell through

Items that a directive asked for, that no later text cancels, and that no current workstream owns by name:

1. `FRAMEWORK_07_3_REPORT.md`.
2. Any recording, on any platform. Five directives asked.
3. The plan-against-Rust cost question (07.3 P6).
4. The four missing 08.1 P6 checks: secrets, unreachable routes, unused modules, feature coupling.
5. Native styling **as the default** (08 v2 P5).
6. The Travel Lab on native chrome (08 v2 P6, 08.2 P2, 08.3 P7).
7. The two 08 reports that still read "in progress".
