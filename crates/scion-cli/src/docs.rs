//! `scion docs --llms` — Compact, machine-readable `llms.txt` API & widget reference
//! for AI coding agents (Codex, Claude Code, ACP clients).
//!
//! `scion docs --llms` emits the full reference; `--llms --index` emits the root `llms.txt`
//! topic index; `--llms --topic <name>` emits one topic-scoped reference formatted strictly as
//! `API` / `Rules` (mapped to `scion check`) / `Parity` (React Native & Flutter equivalents) /
//! `Migration`.

use scion_core::component::{Component, Hosts, View};
use scion_core::{EventKind, WidgetKind};

use crate::skills::guide_parts;

/// The topic-scoped agent references available via `scion docs --llms --topic <name>`.
pub const TOPICS: &[&str] = &[
    "layout",
    "testing",
    "motion",
    "state",
    "navigation",
    "data",
    "ai",
    "security",
    "ota",
    "shipping",
    "ui-craft",
    "ddd",
    "ship",
    "plugins",
];

/// Generates the root `llms.txt` index: the architecture invariants, the build/verify commands,
/// and the list of topic-scoped references an agent can drill into with `--topic <name>`.
pub fn generate_llms_index() -> String {
    let mut s = String::new();
    s.push_str(
        r#"# Project Scion — llms.txt (root index)

Project Scion builds 100% Safe Rust apps that drive authentic native OS views (UIKit / Android
Views) at runtime through one geometry authority (`scion-layout` / `taffy`). No Swift/Kotlin
transpilation, no DSL, no proc-macros in user code, no nested generic widget types.
Start a task with `scion docs --task "<the task>"` (MCP `scion_context`): the closest compiled recipe, signatures and platform limits, within `--budget <tokens>`.
Rules, recipes and an error-to-fix table: the `scion` skill (`scion skills install`, then `.claude/skills/scion/SKILL.md`; `scion docs --guide` prints all of it).
Look a name up before using it: `scion api search <words>`, `scion api show <name>`.

## App code rules
- Entry: `pub fn build_app(rt: &mut Runtime)` in `src/lib.rs` + `scion::android_entry!(build_app);`; `src/main.rs` calls `run_app(build_app)`.
- Build in `rt.build(|cx| ..)`; every builder takes and returns a concrete `NodeBuilder<'_>` (flat arena, no generic widget types).
- Standard widgets are native views (`UILabel`, `UIButton`, Android `TextView`, ...); never draw them on a pixel canvas. GPU only via `.shader(..)` / `cx.metal_surface()`.
- Layout is `taffy` flexbox/grid on the builder: `.gap`, `.padding`, `.flex_grow`, `.align_items`, `.justify_content`, `.width(Dimension::Percent(100.0))`; no fixed phone widths.
- State: `cx.use_state(v)` returns a `Copy` `Signal<T>`; `.get()` inside `reactive_text` / `.reactive(|patch| ..)` / `use_derived` / `use_effect` subscribes; `.set` / `.update` re-run only those closures. Business logic: `Bloc` + `cx.create_store`.
- Async: `cx.spawn(async move { .. })` runs on the UI thread; await `fetch` / `sse` / `ws::connect` and write results into signals; cancelled with its view.
- Colors, spacing and type from `Theme` tokens (`Preset::X.resolve(cx)`), never hex literals in screens; money as `i64` cents; `unsafe` is forbidden in app code.

## Import map (compiled by `cargo test -p scion-framework --test ai_imports`)
```rust
"#,
    );
    s.push_str(include_str!("../bundled/imports.rs"));
    s.push_str(
        r#"```

## Build & Verify (agents run these)
- `cargo check` — must compile with no warnings
- `scion check --strict` — static guardrails SCION001-SCION028 + `cargo check`, with a gate receipt (`pass` / `fail` / `degraded` when a check could not run because an SDK, a tool or a built iOS release is missing, `--json`); also fails on stale generated docs and on an iOS release binary that links `wasmi` / `dlopen`
- `scion verify` — multi-viewport + RTL + accessibility + native/OTA parity + <2.0ms P99 frame-budget audit (JSON) of the app in the current project (a generated harness in `~/.scion/cache/verify`; `--reference` audits hello-lippie). Findings are tiered: `floor` blocks (overflow, truncation, overlap, missing labels, `low_contrast`, a release binary linking an interpreter), `reflex` blocks unless the node is tagged `justify:<reason>` (`touch_target_too_small`, `placeholder_copy`, `duplicated_boilerplate`), `finish` never blocks (`redundant_a11y_hint`)
- `scion api search <words>` / `show <name>` / `platforms` — the real API with signature, source line, example and iOS / Android / Web support; a name that does not exist exits 1 with the nearest real ones (`--json`)
- `cargo test` — behaviour of a screen, headless (topic `testing`)
- `scion doctor` — toolchains + App Store / Google Play submission audit (also gates `scion ship`)
- `scion docs --write` — regenerate `ARCHITECTURE.md` and `llms.txt` after changing a public API
- `scion identity --tolerance 0.5` — cross-platform frame-identity + 44x44 touch-target audit
- `scion cache status` / `scion cache prune` — inspect or shrink the shared build cache
- `scion docs --llms --topic <name>` — drill into one topic below

## Topics (`scion docs --llms --topic <name>`)
"#,
    );
    for t in TOPICS {
        s.push_str(&format!("- `{t}` — {}\n", topic_one_liner(t)));
    }
    s.push_str("\nFull reference: `scion docs --llms`.\n");
    s
}

fn topic_one_liner(topic: &str) -> &'static str {
    match topic {
        "layout" => "responsive taffy layout, safe-area/IME, auto-grid, DPI snapping, fluid type",
        "testing" => "drive a screen headless in `cargo test`: find nodes, send events, read text",
        "motion" => "springs, entrances, gestures; what each platform has been seen running",
        "state" => "Copy Signal<T> vs Bloc Store<B>, Selector<T>, Effect, then_if",
        "navigation" => "Router<R> stacks/tabs/sheets, auth .gate, typed DeepLinkTable, deep links",
        "data" => "declarative async Query<T> with 4 states + stale-while-revalidate",
        "ai" => "zero-bridge LlmEngine, AiEffect::stream_chat, HybridRouterEngine, thinking_budget",
        "security" => "Redacted<T>, SecureStorage, OTA anti-downgrade, OtaLimits sandbox (SCION008)",
        "ota" => "signed wasmi interpreted hotfixes, ABI fingerprint, anti-downgrade",
        "shipping" => "pure-Rust iOS/Android signing, PrivacyInfo.xcprivacy, 16KB ELF alignment",
        "ui-craft" => "anti-slop native screens: tokens, spacing, 4-state screens, 120-200 FPS motion (SCION009/011)",
        "ddd" => "Clean Architecture / DDD: pure domain, i64 money, newtypes, closed enums (SCION010/012)",
        "ship" => "pre-release audit: check/verify/identity, Redacted+SecureStorage, OTA, privacy, alignment",
        "plugins" => "151-plugin catalog: `scion plugin search/info/add`, Tier A/B/C rules",
        _ => "",
    }
}

/// Generates one topic-scoped agent reference (`API` / `Rules` / `Parity` / `Migration`), or
/// `None` if `topic` is not one of [`TOPICS`].
pub fn generate_topic_reference(topic: &str) -> Option<String> {
    let body = match topic {
        "layout" => LAYOUT_TOPIC,
        "testing" => return Some(format!("{TESTING_TOPIC}{}", skill_section("### 18. Test a screen without a device"))),
        "motion" => return Some(format!("{MOTION_TOPIC}{}", skill_section("## Motion (WHEN / DO / BECAUSE)"))),
        "state" => STATE_TOPIC,
        "navigation" => NAVIGATION_TOPIC,
        "data" => DATA_TOPIC,
        "ai" => AI_TOPIC,
        "security" => SECURITY_TOPIC,
        "ota" => OTA_TOPIC,
        "shipping" => SHIPPING_TOPIC,
        "ui-craft" => UI_CRAFT_TOPIC,
        "ddd" => DDD_TOPIC,
        "ship" => SHIP_TOPIC,
        "plugins" => return Some(format!("{PLUGINS_TOPIC}{}", plugin_index())),
        _ => return None,
    };
    Some(body.to_string())
}

/// A section of the guide, whose snippets compile as doctests, up to the next heading.
fn skill_section(heading: &str) -> &'static str {
    let (core, references) = guide_parts();
    let Some((text, start)) = std::iter::once(core)
        .chain(references.into_iter().map(|r| r.body))
        .find_map(|text| text.find(heading).map(|at| (text, at)))
    else {
        return "";
    };
    let end = text[start + heading.len()..].find("\n##").map_or(text.len(), |at| start + heading.len() + at + 1);
    &text[start..end]
}

const TESTING_TOPIC: &str = r#"# Project Scion — Topic: testing

## API
- `Runtime::with_viewport(Viewport { .. })`, `build_app(&mut rt)`, `rt.flush_mutations()`, `LayoutEngine::new().compute(&mut rt, &mut MockTextMeasurer::new())`: a screen without a device.
- `rt.nodes()` yields `(NodeId, &UiNode)`; a node has `text`, `tag`, `test_id`, `a11y_label`, `visibility.hidden`, `event_handlers`.
- `rt.tap(id)` taps a node or turns a switch, `rt.enter_text(id, "..")` fills a field or moves a slider to a number; both say whether the node took it. `rt.dispatch_event(handler, EventPayload::Scroll { .. } | ..)` sends any other event, `rt.advance_clock(ms)` fires timers.

## Rules (scion check / verify)
- `scion verify --summary` audits layout and accessibility on the device matrix; it does not know what the app should do. That is what these tests are for.
- `.unwrap()` / `.expect()` are allowed in tests, not in app code (SCION017).

## Parity
- React Native: Testing Library `fireEvent.press(getByTestId(..))` -> `rt.tap(..)` on the node with that `test_id`.
- Flutter: `tester.tap(find.byKey(..))` + `pump()` -> `rt.tap(..)` + `flush_mutations()`.

## Migration
"#;

const MOTION_TOPIC: &str = r#"# Project Scion — Topic: motion

