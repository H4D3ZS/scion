# Framework boundary audit

Read-only audit of commit `6bed49e` on `feat/scion-stability-04`. Nothing was built or run, so every claim is about
source and manifests, not about compiled binaries. Paths are relative to the repository root.

**Result.** The normal dependency graph is acyclic, and no finance, travel or healthcare logic was found in a
framework crate. Two items are defective: `.with_native_view` does nothing on Android although it is documented there,
and the generated dependency map in `ARCHITECTURE.md` omits every renamed dependency. The other gaps are partial:
`scion-ui` reaches past the SDK into the platform adapters, `unsafe` also lives in `scion-ai`, which the stated rule
does not list, and the prelude exports capability traits that have no device implementation.

## Crate dependency edges

32 workspace members: 19 in `crates/`, 11 in `examples/`, 2 in `apps/`. The facade in `crates/scion` is the package
`scion-framework`, imported as `scion`. There are 90 distinct normal edges, or 105 counting dev-dependencies.

Source: `cargo metadata --no-deps --format-version 1 --offline`, compared with the root `Cargo.toml:3-36`.
A label in parentheses is the target or kind the edge is limited to.

```text
# crates/
scion-agent-cockpit -> scion-agent-protocol, scion-framework, scion-layout (dev), scion-platform
scion-agent-protocol -> scion-net
scion-ai -> scion-core
scion-android -> scion-core, scion-layout, scion-net (Android), scion-ota (Android, optional), scion-platform (Android), scion-ui (dev)
scion-cli -> scion-codesign, scion-core, scion-ios-deploy, scion-layout, scion-ota, scion-plugin, scion-ui, scion-wasm-abi, scion-web
scion-codesign -> (no workspace dependency)
scion-core -> (no workspace dependency)
scion-framework -> scion-core, scion-layout, scion-net (optional), scion-platform, scion-ui (optional)
scion-ios -> scion-core, scion-layout, scion-net (iOS), scion-ota (iOS, optional), scion-platform (iOS)
scion-ios-deploy -> scion-codesign
scion-layout -> scion-core
scion-net -> scion-core (dev)
scion-ota -> hot-fixture (dev), scion-core, scion-layout, scion-net, scion-wasm-abi
scion-platform -> scion-core
scion-plugin -> scion-core, scion-platform
scion-router -> scion-core
scion-ui -> scion-android (Android), scion-core, scion-ios (iOS), scion-layout, scion-ota (optional), scion-platform, scion-router
scion-wasm-abi -> scion-core, scion-layout, scion-net (wasm32, optional)
scion-web -> scion-core, scion-layout, scion-wasm-abi

# examples/ and apps/
hello-lippie -> scion-ui
hello-lippie-wasm -> hello-lippie, scion-core, scion-wasm-abi
hot-fixture -> scion-core, scion-net (optional), scion-router, scion-wasm-abi
motion-acceptance -> scion-core, scion-layout (dev), scion-ui, scion-wasm-abi
motion-lab-wasm -> scion-core, scion-ui, scion-wasm-abi
native-input -> scion-android (Android), scion-core, scion-ios (iOS), scion-layout (dev), scion-ui, scion-wasm-abi
scion-commerce-wasm -> scion-framework, scion-layout (dev), scion-wasm-abi
scion-finance -> scion-framework, scion-layout (dev), scion-ui (dev)
scion-gallery -> scion-android (Android), scion-framework (dev), scion-ios (iOS), scion-layout (dev), scion-ui
scion-gallery-wasm -> scion-core, scion-gallery, scion-wasm-abi
scion-go -> scion-agent-cockpit, scion-agent-protocol, scion-framework, scion-layout (dev), scion-platform, scion-wasm-abi
scion-remote -> scion-agent-cockpit, scion-agent-protocol, scion-framework, scion-layout (dev), scion-platform
scion-travel -> scion-framework, scion-layout (dev), scion-ui (dev)
```

**Cycles** (depth-first search over those edges): none among normal edges. Including dev edges there is one,
`scion-ui -> scion-android -> scion-ui`.

`cargo tree -i jni` and `cargo tree -i objc2-ui-kit` for the mobile targets failed offline because some crates are not
in the local cache. External adapter dependencies were therefore read from the manifests only.

## Layer violations

The brief lists the platform adapters as the innermost layer. In the code they sit beside the SDK and implement its
traits, so `scion-ios` and `scion-android` depend on `scion-core`, `scion-layout` and `scion-platform`. That is
dependency inversion, and it is not counted as a violation.

