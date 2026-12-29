# Capability matrix

Written by A1. All code was read at **`431a793`** (`git show HEAD:`) unless a row names another commit.
Nothing was built or run, so every test named here was **read, not executed**. `file:line` means that file
at `431a793`.

## 1. How to read a row

**Class**: `verified` · `partial` · `defective` · `missing` · `delegated` · `unsupported`.

**Tier** is the highest one an artefact in this repository supports:

| Tier | Meaning |
|---|---|
| code-read | Someone read the source |
| compiled | A cross-target build or clippy run is on record |
| headless | A host test exists, with no real OS view |
| emulator, simulator, device | It ran there, and the artefact is committed |

A tier with **@commit** is historical: it ran on that commit and not on this one.

### Three limits on every row

1. **`431a793` has never had a green gate.** The coordinator's 08.4 report (§1.1, uncommitted) says P9's
   round 1 failed one test of 2,176, `release_tests::a_miss_builds_in_the_cache_and_the_next_ship_is_a_hit`,
   deterministically. The last green full gate is `f1a9256`. So "headless" here means that a test exists at
   `431a793` and that the suite was otherwise reported green.
2. **No new iOS runtime evidence can be produced on this Mac. Old iOS runtime evidence does exist.** See §2.
3. **P2 is running.** `examples/android-contract-probe/` mounts every `WidgetKind` on the emulator. Its
   results are not committed and are not used here. They should raise most Android rows in §3.

## 2. Corrections to the seed set and the framing

| Claim in the brief | Finding | Evidence |
|---|---|---|
| Android never calls the `.with_native_view` hooks | **False since `f2fc48e`** (28 Dec, 22:14) | `run_native_view_hooks`, `crates/scion-android/src/jni_bridge.rs:911`, called at `:897`; tests at `runner_contract_tests.rs:1129` and `chrome_tests.rs:204`. The 08.3 report §5.4 repeats the old claim, and `AGENTS.md:124` words it as "at fe66e23". Tier: headless |
| 37 Android `sdk::*` calls discard `NoSuchMethodError` | **Wrong number, right defect.** 37 is how many `scion*` methods no test named. Rust made 36 such calls. The literal pattern `let _ = with_host(` occurs **29** times. All callers lose the error anyway, because `with_host` ends in `.ok()` | `agentic-surface.md` §7; `crates/scion-android/src/sdk/mod.rs:140-151`. `p6_runner_calls.rs` now fails if a name or signature is missing. What is left is that a Java **exception** at run time is still discarded |
| No iOS row can be above "compiled" | **True of new evidence, false of the record.** The repo holds iOS Simulator runs of 25 Dec and iPhone XR frame timings of 11 Dec | `benchmarks/motion/ios26-simulator-release.json` (18 of 18); `STABILITY_04_REPORT.md:160`; `benchmarks/compare/README.md`, device table. `crates/scion-ios` has 29 commits since `109da4b`, so these are historical and not evidence for `431a793` |
| Nine viewports × light/dark × three font scales | **That would be 54. The matrix is 22 hand-picked scenarios**, and it has a hole: every dark scenario uses font scale 1.5 or 2.0. **Dark at the default text size is never audited**, and light at 1.5 is not either | `device_matrix()`, `crates/scion-cli/src/verify.rs:254` |
| `scion verify` has eleven detectors | It has **twelve** kinds. `release_links_interpreter` reads a binary, not a tree | `verify.rs:679`; the table in `agentic-surface.md` §5 lists 12 rows |
| §4.13 is "fixed" | **Not in a commit.** `booted_screen` is still in `verify.rs` at `431a793`. The fix is in the working tree | `git diff HEAD -- crates/scion-cli/src/verify.rs` |
| `AuditViolation::kind` is a string | True | `verify.rs:55` |
| DevTools compiles wider than the guardrail | True, and **already ruled acceptable** (08.2 report §5.1), because release binaries are scanned | §8 |
| `cx.lazy_list` mounts no rows | True. `scion check` refuses it (`14ce55d`) | `runtime.rs:3131`; `build_lazy_item` at `:1156` has no host caller; `component.rs:523` |
| `scion verify` audits one screen per app | True | `verify.rs:640-676` builds once per scenario and never navigates |