## API
- `.entering(scion::motion::Preset::FadeInUp(16.0))` (the prelude's `Preset` is the theme one), `.layout_transition(SpringConfig::snappy())`, `.on_pan_motion(..)`, `.on_scroll_motion(..)`; signatures: `scion api show <name>`.

## Rules
- What each platform has been seen running: `scion api platforms motion-verified`.
- Animate transforms and opacity, never `width` or `padding`.

## Parity
- React Native: Reanimated `entering={FadeInUp}` -> `.entering(..)`; `LinearTransition` -> `.layout_transition(..)`.
- Flutter: `AnimatedSwitcher` / implicit animations -> `.reactive(..)` with `.transition(..)`.

## Migration
"#;

const LAYOUT_TOPIC: &str = r#"# Project Scion — Topic: layout

## API
- Containers: `cx.vstack`, `cx.hstack`, `cx.zstack`, `cx.auto_grid(min_item_width, ..)`, `cx.adaptive_stack(breakpoint, ..)`, `cx.readable_container(max_w, ..)`, `cx.scroll_view(axis, ..)`.
- Layout modifiers: `.padding`, `.gap`, `.width/.height(impl Into<Dimension>)`, `.flex_grow/.flex_shrink`, `.align_items/.align_self(Align)`, `.justify_content(Justify)`, `.aspect_ratio`.
- Responsive: `FluidValue { min, vw_percent, max }.resolve(&viewport)`, `.fluid_font/.fluid_padding/.fluid_gap`, `.on_compact/.on_medium/.on_expanded`, `SizeClass`/`SizeTier`/`Orientation`.
- Insets: `.ignore_safe_area()`, `.avoid_keyboard(KeyboardBehavior::PadBottom)`.
- Right-to-left: `Viewport::direction` (`LayoutDirection::{Ltr, Rtl}`) follows the OS language and mirrors rows, grids and alignment. Use `.padding_start/.padding_end/.margin_start/.margin_end` for edges that should mirror, and `Insets` for ones that should not.
- Text measurement: `GlyphRunCache::wrap(&mut measurer)` caches any `TextMeasurer`.
- Nested scrolling: perpendicular scroll containers lock to one axis per drag (`ScrollAxisLock`).

## Rules (scion check / verify / identity)
- Single geometry authority: taffy computes `(x,y,w,h)`; never Auto Layout / ConstraintLayout.
- DPI pixel snapping before `SetFrame`: `(v * scale_factor).round() / scale_factor`.
- `scion verify` fails on horizontal overflow past `usable_width`, zero-area leaves, sibling overlap, Dynamic Type truncation.
- `scion identity --tolerance 0.5` fails on cross-platform frame drift, spacing drift, near-miss misalignment, and interactive controls below 44x44.

## Parity
- Hooks: `cx.use_state(v)` (useState) / `cx.use_derived(|| ..)` (useMemo) / `cx.use_effect(|| ..)` (useEffect, dependencies tracked automatically) / `cx.use_query::<T>()`.
- Familiar names (`scion_ui::ergonomics`): `Row`/`Column`/`Stack`/`Spacer`, `Pressable`, `ScrollView::vertical`, `VirtualList::builder` (FlatList / ListView.builder), `VirtualGrid::builder`, `Modal`, `BottomSheet`. Full guide: `docs/MIGRATION.md`.
- React Native: `View`+Flexbox -> `cx.vstack/.hstack` + taffy; `Dimensions`/`useWindowDimensions` -> `Viewport`; `SafeAreaView` -> automatic `Screen` safe-area injection.
- Flutter: `Column`/`Row`/`Expanded` -> `vstack`/`hstack`/`.flex_grow`; `MediaQuery` -> `Viewport`; `LayoutBuilder` -> `.on_compact/.on_expanded`.

## Migration
```rust
cx.auto_grid(160.0, |cx| {            // RN FlatList numColumns / Flutter GridView
    for p in products { product_card(cx, p); }
});
cx.vstack(|cx| { /* ... */ }).padding_all(16.0).gap(8.0); // 4/8pt scale
```
"#;

const STATE_TOPIC: &str = r#"# Project Scion — Topic: state

## API
- Local ephemeral UI state: `Signal<T>` (Copy even when `T: !Copy`). `rt.create_signal(v)`, `s.get()/.with()`, `s.set()/.update()/.set_if_changed()`.
- Shared business logic: `Store<B>` (`Bloc`): `fn reduce(&mut State, Event) -> Effect<Event>`. `cx.create_store::<B>(init)`, `cx.use_store::<B>()`.
- Dispatch: `store.dispatch(ev)`, read via `store.with_state(|s| ..)`.
- Fine-grained slices: `let c = store.select(|s| s.count);` -> Copy `Selector<T>` (PartialEq-diffed).
- Post-mutation hook: `store.then_if(ev, |s| s.is_ready, move || ..)` runs the callback only if the predicate holds after the reducer ran (clean navigation after a successful mutation).
- Effects: `Effect::none/emit/batch/delay(ms,ev)/debounce(key,ms,ev)/custom/task`.
- Lifecycle: `rt.on_lifecycle(store, |e| match e { LifecycleEvent::Background => Some(Ev::Pause), _ => None })`; events are `Foreground`, `Inactive`, `Background`, `LowMemory`.
- After the system ended the app in the background, routes, fields, switches, choices, open sheets and scroll offsets are there again by themselves. `cx.restores(signal)` right after the hook adds what the user chose in another way (a chip, a row, the key of a `cx.dynamic`); `cx.restores_as(signal, save, read)` for a type without a text; `rt.persist_store("cart", store, encode, decode)` for a store. A screen comes back whole or not at all; `cx.started_afresh()` says that it did not. Signals made in a `for` never come back: build rows with `cx.keyed`, and give a helper that makes signals `#[track_caller]`. `cx.never_restores(signal)` for a setting you store yourself, `cx.restores_over(date)` for a start that moves. Secret fields are never saved: masked, `TextContent::{Password, NewPassword, OneTimeCode, CardNumber, CardSecurityCode}`, `Field::private(..)` or `.private()`.

## Rules (scion check)
- Writing a signal marks only subscribed `NodeId`s dirty; mutating unrelated `Store` fields marks zero unsubscribed nodes.
- Never `std::thread::sleep`; schedule via `VirtualClock` (`rt.advance_clock`).
- Secrets in state must be `Redacted<T>` (SCION008) so `scion mcp` snapshots mask them.

## Parity
- React Native: `useState` -> `Signal<T>`; Redux/Zustand -> `Store<B>` + `Effect`; `useSelector` -> `store.select`.
- Flutter: `setState` -> `Signal<T>`; Bloc/Cubit -> `Store<B>`; `context.select` -> `store.select`.

## Migration
```rust
// Redux thunk dispatch-then-navigate -> then_if
store.then_if(Auth::SignIn(creds), |s| s.is_authenticated, move || router.replace(Home));
```
"#;

const NAVIGATION_TOPIC: &str = r#"# Project Scion — Topic: navigation

## API
- `Router<R>` (Copy handle over `Store<RouterBloc<R>>`): `Router::new(&rt, Home)` / `with_tabs(&rt, vec![..])`.
- Navigate: `.push/.pop/.pop_to_root/.replace/.switch_tab/.present_sheet/.dismiss_sheet`.
- Selectors: `.select_current/.select_tab/.select_sheet_id`.
- Auth gate: `router.gate(predicate_fn, fallback_route)` switches to `fallback` while `predicate_fn()==false` and restores the saved primary stack when it returns `true`; re-check with `router.refresh_gate()` after sign-in/out; `router.is_gated()`.
- Typed deep links: `DeepLinkTable::new().link0("cart", || Cart).link1("products/{id}", |id: u64| Product(id)).link2(..)`; resolve `table.resolve_url("lippie://products/42")`. Capture types via `FromSegment`: `String`, `i64`, `u64`, `bool`.
- Rendering: build the screen from `router.select_current()`, and use `BottomSheet` for sheets. `router.flush_to_runtime(&mut rt)` emits `PushRoute/PopRoute/PresentSheet/DismissSheet`, which carry no content: they do not present your screen.

## Rules (scion check / ship)
- The router is the only back stack. No `UINavigationController` or `UITabBarController` stands behind it; the system draws the bars and reports taps.
- `scion ship` auto-emits `CFBundleURLTypes` (Info.plist) and `<intent-filter>` entries from `[links]` in `scion.toml`.

## Parity
- React Native: React Navigation / Expo Router stacks & tabs -> `Router::with_tabs`; auth redirect -> `.gate`; linking config -> `DeepLinkTable`.
- Flutter: Navigator 2.0 / GoRouter -> `Router<R>`; `redirect:` -> `.gate`; route params -> typed `.link1/.link2`.

## Migration
```rust
let table = DeepLinkTable::new()
    .link1("products/{id}", |id: u64| ShopRoute::Product(id)); // GoRouter '/products/:id'
router.gate(is_signed_in, ShopRoute::Login);                   // GoRouter redirect
```
"#;

const DATA_TOPIC: &str = r#"# Project Scion — Topic: data

## API
- `let q = cx.use_query::<T>();` (or `Query::<T>::new(&rt)` outside a build) holds a reactive `Signal<QueryState<T>>`.
- `QueryState<T>::{Idle, Loading, Ready(T), Stale(T), Error(String)}` with `.value()`, `.is_fetching()`.
- `q.load(cx, || async { .. })` asks and ends as `Ready` or `Error`; `q.load_with_retry(cx, 2, 500, ..)` asks again after an error. Call it once, beside `use_query`, not in the `match`.
- `q.begin_load()/.refetch()/.invalidate()` only change the state (`Ready(v)` becomes `Stale(v)`): **they ask nobody**. Without a task that then calls `q.resolve(v)` or `q.fail(msg)` the screen loads for ever.
- Drive completions from an `Effect::task` feeding `handle.dispatch(..)` back onto the UI thread via `MainThreadWaker`.
- Or `cx.spawn(async move { .. })`: runs on the UI thread (writes signals directly), cancelled when its container is removed. Await `scion::net::{fetch(Request::get(url)), sse(req).next(), ws::connect(url)?.next()}` in it; `res.json::<T>()`, `NetError::{Timeout, Cancelled, Transport, Unreachable, ..}`.
- `?` on a `NetError` gives a `Failure` of the same state: a timeout and a lost connection are `Inconclusive`, so `load_with_retry` does not send the request again, and a server that was never reached is `Blocked`. A `NetError` cannot be printed with `{}` for that reason (`.text()` is for a log). In a query prefer `scion::net::Client`: it knows the method, so it can also say that an unreadable answer to a read is a plain `Failed`.

## Rules (scion check)
- Async screens render all four states: Loading (Shimmer), Empty, Error (non-destructive retry preserving stale items), Populated (`virtual_list` / `VirtualList::builder`).
- Never block the UI thread; background work goes through `Effect::task` (executor-agnostic).

## Parity
- React Native: TanStack Query / SWR -> `Query<T>`; `isLoading/isError/data` -> `QueryState`.
- Flutter: `FutureBuilder`/`AsyncValue` (Riverpod) -> `Query<T>` + `QueryState`.

## Migration
```rust
let q = cx.use_query::<Vec<Item>>();
let api = net::Client::new("https://api.example.com");
q.load(cx, move || api.json(api.get("/items")));
// then, where the state is drawn:
match q.state() {
    QueryState::Idle | QueryState::Loading => cx.shimmer(),
    QueryState::Error(_) => retry_banner(cx),
    QueryState::Ready(items) | QueryState::Stale(items) => list(cx, items),
}
```
"#;

const AI_TOPIC: &str = r#"# Project Scion — Topic: ai

## API
- `LlmEngine: Send + Sync`: `stream_chat(req, cancel, on_chunk)`, `embed(&[&str])`, `capabilities()`.
- `ChatRequest.thinking_budget: Option<u32>` caps reasoning tokens; `StreamChunk::{ThinkingDelta, Token, ToolCall, Done, Failed}`.
- `AiEffect::stream_chat(engine, req, cancel, map_chunk) -> Effect<E>` pushes decoded deltas into `Store<B>::reduce` via `MainThreadWaker`; `CancelToken::cancel()` aborts.
- **What answers today: `RemoteOpenAiEngine`** (any server with the OpenAI chat protocol). `AppleFoundationModelsEngine` and `LlamaEngine` report `AiError::Unsupported`: Scion has no on-device model yet.
- Every request ends with `Done(stats)` or `Failed(AiError::{Failed, Unsupported, NotExecuted, Blocked, Inconclusive})`; `req.with_silence_limit(d)` (default 60 s) ends a silent one as `Inconclusive`. Show it.
- `HybridRouterEngine::new(chain).with_heavy_reasoning_escalation(true)` asks the next engine when one says no before its first chunk. `MockLlmEngine` for tests (`.failing_with(why)`).
- `ModelManager` (verifies a model file it is given), `DeviceMemoryGuard` (suggests a size from memory figures it is given). Nothing loads a model yet.

## Rules (scion check)
- A `.wasm` guest can only send `HostEffectKind::AiChatStream` to its host. It is a wire format: no host in Scion answers it yet, so an app must.
- Privileged `ToolCall`s gate behind explicit user confirmation UI.

## Parity
- React Native: streaming callbacks of a hosted model -> `AiEffect::stream_chat`. On-device LLM modules: no counterpart yet.
- Flutter: a hosted model -> `LlmEngine`. `flutter_gemma` and other on-device inference: no counterpart yet.

## Migration
```rust
let eff = AiEffect::stream_chat(engine, req.with_thinking_budget(2048), cancel,
    |chunk| ChatEvent::Delta(chunk));
```
Read the `scion-ai-patterns` skill (+ `references/mobile-memory-and-ota.md`) before any AI feature; treat model/catalog text as untrusted and gate tool calls behind explicit confirmation.
"#;

const SECURITY_TOPIC: &str = r#"# Project Scion — Topic: security

## API
- `Redacted<T>` (`scion_core`): masks `Debug`/`Display` as `[REDACTED]`; real value via `.expose()/.into_inner()`.
- `scion_platform::SecureStorage` (the iOS Keychain; on Android, AES-256-GCM under a key in the Android Keystore).
- `scion_ota::OtaLimits` (fuel_per_dispatch, memory_pages, max_ops_per_frame) via `OtaManager::with_limits`.

## Rules (scion check)
- SCION008: sensitive key names (`token`, `secret`, `password`, `api_key`, `private_key`, `refresh_token`) written via plaintext `storage::kv()` are an error — use `SecureStorage`.
- OTA patches verified by Ed25519 + SHA-256 + ABI fingerprint AND a monotonic anti-downgrade check (version must exceed the native app and every version seen on its channel, within the same major version; the installed version itself boots again only with the same SHA-256).
- `scion web build --release` ships zero `window.scionAgent` bridge; non-loopback `scion mcp` requires `SCION_MCP_TOKEN` bearer auth.

## Parity
- React Native: `react-native-keychain` -> `SecureStorage`; CodePush signing -> OTA Ed25519 + anti-downgrade.
- Flutter: `flutter_secure_storage` -> `SecureStorage`; Shorebird patch signing -> `scion-ota`.

## Migration
```rust
secure.set("refresh_token", &Redacted::new(token))?; // never storage::kv() (SCION008)
```
"#;

const OTA_TOPIC: &str = r#"# Project Scion — Topic: ota

## API
- `scion ota keygen` (Ed25519 keypair), `scion ota build PACKAGE VERSION DIR [--stage <stage>]` (signs a `.wasm` screen hotfix against `scion-abi.lock`, for staging unless told otherwise), `scion ota verify DIR`.
- A patch is signed for one app, channel and range of native versions, and expires: `[app] bundle_id` and `[ota] min_native_version` in `scion.toml`, or `--app-id`, `--min-native`, `--expires-days` (default 90, at most 366).
- `scion ota publish --stage post-dev|production --version <v> [--package <name> | --wasm <file>] [--push]` signs a patch onto the stage's channel (`staging` / `production`) without Xcode or Gradle.
- In the app: `configure_patch(bundle, state_dir, TrustedKeys::new(key), AppIdentity::new(app_id, channel, env!("CARGO_PKG_VERSION")))`. `.with_key` trusts a second key, `.with_revoked` refuses one.
- Runtime: `OtaManager` loads a signed patch into the `wasmi` pure interpreter behind five host imports (`host_measure_text`, `host_emit_effect`, `host_log`, `host_net`, `host_storage`).

## Rules (scion check / ship)
- A `.wasm` hotfix is UNTRUSTED: zero JIT, no raw `objc2`/`JNIEnv`/`.with_native_view`.
- Release builds never run a patch: the `ota` feature needs debug assertions and SCION016 refuses `wasmi`. Debug builds and development hosts only.
- Accepted only if signed (Ed25519, format 2) by a trusted key for this app, channel, native version and ABI, not expired, of the same major version as the native app, and newer than it and every version seen on the channel. The same version needs the same bytes. Anything else starts the built-in UI. Threats and limits: `docs/OTA_SECURITY.md`.
- `OtaLimits` caps CPU fuel, linear memory, and ops/frame; on exhaustion the host falls back to native AOT (never freeze/OOM).
- Native capability/permission/ABI changes ship through store review, not OTA.

## Parity
- React Native: CodePush / EAS Update JS bundles -> signed interpreted `.wasm` patches.
- Flutter: Shorebird code push -> `scion-ota` (sandboxed interpreter instead of native patching).

## Migration
```sh
scion ota keygen
scion ota build my-app 1.0.1 ./dist   # must exceed the native version and every version seen
scion ota publish --stage post-dev --version 1.0.1 --package my-app-wasm
```
"#;

const SHIPPING_TOPIC: &str = r##"# Project Scion — Topic: shipping

## API
- `scion ship --platform <ios|android> [--format apk|aab] [--ad-hoc] [--dry-run] [--cloud] [--upload]`.
- `scion ship --stage dev` builds with `[profile.dev]` and installs on a simulator (`--go`: Scion Go preview). `--stage post-dev` makes a TestFlight `.ipa` or Play Internal Testing `.aab`/`.apk` on the `staging` OTA channel. `--stage production` makes the App Store `.ipa` (keeping the `.xcarchive` with its `.dSYM`) or Play `.aab` on the `production` channel.
- `scion ship --status [--json]` lists the cached native shells; `--force-rebuild` ignores them; `scion cache prune` evicts old ones, keeping the newest per stage and platform.
- `scion ota publish --stage post-dev|production --version <v>` releases a signed `.wasm` patch without packaging.
- App extensions: `scion open ios --new-extension glance --kind widget|live-activity|share|notification-service` writes its first Swift to `native/ios/extensions/glance/` and `[ios.extensions.glance]` to `scion.toml`. What a widget or a Live Activity shows is one Rust struct (`state = "src/glance.rs::Glance"`), and its Swift type is generated from it. `[ios.intents.track]` with `title`, `link` and `phrases` is an App Intent, with no Swift. An extension becomes a second target with its own bundle ID and entitlements, so only builds with Xcode have it (`scion open ios`, `scion ship --stage post-dev|production` with `team_id` and no certificate file); the direct packager refuses the app, and `scion dev` and `scion deploy` leave the extension out and say so. No plugin adapter goes into an extension.
- `scion open ios [--package <name>] [--no-open]` generates `.scion/ios/App.xcodeproj`, a thin host around `libscion_app.a`, and opens it. Edit `scion.toml`, never the project: it is regenerated.
- Pure-Rust iOS `.ipa` signing via `scion-codesign`; zero-Gradle `.apk`/`.aab` via aapt2 + apksigner.
- `scion sdk <status|verify|pin>` validates `scion.lock` SHA-256 digests.

## Rules (scion check / ship)
- Pre-flight runs `cargo audit` + `scion check` + `scion verify`; iOS auto-injects `PrivacyInfo.xcprivacy`.
- An artifact that is signed for distribution or bound for a store ships only when the strict checks pass: no known vulnerability, no DEGRADED check, no audit or verify that did not run. That is `--stage post-dev`, `--stage production`, `--upload`, and any build with a release keystore or an Apple Distribution certificate, from a cached shell too. Everything else (`--ad-hoc`, a debug key, a development certificate) is told and goes on.
- A package for a store may not have the `motion-acceptance` feature (SCION016).
- Staged ships cache the signed app in `~/.scion/cache/ship/<stage>/<platform>/<native_fingerprint>/`. The fingerprint covers `scion.toml`, plugins, `Cargo.lock`, the privacy manifest, the signing identity and the app's Rust code. On a hit only `app.wasm` and the version change, and the app is signed again.
- With `[ship] guest`, app code ships as a signed `app.wasm` and is left out of the fingerprint, so editing it keeps hitting the cache. Raise `--version` with each guest change and set `SCION_SIGNING_KEY_FILE`. No release build runs the guest (SCION016): what users see is the native code in the shell.
- A miss builds with Xcode if `[ios] team_id` is set, or with Gradle for the vendor code of a plugin, inside the cache; otherwise with Scion's own packager.
- Android verifies 16 KB ELF `PT_LOAD` page alignment.
- `[links]` in `scion.toml` auto-emit `CFBundleURLTypes` (Info.plist) + `<intent-filter>` (AndroidManifest.xml).
- Supply chain: artifact URLs must be https with a lowercase SHA-256; archive extraction rejects Zip-Slip.

## Parity
- React Native: Fastlane / EAS Build -> `scion ship` (no Xcode/Gradle); `Info.plist`/`AndroidManifest` edits -> `scion.toml` + plugins.
- Flutter: `flutter build ipa/appbundle` + codesign -> `scion ship` pure-Rust signing.

## Migration
```toml
# scion.toml
[links]
scheme = "lippie"
hosts = ["app.lippie.com"]   # -> CFBundleURLTypes + <intent-filter> on ship

[app]                        # also what `scion dev` and `scion deploy` use
name = "Lippie"
bundle_id = "com.example.lippie"
version = "1.2.0"            # `--version`, `--build-number` and `--bundle-id` win over these
build = 7
icon = "icon.png"            # square PNG, 1024 pixels or more, for both platforms
splash_background = "#FFFFFF"
splash_dark_background = "#101418"

[ios]
team_id = "ABCDE12345"
signing_identity = "Apple Distribution: Example (ABCDE12345)"
frameworks = ["StoreKit"]    # beyond the ones Scion links
xcframeworks = ["vendor/Scan.xcframework <sha256>"]

[ship]
guest = "lippie-wasm"        # optional

[ota.channels]               # a directory, or the https:// location `--push` uploads to
staging = "dist/ota/staging"
production = "https://cdn.example.com/lippie"
```
"##;

const UI_CRAFT_TOPIC: &str = r##"# Project Scion — Topic: ui-craft (skill: scion-ui-craft)

## API
- Tokens: fields of the `Theme` (`theme.surface`, `theme.surface_elevated`, `theme.ink`, `theme.ink_secondary`, `theme.accent`, `theme.success`, `theme.danger`, `theme.hairline`); 4/8pt spacing (`4,8,12,16,24,32`); 3-tier type (Title/Body/Meta).
- Async screen states: `cx.shimmer()` (Loading), Empty CTA, inline Error retry (a failed refetch keeps the cached `Ready` data), `virtual_list(..)` or `VirtualList::builder(..)` (Populated).
- Motion: `rt.set_transform(node, Transform{..})`/`.transform(..)` (`DirtyKind::PaintOnly`), `SpringSpec`, `.on_pan_motion(..)`, `.hero(key)` + `hero::morph(from, to)`, `.haptic(..)` (a tap, a switch or a slider's step, on iOS and Android).

## Rules (scion check / verify / identity)
- SCION009: no raw hex color literals (`0xRRGGBBAA` / `"#rrggbb"`) in UI modules — use tokens.
- SCION011: every `Query<T>` screen handles all four states. Build the populated state with
  `virtual_list` / `VirtualList::builder`; `cx.lazy_list` is deprecated and shows no rows.
- No emoji as UI icons; `tabular-nums` on dynamic prices/counters; `>= 44x44` hit targets (`scion verify`/`identity`); CTAs in the thumb zone, on a screen with `.avoid_keyboard(KeyboardBehavior::PadBottom)` when inputs exist.

## Parity
- React Native: StyleSheet/NativeWind tokens -> the fields of `Theme`; `FlatList` -> `virtual_list` / `VirtualList::builder`; Reanimated -> `SetTransform` + `SpringSpec`.
- Flutter: `ThemeData`/`ColorScheme` -> `Theme`; `ListView.builder` -> `virtual_list` / `VirtualList::builder`; `Hero` -> `.hero(key)` + `hero::morph`.

## Migration
```rust
// Beside `use_query`, once: `q.load(cx, || async { .. })`. A match that only calls `begin_load` loads for ever.
match q.state() {
    QueryState::Idle | QueryState::Loading => cx.shimmer(),
    QueryState::Error(_) => retry_banner(cx),
    QueryState::Ready(v) | QueryState::Stale(v) => virtual_list(cx, || v.len(), 72.0, 8.0, 600.0, row),
}
```
Read the `scion-ui-craft` skill (+ `references/motion-and-gestures.md`) before any screen.
"##;

const DDD_TOPIC: &str = r#"# Project Scion — Topic: ddd (skill: scion-rust-ddd)

## API
- Layers (inward-only deps): `domain-*` (pure) <- `app-*` (`Store<B>`/`Query<T>`/`Effect`, `app-ports` traits) <- `infra-*` (`TryFrom<Dto>` ACLs) <- `ui-*`/`apps/*`.
- Value objects: `Money { currency, minor_units: i64 }` with `checked_add/checked_sub/checked_mul/apply_bps`; newtypes `ProductId`/`Sku`/`OrderId`/`IdempotencyKey`; closed enums (`OrderStatus`); `thiserror` domain errors.

## Rules (scion check)
- SCION010: no `f32`/`f64` in domain crates or money-named fields (`price/amount/total/subtotal/tax/discount/balance`) — model money as `i64` minor units with checked arithmetic.
- SCION012: `domain-*` crates must not import `scion_core`/`scion_ui`/`scion_platform`/`scion_ios`/`scion_android`/`scion_web`/`scion_ai` or IO/DTO crates.
- No `.unwrap()`/`.expect()` in non-test code; exhaustive `match` on domain enums (no catch-all `_`).

## Parity
- React Native: Redux/Zustand slices -> `Store<B>` + `app-ports`; TS branded types -> newtypes; dinero.js -> `Money` i64 minor units.
- Flutter: Bloc/Cubit + freezed unions -> `Store<B>` + closed enums; `Decimal` money -> `Money` i64 minor units.

## Migration
```rust
pub struct Money { pub currency: CurrencyCode, pub minor_units: i64 }
impl Money { pub fn checked_add(self, o: Money) -> Result<Money, CatalogDomainError> { /* i64 */ } }
```
Read the `scion-rust-ddd` skill (+ `references/bloc-and-ports.md`) before designing crates/BLoCs.
"#;

const SHIP_TOPIC: &str = r#"# Project Scion — Topic: ship (skill: scion-ship-audit)

## API
- Gates: `scion check`, `scion verify` (<2.0ms P99), `scion identity --tolerance 0.5`, `cargo clippy -D warnings`, `cargo test --workspace`.
- `scion ship --platform <ios|android> [--format apk|aab] [--dry-run] [--cloud]` (pure-Rust signing).

## Rules (scion check / ship)
- Secrets/PII in `Redacted<T>`, persisted only via `SecureStorage` (SCION008 bans plaintext `storage::kv()`).
- OTA: Ed25519 + SHA-256 + ABI-fingerprint + monotonic anti-downgrade; `OtaLimits` caps; `[ota.allowed_plugins]`.
- iOS `PrivacyInfo.xcprivacy` + non-empty `Info.plist` usage descriptions per privacy capability; Android 16 KB ELF `PT_LOAD` alignment; https-only SHA-256'd artifacts; Zip-Slip-safe extraction.

## Parity
- React Native: Fastlane/EAS + manual privacy manifest -> `scion ship` + auto `PrivacyInfo.xcprivacy`.
- Flutter: `flutter build ipa/appbundle` + store console -> `scion ship` pre-flight gate.

## Migration
```sh
scion check && scion verify && scion identity --tolerance 0.5
scion ship --platform ios --dry-run   # inspect generated Info.plist + signing
```
Read the `scion-ship-audit` skill and work its checklist top to bottom before a release.
"#;

const PLUGINS_TOPIC: &str = r#"# Project Scion — Topic: plugins

## API
- `scion plugin search [query] [--category <cat>] [--tier a|b|c] [--json]` searches slugs, names, categories and keywords.
- `scion plugin info <slug>` prints the Info.plist keys, entitlements, Android permissions, `SecureStorage` secrets and a Rust quickstart.
- `scion plugin add <slug>... [--dir <app>] [--force] [--kotlin]` installs plugins. It uses a crate in `plugins/` if there is one, else generates `.scion/plugins/scion-plugin-<slug>`; then it adds the path dependency to `Cargo.toml`, registers `[plugins.<slug>]` in `scion.toml` and lists the slug under `[ota.allowed_plugins]`. It refuses an entry whose standing is `delegated` (the framework has it as `sdk::*`) or `unsupported` (no build can make it), adds nothing of the list then, and says the standing of each entry it adds.
- Tier A (pure Rust, 0 KB, over a `scion_platform::http::Api` implementation you supply; Scion ships only a debug mock): `<Name>Client::from_secure_storage(http, &keychain)?`, one method per operation, `.with_base_url(..)` for per-tenant services. Telemetry plugins add `<op>_or_queue(&queue, ..)` and `flush(&queue, n)` over an offline SQLite queue, which needs `SCION_APP_DATA_DIR` set to writable app storage on a device.
- Tier B (operating-system framework, 0 KB) and Tier C (third-party native artifact): `<Name>Plugin::linked()?`, one method per operation over `PluginClient::call` / `PluginClient::stream`, plus `configure(&Credentials)` when the plugin has secrets.
- Every plugin returns `PluginError`, or `NativeFailure` when its entry has types, and ships a deterministic `MockPlugin::new().with_response(..).build()`. Neither error can be printed; `?` into `scion_core::Failure` keeps its state, so a payment whose answer was lost stays inconclusive and is not sent again. `.text()` is for a log.
- `scion plugin info <slug>` and `scion plugin search` show each entry's standing: `partial` (an HTTP client tested against a generated mock), `missing` (a contract, and nobody has written the native half), `defective` (the entry itself is wrong, with what), `delegated`, `unsupported`. `ran`, `ran-ios` and `ran-android`: every call ran on a Mac, a simulator or an emulator, which `info` names. No entry is `verified`, which would mean on a phone of every kind it is for.

## Rules (scion check / ship)
- Run every plugin method on a background task (`Effect::task`): they block.
- Secrets live in `SecureStorage` under the names `scion plugin info` lists, and in `Redacted<String>` in memory. Never ship a service's secret key; Tier A plugins use publishable keys or your backend's tokens.
- A Tier B or C plugin is a contract until it has a native adapter, which is found by its name and needs no registration. **Every Scion build compiles the plugin's own sources into the app: Swift and Objective-C in `native/ios/` with Xcode, Java in `native/android/` with a JDK, and with Gradle what is in Kotlin or uses a Maven library.** Versions of Maven libraries (`maven`) and Swift packages (`swift_packages`) are exact; `scion plugin lock` resolves them and writes `verification-metadata.xml` and `Package.resolved` into the app, which a build needs. The checksums of the Android Gradle plugin and of Kotlin are Scion's own; an app without a Maven library, Kotlin or an `.aar` never comes to Gradle. An unknown key in `scion-plugin.toml` is an error. An adapter with a Swift package is built with Xcode only. Until an adapter is in the app every method ends as blocked (`PluginError::NotLinked`), and a method the adapter has not written yet as unsupported. Twelve entries come with their adapters written (`scion plugin info` says which); the other generated crates include Swift and Java tables to start from under `adapters/` as `.tmpl` files (`--kotlin` for Kotlin), because SCION005 refuses native sources outside `native/ios/` and `native/android/` of a crate whose `scion-plugin.toml` names that phone under `[plugin] native`.
- Tier C SDKs are pinned in the plugin's `scion-plugin.toml` by https URL and SHA-256.
- `scion.toml` wins: edit `[plugins.<slug>.ios.info_plist]`, `.ios.entitlements` or `.android` there to reword a usage description or drop a permission. Replace every `REPLACE_WITH_*` and `example.com` value before shipping.

## Parity
- React Native: `npx expo install` + config plugins -> `scion plugin add`; `expo-*` modules -> Tier B; vendor SDK wrappers -> Tier C.
- Flutter: `flutter pub add` + manual Info.plist / AndroidManifest edits -> `scion plugin add`; MethodChannel / EventChannel -> `PluginClient::call` / `stream`.

## Migration
```sh
scion plugin search "face id"
scion plugin add paymongo biometrics mapbox
```
```rust
let (client, http) = scion_plugin_paymongo::MockPlugin::new()
    .with_response("/payment_methods", 200, &json!({ "data": { "id": "pm_1" } }))
    .build();
client.create_payment_method(&json!({ "data": {} }))?;
assert_eq!(http.recorded_requests().len(), 1);
```
"#;

fn plugin_index() -> String {
    let Ok(catalog) = scion_plugin::PluginCatalog::builtin() else {
        return String::new();
    };
    format!(
        "\n## Index ({} plugins, tier in parentheses)\n{}",
        catalog.entries().len(),
        plugin_list(catalog)
    )
}

/// Renders the catalog as one line per category, with each slug's tier.
pub(crate) fn plugin_list(catalog: &scion_plugin::PluginCatalog) -> String {
    let mut out = String::new();
    for category in scion_plugin::Category::ALL {
        let slugs: Vec<String> = catalog
            .by_category(category)
            .iter()
            .map(|entry| format!("{}({})", entry.slug, entry.tier))
            .collect();
        out.push_str(&format!("- {category}: {}\n", slugs.join(" ")));
    }
    out
}

/// Generates Project Scion's machine-readable `llms.txt` reference covering every
/// `scion-ui` widget, `NodeBuilder` layout/style prop, `Copy` `Signal<T>` API,
/// `VirtualClock` rule, and `scion mcp` JSON-RPC tool.
pub fn generate_llms_txt() -> String {
    r#"# Project Scion — Machine-Readable API Reference (llms.txt)

## Architecture Invariants (Non-Negotiable)
- 100% standard Safe Rust user code: one dependency (`scion`, `default = ["full"]`) and one import (`use scion::prelude::*;`; the `scion-ui` facade's `scion_ui::prelude` is the same set). Full Rust syntax (`format!`, closures, iterators, traits, arbitrary Cargo crates).
- Display pacing (no hardcoded frame rates): `scion_core::display` publishes the panel ceiling (`UIScreen.maximumFramesPerSecond` / `Display.getSupportedModes()`), Low Power / Battery Saver and adaptive refresh; budgets are `1_000_000 / active_hz` us and a frame is dropped above budget x 1.15. Display links and Android frame-rate votes request the panel maximum only while timers, input, springs or shaders run, and stop when idle (LTPO / ARR panels drop); ambient shaders cap at 30Hz in Low Power. Drive animation with `rt.schedule_frame(|now_ms| ..)` or `scion_core::frame_loop(|now_ms| -> bool)` (once per presented frame), never a fixed step. Release velocity comes from coalesced (iOS) / historical (Android) touches via `scion_layout::motion::VelocityTracker`. Generated iOS `Info.plist`s carry `CADisableMinimumFrameDurationOnPhone`.
- Profiling (debug builds, or the `devtools` feature for optimized builds; compiled out of release): `ScionPerfOverlay::show()` floating native HUD (FPS, 60-frame green/amber/red sparkline, dropped frames, Rust+Taffy us, native mount ms, RAM; shake / three-finger tap / `scion.toml` `[dev] perf_overlay = true`). `scion devtools` = browser dashboard over a loopback WebSocket (frame timeline, slow-frame drilldown with route + MutationOp batch + spans, arena snapshot, tap-to-inspect with padding/margin/safe area/native class/signals, op stream, wasmi memory/fuel); `--json`, `--snapshot`, `--inspect <id>`, `--tui`. `scion bench [virtual_list_1000|theme_rebuild|hero_morph|glass_shader_scroll|motion_single|motion_swarm|scroll_motion_state|navigation_churn] [--platform ios|android|host] --max-p99-ms 8.33` reports P50/P95/P99/P99.9, dropped vsyncs (interval > budget x 1.15), the time spent stepping the motion engine, the framework's share of touch-to-render, process CPU (device runs) and peak RSS; apps opt in with `scion_ui::bench::mount_from_env(rt)`.
- Hooks on `UiContext` (all `&mut self`): `cx.use_state(v)` (useState), `cx.use_derived(|| ..)` (useMemo), `cx.use_effect(|| ..)` (useEffect; dependencies tracked automatically), `cx.use_query::<T>()` (async data), `cx.create_store::<B>(state)`, `cx.spawn(fut)`. Familiar names: `Row`/`Column`/`Stack`/`Spacer`/`Pressable`/`ScrollView`/`Modal`, `VirtualList::builder` (FlatList / ListView.builder), `VirtualGrid::builder`. See `docs/MIGRATION.md`.
- ZERO Swift/Kotlin transpilation, ZERO `.swift`/`.kt`/`.xcodeproj`/`build.gradle` files in user repos, ZERO proc-macros (`syn`/`quote`) in user code, ZERO nested generic widget types.
- Flat `SlotMap<NodeId, UiNode>` arena in `scion-core`; concrete `NodeBuilder<'_>` returned by every builder method.
- Single geometry authority: `scion-layout` (`taffy 0.16.1`) with physical DPI pixel snapping (`(v * scale_factor).round() / scale_factor`).
- Direct runtime OS views: UIKit (`objc2-ui-kit`) on iOS; single-call 3-buffer packed-array JNI (`FrameLayout`/`TextView`/`Button`/`EditText`/`ScrollView`/`SurfaceView`) on Android.

## Entry Points
```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    let count = rt.create_signal(0i32);
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.reactive_text(move || format!("Count: {}", count.get()));
            cx.button("Increment").on_tap(move || count.update(|n| *n += 1));
        });
    });
}

scion_ui::android_entry!(build_app); // Android cdylib JNI_OnLoad hook (no-op on iOS/desktop)
// In src/main.rs: fn main() { scion_ui::run_app(build_app); }
```

## Widgets (`UiContext<'_>` -> `NodeBuilder<'_>`)
| Method | `WidgetKind` | Native iOS View | Native Android View |
| --- | --- | --- | --- |
@COMPONENTS@| `cx.vstack(\|cx\| ...)` | `View` (`VStack`) | `UIView` | `FrameLayout` |
| `cx.hstack(\|cx\| ...)` | `View` (`HStack`) | `UIView` | `FrameLayout` |
| `cx.adaptive_stack(breakpoint_w, \|cx\| ...)` | `View` (`AdaptiveStack`) | `UIView` | `FrameLayout` |
| `cx.readable_container(max_w, \|cx\| ...)` | `View` (`VStack`, centered `max_w`) | `UIView` | `FrameLayout` |
| `cx.zstack(\|cx\| ...)` | `View` (`ZStack`) | `UIView` | `FrameLayout` |
| `cx.auto_grid(min_item_width, \|cx\| ...)` | `View` (`AutoGrid`) | `UIView` | `FrameLayout` |
| `cx.view(\|cx\| ...)` | `View` (`Box`) | `UIView` | `FrameLayout` |
| `virtual_list(cx, count, row_h, gap, height, \|cx, i\| ..)` | `LazyList` | `UIScrollView` | `ScrollView` |
| `cx.overlay(Signal<bool>, dismiss_on_backdrop, \|cx\| ...)` | `View` (`ZStack`, top-level portal) | `UIView` (above `UINavigationController`) | `FrameLayout` (above back stack) |

## `NodeBuilder<'_>` Modifiers (Layout, Responsive, Style, Animation, Accessibility, Events)
- Identity: `.id() -> NodeId`, `.tag(&str)`
- Layout: `.padding(Insets)`, `.padding_all(f32)`, `.gap(f32)`, `.width(impl Into<Dimension>)`, `.height(impl Into<Dimension>)`, `.width_pct(f32)`, `.height_pct(f32)`, `.min_width(impl Into<Dimension>)`, `.min_height(impl Into<Dimension>)`, `.max_width(impl Into<Dimension>)`, `.max_height(impl Into<Dimension>)`, `.aspect_ratio(f32)`, `.flex_grow(f32)`, `.flex_shrink(f32)`, `.flex_wrap(bool)`, `.wrap()`, `.align_items(Align)`, `.align_self(Align)`, `.justify_content(Justify)`, `.layout(LayoutStyle)`
- Responsive & Fluid: `.fluid_font(min, vw_pct, max)`, `.fluid_padding(min, vw_pct, max)`, `.fluid_gap(min, vw_pct, max)`, `.on_compact_narrow(\|s\| ...)`, `.on_compact(\|s\| ...)`, `.on_medium(\|s\| ...)`, `.on_expanded(\|s\| ...)`, `.on_landscape(\|s\| ...)`, `.on_portrait(\|s\| ...)`, `.responsive_rule(ResponsiveCondition, \|s\| ...)`
- Screen Insets: `.ignore_safe_area()`, `.avoid_keyboard(KeyboardBehavior::PadBottom | KeyboardBehavior::None)` (automatically applies top, bottom, and horizontal left/right landscape cutout insets)
- Typography: `.font_size(f32)`, `.font_weight(u16 | FontWeight::Regular|Medium|SemiBold|Bold)`, `.font_family(&str)` (a registered or installed family, or `"rounded" | "serif" | "monospace"`), `.line_height(multiple)`, `.letter_spacing(em)`, `.text_align(TextAlign::Start | Center | End)`, `.max_lines(u16)`, `.text_color(u32 /* 0xRRGGBBAA */)`, `.placeholder(&str)`
  - Bundle custom fonts: `rt.register_font(FontAsset { family, weight: FontWeight, bytes })` emits `MutationOp::RegisterFont`; reference via `.font_family("Inter")`, or `rt.set_default_font("Inter")` for the whole app. iOS (CoreText), Android (`Typeface`) and the web (`FontFace`) measure and draw with it; a guest (`scion dev`, OTA) measures its first frame before its fonts have arrived.
- Images: `ImageSource::Bytes(Vec<u8>) | Asset(String) | Url(String)`, `.content_mode(ContentMode::Cover | Contain | Fill)`, `.placeholder_color(u32 | Rgba)`, `.fallback_asset(&str)`
  - Remote `ImageSource::Url` is loaded through an injectable `ImageFetcher` (`MockImageFetcher` for tests / `scion verify`) feeding a bounded LRU `ImageCache` (default 32 MiB): `rt.set_image_fetcher(Arc<dyn ImageFetcher>)`, `rt.request_image(node, url) -> ImageLoadState::{Idle,Loading,Ready,Failed}`, `rt.poll_images()`. Concurrent requests for one URL are deduplicated; completions for unmounted nodes are cancelled; decoded bytes are delivered on the UI thread via the `MainThreadWaker`.
- OS-run transitions: `.transition(TransitionSpec::ease(duration_ms))` or `.transition(TransitionSpec::spring(duration_ms, damping, response))` — drives `UIViewPropertyAnimator` on iOS and `ViewPropertyAnimator` on Android, where a spring is an overshoot curve that ignores `response`; the web uses a CSS ease (instant `CATransaction::setDisableActions(true)` when omitted)
- Composable Rust motion (`scion::motion::*` / `scion::prelude`): `animate(node).translate_x(100.0).duration_bounce(0.4, 0.2).play() -> PlayHandle`, `.ease(Curve::ease_out(), 250)`, `.keyframes(Channel::ScaleX, &[(0.0, 1.0), (0.5, 1.15), (1.0, 1.0)], 300, Curve::ease_in_out())`, `.delay_ms(80)`, `.repeat_times(2)`, `.auto_reverse()`, `.on_complete(|finished| ...)`, plus `sequence([..])`, `parallel([..])`, `stagger(40, [..])`. One property owner (`finger > engine > platform`) arbitrates gestures, engine plays and style transitions across iOS, Android and Web with zero per-frame heap allocations; defaults use `SpringConfig::movement()` (slight overshoot) for spatial channels and `SpringConfig::effects()` (no overshoot) for opacity/color. Drive deterministically in host tests with `MotionHost::advance(&mut rt, ms)`.
- Accessibility (VoiceOver / TalkBack): `.semantics(SemanticsNode::new(SemanticsRole::Button).label(..).hint(..).disabled(bool))` sets everything at once, or `.a11y_label(&str)`, `.a11y_hint(&str)`, `.a11y_role(A11yRole::Button | Header | Text | Image | Input | Link | Tab | List | Alert | Switch | Checkbox | Radio | Slider | None)` (`scion verify` enforces labels & `44×44pt` hit targets on interactive controls)
  - A control you draw says its state with `.a11y_state(A11yState::checked(on) | selected(on) | expanded(on) | value("3 of 5"))`, or `patch.set_a11y_state(..)` in `.reactive(..)` when it changes. Native sliders and switches say their own.
  - Tree structure (`A11yTree`, wire op 40): `.a11y_group()` makes a container and its descendants one single item (joining visible non-hidden child text automatically when `.a11y_label` is omitted), `.a11y_modal()` traps VoiceOver / TalkBack / browser focus inside a visible overlay while keeping its children navigable (`cx.overlay(..)` enables this by default and supports VoiceOver escape / Web Escape), and `.a11y_hidden(true)` silences purely decorative views and icons.
- Long lists: `virtual_list` / `VirtualList::builder` recycle a ring of cells in Rust
  (`scion-ui/src/virtualize.rs`). `cx.lazy_list`, `.template_id` and `rt.update_list_item` are
  deprecated: no host ever ran the row builder, so such a list was always empty.
- Surface: `.background(u32 /* 0xRRGGBBAA */)`, `.corner_radius(f32)`, `.border(f32, u32)`, `.hidden(bool)`, `.opacity(f32)`, `.shadow(Shadow::new(color, y, blur))`, `.gradient(Gradient::linear(angle_deg, [colors]) | Gradient::radial(x, y, radius, [colors]))`, `.corners(Corners::TOP | Corners::ALL.without(..))`, `.elevated(theme, Elevation::Card | Raised | Overlay)` (a themed card, dock or dialog: fill, border, radius and shadow)
  - A box with a visible shadow does not clip its children; a picture, scroll view, list or web view always clips, so give its shadow to the box around it. `Corners` are physical left and right, not mirrored in RTL.
- Events: `.on_tap(\|\| ...)`, `.on_text_changed(\|String\| ...)`, `.on_submit(\|\| ...)`, `.on_long_press(\|\| ...)`, `.on_swipe(\|SwipeDirection::Left|Right|Up|Down\| ...)`, `.on_refresh(\|\| ...)`, `.on_value_changed(\|f32\| ...)`, `.on_event(EventKind, \|EventPayload\| ...)`
  - What fires: tap and long press on any node, on iOS, Android and web. The rest only from these: @EVENTS@. Binding one anywhere else panics in a debug build. Refresh is iOS only, so also give a refresh button. Swipe only for the system back gesture. `.on_pan` hears the drags of a node that has `.on_pan_motion(..)` as well. `EventKind::Scroll` fires on iOS when scrolling settles and on Android and the web while scrolling. `.on_text_changed` runs after the bound signal is updated.
- Controls: `.step(f32)`, `.control_enabled(bool)`, `.control_colors(active, track, thumb)` (`0` = the platform's own) on sliders, switches and spinners; `patch.set_control_value/_enabled/_colors(..)`. `slider` and `switch` write their signal. `.on_value_changed(..)` takes the place of that, so set the signal in it; a value you do not take over is put back on screen.
- Forms & Gestures: `.return_key_type(ReturnKeyType::Done|Next|Search|Send)` on `TextInput`; `.content_type(TextContent::Username|Password|NewPassword|OneTimeCode|CardNumber|Email|Phone|..)` lets the system fill a field in (saved passwords, message codes) and picks its keyboard, `.keyboard(Keyboard::Email|Number|Decimal|Phone|Url)` picks another, `.capitals(Capitals::Never|Words|Sentences|All)` and `.autocorrect(bool)` override what follows from those (all four on iOS and the web; Android does not read them yet); `.refreshing(Signal<bool>)` drives the native pull-to-refresh spinner (`UIRefreshControl`, iOS only) on `ScrollView` / `LazyList`.
- Reactivity: `.reactive(\|patch: &mut NodePatch<'_>\| ...)`
- Web content (iOS and Android; the web host uses a sandboxed `iframe` with no host allowlist and no navigation events): `WebViewConfig::new(url, WebViewPolicy::new(["accounts.example.com", "*.stripe.com"])?.with_callback("myapp://oauth")?)?` loads only `https` pages on those hosts. `.on_navigation(\|NavigationEvent { phase, url }\| ...)` reports `Started`, `Finished`, `Failed`, `Blocked` and `Callback` (OAuth redirects and 3-D Secure completion). Callback URLs can carry secrets, so do not log them.
- Embedded native views: register a factory (`scion_ios::register_platform_view` / `scion_android::register_platform_view`, or `register_platform_view_with(slot, PlatformViewHandlers { create, update, unmount })` for typed params and lifecycle callbacks), mount it with `cx.platform_view("slot")` / `cx.platform_view_with("slot", params_json)` and give it a size. A changed params string emits `MutationOp::UpdatePlatformView`; `.gesture_ownership(GestureOwnership::ScionFirst | HostFirst)` decides whether Scion scroll views or the native view win a touch sequence. `rt.platform_view_state(id)` gives its bounds, clip and visibility; `.on_dispose(\|\| ...)` runs when it is removed.
- E2E identity: `.test_id("checkout.pay")` sets `accessibilityIdentifier` on iOS, the view tag plus `resource-id` (`<package>:id/checkout.pay`) on Android and `data-testid` on the web, carried in `MutationOp::SetAccessibility` next to (never instead of) the spoken `.a11y_label`.
- Brownfield embedding (`scion::brownfield`): `register_screen(name, builder)` publishes a screen; `host_props()` reads the JSON props the host passed; `emit_event(name, payload_json)` sends a typed event back. Hosts mount `ScionViewController` (`scion_embed_view_controller(entry, props_json)`, `scion_embed_set_event_sink`, `scion_embed_set_crash_sink`) on iOS or `ScionFragment.newInstance(entry, propsJson)` + `setEventListener` / `ScionHost.setCrashListener` on Android. One Scion runtime per process.
- FFI panic firewall: every JNI native and UIKit callback funnel runs through `scion_core::crash::guard_mut`; a panic becomes a `CrashReport { entry_point, message, file, line, thread }` delivered to the host's crash listener instead of aborting. `scion build --release --platform <ios|android>` keeps the shipped binary stripped and writes `dist/symbols/` (`.dSYM`, unstripped `.so`, `manifest.json`) for symbolication.
- Raw OS View Escape Hatch: `.with_native_view(\|view: &mut dyn Any\| ...)` (`Retained<UIView>` on iOS)

## Native Stack, Tabs & Bottom Sheet Router (`scion_router::Router<R>`)
- Implement `Route` (`route_id`, optional `title`, optional `parse_deep_link(&str) -> Option<Self>`), and list every screen in `Route::every_route() -> Vec<RouteFixture<Self>>`, which is what `scion verify` opens: `Self::Home.into()`, `RouteFixture::new(Self::Product(1))` with `.signed_out()`, `.modal()`, `.deep_link(url)`, `.state(ScreenState::Empty).prepare(\|rt\| ...)` or `.unsupported("why")`. Without the list only the launch screen is verified, and the report says so.
- Create once with `Router::new(&rt, Home)` or `Router::with_tabs(&rt, vec![Home, Feed])` (backed by `Store<RouterBloc<R>>`, `Copy` handle).
- Navigate cleanly: `router.push(route)`, `router.pop()`, `router.replace(route)`, `router.switch_tab(idx)`, `router.present_sheet("filters", vec![0.5, 1.0])`, `router.dismiss_sheet()`, `router.handle_deep_link("app://profile/1")`.
- Fine-grained selectors: `router.select_current()`, `router.select_tab()`, `router.select_sheet_id()`.
- Render the current screen from `router.select_current()` and sheets with `BottomSheet`. `router.flush_to_runtime(&mut rt)` emits `PushRoute`, `PopRoute`, `PresentSheet` and `DismissSheet`, which carry no content: iOS ignores the push and the pop and opens its native sheet around a `BottomSheet::mount_content`, and the web ignores all four.
- Auth gate: `router.gate(predicate_fn, fallback_route)` switches the active view to `fallback_route` while `predicate_fn() == false` (saving the primary stack) and restores it when `true`; re-check after sign-in/out with `router.refresh_gate()`, query with `router.is_gated()`.
- Typed deep-link patterns (no macros): `DeepLinkTable::new().link0("cart", || Cart).link1("products/{id}", |id: u64| Product(id)).link2("orders/{id}/items/{sku}", |id: u64, sku: String| ...)`; resolve with `table.resolve_url("lippie://products/42")`. Capture types via `FromSegment`: `String`, `i64`, `u64`, `bool`. `scion ship` auto-emits `CFBundleURLTypes` / `<intent-filter>` from `[links]` in `scion.toml`.

## Tier-A `scion-platform` Native APIs & Zero-Gradle Plugins (`scion-plugin.toml`)
- `SecureStorage` has native backends (Keychain / Android KeyStore).
- Interface only: Scion ships at most a debug mock (`Mock*`) and no iOS or Android implementation of these traits. Bring your own, or use the module named: `Location` (`sdk::location`), `CameraCapture` and `QrScanner` (`sdk::camera`), `Biometrics` (`sdk::biometrics`), `PushToken` (`sdk::push`), `PhotoPicker` (`sdk::photos`), `ShareSheet` (`sdk::share`), `Clipboard` (`sdk::clipboard`), `Haptics` (`sdk::haptics`), `http::Api` (`scion::net`), `WebAuth` (a `cx.web_view` with a callback URL), `DeepLinks` (pass the URL to `Router::handle_deep_link`).
- Declarative `scion-plugin.toml` manifests (in project root, `plugins/*/scion-plugin.toml` or `.scion/plugins/*/scion-plugin.toml`) declare `[ios.info_plist]`, `[ios.entitlements]`, `xcframework_url`+`xcframework_sha256`, and `[android]` `permissions`, `activities`, `aar_url`+`aar_sha256`, cached in `~/.scion/cache/plugins/` and merged into `Info.plist` / `AndroidManifest.xml` in pure Rust during `scion dev` and `scion ship`.

## Responsive Design System (`Viewport`, `FluidValue`, `ThemeStyle`)
- `Orientation::Portrait` (`height >= width`) | `Orientation::Landscape` (`width > height`)
- `SizeTier::CompactNarrow` (`< 360pt`) | `Compact` (`360..600pt`) | `Medium` (`600..840pt`) | `Expanded` (`>= 840pt`)
- `SizeClass::Compact` (`< 600pt`) | `Medium` (`600..840pt`) | `Expanded` (`>= 840pt`)
- `Viewport::usable_width()` (`width - safe_insets.left - safe_insets.right`) & `Viewport::usable_height()` (accounts for `safe_insets` + `keyboard_height`)
- `FluidValue { min, vw_percent, max }.resolve(&viewport)` -> smooth `clamp(min, width * vw_percent / 100.0, max)`
- `ThemeStyle::Unified` (default cross-OS visual parity) | `ThemeStyle::PlatformNative` on `Runtime` / `UiContext`
- Overflow-safe `HStack`: `Text`, `TextInput`, and flex-growing children default to `min_width = 0.0` + `flex_shrink = 1.0` so narrow `320pt`–`360pt` screens wrap cleanly without pushing siblings off-screen.

## Copy Reactive Signals (`Signal<T>`) vs. BLoC State Management (`Store<B>`)
- **Use `Signal<T>`** for local, ephemeral UI state (text input buffers, toggle flags, hover/focus, single-screen counters):
  - `Signal<T>` is `Copy` even when `T: !Copy` (e.g., `Signal<String>`).
  - Allocate: `let s = rt.create_signal(initial);` or `cx.create_signal(initial)`
  - Read (tracks active reactive `NodeId`): `s.get()`, `s.with(\|v\| ...)` (untracked: `get_untracked`, `with_untracked`)
  - Write (marks ONLY subscribed `NodeId`s dirty): `s.set(val)`, `s.set_if_changed(val)`, `s.update(\|v\| ...)`
- **Use `Store<B>` (`Bloc`)** for shared business logic, multi-step workflows, timers/debounced search, and auditable unidirectional state machines:
  - Implement `Bloc`: `fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event>`
  - Register once: `let store = cx.create_store::<MyBloc>(initial);` (or `create_debug_store` for `Debug` snapshots in `scion mcp`); look up anywhere with zero provider nesting via `let store = cx.use_store::<MyBloc>();`.
  - Dispatch from any callback with zero `Rc::clone`: `move \|\| store.dispatch(MyEvent::Submit)` (read full state via `store.with_state(\|s\| ...)`).
  - Post-mutation hook: `store.then_if(event, \|s\| s.is_ready, move \|\| router.replace(Home))` dispatches `event` then runs the callback only if the predicate holds against the resulting state (clean navigation after a successful mutation).
  - Fine-grained slices: `let count = store.select(\|s\| s.count);` returns a `Copy` `Selector<T>` (`PartialEq` diffed — mutating unrelated state fields marks ZERO unsubscribed `NodeId`s dirty).
  - Declarative `Effect<E>`: `Effect::none()`, `Effect::emit(ev)`, `Effect::batch(vec![...])`, `Effect::delay(ms, ev)` (`VirtualClock`), `Effect::debounce(key, ms, ev)` (`VirtualClock`), `Effect::custom(\|ctx\| ...)` (escape hatch calling `ctx.dispatch(ev)` or `ctx.dispatcher()`), `Effect::task(\|handle: TaskHandle<E>\| ...)` (executor-agnostic background work; `E: Send`).
  - Middleware: `cx.add_store_observer(observer)` implementing `StoreObserver` (`on_event`, `on_transition`).

## Thread-Safe Main-Loop Wakeup & Executor-Agnostic Async Tasks
- `Effect::task(\|handle: TaskHandle<E>\| ...)` runs background work off the UI thread (no mandatory `tokio`); call `handle.dispatch(event)` from any thread to feed a typed `Event` back into `Store<B>::reduce`. Events cross the boundary type-erased and are re-dispatched on the UI thread, so `B::Event: Send` is required only at the task call site.
- Platform hosts register a `MainThreadWaker` (`Send + Sync`) via `rt.set_waker(Arc<dyn MainThreadWaker>)` — GCD `dispatch_async_f` (iOS), `Handler(Looper.getMainLooper()).post` (Android), microtask / `requestAnimationFrame` (Web). Background dispatches enqueue onto a thread-safe inbox and call `waker.wake()` with zero polling timers.
- `rt.set_task_spawner(Arc<dyn Fn(Box<dyn FnOnce()+Send>)+Send+Sync>)` injects the background executor (`std::thread`, GCD global queue, …); with none set, tasks run inline for deterministic headless execution.
- Drain on the UI thread (and deterministically under `scion verify` / `scion mcp` / tests): `rt.drain_inbox() -> usize`; inspect queue depth with `rt.pending_tasks()`. Obtain a standalone `TaskHandle<B::Event>` for platform bridges via `rt.async_task_handle(store)`.

## Form Focus & Keyboard Avoidance (`FocusManager`)
- `rt.focus(node)`, `rt.blur()`, `rt.focus_next() -> Option<NodeId>`, `rt.focused_node() -> Option<NodeId>` emit `MutationOp::SetFocus(Option<NodeId>)` mapped to `becomeFirstResponder`/`resignFirstResponder` (iOS), and `requestFocus` + `InputMethodManager` (Android), and `focus`/`blur` (web). Mounted `TextInput`s auto-register into the focus traversal order.
- Keyboard-overlap avoidance math: `keyboard_avoidance_offset(field_bottom, viewport_height, keyboard_height, margin) -> f32` returns how far a `ScrollView` must scroll up so a focused field's bottom edge plus `KEYBOARD_AVOIDANCE_MARGIN` clears the keyboard top; returns `0.0` when the keyboard is hidden or the field is already clear.

## 120–200 FPS Engine, GPU Animations & Everyday Primitives
- GPU paint-only fast path: `rt.set_transform(node, Transform { translate_x, translate_y, scale_x, scale_y, rotation_rad, opacity })` emits `MutationOp::SetTransform` WITHOUT a `taffy` layout pass (`DirtyKind::PaintOnly`) -> `CALayer` `CATransform3D`/`opacity` on iOS, hardware `RenderNode` on Android. Also `.transform(Transform)` builder.
- Interruptible velocity-retaining springs: `SpringSpec { mass, stiffness, damping, initial_velocity }` (`.snappy()`, `.with_velocity(v)`, `.angular_frequency()`, `.damping_ratio()`); play one with `animate(node).translate_x(..).spring(SpringConfig::from_spec(spec))`. `.spring(..)` on a node builder is deprecated: no host reads it. A grabbed/retargeted spring keeps its instantaneous velocity.
- Interactive pan gestures: `.on_pan_motion(PanMotionConfig::new(axis).bounds_x(..).snap_x(vec![..]))` on iOS, Android and web. `.on_pan` moves nothing: it receives the `PanEvent`s of the drag of a node that also has `.on_pan_motion(..)`. What has to move with the dragged node follows it: `.follows(source, Channel::TranslateY, vec![ScrollStop::new(Channel::Opacity, input, output)])`. Deterministic axis lock via `lock_pan_axis(dx, dy, slop) -> PanAxis::{Horizontal, Vertical, Undecided}` so horizontal carousels nested in vertical lists never drop touches.
- Shared-element hero transitions: `.hero(key)` on both ends, then `hero::morph(from_key, to_key)` right after the change that reveals the destination (iOS, Android and web; the web flies position and scale and leaves the corner radius). Between two screens: `hero::push(router, card_key, route)` instead of `router.push(route)`, and `.hero_of_page()` on the page's picture: the page grows out of the card, follows a finger from the leading edge, and goes back into the card (iOS and Android; elsewhere an ordinary push).
- Bars above the keyboard: `.avoid_keyboard(KeyboardBehavior::PadBottom)` on the screen pads its bottom by the keyboard's height, which lifts a bar laid out at the bottom.
- Loading skeletons: `cx.shimmer()` (`WidgetKind::Shimmer`; animated on iOS and Android, a still block on the web, so give it a background); staggered entrances `.entrance_stagger(index, delay_ms)`; haptics on a tap, a switch or a slider's step `.haptic(HapticStyle::{Light, Medium, Heavy, Selection, Success, Warning})` and `rt.perform_haptic(style)` (iOS and Android) -> `MutationOp::PerformHaptic`.
- Progress: `cx.progress_bar(ProgressValue::Determinate(f32) | Indeterminate)` (`WidgetKind::ProgressBar`; indeterminate is a still bar on iOS); `rt.set_progress(node, value)` -> `MutationOp::SetProgress`.
- Screen lifecycle: `.on_appear(|| ...)` fires once on first mount (kick off data loads).
- Localization: `tr!("key")` -> `tr_lookup` against the active `LocaleStore`; `register_translations(locale, pairs)`, `set_locale(locale)`, `current_locale()`.

## Declarative Async Data (`Query<T>`)
- `let q = cx.use_query::<T>();` (a hook; `Query::<T>::new(&rt)` outside a build) holds a reactive `Signal<QueryState<T>>`. `QueryState<T>::{Idle, Loading, Ready(T), Stale(T), Error(String)}` (`.value()`, `.is_fetching()`).
- `q.load(cx, || async { .. })` asks once and ends as `Ready` or `Error`; `q.load_with_retry(cx, retries, base_delay_ms, ..)` asks again after an error. Call it beside `use_query`. `q.state()` (reactive read) / `q.state_untracked()`. A refetch keeps a prior `Ready(v)` as `Stale(v)` (stale-while-revalidate).
- For an answer that comes another way (an `Effect::task`): `q.begin_load()`, then `q.resolve(value)` -> `Ready`, or `q.fail(msg)` -> the cached `Ready(v)`, else `Error`. `begin_load`, `refetch` and `invalidate` only change the state; they ask nobody, so without the second call the screen loads for ever.

## Persistent Storage (`scion_platform::storage`)
- Typed key-value: `storage::kv()` (app data dir; `storage::kv_at(dir)` for scoped/test stores) with `set<T: Serialize>(key, &T)`, `get<T: DeserializeOwned>(key) -> Result<Option<T>, StorageError>`, `remove(key)`, `contains(key) -> Result<bool, StorageError>`. An `Err` of `get` is a value that is there and cannot be read, or a folder that is not known yet (`StorageError::NoFolder`): do not take it for an empty one with `.ok()`. What `get` could not read, the next `set` of that key puts aside, one for each key; `put_aside::<OldType>(key)` gives it back, and `remove(key)` deletes both.
- Versioned SQLite (feature `sqlite`): `storage::open_db(name, &[migration_sql])` opens a WAL `rusqlite::Connection`, applying migrations tracked by `PRAGMA user_version`. `sdk::sqlite::Database::migrate(&[..])` does the same for the typed one.
- A document nobody may lose (`kv()` does for a setting): `SaveFile::new(dir, key, version_key, 1)`, `.load::<T>()` -> `Loaded::{Missing, Found(T), Unusable(StorageFault)}`, `.save(&T)`. It copies what it cannot read before replacing it. A new shape: raise the version and add `.upgrade(|from, saved| ..)`, which makes version `from + 1` of a `serde_json::Value`.

## HTTP Interface (`scion_platform::http`) & Device Capabilities
- `http::Api` trait (`fn send(&self, HttpRequest) -> Result<HttpResponse, PlatformError>`) is an interface only: Scion ships `MockHttp` for debug builds and no native implementation. For requests use `scion::net`; implement `http::Api` only for the generated Tier A plugin clients. `send` is blocking: run it inside an `Effect::task` so decoded responses flow back into `Store<B>` via the `MainThreadWaker`. `MockHttp::new().with_response(url, status, body)/.with_failure(url, err)` scripts deterministic responses and records requests for host tests / `scion verify`.
- `HttpRequest::get(url)/.post(url, body)/.header(k, v)` builders; `HttpMethod::{Get,Post,Put,Patch,Delete,Head}`; `HttpResponse { status, headers, body }.is_success()`.
- `QrScanner`, `PhotoPicker` and `ShareSheet` are interfaces with a debug mock only. Use `sdk::camera`, `sdk::photos` and `sdk::share`, which have iOS and Android backends.

## Networking (`scion::net`, default `net` feature)
- `cx.spawn(fut)` runs `fut` on the UI-thread executor (`Runtime::spawn_local` / `cancel_task` / `live_tasks`); a task spawned in a container is dropped, cancelling its in-flight requests, when that container is removed. Wakeups go through `MainThreadWaker` (main dispatch queue / `Looper`), never the display link.
- `fetch(Request::get|post|put|patch|delete(url).header(k, v).json(&v)?.timeout(d)).await -> Result<Response, NetError>`; `Response { status, headers, body }.ok()/.header()/.text()/.json::<T>()`. `timeout` is a connect/idle limit. `Debug` of a request or response leaves out header values, the query and the body.
- `Client::new(base)` is one server: `api.json(api.get("/items").query("q", text)).await -> Result<T, Failure>`, `api.set_header("Authorization", Some(..))`. It ends every request after 45 s, sends identical reads once, and asks again (3 attempts) only after a clear no and only where arriving twice does no harm; a POST needs `.idempotency_key(key)`. No answer is `Inconclusive` and is never sent again by itself; a server that was not reached is `Blocked`. `NetError::outcome(method)` says the same for a plain `fetch`.
- Work offline: `storage::sync::Replica` keeps the server's data and the changes that wait; the app sends them with `Idempotency-Key`.
- `sse(request)` -> `SseStream`; `stream.next().await -> Option<Result<SseEvent { event, data, id }, NetError>>`. `ws::connect(url)? -> WebSocket` with `send_text/send_binary` and `next().await -> Option<Result<Message, NetError>>`; dropping a stream or socket closes it.
- Transports: iOS `NSURLSession` (HTTP/2, HTTP/3 via Alt-Svc, `URLSessionWebSocketTask`), Android `ScionNet` (`HttpURLConnection` + RFC 6455 over the platform `SSLSocket`), host `http://`/`ws://` for previews and tests. OTA guests reach the same transport through `scion_net::bridge` (`host_net` / `scion_net_deliver`), so AOT and `wasmi` builds run identical code; `OtaSession::with_network(false)` turns it off.

## Hot Reload (`scion dev`, debug builds only)
- `scion dev [--device sim|ios|android|<host:port>] [--package <app>]` builds and launches the app with the `hot-reload` feature (`scion-ui/hot-reload` / `scion/hot-reload`), connects to its `DevTools` socket (port 9339) and takes single keystrokes: `r` hot reload (state kept), `R` hot restart (state reset, runs from `main()`), `p` perf HUD, `d` `DevTools` dashboard, `c` clear, `q` / `Ctrl+C` quit. Saving a `.rs` file reloads (120ms debounce); `*.tokens.json` / `tokens/*.json` (theme token names such as `accent`, `radius_card`, `l`; colors `#RRGGBB[AA]`, sizes in points) and `*.metal` (whole library, iOS) / `<preset>.agsl` (`aurora|ripple|foil|grain` `main`, Android 13+) patch live with no Rust compile. Each action prints `Hot reloaded in 640ms (compile 590ms · transfer 12ms · apply 38ms · preserved 14 signals)`. `--keys rR` runs keys non-interactively and exits (CI, agents); `--no-install` attaches to a running app; `--guest <pkg>` uses a package that already exports `scion_init` instead of the generated thin guest (`export_guest_app!(app::build_app)`, `--entry` / `scion.toml` `[dev] entry`).
- Reloads run the new code as a `wasmi` guest. State never survives as raw linear memory: every signal is keyed by `(nearest user-tagged ancestor or "app", creation order, type)` and its value captured through a codec (scalars, `String`, `Option`/`Vec` of them built in; `hot::register_codec` / `register_serde` for your own types). After the fresh build, matching values are restored before the first frame; a changed type, a value that no longer decodes, or a removed hook falls back to the initial value with one concise warning. Routers keep their tab stacks (`Route::from_route_id`, default `parse_deep_link`). The first frame is diffed against the mounted views (`hot::reconcile`): surviving views are kept and patched in place, recreated scroll containers get their offset back, so nothing flashes.
- Before a swap the old code is torn down at a frame boundary: `cx.spawn` tasks, timers and frame loops are cancelled and the old guest's network bridge cancels its open requests and sockets. A guest that fails to build or traps keeps the previous code running and shows a dismissible native error banner with the Rust file:line (panics are located through a guest panic hook); the next clean build removes it.
- Everything above is compiled only into debug builds (or `devtools` builds): release binaries have no reload transport, snapshot exports or banner. The device socket binds loopback; a physical iPhone over Wi-Fi needs `SCION_DEVTOOLS_BIND=<ip>` and a `SCION_DEV_TOKEN` of 16+ characters in the app's environment and `scion dev --host <ip> --token <token>` (USB: `iproxy`, Android: `adb forward`, both done for you).

## Scion Go — Live Device Preview (`scion go`)
- `scion go [package] [--host <ip>] [--port <n>] [--once]` is `scion dev --qr`: it builds the wasm guest, serves it with a SHA-256 manifest under an unguessable path until Ctrl+C, and prints a QR code that the Scion Go app (`apps/scion-go`) scans. The phone previews over Wi-Fi with no `.ipa`/`.apk` rebuild; an Android phone can use the cable with `--host 127.0.0.1` and `adb reverse tcp:8787 tcp:8787`. It does not watch the sources: run it again after an edit, or use `scion dev` for hot reload.

## Security Model & Secrets (Non-Negotiable)
- **Secrets never in plaintext storage.** Store tokens, passwords, API keys, and refresh tokens in `scion_platform::SecureStorage` (the iOS Keychain; on Android, AES-256-GCM under a key in the Android Keystore) — NOT in `storage::kv()`, which is plaintext app-data. `scion check` emits `SCION008` (error) when a sensitive key name (`token`, `secret`, `password`, `api_key`, `private_key`, `refresh_token`) is written via `storage::kv()`.
- **`Redacted<T>` (`scion_core::Redacted`)** wraps a secret so its `Debug`/`Display` render `"[REDACTED]"` while equality, ordering, hashing, and `Deref` access still operate on the inner value. Wrapping a secret in a `Store`/`Signal` state field guarantees it is masked in `scion mcp` `get_stores` and `StoreDebugSnapshot` even in debug builds; read the real value explicitly with `.expose()` / `.into_inner()`.
- **OTA trust boundary (native vs. Wasm).** Native AOT Rust (`scion-ios`/`scion-android`) is fully trusted. A `scion-ota` `.wasm` hotfix is UNTRUSTED code: it runs only inside the `wasmi` pure interpreter (zero JIT) behind five sandboxed host imports (`host_measure_text`, `host_emit_effect`, `host_log`, `host_net`, and `host_storage`, which answers a guest inside a phone app that nothing is kept) — never raw `objc2`, `JNIEnv`, or `.with_native_view`. It runs in debug builds and development hosts only. The Ed25519 signature covers the app id, channel, version, minimum native version, ABI, payload hash and size, and issue and expiry time; all are checked at installation and at every start. The version must have the native app's major version and exceed it and every version seen on the channel, and a seen version is accepted again only with the same SHA-256. See `docs/OTA_SECURITY.md`.
- **`OtaLimits` sandbox caps** (`scion_ota::OtaLimits`, configurable via `OtaManager::with_limits`): `fuel_per_dispatch` (default `5_000_000` wasmi fuel units; CPU bound per frame), `memory_pages` (default `256` pages = 16 MiB linear-memory cap), and `max_ops_per_frame` (default `10_000` `MutationOp`s). On fuel/memory/op-cap exhaustion the interpreter aborts the call cleanly and the host falls back to native AOT Rust — never a freeze or OOM.
- **What an agent sees.** `scion mcp` shows `[REDACTED]` for what is typed into a masked field, for store fields and events named after a secret, for credentials in the files it searches, and for the passwords in its own environment. A password that the user reveals on screen is shown. Keep secrets in `Redacted<T>` all the same.
- **Loopback lock & bearer auth.** `scion mcp` and `scion web dev` bind to `127.0.0.1` by default. A non-loopback `--host` prints a random 32-byte hex `SCION_MCP_TOKEN` and rejects any request without a matching `Authorization: Bearer <token>` header (HTTP `401`). `scion web build --release` ships zero inspection/synthetic-input bridge hooks (`window.scionAgent` is gated behind debug builds / `--dev-bridge`).
- **Supply-chain integrity.** `scion-plugin.toml` / `scion.lock` artifact URLs must be `https://`; a lowercase SHA-256 digest is mandatory; runner SDKs and `.scion-pkg` archives support a detached Ed25519 `.sig`. Archive extraction (`.aar`/`.xcframework`/`.ipa`/`.apk`) rejects Zip-Slip entries (`..`, absolute/rooted paths, Windows drive prefixes, escaping symlinks) before caching under `~/.scion/cache/`.

## Pluggable Fast Dev Backend
- `scion dev` / `scion check` accept `--backend auto|flint|cranelift|llvm`. `auto` detects `flint` (LLVM-free C backend) or `rustc_codegen_cranelift` on `PATH` for sub-second host builds, else falls back to `cargo` (LLVM). `scion ship` / `scion ota build` stay strictly on LLVM (`opt-level="z"`, LTO, 16 KB Android page alignment).

## Build Cache & Disk Usage (`scion cache`)
- Every `scion` build goes to `~/.scion/cache/target/v<scion version>`, shared by all projects; wasm guests go to `~/.scion/cache/wasm-target`. Do not create per-project target directories. Opt out with `CARGO_TARGET_DIR=<dir>` or `SCION_LOCAL_TARGET=1` (project `target/`).
- `sccache` is off by default, even when installed. Opt in with `SCION_SCCACHE=1`; an already configured `rustc-wrapper` always wins.
- Out of disk? Run `scion cache status`, then `scion cache prune --dry-run`, then `scion cache prune`. Never `rm -rf ~/.scion`: it holds the debug keystore and pinned plugins.
- After `scion ship` and `scion clean`, a background prune runs if `~/.scion/cache` exceeds `SCION_CACHE_MAX_GB` (default `8`; `0` disables it).

## AI (`scion-ai`)
- Unified `LlmEngine: Send + Sync` trait: `stream_chat(req: ChatRequest, cancel: CancelToken, on_chunk: Box<dyn FnMut(StreamChunk)+Send>) -> Result<CompletionStats, AiError>`, `embed(&[&str]) -> Result<Vec<Vec<f32>>, AiError>`, `capabilities() -> EngineCapabilities { context_window, accelerator: AppleFoundationModels|Metal|Vulkan|CpuNeon|Remote, estimated_ram_bytes, ready: Result<(), AiError> }`.
- Engines: `RemoteOpenAiEngine` (feature `remote-openai`, default) answers from any OpenAI-compatible server. `AppleFoundationModelsEngine` (`apple-foundation-models`) and `LlamaEngine` (`local-llama`) are **unsupported**: their `ready` is `Err(AiError::Unsupported(..))`. There is no on-device model in Scion yet.
- `ChatRequest` carries `thinking_budget: Option<u32>` (the router's measure of a heavy request; the remote protocol has no field for it), `max_tokens` and `silence_limit` (default 60 s). The remote engine refuses a request with `tools` as `Unsupported`. `StreamChunk::{ThinkingDelta(String), Token(String), ToolCall { id, name, arguments_json }, Done(CompletionStats), Failed(AiError)}`; `ChatRole::{System,User,Assistant,Tool}`; `ToolSpec { name, description, schema_json }`.
- `AiError::{Failed, Unsupported, NotExecuted, Blocked, Inconclusive}` (`.message()`, `.may_retry()`: only after `Failed`). A refused connection is `Blocked`; silence, a lost connection and a cut-off answer are `Inconclusive`.
- `AiEffect::stream_chat(engine: Arc<dyn LlmEngine>, req, cancel, map_chunk)` returns an `Effect<E>` built on `Effect::task` + `MainThreadWaker`: a background thread pushes deltas into `Store<B>::reduce`, and the last one is always `Done` or `Failed`. `CancelToken::cancel()` ends it. Number the requests and ignore chunks with an old number.
- `HybridRouterEngine::new(chain).with_heavy_reasoning_escalation(true)` asks engines in order and goes on when one is not ready or says no before its first chunk; it never joins two answers and never asks again after `Inconclusive`. A high `thinking_budget` starts at a `Remote` engine. `MockLlmEngine` is the deterministic host/test engine; `.failing_with(why)` scripts a failure.
- `HostEffectKind::AiChatStream` / `AiEmbed` (`host_emit_effect`) are the wire format for a `.wasm` guest that asks its host. No host in Scion answers them yet.
- For the day a local engine exists: `ModelManager::install_bytes` checks the SHA-256 of model bytes the app downloaded before it puts the file in place, and `DeviceMemoryGuard::new(DeviceMemoryProfile::new(total, available))` recommends a `QuantTier` and an `n_ctx` for memory figures the app supplies. Nothing in Scion loads a model file.
- `scion ai init` sets up nothing and exits with an error that says why: the remote engine and the router need no setup, and the on-device engines are unsupported. It used to write a `scion-plugin.toml` that named native archives nobody has published, and the increased-memory entitlement, which a store build was then signed for; take that entitlement out again if an earlier run left it.

## Overlay Portals (`cx.overlay`)
- `cx.overlay(visible: Signal<bool>, dismiss_on_backdrop: bool, \|cx\| ...)` renders a top-level portal above the active `Router` stack (Toasts, Alert Dialogs, Popovers) with no z-index fighting, emitting `MutationOp::PresentOverlay` / `DismissOverlay`. Visibility is reactive on `visible`; tapping the backdrop sets `visible = false` when `dismiss_on_backdrop` is set.

## Dimension, Alignment & Scroll Axes
- `Dimension::Auto | Dimension::Px(f32) | Dimension::Percent(f32)` (`f32` converts into `Dimension::Px`)
- `Align::Stretch | Start | Center | End`
- `Justify::Start | Center | End | SpaceBetween | SpaceAround | SpaceEvenly`
- `ScrollAxis::Vertical | Horizontal | Both`

## Deterministic `VirtualClock`
- Never call `std::thread::sleep` in tests or UI logic.
- Schedule timers via `rt.schedule_after(ms, cb)`, `rt.schedule_interval(ms, cb)`, `rt.schedule_debounce(key, ms, cb)`.
- Fast-forward deterministic time in 0ms wall time via `rt.advance_clock(ms)` or MCP `advance_clock`.

## CLI & MCP Tools (`scion`)
- `scion web build|dev PACKAGE [DIR]` packages a Wasm screen as a standalone browser preview.
- `scion go [PACKAGE] [--host <ip>] [--port <n>]` serves the wasm preview on the LAN and prints a QR code for the Scion Go app.
- `scion ota keygen` creates the signing and public key files. Keep the private key outside source control. Embed the public key in the native release.
- `scion ota build PACKAGE VERSION DIR` signs a screen hotfix using SCION_SIGNING_KEY_FILE against the last shipped scion-abi.lock. Use SCION_PUBLIC_KEY_FILE with `scion ota verify DIR`. Ship native capabilities, permissions, and ABI changes through store review. Interpretation and signing alone do not establish store approval.
- `scion new <name>` — scaffold minimal Safe Rust app + `.mcp.json`
- `scion new feature <name>` / `scion new screen <name> [--feature <name>]` — in that app: a feature crate with a screen, a test and a tab, or one more screen and its test
- `scion lock [--dir <app>]` — after a `Cargo.toml` was edited by hand: brings `Cargo.lock` along and lists what comes in. `scion new` and `scion plugin add` do it themselves; no build does, and every build refuses a stale one
- `scion doctor [--dir <path>] [--json]` — verify iOS/Android toolchains + exact fix commands, then audit the app against store rules: 16 KB ELF pages, `android:exported` and SDK levels, `Info.plist`, `PrivacyInfo.xcprivacy` required-reason APIs, entitlements. `scion ship` runs it as a gate and adds the built Mach-O's `LC_BUILD_VERSION`
- `scion docs --write` — regenerate `ARCHITECTURE.md` and `llms.txt` from the crates, plugin catalog and lints
- `scion check [path] [--strict] [--static-only] [--json]` — static guardrail & `cargo check` diagnostics. Rules: SCION001-008 (safe-Rust/no-Gradle-Xcode/assets/secrets) plus anti-slop & DDD lints SCION009 (no raw hex colors in UI modules), SCION010 (no float money / domain floats — use `i64` minor units), SCION011 (4-state `Query<T>`, and lists built with `virtual_list` — `lazy_list` draws no rows), SCION012 (pure `domain-*` crates: no `scion_*`/IO imports), SCION013 (`--strict` only: `ARCHITECTURE.md` / `llms.txt` match the code), SCION014-015 (`cargo check` itself), SCION016 (`--strict` only: built iOS release binaries link no `wasmi` interpreter, dynamic code loader or DevTools server, and are what the current source builds; `scion ship` audits the finished `.ipa`/`.apk`/`.aab` the same way and reports each SHA-256), and the production-hygiene audit SCION017 (no `.unwrap()` / `.expect()` outside tests), SCION018 (`unsafe` needs a `// SAFETY:` comment), SCION019 (`#[allow]` needs a `reason`), SCION020 (no blocking calls in `async` files), SCION025 (system symbols that only iOS can draw), SCION034 (an app with a gate or a sign-in calls `signed_out()`), SCION035 (handlers for buttons, silent pushes, tasks and transfers are registered in `on_launch`, which `android_entry!` names and `main.rs` calls), the layering rules SCION026-SCION027 (a crate declares its architectural layer, and its dependencies obey that layer's table; the modules inside a crate are held to the same table, by their name or by `[package.metadata.scion.modules]`), SCION028 (every manifest, setting and source file could be read: a rule that did not see the whole project fails), and two limits a project sets for itself in `[workspace.metadata.scion.limits]`: SCION029 (`module_cycles`: modules of a crate that use each other in a circle) and SCION030 (`file_lines`: a source file longer than that). Where no limit is set the receipt says `skipped`, not `pass`. The receipt names each directory the rules did not read (`not_read`). `cargo check` compiles for this computer only: code for iOS and Android is `not-executed` in the receipt (`cargo_check_devices`). Output ends with a gate receipt: git tree, tools found, every check run or skipped; status `PASS` / `FAIL` / `DEGRADED` (a missing Android SDK or Xcode never passes silently; `--require-tools` fails it)
- `scion docs --task <text|file|-> [--budget <tokens>] [--error <log|text>] [--have <names>] [--json]` — what one task needs within a token budget: the closest compiled recipe, exact signatures, platform limits, test helpers, and what Scion does not have. `--section <name>` prints one part of the guide, `--guide` all of it
- `scion docs --llms [--index | --topic <layout|state|navigation|data|ai|security|ota|shipping|ui-craft|ddd|ship|plugins>]` — emit this reference, the root topic index, or one topic-scoped `API`/`Rules`/`Parity`/`Migration` guide
- `scion identity [--tolerance 0.5] [--width 360.0] [--json]` — audit cross-platform frame identity (single geometry authority) and `44×44` touch targets at a normalized width
- `scion dev ... [--screen <route>]` / `scion verify [--screen <route>]` — deep-launch directly into a single screen, bypassing login/onboarding
- `scion api search <words> [--limit N] | show <name> | platforms [name] [--json]` — source-derived API lookup: signature, docs, `file:line`, example, platform support. Exit code 1 plus the nearest real names when nothing matches.
- `scion mcp [--root <dir>] [--read-only] [--allow-network]` — stdio JSON-RPC agent server exposing `inspect_tree`, `get_signals`, `get_stores`, `get_viewport`, `set_viewport`, `advance_clock`, `tap_node`, `type_text`, `focus_node`, `submit_input`, `long_press_node`, `swipe_node(direction)`, `trigger_refresh`, and `run_verify` for driving multi-field forms, overlays, and pull-to-refresh flows deterministically, plus the root-confined workspace tools `search`, `patch_apply`, `scion_check`, `scion_verify`, `scion_imports`, and iOS target tools `scion_ios_devices`, `scion_ios_doctor`, `scion_ios_deploy`
- `scion build --release --platform <ios|android> [--package <name>] [--dir <path>] [--abi <list>]` — release build that exports `dist/symbols/` (iOS `.dSYM`, Android unstripped `.so` per ABI, `manifest.json`) while the shipped binary stays stripped (`scion build --ios` runs the Phonycode `.app` + `.ipa` build driver)
- `scion device <list|boot|screenshot|tap>` — unified iOS (`simctl`) + Android (`emulator`/`adb`) JSON device control
- `scion devices --ios [--json]` — unified pure-Rust iOS target discovery across physical USB/Wi-Fi (`usbmuxd`) and macOS Simulators (`simctl`) with a `KIND` column. Virtual iPhones are *blocked* pending legal review (`virtual-ios-not-authorized`): nothing looks for one
- `scion deploy --ios [--p12 <path> --profile <path>] [--app <bundle.app>|--package <name>] [--target <id|name|kind>] [--release] [--phonycode] [--out <ipa>] [--launch] [--logs]` — pure-Rust inside-out `apple-codesign` signing (with 2.5.2 release check), `usbmuxd`/`simctl` install, launch, and real-time log/stdio streaming. Off a Mac, building and signing are *blocked*; an `.ipa` that a Mac signed installs with `--no-sign`
- `scion phonycode <doctor|devices|build|run|screenshot>` — iOS build with `clang`/`lld` in place of Xcode's tools, on a Mac only, signing, running, and Simulator screenshots
- `scion run --ios [--device | --target <id|usb|sim>] [--p12 <path> --profile <path>] [--phonycode]` — build and run on physical iOS hardware or a Simulator
- `scion dev [--device sim|ios|android|<host:port>]` — interactive hot reload / restart / asset patching (`--once --platform <ios|android>`: one build, package & install)
- `scion verify [--dir <path>] [--screen <route> | --all-screens]` — audits every screen listed in `Route::every_route`, each opened in turn and confirmed from the mounted tree (`routes` in the report: requested, observed, verified, failed, unsupported, inconclusive). Universal Device Matrix (`320×568` Mini/Split View, `360×800`, `375×667`, `393×852` + IME `336pt`, `430×932`, `852×393` landscape with `59pt` side cutouts, `673×841` foldable, `834×1194`, `1024×1366` tablets; light/dark; `1.0x`/`1.5x`/`2.0x` font scale, and `3.1x` on the `393×852`; overflow, `44×44pt` touch targets, truncation, sibling overlap) + 42 parity conformance cases
- `scion ship --platform <ios|android> [--format apk|aab] [--ad-hoc] [--dry-run] [--cloud]` — pre-flight release gate, pure-Rust `.ipa` signing (auto-injecting `PrivacyInfo.xcprivacy`), zero-Gradle `.apk` & `.aab` with Android 16 KB ELF `PT_LOAD` page-alignment verification
- `scion ship --stage <dev|post-dev|production> --platform <ios|android> [--guest <pkg> | --wasm <file>] [--force-rebuild]` — staged release that reuses the signed native shell cached under `~/.scion/cache/ship` while nothing native changed, re-signing it around a new `app.wasm` and version; `scion ship --status [--json]` lists the cached shells
- `scion ota publish --stage <post-dev|production> --version <v> [--package <name> | --wasm <file>] [--push]` — sign a `.wasm` patch onto the stage's OTA channel without Xcode or Gradle
- `scion open ios [--package <name>] [--no-open]` — generate `.scion/ios/App.xcodeproj` from `scion.toml` and open it in Xcode
- `scion sdk <status|verify|pin|import-ios|ios-status>` — inspect/pin/validate `scion.lock` SHA-256 digests or register another `iPhoneOS.sdk` for `scion phonycode` on a Mac (*blocked* on any other computer)
- `scion plugin <search|info|add>` — search and install the 151-plugin catalog (see `scion docs --llms --topic plugins`)
- `scion skills install [path] [--target claude|codex|agents|all]` — install the official migration skills (see below) as `SKILL.md` files into `.claude/`, `.codex/`, and/or `.agents/`
- `scion cache status [--json]` — disk usage of `~/.scion/cache/{target,wasm-target,plugins}`, `~/.scion/sdk`, and stale local `target/` folders
- `scion cache prune [--days 7] [--max-gb 8] [--all] [--dry-run] [--json]` — LRU-evict build artifacts, always keeping the most recent build (unless `--all`) and skipping directories a build is using
- `scion clean [path]` — remove a project's local `target/` (keeps `target/ship`)
- `scion ai test [--package <name>]` — runs the project's AI tests. `--with-local-ai` (also of `scion ship` and `scion build`) is unsupported and refused: there is no on-device model to build in
- `scion gc [--max-age-days 7] [--dry-run]` — prune `~/.scion/cache/target` & unavailable simulators
- `scion mcp` — JSON-RPC 2.0 stdio MCP server. The UI tools drive the app at `--root`, compiled and run headless in a process of its own (the hello-lippie demo in a checkout of Scion, where `open_app`, `audit_screen` and `native_picture` are absent and `run_verify` is there):
  - `open_app` (`route`, `fresh`): build it, or build it again after an edit with the screen and the entered state kept, and open a route by its id or a link
  - On a Mac its requests reach this computer and no other, so that a tap on "Pay" does not pay; `--allow-network` lets them out. Elsewhere nothing holds them. `network` in the first answer says which
  - `audit_screen`: what `scion verify` says of the screen as it is, with the place in the source; `native_picture` (`route`, `look`): a picture in UIKit on a Mac
  - `inspect_tree`: returns every node's `node_id`, `kind`, `tag`, `text`, `value` (sliders and switches), `hidden`, snapped `frame`, `content_size`
  - `get_signals`: returns live signal count, dirty nodes, clock timestamp, and reactive text values
  - `get_stores`: returns registered BLoC stores, debug state snapshots, and bounded transition history; a release build of the CLI has neither and answers `status: unsupported` with the reason
  - `get_viewport` / `set_viewport`: read or resize viewport, dark mode, font scale, and keyboard height
  - `advance_clock`: fast-forward `VirtualClock` by `ms` milliseconds in 0ms
  - `tap_node`: tap a node or turn a switch by `node_id`, `tag` (in every tool a tag, `test_id`, label or text), or `(x, y)` hit-test
  - `type_text`: set a field's text, or a slider to a number, by `node_id` or `tag`
  - `run_verify`: run the full autonomous layout + parity audit and return JSON
  - `search`: read-only substring search over whitelisted text files under `--root` (skips `target/`, `.git/`, symlinks; 50 hits unless `max_results` asks for up to 200). Credentials are masked before it matches, so a masked value cannot be searched for
  - `patch_apply`: apply a unified diff atomically (validated in full first, temp+rename writes); paths must stay inside the root (no `..`, absolute paths or symlink escapes); refused under `--read-only`
  - `scion_context` (`task`, `budget`, `error`, `have`, `section`): the same as `scion docs --task`
  - `scion_api` (`action`: `search` | `show` | `platforms`, `query`): the same lookup as `scion api`
  - `scion_native` (`query`): what a widget, component or `scion:` tag is on iOS, Android and the web, read from the hosts' code
  - `scion_layer` (`path`): the layer of a file or crate of the project, what it may and does depend on, and who uses it
  - `scion_check` / `scion_verify` / `scion_imports`: the `scion check --strict` diagnostics + receipt, the tiered `scion verify` report (failing scenarios in full) and the compile-verified import map as compact JSON
  - Transport is stdio or `127.0.0.1` HTTP; a non-loopback `--host` requires the printed `SCION_MCP_TOKEN` bearer token

## Agent Skills (open `SKILL.md` standard, progressive disclosure)
- Seven official skills ship inside the `scion` binary (also at `skills/` in the repository, installable with `npx skills add H4D3ZS/scion-framework` into Claude Code, Cursor, Codex, OpenCode and Gemini CLI, or as the `.claude-plugin`). `scion skills list` prints them; `scion skills install [path] [--target claude|codex|agents|all] [--skill <name>|all]` (default: all skills, all targets) writes `<target>/skills/<name>/SKILL.md` + `references/*.md` and generates a lean root `AGENTS.md` (<100 lines: invariants, build/verify commands, and triggers for when to read each skill). `scion new <name> --with-skills` scaffolds with all seven pre-installed under `.claude/skills/` + `.agents/skills/` and an `AGENTS.md`.
  - `scion` (+ `references/themes/*.md`): writing an app — rules, the `cargo check` / `scion check --strict` / `scion verify` workflow, the compiler-checked error table, recipes that compile as doctests, motion presets (WHEN / DO / BECAUSE) and six theme recipes (liquid glass, material crisp, editorial paper, dark forge, high-contrast utility, warm commerce). Read before generating any app code.
  - `scion-ui-craft` (+ `references/motion-and-gestures.md`): anti-slop native screens — token-only color (SCION009), 4/8pt spacing, 3-tier type, mandatory 4-state async screens + `virtual_list` (SCION011), thumb-zone ergonomics, 120–200 FPS GPU motion. Read before any UI screen/component.
  - `scion-rust-ddd` (+ `references/bloc-and-ports.md`): Clean Architecture / DDD — pure `domain-*` crates (SCION012), `app-ports` traits, infra `TryFrom<Dto>` ACLs, thin UI; `i64` money (SCION010), newtypes, closed enums, typed `thiserror`, zero `.unwrap()`. Read before designing crates/domain/BLoCs.
  - `scion-ai-patterns` (+ `references/mobile-memory-and-ota.md`): AI features on a hosted or LAN model — `LlmEngine` + `AiEffect::stream_chat` + `HybridRouterEngine`, showing `Failed`, `CancelToken`, confirmation-gated tool calls. It says what is not there yet: on-device models. Read before any AI feature.
  - `scion-ship-audit`: pre-release checklist — `scion check`/`verify`/`identity`, `Redacted<T>` + `SecureStorage` hygiene, OTA anti-downgrade, `PrivacyInfo.xcprivacy`, 16 KB Android ELF alignment. Read before cutting a release.
- The two migration workflows (also installed above):
  - `migrate-from-react-native`: port a React Native / Expo app — native SDK inventory, a strict RN→Scion mapping (`View`/`Text`/`Pressable`/`FlatList` -> Scion nodes & `virtual_list`, `useState` -> `Signal<T>`, Zustand/Redux -> `Store<B>` + `Effect`, Expo Router -> `Router<R>`, Expo modules -> `scion-platform` / `scion-plugin.toml`, EAS Update -> `scion-ota`), phased route-by-route porting, and the mandatory `scion verify` + `scion mcp` parity gates.
  - `migrate-from-flutter`: port a Flutter app — `pubspec.yaml` plugin inventory, a strict Flutter→Scion mapping (`Column`/`Row`/`Stack`/`Expanded` -> `VStack`/`HStack`/`ZStack`/`.flex_grow`, Bloc/Cubit -> `Store<B>` + `store.select(..)`, `ThemeData` -> `ThemeStyle::Unified` + bundled fonts, GoRouter -> `Router<R>`, Shorebird -> `scion-ota`), phased porting, and the same `scion verify` + `scion mcp` gates.
"#
    .replace("@COMPONENTS@", &component_table())
    .replace("@EVENTS@", &event_support())
}

/// The components that work somewhere, one line for each call that makes one, from their rows in
/// `scion_core::component`. `View` is not one: its calls are layouts, which the reference names itself.
fn component_table() -> String {
    let class = |view: View| if view.own.is_empty() { format!("`{}`", view.class) } else { format!("`{}` (`{}`)", view.own, view.class) };
    let mut out = String::new();
    let listed = |row: &&Component| row.works_on != Hosts::NONE && row.kind != WidgetKind::View;
    for row in WidgetKind::ALL.iter().map(|kind| kind.component()).filter(listed) {
        for call in row.calls {
            let (call, note) = (call.replace('|', "\\|"), if row.note.is_empty() { String::new() } else { format!("; {}", row.note) });
            out.push_str(&format!("| `cx.{call}` | `{}`{note} | {} | {} |\n", row.name, class(row.ios), class(row.android)));
        }
    }
    out
}

/// Which components raise the events that not every node has, and on which hosts.
fn event_support() -> String {
    let mut lines: Vec<(EventKind, Hosts, Vec<&str>)> = Vec::new();
    for row in WidgetKind::ALL.iter().map(|kind| kind.component()).filter(|row| row.works_on != Hosts::NONE) {
        for &(event, hosts) in row.raises {
            match lines.iter_mut().find(|(known, on, _)| *known == event && *on == hosts) {
                Some((.., names)) => names.push(row.name),
                None => lines.push((event, hosts, vec![row.name])),
            }
        }
    }
    let on = |hosts: Hosts| {
        let names = [(Hosts::IOS, "iOS"), (Hosts::ANDROID, "Android"), (Hosts::WEB, "web")];
        names.iter().filter(|(host, _)| hosts.has(*host)).map(|(_, name)| *name).collect::<Vec<_>>().join("+")
    };
    lines.iter().map(|(event, hosts, names)| format!("{event:?} from {} ({})", names.join("/"), on(*hosts))).collect::<Vec<_>>().join(", ")
}