| # | Edge or call | Where | Assessment | Class |
|---|---|---|---|---|
| V1 | `scion-ui` -> `scion-ios`, `scion-android` | `crates/scion-ui/Cargo.toml:55-59` | Skips the SDK layer. `run_app` needs it as the composition root; V2 and V3 do not | PARTIALLY-IMPLEMENTED |
| V2 | `router_host` calls each adapter's `hook_bus` for deep links | `crates/scion-ui/src/router_host.rs:827-857` | `cfg(target_os)` in place of an abstraction | PARTIALLY-IMPLEMENTED |
| V3 | `brownfield::register_screen` calls each adapter | `crates/scion-ui/src/brownfield.rs:67-71` | Same pattern | PARTIALLY-IMPLEMENTED |
| V4 | `scion-android` -> `scion-ui` (dev) | `crates/scion-android/Cargo.toml:60-64` | Upward and cyclic, but tests only. The manifest explains it, and Cargo strips it on publish | COMPLIANT |
| V5 | `scion-ota` -> `examples/hot-fixture` (dev) | `crates/scion-ota/Cargo.toml:32` | A framework crate's tests need an example. No runtime effect | COMPLIANT |
| V6 | `scion-agent-cockpit` -> `scion-framework` | `crates/scion-agent-cockpit/Cargo.toml:10` | An application-layer crate kept in `crates/`. Only the two apps depend on it (2.3) | PARTIALLY-IMPLEMENTED |
| V7 | `scion-cli` -> `scion-ui`, `scion-web` | `crates/scion-cli/Cargo.toml` | Host tool above every layer; no crate depends on it | COMPLIANT |
| V8 | `scion-gallery`, `native-input` -> both adapters | `examples/scion-gallery/src/lib.rs:495-538`, `examples/native-input/src/native_view.rs:17-53` | The documented way to register a custom native view, in safe code | COMPLIANT |

## 1. Dependency graph

**1.1 Runtime layering is acyclic. COMPLIANT.** `scion-core` has no workspace dependency. `scion-layout`,
`scion-router`, `scion-platform` and `scion-ai` depend only on `scion-core`. Only `scion-ui` and the two examples in V8
depend on a mobile adapter, and only `scion-cli` depends on `scion-web`.

**1.2 The published dependency map is wrong. DEFECTIVE.** The map in `ARCHITECTURE.md` is generated by
`scion docs --write`. The parser takes the manifest key as the crate name (`crates/scion-cli/src/project_docs.rs:197-210`),
but `scion` is the key for `scion-framework` and `apple-codesign` is the key for `scion-codesign` (root `Cargo.toml`,
`[workspace.dependencies]`). Those edges disappear:

- `scion-finance` (`ARCHITECTURE.md:56`), `scion-travel` (`:91`) and `scion-ios-deploy` (`:77`) appear to depend on nothing.
- `scion-agent-cockpit -> scion-framework` and `scion-cli -> scion-codesign` are missing.

The map therefore hides the upward edge V6.

## 2. Application logic in framework crates