### Defects no report has recorded

Found by this audit, by reading. None was reproduced by running.

| # | Defect | Evidence |
|---|---|---|
| N1 | **No on-device AI backend can answer.** `AppleFoundationModelsEngine::stream_chat` returns `Err` on every path ("token callback bridge pending"). `LlamaEngine::stream_chat` returns `Err` on every path ("decode loop pending"). `local-candle` is an empty Cargo feature with no code behind it | `crates/scion-ai/src/ffi/apple_fm.rs:72`, `ffi/llama.rs:150`, `Cargo.toml:32` |
| N2 | README line 70 and the `scion-ai-patterns` skill sell those backends as working | `README.md:70` |
| N3 | **`AiEffect` swallows the error.** `let _ = engine.stream_chat(..)`, and the engines send no terminal chunk when they fail. A refused connection leaves the app's store waiting for ever | `crates/scion-ai/src/effect.rs:38`; `remote.rs` returns before the first `on_chunk` |
| N4 | **The hybrid router cannot fall back at the moment it matters.** Once an engine says it is available, any failure returns `AllBackendsFailed`. On a phone with Apple Intelligence, the documented chain Apple → llama → remote would therefore always fail | `hybrid.rs:70-78` |
| N5 | The one working engine ignores `tools`, `max_tokens` and `thinking_budget`, and never yields a `ToolCall`. Only `MockLlmEngine` honours them, and the tests use the mock | `remote.rs:71-85`; `mock.rs:89,105` |
| N6 | The skill teaches `DeviceMemoryGuard::probe()` and `.recommend()`. Neither exists | `skills/scion-ai-patterns/references/mobile-memory-and-ota.md`; `model_manager.rs:185,197` |
| N7 | The `llama.h` bindings pass scalars where, from my knowledge of that API, llama.cpp takes parameter structs by value. If so this is undefined behaviour under a comment that says the signatures match. **Check against a real header** | `ffi/llama.rs:63-78` |
| N8 | **`[links] hosts` does nothing on iOS.** Only the custom scheme is written. There is no associated-domains entitlement and no `NSUserActivity` handler anywhere. The guide says hosts produce `CFBundleURLTypes` | `crates/scion-cli/src/links.rs:85-88`, `docs.rs:394`; `app.rs:1254` handles only `openURLContexts` |
| N9 | `sdk::video::set_muted` on Android is an empty Java body. The Rust doc says so; the caller gets no signal | `ScionHost.java:1940` |
| N10 | `AGENTS.md` calls sub-300 ms hot reload unmeasured. `benchmarks/compare/README.md` records 164, 174 and 183 ms on a Simulator (10 Dec) | `doc-claims.md` row 50 searched `docs/`, the README and the website, not `benchmarks/` |
| N11 | `sdk::permissions::request` promises "the resulting status". On Android it starts the prompt and reads the status at once, before the user can answer | `sdk/permissions.rs:83`; `scion-android/src/sdk/mod.rs:340-355` |

N1 to N5 are the milestone's own defect class: compiled, documented, recommended, inert.

## 3. The 17 widget kinds

Order and count from `pub enum WidgetKind`, `crates/scion-core/src/mutation.rs`. The row numbers are in
`crates/scion-core/src/component.rs`. Every kind has a typed row, checked at compile time, plus host-text
checks in `crates/scion-cli/tests/d1_component_hosts.rs` and `d1_component_contract.rs`. Those tests read the
phone mounters **as text**. They prove that a class is named and not that it behaves.

