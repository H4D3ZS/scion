# Competitive gap matrix

Written by A1 on 29 Dec 2026. Scion is judged as it is at **`431a793`**; see `capability-matrix.md`.

## 1. The short version

**Scion is ahead in three places:** installed size against React Native, Flutter and Compose Multiplatform;
architecture rules that are checked by default; and a layout and accessibility audit over many screen sizes that
needs one command and no written test. The last one covers one screen per app today, so it is a lead in design only.

**It is behind almost everywhere else**, and the reasons are more often missing evidence and missing breadth
than bad design:

- **Nobody has shipped a Scion app to a store**, and no phone has run this code. Every mature competitor has
  years of both.
- **Text fields cannot ask for an email or number keyboard or offer a saved password.** React Native documents
  both in its core `TextInput`. This is the cheapest serious gap to close.
- **No background execution, no remote push on Android, no in-app purchase, no iOS universal links.** Expo
  documents the first two as ordinary modules.
- **An agent cannot drive the user's own app** through Scion's tools. With Flutter's and Expo's it can.
- **On-device AI does not work**, although the README lists it as an advantage.

## 2. The matrix

Read each cell as "Scion compared with this framework": **A** ahead · **=** parity · **b** behind ·
**U** unsupported in Scion · **?** not established.

**Bold** cells rest on a source read for this audit (§3) or on a measurement in this repository. **Plain cells
are my judgement from general knowledge of the framework, with no source fetched.** Treat plain cells as
hypotheses.

| | Native views | Navigation | Animation, gesture | State | Lifecycle | Hot reload | Build, sign, ship | Size | Start-up | Agent tools | Architecture rules |
|---|---|---|---|---|---|---|---|---|---|---|---|
| React Native | **b** | **b** | b | b | b | = | b | **A** | ? | b | A |
| Expo | **b** | **b** | b | b | **b** | = | **b** | A | ? | **b** | A |
| Flutter | **A** | b | b | = | **b** | **=** | b | **A** | ? | **b** | **A** |
| SwiftUI | b | b | b | = | b | = | b | b | ? | **b** | A |
| Jetpack Compose | b on Android | b | **b** | b | **b** | = | b | = | ? | b | A |
| Kotlin / Compose Multiplatform | A on iOS, b on Android | b | b | = | b | **A** | b | **A** | ? | **b** | = |
| .NET MAUI | = | b | = | = | **b** | **=** | b | A | ? | A | A |
| NativeScript | **b** | b | = | = | b | = | b | A | ? | A | A |
| Lynx | **=** | ? | = | = | ? | **=** | ? | ? | ? | ? | A |
| Dioxus | **A** | A | **A** | = | = | A | = | ? | ? | A | A |
| Tauri | **A** | A | A | = | b | = | b | ? | ? | A | A |
| Slint | **A** | A | = | = | = | = | = | ? | ? | ? | A |

Three things to keep in mind:

- **"Ahead" on architecture is cheap.** It means that Scion ships a rule and the other does not by default.
  Teams elsewhere add one: module boundaries in Gradle, lint rules in JavaScript.
- **Dioxus, Tauri and Slint aim at the desktop first.** Being ahead of them on mobile is a low bar.
- **Start-up is "?" for all twelve.** No like-for-like measurement exists. Scion's only figures are an emulator
  median of 1,720 ms cold and 1,031 ms warm over 10 runs each, with a spread above 60 %
  (`benchmarks/perf/results/emulator-start-api36.json`).

## 3. Axis by axis

### Native-view fidelity