Method: a case-insensitive scan of `crates/*/src/**/*.rs` for all the requested terms, with each match tagged as code,
string, comment or test. It returned 673 matches; all are in the [appendix](#appendix-every-vocabulary-match).
**Itinerary, traveller, journey, portfolio, IBAN, patient and prescription have no matches.**

| Judgement | Matches |
|---|---|
| Generic concept: frame, byte, token and storage budgets, Git checkouts, `CATransaction`, SQLite transactions, route or animation destinations | 555 |
| Documentation example | 40 |
| Domain-named presentation API | 26 |
| False match on `CheckOutcome` | 26 |
| Test fixture | 23 |
| SF Symbol names | 3 |

**2.1 `scion-ui` ships domain-named UI kits. PARTIALLY-IMPLEMENTED.** `scion_ui::blocks` calls itself "domain block
kits" (`crates/scion-ui/src/blocks/mod.rs:1-9`). It includes `booking_slot_picker` (`blocks/commerce.rs:856`),
`sticky_checkout_bar` (`:789`), `price_breakdown_card` (`:520`) and `LedgerItem` / `activity_ledger_row`
(`blocks/dashboard.rs:205,222`).

- They are mostly presentation. Amounts arrive as formatted strings, and no tax, balance, availability or booking rule
  was found in them.
- A little domain knowledge does leak. `percent_off` parses two price strings and computes a discount
  (`crates/scion-ui/src/rich.rs:212-219`). It keeps only digits and `.`, so with decimal commas `1.299,00` reads as
  1.299 and `999,00` as 99900, and the badge disappears.
- `"Order summary"` and `"{}% verified"` are fixed English text (`blocks/commerce.rs:531,731`).
- The kits are not really optional. `scion` has `commerce`, `social`, `chat` and `dashboard` features
  (`crates/scion/Cargo.toml:37-40`), but they only gate module aliases (`crates/scion/src/lib.rs:167-178`). The
  `scion-ui` prelude exports the kits unconditionally (`crates/scion-ui/src/lib.rs:91-110`), and `scion-ui` has no such feature.

**2.2 No reference-app business logic was found in a framework crate. COMPLIANT.** The remaining domain words are in
examples, fixtures and tooling. `scion-cli` embeds the `hello-lippie` counter as its own reference app
(`crates/scion-cli/src/reference_app.rs:1-6`), which is deliberate. One `scion-cli` unit test reads a file from the
Finance Lab (`crates/scion-cli/src/compose.rs:1985-1990`), so that test fails if the example moves. Its comment says
`scion-cli` "does not depend on the framework" (`:1981-1983`), which is out of date: it depends on `scion-ui`.

**2.3 A product lives among the framework crates. PARTIALLY-IMPLEMENTED.** `scion-agent-cockpit` is a complete UI for
coding agents, with hosts, threads, approvals and diffs (`crates/scion-agent-cockpit/src/lib.rs:1-37`).
`scion-agent-protocol` is a client for T3 Code and Paseo servers (`crates/scion-agent-protocol/src/lib.rs:1-8`). Both
have `publish = false`, and no framework crate depends on them, so the problem is location rather than coupling.

## 3. `unsafe` isolation

"Mentions" is the raw `grep -rn "unsafe"` line count. The other columns count real tokens after comments and strings
are removed. "Attributes" are forms such as `#[unsafe(no_mangle)]`.

| Crate | Mentions | Blocks | `impl` | Attributes | `extern` / `fn` | Crate-level lint |
|---|---:|---:|---:|---:|---:|---|
| `scion-ios` | 551 | 295 | 62 | 165 | 28 | none |
| `scion-android` | 60 | 6 | 0 | 48 | 5 | none |
| `scion-wasm-abi` | 34 | 5 | 0 | 24 | 1 | `forbid`, except in wasm guest builds (`src/lib.rs:14`) |
| `scion-ai` | 15 | 9 | 2 | 0 | 2 | `forbid`, unless a native backend is on (`src/lib.rs:11-17`) |
| `scion-ui` | 5 | 0 | 0 | 2 | 0 | `forbid` (`src/lib.rs:6`) |
| `scion-cli` | 75 | 0 | 0 | 0 | 0 | `forbid` (`src/lib.rs:6`, `src/main.rs:3`) |
| `scion-codesign` | 0 | 0 | 0 | 0 | 0 | **none** |
| `scion-net` | 0 | 0 | 0 | 0 | 0 | **none** |
| `scion` | 1 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-core` | 2 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-layout` | 1 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-platform` | 2 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-plugin` | 3 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-router` | 1 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-ota` | 1 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-web` | 1 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-ios-deploy` | 2 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-agent-cockpit` | 1 | 0 | 0 | 0 | 0 | `forbid` |
| `scion-agent-protocol` | 2 | 0 | 0 | 0 | 0 | `forbid` |

**3.1 The claim "`unsafe` lives only in `scion-ios`, `scion-android`, `scion-cli` and an ABI crate" is not exact.
PARTIALLY-IMPLEMENTED.**

- **Violation: `scion-ai`.** It has C bindings in `src/ffi/llama.rs` and `src/ffi/apple_fm.rs`. They are confined to
  one documented module (`src/ffi/mod.rs:1-7`), but the rule does not name this crate. `apple-foundation-models` is a
  default feature, so an ordinary iOS build of this crate compiles `unsafe` code.
- **Over-permissive entry: `scion-cli`.** It has no `unsafe` code and forbids it. All 75 mentions are text.
- **Macro output: `scion-ui`.** Its two attributes are inside `android_entry!`
  (`crates/scion-ui/src/lib.rs:192-219`). They expand in the app crate with `#[allow(unsafe_code)]`, so an app library
  that uses the macro must use `deny` rather than `forbid`. No app writes `unsafe` itself.

**3.2 Application code is safe Rust. COMPLIANT.** `grep -rnE '\bunsafe\b' examples apps --include='*.rs'` finds only
`unsafe_code` lint lines.

**3.3 `SAFETY` comments are nearly complete on blocks, not on `unsafe impl`. PARTIALLY-IMPLEMENTED.** The scan
accepted a comment on the same statement, directly above it, or on the first line inside the block. The misses were
then read by hand.

| Crate | Blocks with `SAFETY` | `unsafe impl` with `SAFETY` |
|---|---|---|
| `scion-ios` | 292 / 295 (99%) | 6 / 62 |
| `scion-android` | 6 / 6 | none |
| `scion-wasm-abi` | 5 / 5 | none |
| `scion-ai` | 9 / 9 | 2 / 2 (one shared comment) |

- The three blocks without one are `crates/scion-ios/src/platform_bridges.rs:141`, `src/sdk/photos.rs:110` and
  `src/sdk/system_ui.rs:44`.
- The 56 uncommented `impl`s are Objective-C protocol conformances such as `NSObjectProtocol`.
- No crate enables `clippy::undocumented_unsafe_blocks`, so nothing keeps this ratio from slipping.
- The comment on `LlamaEngine` says it is used from one thread at a time (`crates/scion-ai/src/ffi/llama.rs:88-91`).
  That supports `Send` but not `Sync`, which allows shared use from several threads through safe code. The risk is
  latent, because the decode loop does not exist yet (`:148-150`).

**3.4 Two crates do not lock in their safety. PARTIALLY-IMPLEMENTED.** `scion-net` and `scion-codesign` contain no
`unsafe` but declare neither `forbid` nor `deny`.

## 4. Platform adapters behind abstractions

**4.1 The SDK layer is a real abstraction. COMPLIANT.** Traits and a process-wide registry live in `scion-platform`,
and each adapter installs its implementation at boot (`crates/scion-platform/src/sdk/mod.rs:1-8`).

| Capability | Contract | iOS | Android |
|---|---|---|---|
| Secure storage | `SecureStorage` (`scion-platform/src/lib.rs:98`), `secure::open` (`secure.rs:40`) | `scion-ios/src/secure_storage.rs:49,69` | `scion-android/src/secure_storage.rs:24,41` |
| Clipboard | `ClipboardProvider` (`sdk/clipboard.rs:8`) | `sdk/clipboard.rs:10` | `sdk/mod.rs:563` |
| Haptics | `HapticProvider` (`sdk/haptics.rs:40`) | `sdk/haptics.rs:16` | `sdk/mod.rs:291` |
| Lifecycle | `LifecycleEvent` enum (`scion-core/src/lifecycle.rs:12`), delivered to `Runtime::dispatch_lifecycle` (`runtime.rs:312`) | `app.rs:962,1207-1218` | `jni_bridge.rs:682,1458` |

Both adapters install the same 17 SDK providers (`crates/scion-ios/src/sdk/mod.rs:47-79`,
`crates/scion-android/src/sdk/mod.rs:172-218`). A release build without a secure-storage backend returns an error
instead of falling back silently (`crates/scion-platform/src/secure.rs:47-55`).

**4.2 Older duplicate traits have no device implementation. PARTIALLY-IMPLEMENTED.** `scion-platform/src/lib.rs` also
defines `Clipboard`, `Haptics`, `WebAuth`, `Location`, `CameraCapture`, `Biometrics`, `PushToken`, `DeepLinks`,
`QrScanner`, `PhotoPicker` and `ShareSheet`. A search for `impl <trait> for` finds debug mocks for most of them, and
nothing at all for `Clipboard` and `Haptics`. The docs say so honestly (`:3-8`, `:152-169`), but the prelude exports
eight of them (`crates/scion-ui/src/lib.rs:165-169`), while the working APIs are under `scion::sdk`.

**4.3 `scion-ui` uses `cfg(target_os)` as an abstraction in two places. PARTIALLY-IMPLEMENTED.** These are V2 and V3.
Each adapter has its own `hook_bus` with different event names: `OPEN_URL` on iOS and `NEW_INTENT` on Android. A shared
"URL opened" hook in `scion-platform` would remove the first; a registration trait would remove the second.

| Other `cfg` use | Where | Judgement |
|---|---|---|
| `run_app` and `android_entry!` | `scion-ui/src/lib.rs:195-239` | Composition root; appropriate |
| `TransitionStyle::Auto` picks iOS or Material motion | `scion-ui/src/router_host.rs:70-81` | Presentation policy; could be a runtime value |
| iOS data directory | `scion-platform/src/storage.rs:71` | One platform fact in the shared crate; Android uses an environment variable |
| `target_arch = "wasm32"` | `scion-net/src/host.rs`, `scion-core/src/devtools/frame.rs:194-214` | Capability difference; appropriate |
| Host OS checks | `scion-cli`, `scion-ios-deploy`, `scion-codesign` | Developer tooling; not app code |

**4.4 `.with_native_view` is silently ignored on Android. DEFECTIVE.** The core documents that the hook receives
`&mut JObject` on Android (`crates/scion-core/src/runtime.rs:4133-4144`). Only the iOS mounter calls
`invoke_native_view_hooks` (`crates/scion-ios/src/mounter.rs:1458-1461`). A search of `crates/` finds no call in
`scion-android`, so the callback never runs and nothing reports it. `register_platform_view` is the working Android route.

**4.5 Voice dictation has no Android backend. PARTIALLY-IMPLEMENTED.** Only iOS installs one
(`crates/scion-ios/src/platform_bridges.rs:48`). Android documents the gap
(`crates/scion-android/src/platform_bridges.rs:3`), and callers get an unavailable stub
(`crates/scion-platform/src/speech.rs:70-76`).

**4.6 The web adapter has no SDK backends. PARTIALLY-IMPLEMENTED.** `scion-web` does not depend on `scion-platform` and
installs no provider. In a release build, `clipboard::set_string` without a provider does nothing and reports nothing
(`crates/scion-platform/src/sdk/clipboard.rs:49-58`), unlike secure storage, which returns an error.

## 5. Public API surface

**Intended for apps:** `scion` (one dependency, one import) and `scion-ui`. `scion-net` and `scion-platform` are
reached through `scion`. **Internal:** the three adapters, `scion-wasm-abi`, `scion-ota` and the tooling crates.

**5.1 No raw `objc2` or `jni` type is exported by the prelude. COMPLIANT.** Outside the adapters, the only `objc2` and
`jni` matches in `crates/*/src` are text or comments. `with_native_view` passes `&mut dyn Any`. Adapter functions such
as `register_platform_view` do expose native types, but they need a direct adapter dependency or the `#[doc(hidden)]`
Android re-export (`crates/scion-ui/src/lib.rs:26-28`).

**5.2 The prelude exports framework internals. PARTIALLY-IMPLEMENTED.** `pub use scion_core::*`
(`crates/scion-ui/src/lib.rs:157`) brings in everything public in the core. That includes:

- wire and FFI helpers: `MutationOp`, `WIRE_VERSION`, `node_id_from_i32_pair` (`crates/scion-core/src/lib.rs:76-85`);
- engine types: `UiNode`, `MotionEngine`, `MotionBatch`, `MotionHost` (`:86-106`);
- the public modules `ingress`, `motion_wire`, `devtools` and, in debug builds, `hot` (`:13-32`).

None of these is `unsafe`, but an app can come to depend on them, which makes the core harder to change. An explicit
list, like the one used for `scion_ui` items, would fix it.

**5.3 `scion` re-exports three whole crates. PARTIALLY-IMPLEMENTED.** `scion_core`, `scion_layout` and `scion_platform`
are public at the facade root (`crates/scion/src/lib.rs:43-45`). `scion_layout` in turn re-exports `taffy` types
(`crates/scion-layout/src/lib.rs:37`), so a `taffy` upgrade can change Scion's public API.

## 6. Compose, Scion Intelligence and RSI

| Name | Implementation | Depends on | In an app binary? |
|---|---|---|---|
| Compose v1 | `crates/scion-cli/src/compose.rs` | `serde`, `Workspace`, `semantic` | No |
| Semantic Compose (v2) | `crates/scion-cli/src/semantic.rs` and `semantic/` | `compose` | No |
| Scion Intelligence | `diagnose.rs`, `knowledge.rs`, `incidents.rs`, `task_context.rs`; MCP surface in `intelligence.rs` | Each other; `task_context` also uses `scion-plugin` | No |
| RSI | No module has this name. The controlled loop is `proposal.rs` with `knowledge.rs`, `receipts.rs` and `incidents.rs` | Same crate | No |

`motion_compose.rs`, `composer.rs` and the cockpit's composer are unrelated uses of the word.

**6.1 All three respect the boundaries. COMPLIANT.** They exist only in `scion-cli`, which forbids `unsafe` and which no
crate depends on. Compose writes ordinary Rust source that the app then owns (`compose.rs:1-10`, `semantic.rs:1-6`).
Its output is a developer-time scaffold, not a runtime language.

**6.2 RSI is human-gated by design. COMPLIANT.** `proposal.rs` rejects a change that touches the files that judge it,
and it never merges (`:1-11`, `:39-51`). Its header says it is not a sandbox: the proposed code runs with the user's
rights. "RSI" appears only in reports, for example `docs/AGENTIC_05_3_REPORT.md:98-108`.

**6.3 The modules are coupled in both directions. PARTIALLY-IMPLEMENTED.** `compose` calls `semantic`
(`compose.rs:1124`), and `semantic` imports `compose` (`semantic.rs:23`). `knowledge`, `diagnose` and `incidents` also
form a loop (`knowledge.rs:28-29`, `diagnose.rs:25-26`, `incidents.rs:16-18`). This is legal inside one crate, but
neither group can be split out as it stands.

**6.4 `scion-ai` is a separate, unfinished runtime. PARTIALLY-IMPLEMENTED.** It is the in-app model client, not Scion
Intelligence. No workspace crate depends on it. The Apple and `llama.cpp` engines both return "pending" errors
(`crates/scion-ai/src/ffi/apple_fm.rs:69-73`, `ffi/llama.rs:148-150`).

## 7. Debug surfaces in release builds

The code gates on `any(debug_assertions, feature = "devtools")`, which is wider than the repository rule of
`debug_assertions` alone.

| Surface | Gate | Class |
|---|---|---|
| DevTools and hot-reload socket (`scion-core/src/devtools/server.rs:192`) | `any(debug_assertions, feature = "devtools")` (`devtools/mod.rs:21-28`) | PARTIALLY-IMPLEMENTED |
| Hot-reload state (`scion_core::hot`) | Same (`scion-core/src/lib.rs:19-20`) | PARTIALLY-IMPLEMENTED |
| Hot-reload host code | `cfg(scion_hot)`, set by `scion-ios/build.rs` and `scion-android/build.rs`; also needs `hot-reload` | COMPLIANT |
| `ota` / `hot-reload` interpreter in release | `compile_error!` in `scion-ui/src/lib.rs:12-15`, `scion-ios/src/lib.rs:14-17`, `scion-android/src/lib.rs:13-16` | COMPLIANT |
| Store snapshots and history | `debug_assertions` (`scion-core/src/runtime.rs:661-669`) | COMPLIANT |
| Guest hot exports | `any(debug_assertions, feature = "devtools")` (`scion-wasm-abi/src/guest.rs:691-728`) | PARTIALLY-IMPLEMENTED |
| Browser agent bridge | Left out unless requested or a debug CLI makes a non-release bundle (`scion-cli/src/web.rs:117-118`) | COMPLIANT |
| `scion mcp` server | Ungated, but only in the developer CLI (`scion-cli/src/mcp.rs:174-182`) | COMPLIANT |

**7.1 `devtools` can put the debug socket in a release build. PARTIALLY-IMPLEMENTED.** The feature is off by default
and is used to profile optimized builds. Unlike `ota`, it has no `compile_error!` in release. Three things limit the risk:

- the server listens on loopback unless both an address and a token of at least 16 characters are set (`server.rs:101-116`);
- the release audit rejects any binary that contains the server (`crates/scion-ios-deploy/src/signing.rs:44-51,97-99`);
- that audit covers iOS and Android packages (`crates/scion-cli/src/release.rs:23`).

A release built with plain `cargo build` and never passed through Scion's checks has no such protection.

**7.2 No ungated listening socket was found in an app-linked crate. COMPLIANT.** A search for `TcpListener`,
`UdpSocket` and `UnixListener`, leaving out the developer tooling crates, finds only `devtools/server.rs`.

**7.3 A small inert trace remains. COMPLIANT.** The Android export `nativeDevtoolsEnabled` is always compiled and
returns `false` in a plain release (`jni_bridge.rs:1898-1907`). The guest export `scion_store_summary` returns a count
and empty lists (`guest.rs:459-471`). The `motion-acceptance` test feature is not tied to
`debug_assertions` either, but it is off by default and adds no socket.

**7.4 Actual release binaries. UNVERIFIED.** The test that builds a release and looks for these markers is
`crates/scion-cli/tests/hot_release_audit.rs`. It is `#[ignore]`d because it is slow, and it was not run here.

## 8. Mixed responsibilities

Judged by content, not size. All five are **PARTIALLY-IMPLEMENTED**: they work, but the boundaries inside them are weak.

| Module | Distinct responsibilities | Evidence |
|---|---|---|
| `scion-core/src/runtime.rs` | Node arena and mutation flush; signals and stores; persistence; focus; image loading; timers and async tasks; accessibility queries; hot-reload restore; the entire public builder API | `Runtime` at `:108`; `persist_store` `:338`; `focus` `:422`; `request_image` `:469`; `hot_restore` `:717`; `spawn_local` `:961`; `flush_mutations` `:1444`; `node_semantics` `:1625`; `UiContext` `:2544`; `NodeBuilder` `:3186` |
| `scion-layout/src/motion.rs` | A motion command queue and vocabulary inside the layout crate, next to a second motion system in `scion-core/src/motion.rs` | Its header says it is there because every mounter already depends on `scion-layout` (`:11-12`). The core header describes the split (`scion-core/src/motion.rs:3-8`) |
| `scion-cli` | App toolchain; release signing and upload; machine-wide disk and build-lock management; Compose; diagnosis and knowledge; MCP server | Module list, `crates/scion-cli/src/lib.rs:9-79` |
| `scion-cli/src/ship.rs` | ELF alignment checks; privacy manifests; Xcode project generation; App Store credentials; cloud VM builds; iOS signing; Android keystores; its own Base64 and PEM decoding | `:61`, `:171`, `:1239`, `:1288`, `:1429`, `:1463`, `:2552`, `:2663-2703` |
| `scion-android/src/sdk/mod.rs` | All 17 SDK providers with their callback slots, JNI helpers and result dispatch in one file | Providers from `:291` to `:1443`. The iOS adapter has one file per capability in `scion-ios/src/sdk/` |

`scion-core` also carries non-UI services: the DevTools server, image cache, query cache and crash firewall. `scion-ui`
exposes its benchmark scenarios as public API (`crates/scion-ui/src/bench.rs:1-15`).

## Suggested order of work

1. Call the native-view hooks on Android, or correct the documentation and report the unsupported call (4.4).
2. Resolve renamed dependencies in the `ARCHITECTURE.md` generator (1.2).
3. Move deep-link and screen registration behind `scion-platform` (4.3).
4. Replace `pub use scion_core::*` with an explicit list, and remove the unimplemented traits from the prelude (5.2, 4.2).
5. Update the `unsafe` rule to name `scion-ai` and `scion-wasm-abi`, add `forbid` to `scion-net` and `scion-codesign`,
   and enable `clippy::undocumented_unsafe_blocks` (3.1, 3.3, 3.4).
6. Decide whether a release build with `devtools` should fail to compile without an explicit profiling opt-in (7.1).

## Appendix: every vocabulary match

Counts are matches; a line with two matches is listed once. Classes were assigned by file and term, then checked against
the matched text.

### A. Domain-named presentation API in the framework (see finding 2.1): 26 matches

| File (under `crates/`) | Term | Lines |
|---|---|---|
| `scion-ui/src/blocks/commerce.rs` | checkout | 2, 787, 789, 795, 811, 813 |
| `scion-ui/src/blocks/commerce.rs` | booking | 3, 854, 856 |
| `scion-ui/src/blocks/dashboard.rs` | ledger | 2, 203, 205, 222, 224, 262 |
| `scion-ui/src/blocks/dashboard.rs` | transaction | 220 |
| `scion-ui/src/blocks/mod.rs` | checkout | 6 |
| `scion-ui/src/blocks/mod.rs` | booking | 6 |
| `scion-ui/src/blocks/mod.rs` | ledger | 8 |
| `scion-ui/src/lib.rs` | booking | 98 |
| `scion-ui/src/lib.rs` | checkout | 100 |
| `scion-ui/src/lib.rs` | ledger | 103 |
| `scion/src/lib.rs` | checkout | 170 |
| `scion/src/lib.rs` | ledger | 176 |

### B. Generic framework or tooling concept: 555 matches

| File (under `crates/`) | Term | Lines |
|---|---|---|
| `scion-agent-protocol/src/lib.rs` | checkout | 362 |
| `scion-ai/src/hybrid.rs` | budget | 8, 16, 41 |
| `scion-ai/src/mock.rs` | budget | 44, 87, 89 |
| `scion-ai/src/types.rs` | budget | 72, 83, 87, 88, 89, 98 |
| `scion-android/src/jni_bridge.rs` | budget | 1942, 1950, 1957, 2018, 2019 |
| `scion-android/src/jni_bridge/probe.rs` | budget | 24, 155 |
| `scion-cli/src/android_package.rs` | checkout | 24 |
| `scion-cli/src/api.rs` | checkout | 292 |
| `scion-cli/src/api_index.rs` | checkout | 32, 145, 147, 151 |
| `scion-cli/src/bench.rs` | budget | 1, 58, 59, 77, 82, 99, 101, 103, 143, 197, 444, 447, 483, 519, 527 |
| `scion-cli/src/build_cache.rs` | budget | 219 |
| `scion-cli/src/build_lock.rs` | checkout | 339, 389, 391, 392, 398, 399, 403, 405, 414, 432, 1440, 1449, 1450, 1456 |
| `scion-cli/src/cache.rs` | checkout | 401, 434, 435, 447, 553, 554, 1240 |
| `scion-cli/src/check.rs` | checkout | 101 |
| `scion-cli/src/devtools.rs` | budget | 127 |
| `scion-cli/src/diagnose.rs` | checkout | 1671, 1778 |
| `scion-cli/src/docs.rs` | budget | 39, 63, 90, 290, 306, 559, 560, 749, 751, 752, 780, 817, 827 |
| `scion-cli/src/docs.rs` | transaction | 622 |
| `scion-cli/src/doctor.rs` | budget | 142, 144, 149 |
| `scion-cli/src/hot_dev.rs` | checkout | 282 |
| `scion-cli/src/knowledge.rs` | checkout | 4, 1126 |
| `scion-cli/src/main.rs` | checkout | 27, 320, 323, 325, 333, 546, 986, 988 |
| `scion-cli/src/main.rs` | budget | 182, 231, 260 |
| `scion-cli/src/mcp.rs` | checkout | 17, 801, 1266 |
| `scion-cli/src/plugin.rs` | checkout | 1408 |
| `scion-cli/src/project_docs.rs` | checkout | 89 |
| `scion-cli/src/proposal.rs` | checkout | 220, 422 |
| `scion-cli/src/receipts.rs` | checkout | 284 |
| `scion-cli/src/release.rs` | destination | 971, 1028 |
| `scion-cli/src/scaffold.rs` | checkout | 25, 37, 43, 44, 46, 49, 50, 53, 55, 59, 84, 475, 476 |
| `scion-cli/src/scaffold.rs` | budget | 139 |
| `scion-cli/src/scaffold.rs` | destination | 219 |
| `scion-cli/src/skills.rs` | budget | 178 |
| `scion-cli/src/storage.rs` | budget | 1, 52, 103, 105, 115, 148, 149, 165, 223, 224, 229, 257, 969, 970, 974, 975, 976, 978, 983, 986, 988, 991, 992, 993, 997, 1024, 1076, 1080, 1081, 1082, 1108, 1109, 1249, 1250, 1255, 1444, 1446, 1454, 1512, 1514, 1521, 1526, 1531, 1536, 1543, 1546, 1552, 1553, 1554, 1555, 1556, 1806, 1807, 1813, 1814 |
| `scion-cli/src/storage.rs` | checkout | 500, 550, 557, 624, 634 |
| `scion-cli/src/storage/guard.rs` | budget | 14, 172, 173 |
| `scion-cli/src/storage/reclaim.rs` | budget | 20, 164, 702 |
| `scion-cli/src/storage/reclaim.rs` | checkout | 144, 149, 231, 239, 339, 387, 394, 472, 511, 543, 563, 745, 808, 915, 1103, 1104, 1126 |
| `scion-cli/src/supply_chain.rs` | destination | 116 |
| `scion-cli/src/symbols.rs` | checkout | 45 |
| `scion-cli/src/task_context.rs` | budget | 27, 34, 35, 37, 43, 44, 350, 359, 379, 380, 408, 980, 1363, 1364, 1386, 1388, 1403, 1487, 1675, 1676, 1711, 1716, 1736, 1739 |
| `scion-cli/src/task_context/tests.rs` | budget | 1, 25, 26, 46, 47, 48, 49, 98, 108, 109, 111, 120, 192, 208, 258, 271, 272, 282, 286, 318 |
| `scion-cli/src/verify.rs` | budget | 10, 191, 192, 195, 201, 202, 226, 677, 721, 722, 767, 770 |
| `scion-cli/src/verify.rs` | checkout | 575, 576, 1772, 1774, 1781, 1826, 1831, 1861 |
| `scion-codesign/src/bundle_signing.rs` | destination | 31, 160, 162, 401, 408, 457 |
| `scion-codesign/src/code_requirement.rs` | destination | 797, 1220, 1315 |
| `scion-codesign/src/code_resources.rs` | destination | 1103, 1380 |
| `scion-core/src/devtools/frame.rs` | budget | 297, 301, 306, 307 |
| `scion-core/src/devtools/json.rs` | budget | 33, 38, 53, 59, 136 |
| `scion-core/src/devtools/mod.rs` | budget | 9 |
| `scion-core/src/devtools/ring.rs` | budget | 21, 40, 168, 176, 220, 221, 225 |
| `scion-core/src/devtools/sample.rs` | budget | 10, 11, 38, 54, 68, 71 |
| `scion-core/src/devtools/stats.rs` | budget | 10, 12, 22, 23, 24, 186, 211, 213, 223, 227, 231 |
| `scion-core/src/display.rs` | budget | 7, 21, 75, 77, 84, 87, 89, 90, 177, 178, 188, 190, 192 |
| `scion-core/src/lib.rs` | budget | 62 |
| `scion-core/src/media.rs` | budget | 15, 68, 71, 78, 79, 81, 88, 89, 93, 95, 96, 131, 135, 157, 281, 283, 286, 287, 289, 302 |
| `scion-core/src/motion_probe.rs` | budget | 137 |
| `scion-core/src/perf.rs` | destination | 137, 141, 143, 145, 147, 149, 154, 158, 159, 163, 164, 165, 166, 167 |
| `scion-core/src/perf.rs` | budget | 184, 186 |
| `scion-core/src/runtime.rs` | budget | 1480, 1481, 1483 |
| `scion-ios-deploy/src/logs.rs` | budget | 28 |
| `scion-ios/src/app.rs` | transaction | 253 |
| `scion-ios/src/app/probe.rs` | budget | 30, 107 |
| `scion-ios/src/devtools.rs` | budget | 4, 6, 102, 238, 252, 289, 299, 300, 301, 318, 319, 320, 340, 354, 362 |
| `scion-ios/src/frame_probe.rs` | budget | 6, 28, 87, 144, 145, 146, 147, 150, 155, 176 |
| `scion-ios/src/images.rs` | budget | 8, 34, 35, 36, 37, 116, 145, 163 |
| `scion-ios/src/mounter.rs` | transaction | 31, 976, 989, 990, 1006 |
| `scion-ios/src/mounter.rs` | destination | 607 |
| `scion-ios/src/mounter/feedback.rs` | transaction | 25, 208, 209, 255, 278, 282, 285 |
| `scion-ios/src/mounter/hero.rs` | destination | 3, 21 |
| `scion-ios/src/mounter/hero.rs` | transaction | 14, 138, 140, 157 |
| `scion-ios/src/mounter/motion.rs` | transaction | 17, 314, 315, 362, 817, 824, 825, 863 |
| `scion-ios/src/mounter/shader.rs` | transaction | 435 |
| `scion-ios/src/mounter/surface.rs` | transaction | 11, 182, 183, 184, 191 |
| `scion-ios/src/sdk/media_library.rs` | transaction | 74, 116, 121 |
| `scion-layout/src/motion.rs` | destination | 529 |
| `scion-ota/src/lib.rs` | budget | 47 |
| `scion-ota/src/parity.rs` | budget | 21, 23, 50, 61, 65, 78, 80, 327, 331, 333, 334, 344, 346 |
| `scion-ota/src/runtime.rs` | budget | 152, 416, 419 |
| `scion-platform/src/sdk/sqlite.rs` | transaction | 131, 134, 135, 137, 139, 140, 155, 156, 157, 160, 161, 210, 214, 222 |
| `scion-router/src/lib.rs` | destination | 71, 539, 546, 573 |
| `scion-ui/src/adaptive.rs` | destination | 93 |
| `scion-ui/src/bench.rs` | budget | 622 |
| `scion-ui/src/hero.rs` | destination | 4, 5, 14, 87 |
| `scion-ui/src/kit/navigation_bar.rs` | destination | 3, 55 |
| `scion-wasm-abi/src/codec.rs` | budget | 100 |
| `scion-wasm-abi/src/guest/wasm_exports/probe.rs` | budget | 15, 132 |
| `scion-web/src/shell.rs` | budget | 411 |

### C. Documentation, doc-comment or guide example: 40 matches

| File (under `crates/`) | Term | Lines |
|---|---|---|
| `scion-cli/src/docs.rs` | cart | 214, 239, 649 |
| `scion-cli/src/docs.rs` | sku | 449, 649 |
| `scion-cli/src/docs.rs` | checkout | 637 |
| `scion-cli/src/templates.rs` | ledger | 21 |
| `scion-core/src/host.rs` | checkout | 15, 16 |
| `scion-core/src/host.rs` | cart | 19 |
| `scion-core/src/runtime.rs` | checkout | 3831, 3835 |
| `scion-router/src/lib.rs` | cart | 1402, 1435 |
| `scion-router/src/lib.rs` | sku | 1404, 1458 |
| `scion-ui/src/adaptive.rs` | ledger | 33 |
| `scion-ui/src/brownfield.rs` | checkout | 10, 12, 25, 39, 42 |
| `scion-ui/src/brownfield.rs` | cart | 30, 32, 34, 42, 43 |
| `scion-ui/src/controls.rs` | booking | 596 |
| `scion/src/cookbook.rs` | invoice | 209 |

### D. Test fixture: 23 matches

| File (under `crates/`) | Term | Lines |
|---|---|---|
| `scion-cli/src/app_icon.rs` | budget | 361 |
| `scion-cli/src/check.rs` | cart | 1677, 1704, 1709, 1740, 1745 |
| `scion-cli/src/proposal.rs` | cart | 643 |
| `scion-cli/src/sdk_modules.rs` | checkout | 700, 705 |
| `scion-core/src/devtools/frame.rs` | checkout | 395, 404, 411 |
| `scion-core/src/hot/mirror.rs` | cart | 550 |
| `scion-core/src/hot/mod.rs` | cart | 352 |
| `scion-router/src/lib.rs` | cart | 1498, 1507, 1515, 1526, 1539 |
| `scion-ui/src/validate.rs` | budget | 409, 411 |

### E. Platform data (SF Symbol names): 3 matches

| File (under `crates/`) | Term | Lines |
|---|---|---|
| `scion-core/src/symbol_names.rs` | cart | 157, 158, 159 |

### F. False match (`CheckOutcome`, a CLI gate result): 26 matches

| File (under `crates/`) | Term | Lines |
|---|---|---|
| `scion-cli/src/check.rs` | checkout | 66, 81, 316, 325, 331, 350, 363, 375, 393, 399, 411, 425, 434, 443, 462, 471, 525, 528, 533, 538, 1964, 1967 |