"Input" is `benchmarks/native-input` (Android 16 emulator 21 pass, iOS 26.3 Simulator 19 pass, 25 Dec, at
`61ed51c`). "Perf" is `benchmarks/perf/results/emulator-api36.json` (29 Dec, source `ec885f2`), which
measures cost and shows only that the workload ran.

| Kind | Class | Android | iOS | Notes |
|---|---|---|---|---|
| Screen (`:428`) | verified | emulator (Input) | simulator @`61ed51c` | Safe area and keyboard padding. Keyboard height is 0 below Android 11 |
| View (`:443`) | verified | emulator (Input) | simulator @`61ed51c` | Carries the native request tags of §4 |
| Text (`:458`) | verified | emulator (Input) | simulator @`61ed51c`; device @11 Dec for `theme_rebuild` | iOS draws UIKit-laid text into a layer (`async_text.rs`). Ruled acceptable in 08.2 §5.2 |
| Button (`:474`) | verified | emulator (Input) | simulator @`61ed51c` | |
| TextInput (`:489`) | **partial** | emulator (Input, Perf `keyboard`) | simulator @`61ed51c` | **No keyboard type, autofill, capitalisation or autocorrect control on either host.** No `keyboardType` or `textContentType` in `scion-ios`; Android sets text, password and multiline only (`ScionViewMounter.java:1394,3271-3278`). An email, number or saved-password field cannot be built. iOS ignores `.placeholder_color` on one line |
| ScrollView (`:508`) | **partial** | emulator (Input) | simulator @`61ed51c` | Pull to refresh is iOS only; Android logs and drops it (`ScionViewMounter.java:1076`) |
| LazyList (`:523`) | **defective** | code-read | code-read | Shows no rows on any host. Use `virtual_list` |
| MetalSurface (`:538`) | partial | compiled | compiled | An empty element on the web. No artefact shows anything drawn into one |
| Image (`:553`) | verified on Android | emulator (Perf `image_grid`; 07 screenshots) | compiled | `ImageSource::Bytes` is packed again at every cell reuse, about 1.7 ms (`RESULTS.md`) |
| ProgressBar (`:568`) | verified on Android | emulator (Perf `pair_progress`) | compiled | Indeterminate is a still half-full bar on iOS |
| Shimmer (`:583`) | partial | compiled | compiled | Empty on the web. iOS greys have no dark variant (`ios-native.md`, not rechecked) |
| WebView (`:598`) | partial | compiled | compiled | The web host does not enforce the host list |
| RichTextInput (`:613`) | partial | compiled | compiled | `.on_submit` never fires on phones; `.return_key_type` is ignored on iOS |
| PlatformView (`:639`) | verified | emulator (Input, host-first scenarios) | simulator @`61ed51c` | Empty on the web |
| Slider (`:654`) | partial | compiled | compiled | Two-way binding has a headless test. No runtime artefact found |
| Switch (`:670`) | verified on Android | emulator (Perf `pair_switch`) | compiled | |
| Spinner (`:686`) | partial | compiled | compiled | No runtime artefact found |

## 4. Native chrome, navigation and lists