| Finding | Source |
|---|---|
| Expo ships Liquid Glass on `UIVisualEffectView`, and a UI package with **real SwiftUI and Jetpack Compose components**. A related Expo page calls it production-ready from SDK 56 | [glass-effect](https://docs.expo.dev/versions/latest/sdk/glass-effect/), [@expo/ui](https://docs.expo.dev/versions/latest/sdk/ui/) |
| React Native removed its bridge; JSI is on by default from 0.76. **`README.md` still says "OS views via JS bridge / JSI"** | [architecture](https://reactnative.dev/architecture/landing-page) |
| React Native text fields take a keyboard type, autofill, capitalisation and autocorrection. **Scion has none of them** | [TextInput](https://reactnative.dev/docs/textinput) |
| Flutter answers "does it use platform widgets?" with "No": it draws its own with Impeller | [FAQ](https://docs.flutter.dev/resources/faq) |
| Flutter has not shipped Liquid Glass. Official work is reported as under way, through a third party quoting Flutter's blog | [issue 170310](https://github.com/flutter/flutter/issues/170310), [secondary](https://github.com/Eragon67360/lebontemperament_turbo/issues/549) |
| NativeScript maps its `Button` to `UIButton` and `android.widget.Button` and gives JavaScript the platform APIs directly. Scion's equivalent needs Rust FFI or a plugin | [Button](https://docs.nativescript.org/ui/button), [docs](https://docs.nativescript.org/) |
| Lynx backs `view` with `UIView` and `ViewGroup`, and offers its own renderer as an option | [llms.txt](https://lynxjs.org/next/llms.txt) |
| Dioxus mobile renders in a WebView, or with WGPU as an experiment. Tauri uses the system web view | [Dioxus](https://dioxuslabs.com/learn/0.7/guides/platforms/mobile/), [Tauri](https://v2.tauri.app/start/) |
| Slint draws with FemtoVG, Skia or software. Native styling is documented only for its Qt backend | [backends](https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backends_and_renderers/) |

Scion's own position: the primitives are real OS views, and most of the chrome is drawn. No Material component
is reachable on Android. No iOS alert, menu or picker is native. **"Authentic OS views" is true of the
primitives and not of the whole screen**, and neither lab shows otherwise.

### Navigation

- React Navigation's native stack uses **`UINavigationController` and `Fragment`**, with large titles, native
  search bars and sheet detents ([native stack](https://reactnavigation.org/docs/native-stack-navigator/)).
  Scion draws all of these except the sheet and the bare bars.
- Expo's native tabs use the system tab bar; the import lost its `unstable-` prefix at SDK 58. They have real
  limits: at most five tabs on Android, no tabs added at run time, every tab rendered at start
  ([native tabs](https://docs.expo.dev/router/advanced/native-tabs/)). **Scion's router beats that last one**: it
  builds a tab on first visit, and a closed gate builds nothing behind it (`router_host.rs:1116,1152`).
- Scion lacks iOS universal links entirely (`capability-matrix.md`, N8).

### Animation and gesture

- Scion has springs, keyframes, sequences, layout transitions, exits and interruption on one engine with a
  seekable clock, 18 of 18 scenarios on an emulator and a Simulator on 25 Dec.
- **It has no pinch, no rotation and no double tap**, and no Lottie or Rive.
- Reanimated runs animations on the UI thread ([docs](https://docs.swmansion.com/react-native-reanimated/docs/fundamentals/getting-started/)).
- Compose has shared elements tied to navigation. Its documented limits are useful: no View interop, so no
  dialogs or bottom sheets ([shared elements](https://developer.android.com/develop/ui/compose/animation/shared-elements)).
  For Scion's `hero` I found neither a stated limit there nor a test.
- Dioxus: native Android animations are not supported yet, by its own mobile guide.

### State

Signals, a `Bloc` store, selectors and `Query` cover the basics. Against the React ecosystem Scion lacks
cached server state: no keys, no pagination, no deduplication, no optimistic update.

Measured on an M1, 10 Dec: one million events through the store took 84.6 ns each in Scion, 163 in Dart and
178 in Node (`benchmarks/compare/README.md`). It measures a counter loop and not an application.

### Lifecycle

| | Scion | Others |
|---|---|---|
| Background work | none | Expo wraps `BGTaskScheduler` and `WorkManager` ([docs](https://docs.expo.dev/versions/latest/sdk/background-task/)). WorkManager work survives reboots ([docs](https://developer.android.com/develop/background-work/background-tasks/persistent)) |
| Process death | the app wires its own writer | Flutter has `RestorationManager` ([docs](https://docs.flutter.dev/platform-integration/android/restore-state-android)) |
| Event surface | four events | MAUI raises six window events and exposes most native ones, including scenes and user activities ([docs](https://learn.microsoft.com/en-us/dotnet/maui/fundamentals/app-lifecycle)) |
| Remote push | iOS token only | Expo: FCM and APNs, background delivery, actions ([docs](https://docs.expo.dev/versions/latest/sdk/notifications/)) |

This is the axis where Scion is furthest behind.

### Hot reload

- **Measured**, iPhone 16 Pro Simulator, both in debug, 10 Dec, three edits: Scion 164, 174 and 183 ms; Flutter
  310, 221 and 194 ms. Different apps (`hello-lippie` against the bench app) and three samples, so I call it
  parity and not a win.
- Scion reloads a wasm copy run by an interpreter. Flutter reloads the app itself
  ([limits](https://docs.flutter.dev/tools/hot-reload)).
- Compose Hot Reload targets the desktop only; its page offers the desktop app as a sandbox
  ([docs](https://kotlinlang.org/docs/multiplatform/compose-hot-reload.html)).
- Dioxus patches real Rust, as an experiment, and tracks only the last crate, not a workspace
  ([docs](https://dioxuslabs.com/learn/0.7/essentials/ui/hotreload)). Whether it reaches a physical iPhone is
  unclear from what I read.
- **Updates to a shipped app**: Expo can send JavaScript, styles and images
  ([EAS Update](https://docs.expo.dev/eas-update/introduction/)). Scion refuses this in release builds, on
  purpose. For a buyer who needs it: **U**.

### Build, sign, ship

Scion's design is good: no Xcode or Gradle project in the repository, and signing in Rust. **None of it has
been accepted by Apple or Google.** EAS manages credentials, builds iOS on hosted Macs and submits
([EAS Build](https://docs.expo.dev/build/introduction/)). Until one TestFlight build and one Play internal
build exist, Scion is behind everything that has them.

### Size

All measured 10 Dec 2026, release, arm64 iPhone, installed (`benchmarks/compare/README.md`):

| | Installed | Compressed |
|---|---|---|
| Scion `hello-lippie` | 1.4 MB | 0.6 MB |
| Scion `scion-gallery` | 1.8 MB | 0.8 MB |
| Flutter bench app | 13.7 MB | 5.8 MB |
| React Native bench app | 17.8 MB | 5.1 MB |

Android arm64 release APK: 941 KB against 15.6 MB and 18.5 MB (`EVIDENCE.md` keeps both hashes). The apps are not
the same app. The gap is too large for that to matter. **It has not been re-measured since.** The iOS host has had
54 commits from 12 Dec on.

JetBrains puts Compose Multiplatform at about 9 MB over a SwiftUI app
([vendor figure, 2025](https://blog.jetbrains.com/kotlin/2025/05/compose-multiplatform-1-8-0-released-compose-multiplatform-for-ios-is-stable-and-production-ready/)).
Tauri claims under 600 KB for a minimal app, without saying mobile, so I left it at "?".

### Agent and AI ergonomics

| | Scion | Others |
|---|---|---|
| Drive the user's running app | **no**: the UI tools load `hello-lippie` | Flutter: hot reload, tap, screenshot, widget tree, runtime errors ([server](https://github.com/dart-lang/ai/tree/main/pkgs/dart_mcp_server)). Expo: screenshot, tap, type, scroll, find a view ([docs](https://docs.expo.dev/eas/ai/mcp/)). Xcode 26.3: renders previews ([secondary](https://cosmo-edge.com/xcode-26-3-mcp-ai-agentic-coding/)). Compose Hot Reload has a server too |
| Deterministic time | yes, also offered to a workstream as a tool | Flutter widget tests and Compose tests also step a fake clock (general knowledge, no source fetched). I found no workstream tool that does |
| Works with no device | yes | Expo's local tools need a Simulator and a Mac. Flutter widget tests need no device (general knowledge) |
| Layout and accessibility audit without writing a test | yes, **one screen per app** | none found; Flutter and Compose offer the checks inside tests you write |
| Receipts that name what did not run | yes | none found |
| On-device model | **inert** | not compared |

Point the UI tools at the user's app, and audit every route, and Scion could lead here. Today it does not.

### Architecture enforcement

Scion is ahead, and this is its best-supported claim: SCION026 and SCION027 read the Cargo graph, and all 18
forbidden layer pairs were planted and refused. Flutter says of its own guidance: "treat these recommendations
as recommendations, and not steadfast rules" ([guide](https://docs.flutter.dev/app-architecture/recommendations)).

Two limits: it cannot see inside a crate, and each lab keeps screens, store and storage in one.

## 4. Frame figures: what may be quoted

The brief calls line 71 of `benchmarks/compare/README.md` a withdrawal. **It is now the opposite**: the Simulator
`theme_rebuild` row was withdrawn for a few hours on 29 Dec and is back, with the recorder's measured cost beside
it. The brief also calls the file's frame data the one competitive measurement. It holds six: size, store cost,
test loop, hot reload, Simulator frames and device frames.

As the report states them, iPhone XR, 60 Hz, 11 Dec, 10 s each, main-thread intervals only:

| Scenario | Scion dropped | Flutter dropped | React Native dropped |
|---|---|---|---|
| `virtual_list_1000` | 0 | 0 | 0 |
| `theme_rebuild`, three runs | 0, 0, 0 | 0, 0, 0 | 2, 7, 5 |
| `hero_morph` | 0 | 0 | 0 |
| `glass_shader_scroll` | 0 | 0 | not applicable |

"0 dropped" means that the main thread missed no interval. It does not mean that every frame reached the
display; the report says so. It also says that Scion's own work per frame was **higher** than Flutter's figure
(10.3 to 22.6 ms against 3.2 to 3.4 ms at p99 on `theme_rebuild`), that the two do not measure the same work, and
that the margin is thin. **Quote it as a tie with Flutter on one old phone, on code that has since changed.**
There is no Android phone figure for anyone.

## 5. What developers complain about elsewhere

From the State of React Native 2025 survey ([opinions](https://results.stateofreactnative.com/en-US/opinions/);
counts from a [secondary post](https://dev.to/nathanfallet/why-might-new-mobile-frameworks-solve-only-half-of-react-natives-problems-2eg9)):
dependencies and ecosystem first (82 of 260 answers), then version changes, building, upgrades and performance.

| Pain | Scion today |
|---|---|
| Dependencies, ecosystem | Few dependencies, and few libraries. The 150 catalogue entries are mostly generated clients and stubs |
| Version changes, upgrades | No `upgrade` command and no release channel. Untested by definition: there are no outside users |
| Building | A real strength in design. It needs outside users to prove it |
| Debugging | DevTools, `diagnose` and symbols exist. No network or database inspector |

## 6. The gaps worth closing first

Ordered by how many ordinary apps each one stops, then by effort:

1. Keyboard type, autofill, capitalisation and autocorrection on text fields.
2. MCP and `verify` on the user's own app, every route.
3. Either finish the AI backends or take the claim out of the README and the skill.
4. iOS universal links.
5. One real TestFlight build and one real Play internal build.
6. Android remote push and background work. Both wait on the AndroidX ruling (`directive-reconciliation.md`, C3).
7. Pull to refresh on Android; pinch on both.

## 7. Sources I could not use

NativeScript's introduction page and JetBrains' page on iOS behaviour returned 404. Apple's page on external agents
and Lynx's spec pages gave no body text. Pages were read through a summarising fetch tool, so check any wording
before quoting it in public. I found no source for Lynx navigation, or for the size of NativeScript, Lynx, Dioxus
or Slint mobile apps.