| Capability | Class | Android | iOS | Evidence and gap |
|---|---|---|---|---|
| Router: stack, tabs, modals, gate, results | verified | emulator (07 screenshots, Perf `navigation`) | headless | `router_tests.rs`, `b2_navigation_truth.rs`, `router_host.rs:949-1426` |
| Native push and pop | unsupported | — | — | By decision: one Rust back stack (`component-contracts.md` §1). `mounter.rs:1206` ignores the ops |
| Native tab bar, app bar, toolbar | partial | unsupported: refused and drawn instead | headless logic, compiled views | `navigation.rs`, `mounter/native.rs`, `navigation_tests.rs`. **Neither lab and not the gallery uses them**; only `benchmarks/perf` does |
| Native sheet | partial | unsupported: refused | compiled | `present_sheet` (`router/lib.rs:1162`) presents nothing unless the app calls `flush_to_runtime`; `BottomSheet::mount_native` is the working path |
| Alert, action sheet, menu, select, time, calendar | partial | emulator (Perf `pair_*`) | missing: drawn instead | Android declares 8 components (`native.rs:16`); iOS declares none of these (`scion-ios/src/native.rs`) |
| Native date picker, context menu | partial | headless | missing | `scion-android/tests/native_tests.rs` |
| Interactive back | partial | compiled (predictive back) | compiled | The gesture was not in the acceptance runs. `rapid_navigation_leaves_one_screen...` covers the Rust side |
| Custom-scheme deep links | partial | compiled | compiled | Router side tested. Delivery from the OS has no artefact |
| Universal links and App Links | **defective** | partial: a verified filter is written | **missing** | N8 |
| Route state restoration | partial | headless | headless | `nav_state` encodes tabs and stacks. No `onSaveInstanceState` and no `NSUserActivity` |
| Recycled lists | verified | emulator (Perf `list_scroll`) | device @11 Dec, 0 dropped | `virtualize.rs:139` |
| Glass | partial | emulator: a tonal surface, on purpose | compiled | `glass_tests.rs`. Never seen on an iOS 26 screen |
| Accessibility roles and state | partial | headless | headless | No TalkBack or VoiceOver session is on record at this commit. The iOS self-announcing list (`mounter/control.rs:376`) is unchecked |
| Right to left | partial | headless | headless | The iOS edge-back recogniser is left edge only (`ios-native.md`, not rechecked) |
| Localisation | partial | headless | headless | `locale.rs` is a string table. No plural rules, no message format |

## 5. Motion

| Capability | Class | Tier | Evidence |
|---|---|---|---|
| Springs, timing, decay, keyframes, sequence, parallel, stagger, repeat | verified | emulator and simulator @`109da4b` | 18 of 18 on each, `benchmarks/motion/*.json` |
| Layout transitions, exits, interruption, re-grab, reduced motion, idle shutdown | verified | as above | Gestures were **injected behind the OS recognisers**, and reduced motion at the setter |
| Pan, snap, flick | partial | as above | A finger has not driven them since the XR check of early December (`MOTION_PARITY.md`) |
| Scroll-linked motion, parallax | verified | as above | Web does not stretch parallax |
| Shared elements (`hero`) | partial | compiled | iOS and Android; missing on the web |
| **Pinch, rotate, double tap** | **missing** | — | `EventKind` has none, and no recogniser exists in either host |
| Lottie, Rive | missing | — | No code |
| Sustained 60, 90 or 120 fps | not established | — | No phone. `benchmarks/perf/RESULTS.md` says so |

## 6. State, lifecycle, storage

| Capability | Class | Tier | Evidence and gap |
|---|---|---|---|
| `Signal<T>`, derived, effects | verified | headless | `core_tests.rs`; `use_derived` `runtime.rs:2716` |
| `Store`, `Bloc`, selectors, debounce, delay | verified | headless | `store_tests.rs` |
| Async: `spawn`, `Query` with retry | partial | headless | `query.rs`. No cache keys, pagination, deduplication or optimistic update |
| `SaveFile`, `kv()` | verified | headless | `p5_save_file_tests.rs`. A failed copy is reported |
| `persist_store` and snapshot | partial | headless | The app has to supply encoder, decoder **and** the writer (`runtime.rs:340,389`); no host saves it by itself |
| `SecureStorage` | partial | headless | Android on a desktop JVM with a stand-in keystore. `delete` cannot report failure. iOS compiled |
| Foreground, inactive, background, low memory | verified | emulator and simulator @`61ed51c` | `lifecycle.rs`; both hosts call `dispatch_lifecycle` |
| **Background execution** (BGTaskScheduler, WorkManager, background transfer) | **missing** | — | No match in any host |
| Permission change, audio interruption, thermal events | missing | — | `thermal_state()` can be polled only |
| Form validation | verified | headless; emulator screenshot @`ed70ff2` | `validate.rs` |

## 7. `sdk::*`: 20 modules

Common to all: each portable module has 1 to 3 unit tests, and those run **without** a backend. Both hosts
have an implementation (17 through a provider, 3 direct). `tests/sdk_recipe.rs` compiles eight of them. On
Android every name and signature is checked against the Java source. `STABILITY_03_1_REPORT.md:52` says browser,
permissions and location were tried by hand on virtual devices. **No committed artefact shows any module's
result on a phone, an emulator or a Simulator.** So none is `verified`.

| Module | Class | Android gap | iOS gap |
|---|---|---|---|
| audio | partial | Pause, resume, stop and volume drop errors | none read |
| biometrics | partial | Reports fingerprint for any modality; PIN fallback needs API 30 | none read |
| browser | **delegated** | Opens the default browser; options have no effect (documented) | `SFSafariViewController` |
| camera | partial | **Movie recording returns `Unavailable`** (`ScionHost.java:1890`); torch, switch and zoom drop errors | none read |
| clipboard | partial | Set and clear drop errors. Text only | text only |
| device | partial | A failed call becomes an empty string, or `is_physical_device: true` (`sdk/mod.rs:590-598`) | none read |
| document_picker | delegated | `ACTION_OPEN_DOCUMENT` | `UIDocumentPickerViewController` |
| filesystem | partial | A failed call falls back to the temp directory (`:555`) | none read |
| haptics | partial | Errors dropped | none read |
| location | partial | Start, stop and permission request drop errors | none read |
| media_library | partial | — | none read |
| network | partial | A failed call reads as "not connected" | none read |
| permissions | partial | N11 | non-notification answers arrive later |
| photos | delegated | `ACTION_GET_CONTENT`, not the Photo Picker | `PHPickerViewController` |
| push | partial | **Local only.** `register` returns an error, and remote push needs a transport nobody has written. Badge ignored | APNs token through `on_token`. No actions, categories or service extension |
| secure_store | partial | see §6 | compiled |
| share | partial | Files unavailable (documented) | none read |
| sqlite | verified | — | headless only: `rusqlite`, three tests |
| system_ui | partial | Errors dropped | Resetting brightness does nothing (documented) |
| video | **defective** | N9; play, pause and seek drop errors | none read |

"None read" means I saw no gap in the source I read. It is not a finding that none exists.

Not present in any form: in-app purchase, maps, Bluetooth, NFC, sensors, contacts, calendar, health, widgets,
Live Activities, share extensions, passkeys. Some have a catalogue entry (`plugins/catalog.toml`), whose
Tier B and C crates return `NotLinked` until the app writes the native side. That is **delegated**, and the
README says so. Voice dictation is an interface only and returns `Unavailable` (`speech.rs:1`): **missing**.

## 8. Networking, AI, OTA

| Capability | Class | Tier | Evidence and gap |
|---|---|---|---|
| HTTP | verified | headless | `mock_server_tests.rs`, `net_jvm_tests.rs`, `net_sim_tests.rs` (runs only on iOS). TLS is delegated to the OS |
| SSE, WebSocket, reconnect | verified | headless | `reconnect_tests.rs` |
| Upload and download progress, multipart, certificate pinning, OpenAPI, GraphQL | missing | — | No match in `scion-net` |
| Remote OpenAI-compatible chat | partial | headless, against a parser and a mock | N3, N5. It brings its own TLS stack through `ureq` |
| Apple Foundation Models, llama.cpp, candle | **defective** | code-read | N1. No crate or app in the workspace depends on `scion-ai` |
| Hybrid router | **defective** | headless passes with mocks | N4 |
| Model manager | partial | headless | Verifies bytes already in memory. The downloader its docs mention does not exist |
| Signed OTA patches | verified for debug and dev hosts | headless | `attack_tests.rs`, `ota_tests.rs`, `power_cut_tests.rs` |
| OTA in a store build | **unsupported** | — | Compiled out on purpose; SCION016 refuses it (`OTA_SECURITY.md`) |

## 9. CLI, verification and shipping

Every option a command declares is read by that command (`p6_declared_options_are_read.rs`). That test proves
that the name is read and not that it has an effect.

| Command | Class | Tier | Evidence and gap |
|---|---|---|---|
| `new`, four architecture profiles | verified | headless | `c4_architecture_profiles.rs`, `p5_layer_rejections.rs` |
| `add` | verified | headless | unit tests in `sdk_modules.rs` |
| `dev` (hot reload) | partial | headless; simulator @10 Dec with timings | `hot_reload_tests.rs`. It runs a wasm copy of the app, not the native code |
| `dev --once`, `run`, `deploy`, `devices`, `phonycode` | partial | headless | `phonycode_tests.rs`. Needs a device to go further |
| `device` | partial | code-read | No test names it |
| `go` | partial | headless | Phone preview needs the Scion Go app |
| `check` | verified | headless | `p0_receipt.rs`, `p0_release_provenance.rs` |
| `verify` | **defective** | headless | One screen per app; no dark at 1.0; mock text measurer; widths inside sideways scrollers are skipped and reported (`verify.rs:703`) |
| `identity` | partial | headless | 2 unit tests |
| `doctor` | verified | headless | `store_audit_tests.rs` |
| `diagnose`, `knowledge`, `compose`, `handoff`, `api`, `docs`, `skills` | verified | headless | `intelligence_tests.rs`, `learning_loop_tests.rs`, `api_tests.rs`, `skills_tests.rs`, unit tests |
| `mcp` | partial | headless | 25 tools. **UI tools drive the reference app, not the user's** (`mcp.rs:84`, `main.rs:971`). `scion_layer` has no test |
| `devtools`, `bench` | partial | emulator @28 Dec | The two cannot be separated: telemetry needs the feature |
| `web`, `ui`, `open`, `sdk`, `plugin`, `ota`, `ai init` | partial | headless | `ai init` writes placeholder digests for archives nobody has published |
| `cache`, `storage`, `clean`, `gc`, `build-lock` | verified | headless | `storage_tests.rs`, `build_lock_tests.rs` |
| `ship`: signed APK, AAB | partial | emulator @25 Dec, debug key | `SIGNING_READINESS.md`. Reproducible on one machine |
| `ship`: IPA | partial | host `codesign --verify` only | Never signed with a real Apple certificate |
| `ship --upload`, TestFlight, Play | **not executed** | — | No credentials. Class: missing evidence, not missing code |
| `ship` preflight checks the right app | verified | headless | `ship_verifies_the_app_tests.rs` (`f97f23a`). `AGENTS.md` still describes the older behaviour, dated |

## 10. Architecture, contract, DevTools

| Capability | Class | Tier | Evidence and gap |
|---|---|---|---|
| SCION026 domain purity | verified | headless | `c4_layer_rules.rs`, `p0_hidden_dependencies.rs` |
| SCION027 layer direction | verified | headless | All 18 forbidden pairs planted. Each lab's screens, store and storage are one crate, so it cannot see inside them |
| SCION028 a check that could not read is an error | verified | headless | `p0_receipt.rs` |
| Typed component contract | verified | headless | 17 rows, exhaustive `match`, compile-time checks |
| DevTools gate | partial | headless | `any(debug_assertions, feature = "devtools")`, `devtools/mod.rs:21`. `scion check --strict` scans iOS binaries; `scion ship` also scans the APK and AAB. A plain `cargo build` is scanned by nobody |

## 11. What I could not classify

- **Whether the 60-odd `UiContext` and `Runtime` methods outside the widget rows work.** P6 left them open.
  I found nothing new there, and I did not walk all of them.
- **`scion-ui` builders.** B2's differential test covers `scion-core` only.
- **iOS SDK modules in depth.** I read the headers and grepped the bodies.
- **The web host per kind.** I relied on the component rows.
