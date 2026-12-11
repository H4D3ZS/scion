//! `scion docs --llms` — Compact, machine-readable `llms.txt` API & widget reference
//! for AI coding agents (Codex, Claude Code, ACP clients).
//!
//! `scion docs --llms` emits the full reference; `--llms --index` emits the root `llms.txt`
//! topic index; `--llms --topic <name>` emits one topic-scoped reference formatted strictly as
//! `API` / `Rules` (mapped to `scion check`) / `Parity` (React Native & Flutter equivalents) /
//! `Migration`.

/// The topic-scoped agent references available via `scion docs --llms --topic <name>`.
pub const TOPICS: &[&str] = &[
    "layout",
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
Agent skill with compiled recipes and an error-to-fix table: `ai/SKILL.md`.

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
- `scion check --strict` — static guardrails SCION001-SCION020 + `cargo check`, with a gate receipt (`pass` / `fail` / `degraded` when an SDK is missing, `--json`); also fails on stale generated docs and on an iOS release binary that links `wasmi` / `dlopen`
- `scion verify` — multi-viewport + RTL + accessibility + native/OTA parity + <2.0ms P99 frame-budget audit (JSON) of the app in the current project (a generated harness under `target/scion-verify/`; `--reference` audits hello-lippie). Findings are tiered: `floor` blocks (overflow, truncation, overlap, missing labels, `low_contrast`, a release binary linking an interpreter), `reflex` blocks unless the node is tagged `justify:<reason>` (`touch_target_too_small`, `placeholder_copy`, `duplicated_boilerplate`), `finish` never blocks (`redundant_a11y_hint`)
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
        "plugins" => "150-plugin catalog: `scion plugin search/info/add`, Tier A/B/C rules",
        _ => "",
    }
}

/// Generates one topic-scoped agent reference (`API` / `Rules` / `Parity` / `Migration`), or
/// `None` if `topic` is not one of [`TOPICS`].
pub fn generate_topic_reference(topic: &str) -> Option<String> {
    let body = match topic {
        "layout" => LAYOUT_TOPIC,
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
- Surviving process death: `rt.persist_store("cart", store, encode, decode)`, then `rt.set_snapshot_sink(|snap| { let _ = storage::kv().save_snapshot(&snap); })` and, at launch, `rt.restore_state(&snapshot)`. Snapshots are plaintext, so leave secrets out.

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
- Native flush: `router.flush_to_runtime(&mut rt)` emits `PushRoute/PopRoute/PresentSheet/DismissSheet`.

## Rules (scion check / ship)
- Route transitions emit native `MutationOp`s -> `UINavigationController` / Android back stack; no custom pixel canvas.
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
- `q.begin_load()/.refetch()` keep a prior `Ready(v)` as `Stale(v)` (stale-while-revalidate); `q.resolve(v)` -> Ready; `q.fail(msg)` keeps cache as Stale else Error; `q.invalidate()`.
- Drive completions from an `Effect::task` feeding `handle.dispatch(..)` back onto the UI thread via `MainThreadWaker`.
- Or `cx.spawn(async move { .. })`: runs on the UI thread (writes signals directly), cancelled when its container is removed. Await `scion::net::{fetch(Request::get(url)), sse(req).next(), ws::connect(url)?.next()}` in it; `res.json::<T>()`, `NetError::{Timeout, Cancelled, Transport, ..}`.

## Rules (scion check)
- Async screens render all four states: Loading (Shimmer), Empty, Error (non-destructive retry preserving stale items), Populated (pooled `LazyList` with explicit `template_id`).
- Never block the UI thread; background work goes through `Effect::task` (executor-agnostic).

## Parity
- React Native: TanStack Query / SWR -> `Query<T>`; `isLoading/isError/data` -> `QueryState`.
- Flutter: `FutureBuilder`/`AsyncValue` (Riverpod) -> `Query<T>` + `QueryState`.

## Migration
```rust
match q.state() {
    QueryState::Loading => cx.shimmer(),
    QueryState::Error(_) => retry_banner(cx),
    QueryState::Ready(items) | QueryState::Stale(items) => list(cx, items),
    QueryState::Idle => { q.begin_load(); }
}
```
"#;

const AI_TOPIC: &str = r#"# Project Scion — Topic: ai

## API
- `LlmEngine: Send + Sync`: `stream_chat(req, cancel, on_chunk)`, `embed(&[&str])`, `capabilities()`.
- `ChatRequest.thinking_budget: Option<u32>` caps reasoning tokens; `StreamChunk::{ThinkingDelta, Token, ToolCall, Done}`.
- `AiEffect::stream_chat(engine, req, cancel, map_chunk) -> Effect<E>` pushes decoded deltas into `Store<B>::reduce` via `MainThreadWaker`; `CancelToken::cancel()` aborts.
- `HybridRouterEngine::new(chain).with_heavy_reasoning_escalation(true)` (AppleFoundationModels -> LocalLlama -> RemoteOpenAi). `MockLlmEngine` for tests.
- `ModelManager` (atomic GGUF download + SHA-256 verify), `DeviceMemoryGuard` (QuantTier + safe n_ctx).

## Rules (scion check)
- Native weights live in the AOT binary; `.wasm` OTA patches only hot-update prompts/tool schemas via `HostEffectKind::AiChatStream` (never raw FFI).
- Privileged `ToolCall`s gate behind explicit user confirmation UI.
- Unsafe AI FFI is quarantined to `scion-ai/src/ffi/` (SCION006 allowlist).

## Parity
- React Native: on-device LLM native modules -> `LlmEngine` trait; streaming callbacks -> `AiEffect::stream_chat`.
- Flutter: `flutter_gemma`/MethodChannel inference -> `LlmEngine` + `HybridRouterEngine`.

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
- `scion_platform::SecureStorage` (iOS Keychain / Android KeyStore / EncryptedSharedPreferences).
- `scion_ota::OtaLimits` (fuel_per_dispatch, memory_pages, max_ops_per_frame) via `OtaManager::with_limits`.

## Rules (scion check)
- SCION008: sensitive key names (`token`, `secret`, `password`, `api_key`, `private_key`, `refresh_token`) written via plaintext `storage::kv()` are an error — use `SecureStorage`.
- OTA patches verified by Ed25519 + SHA-256 + ABI fingerprint AND a monotonic anti-downgrade check (version must strictly exceed `max(base, last_installed)`).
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
- `scion ota keygen` (Ed25519 keypair), `scion ota build PACKAGE VERSION DIR` (signs a `.wasm` screen hotfix against `scion-abi.lock`), `scion ota verify DIR`.
- `scion ota publish --stage post-dev|production --version <v> [--package <name> | --wasm <file>] [--push]` signs a patch onto the stage's channel (`staging` / `production`) without Xcode or Gradle.
- Runtime: `OtaManager` loads a signed patch into the `wasmi` pure interpreter behind three host imports (`host_measure_text`, `host_emit_effect`, `host_log`).

## Rules (scion check / ship)
- A `.wasm` hotfix is UNTRUSTED: zero JIT, no raw `objc2`/`JNIEnv`/`.with_native_view`.
- Accepted only after Ed25519 + SHA-256 + ABI-fingerprint verification AND monotonic anti-downgrade.
- `OtaLimits` caps CPU fuel, linear memory, and ops/frame; on exhaustion the host falls back to native AOT (never freeze/OOM).
- Native capability/permission/ABI changes ship through store review, not OTA.

## Parity
- React Native: CodePush / EAS Update JS bundles -> signed interpreted `.wasm` patches.
- Flutter: Shorebird code push -> `scion-ota` (sandboxed interpreter instead of native patching).

## Migration
```sh
scion ota keygen
scion ota build my-app 2 ./dist   # version MUST exceed last installed (anti-downgrade)
scion ota publish --stage post-dev --version 1.0.1 --package my-app-wasm
```
"#;

const SHIPPING_TOPIC: &str = r#"# Project Scion — Topic: shipping

## API
- `scion ship --platform <ios|android> [--format apk|aab] [--ad-hoc] [--dry-run] [--cloud] [--upload]`.
- `scion ship --stage dev` builds with `[profile.dev]` and installs on a simulator (`--go`: Scion Go preview). `--stage post-dev` makes a TestFlight `.ipa` or Play Internal Testing `.aab`/`.apk` on the `staging` OTA channel. `--stage production` makes the App Store `.ipa` (keeping the `.xcarchive` with its `.dSYM`) or Play `.aab` on the `production` channel.
- `scion ship --status [--json]` lists the cached native shells; `--force-rebuild` ignores them; `scion cache prune` evicts old ones, keeping the newest per stage and platform.
- `scion ota publish --stage post-dev|production --version <v>` releases a signed `.wasm` patch without packaging.
- `scion open ios [--package <name>] [--no-open]` generates `.scion/ios/App.xcodeproj`, a thin host around `libscion_app.a`, and opens it. Edit `scion.toml`, never the project: it is regenerated.
- Pure-Rust iOS `.ipa` signing via `apple-codesign`; zero-Gradle `.apk`/`.aab` via aapt2 + apksigner.
- `scion sdk <status|verify|pin>` validates `scion.lock` SHA-256 digests.

## Rules (scion check / ship)
- Pre-flight runs `cargo audit` + `scion check`; iOS auto-injects `PrivacyInfo.xcprivacy`.
- Staged ships cache the signed app in `~/.scion/cache/ship/<stage>/<platform>/<native_fingerprint>/`. The fingerprint covers `scion.toml`, plugins, `Cargo.lock`, the privacy manifest, the signing identity and the app's Rust code. On a hit only `app.wasm` and the version change, and the app is signed again.
- With `[ship] guest`, app code ships as a signed `app.wasm` and is left out of the fingerprint, so editing it keeps hitting the cache. Raise `--version` with each guest change (anti-downgrade), set `SCION_SIGNING_KEY_FILE`, and call `configure_patch` in the app, or the device runs the old native code.
- A miss builds with Xcode if `[ios] team_id` is set, or Gradle if it is installed, inside the cache; otherwise with Scion's own packager.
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

[app]
bundle_id = "com.example.lippie"
icon = "icon.png"            # 1024x1024

[ios]
team_id = "ABCDE12345"
signing_identity = "Apple Distribution: Example (ABCDE12345)"
frameworks = ["StoreKit"]    # beyond the ones Scion links
xcframeworks = ["vendor/Scan.xcframework"]

[ship]
guest = "lippie-wasm"        # optional

[ota.channels]               # a directory, or the https:// location `--push` uploads to
staging = "dist/ota/staging"
production = "https://cdn.example.com/lippie"
```
"#;

const UI_CRAFT_TOPIC: &str = r##"# Project Scion — Topic: ui-craft (skill: scion-ui-craft)

## API
- Tokens: `ThemeStyle` semantic colors (`surface`, `surface_elevated`, `ink_primary`, `ink_secondary`, `accent`, `success`, `danger`, `border_hairline`); 4/8pt spacing (`4,8,12,16,24,32`); 3-tier type (Title/Body/Meta).
- Async screen states: `cx.shimmer()` (Loading), Empty CTA, inline Error retry (keeps `QueryState::Stale`), pooled `cx.lazy_list(..).template_id(..)` (Populated).
- Motion: `rt.set_transform(node, Transform{..})`/`.transform(..)` (`DirtyKind::PaintOnly`), `SpringSpec`, `.on_pan`, `.shared_element("tag")`, `.keyboard_docked()`, `.haptic(..)`.

## Rules (scion check / verify / identity)
- SCION009: no raw hex color literals (`0xRRGGBBAA` / `"#rrggbb"`) in UI modules — use tokens.
- SCION011: every `Query<T>` screen handles all four states; `lazy_list` declares a `template_id`.
- No emoji as UI icons; `tabular-nums` on dynamic prices/counters; `>= 44x44` hit targets (`scion verify`/`identity`); CTAs in the thumb zone with `.keyboard_docked()` when inputs exist.

## Parity
- React Native: StyleSheet/NativeWind tokens -> `ThemeStyle`; `FlatList` -> pooled `lazy_list`; Reanimated -> `SetTransform` + `SpringSpec`.
- Flutter: `ThemeData`/`ColorScheme` -> `ThemeStyle`; `ListView.builder` -> `lazy_list`; `Hero` -> `.shared_element`.

## Migration
```rust
match q.state() {
    QueryState::Loading => cx.shimmer(),
    QueryState::Error(_) => retry_banner(cx),
    QueryState::Ready(v) | QueryState::Stale(v) => cx.lazy_list(v.len(), row).template_id(1),
    QueryState::Idle => { q.begin_load(); }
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
- `scion plugin add <slug>... [--dir <app>] [--force]` installs plugins. It uses a crate in `plugins/` if there is one, else generates `.scion/plugins/scion-plugin-<slug>`; then it adds the path dependency to `Cargo.toml`, registers `[plugins.<slug>]` in `scion.toml` and lists the slug under `[ota.allowed_plugins]`.
- Tier A (pure Rust over `scion_platform::http::Api`, 0 KB): `<Name>Client::from_secure_storage(http, &keychain)?`, one method per operation, `.with_base_url(..)` for per-tenant services. Telemetry plugins add `<op>_or_queue(&queue, ..)` and `flush(&queue, n)` over an offline SQLite queue, which needs `SCION_APP_DATA_DIR` set to writable app storage on a device.
- Tier B (operating-system framework, 0 KB) and Tier C (third-party native artifact): `<Name>Plugin::linked()?`, one method per operation over `PluginClient::call` / `PluginClient::stream`, plus `configure(&Credentials)` when the plugin has secrets.
- Every plugin returns `PluginError` and ships a deterministic `MockPlugin::new().with_response(..).build()`.

## Rules (scion check / ship)
- Run every plugin method on a background task (`Effect::task`): they block.
- Secrets live in `SecureStorage` under the names `scion plugin info` lists, and in `Redacted<String>` in memory. Never ship a service's secret key; Tier A plugins use publishable keys or your backend's tokens.
- Tier B and C return `PluginError::NotLinked` until the platform host registers an adapter with `scion_plugin::link(slug, client)`. Tier B crates include Swift and Kotlin stubs under `adapters/` as `.tmpl` files, because SCION005 bans native sources in app repos.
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
- Profiling (debug builds, or the `devtools` feature for optimized builds; compiled out of release): `ScionPerfOverlay::show()` floating native HUD (FPS, 60-frame green/amber/red sparkline, dropped frames, Rust+Taffy us, native mount ms, RAM; shake / three-finger tap / `scion.toml` `[dev] perf_overlay = true`). `scion devtools` = browser dashboard over a loopback WebSocket (frame timeline, slow-frame drilldown with route + MutationOp batch + spans, arena snapshot, tap-to-inspect with padding/margin/safe area/native class/signals, op stream, wasmi memory/fuel); `--json`, `--snapshot`, `--inspect <id>`, `--tui`. `scion bench [virtual_list_1000|theme_rebuild|hero_morph|glass_shader_scroll] [--platform ios|android|host] --max-p99-ms 8.33` reports P50/P95/P99/P99.9, dropped vsyncs (interval > budget x 1.15) and peak RSS; apps opt in with `scion_ui::bench::mount_from_env(rt)`.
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
| `cx.screen(\|cx\| ...)` | `Screen` | `UIView` | `FrameLayout` |
| `cx.vstack(\|cx\| ...)` | `View` (`VStack`) | `UIView` | `FrameLayout` |
| `cx.hstack(\|cx\| ...)` | `View` (`HStack`) | `UIView` | `FrameLayout` |
| `cx.adaptive_stack(breakpoint_w, \|cx\| ...)` | `View` (`AdaptiveStack`) | `UIView` | `FrameLayout` |
| `cx.readable_container(max_w, \|cx\| ...)` | `View` (`VStack`, centered `max_w`) | `UIView` | `FrameLayout` |
| `cx.zstack(\|cx\| ...)` | `View` (`ZStack`) | `UIView` | `FrameLayout` |
| `cx.auto_grid(min_item_width, \|cx\| ...)` | `View` (`AutoGrid`) | `UIView` | `FrameLayout` |
| `cx.view(\|cx\| ...)` | `View` (`Box`) | `UIView` | `FrameLayout` |
| `cx.scroll_view(axis, \|cx\| ...)` | `ScrollView` | `UIScrollView` | `ScrollView` |
| `cx.text(str)` | `Text` | `UILabel` | `TextView` |
| `cx.reactive_text(\|\| String)` | `Text` | `UILabel` | `TextView` |
| `cx.button(label)` | `Button` | `UIButton` | `Button` |
| `cx.text_input(Signal<String>)` | `TextInput` | `UITextField` | `EditText` |
| `cx.image(ImageSource)` | `Image` | `UIImageView` | `ImageView` |
| `cx.lazy_list(count, \|cx, i\| NodeId)` | `LazyList` | `UIScrollView` (pooled) | `ScrollView` (pooled) |
| `cx.lazy_list_templated(template_id, count, \|cx, i\| NodeId)` | `LazyList` | `UIScrollView` (pooled) | `ScrollView` (pooled) |
| `cx.metal_surface()` | `MetalSurface` | `ScionMetalView` (`CAMetalLayer`) | `SurfaceView` |
| `cx.rich_text_input(Signal<String>)` | `RichTextInput` | `UITextView` | `EditText` (multi-line) |
| `cx.web_view(WebViewConfig)` | `WebView` | `WKWebView` | `WebView` |
| `cx.platform_view(slot)` / `cx.platform_view_with(slot, params_json)` | `PlatformView` | any registered `UIView` | any registered `View` |
| `cx.overlay(Signal<bool>, dismiss_on_backdrop, \|cx\| ...)` | `View` (`ZStack`, top-level portal) | `UIView` (above `UINavigationController`) | `FrameLayout` (above back stack) |

## `NodeBuilder<'_>` Modifiers (Layout, Responsive, Style, Animation, Accessibility, Events)
- Identity: `.id() -> NodeId`, `.tag(&str)`
- Layout: `.padding(Insets)`, `.padding_all(f32)`, `.gap(f32)`, `.width(impl Into<Dimension>)`, `.height(impl Into<Dimension>)`, `.width_pct(f32)`, `.height_pct(f32)`, `.min_width(impl Into<Dimension>)`, `.min_height(impl Into<Dimension>)`, `.max_width(impl Into<Dimension>)`, `.max_height(impl Into<Dimension>)`, `.aspect_ratio(f32)`, `.flex_grow(f32)`, `.flex_shrink(f32)`, `.flex_wrap(bool)`, `.wrap()`, `.align_items(Align)`, `.align_self(Align)`, `.justify_content(Justify)`, `.layout(LayoutStyle)`
- Responsive & Fluid: `.fluid_font(min, vw_pct, max)`, `.fluid_padding(min, vw_pct, max)`, `.fluid_gap(min, vw_pct, max)`, `.on_compact_narrow(\|s\| ...)`, `.on_compact(\|s\| ...)`, `.on_medium(\|s\| ...)`, `.on_expanded(\|s\| ...)`, `.on_landscape(\|s\| ...)`, `.on_portrait(\|s\| ...)`, `.responsive_rule(ResponsiveCondition, \|s\| ...)`
- Screen Insets: `.ignore_safe_area()`, `.avoid_keyboard(KeyboardBehavior::PadBottom | KeyboardBehavior::None)` (automatically applies top, bottom, and horizontal left/right landscape cutout insets)
- Typography: `.font_size(f32)`, `.font_weight(u16 | FontWeight::Regular|Medium|SemiBold|Bold)`, `.font_family(&str)`, `.text_color(u32 /* 0xRRGGBBAA */)`, `.placeholder(&str)`
  - Bundle custom fonts for pixel-identical glyph metrics across iOS (CoreText), Android (`Typeface`), and Web (`@font-face`): `rt.register_font(FontAsset { family, weight: FontWeight, bytes })` emits `MutationOp::RegisterFont`; reference via `.font_family("Inter")`.
- Images: `ImageSource::Bytes(Vec<u8>) | Asset(String) | Url(String)`, `.content_mode(ContentMode::Cover | Contain | Fill)`, `.placeholder_color(u32 | Rgba)`, `.fallback_asset(&str)`
  - Remote `ImageSource::Url` is loaded through an injectable `ImageFetcher` (`MockImageFetcher` for tests / `scion verify`) feeding a bounded LRU `ImageCache` (default 32 MiB): `rt.set_image_fetcher(Arc<dyn ImageFetcher>)`, `rt.request_image(node, url) -> ImageLoadState::{Idle,Loading,Ready,Failed}`, `rt.poll_images()`. Concurrent requests for one URL are deduplicated; completions for unmounted nodes are cancelled; decoded bytes are delivered on the UI thread via the `MainThreadWaker`.
- 120fps OS-Thread Transitions: `.transition(TransitionSpec::ease(duration_ms))` or `.transition(TransitionSpec::spring(duration_ms, damping, response))` — drives `UIViewPropertyAnimator` on iOS and `ViewPropertyAnimator` on Android (instant `CATransaction::setDisableActions(true)` when omitted)
- Accessibility (VoiceOver / TalkBack): `.semantics(SemanticsNode::new(SemanticsRole::Button).label(..).hint(..).disabled(bool))` sets everything at once, or `.a11y_label(&str)`, `.a11y_hint(&str)`, `.a11y_role(A11yRole::Button | Header | Text | Image | Input | Link | Tab | Switch | None)` (`scion verify` enforces labels & `44×44pt` hit targets on interactive controls)
- `LazyList` View Pooling: `.template_id(u32)` + `rt.update_list_item(list_id, slot_index, item_index)` emitting `MutationOp::BindListTemplate` / `MutationOp::UpdateListItem`
- Surface: `.background(u32 /* 0xRRGGBBAA */)`, `.corner_radius(f32)`, `.border(f32, u32)`, `.hidden(bool)`, `.opacity(f32)`
- Events: `.on_tap(\|\| ...)`, `.on_text_changed(\|String\| ...)`, `.on_submit(\|\| ...)`, `.on_long_press(\|\| ...)`, `.on_swipe(\|SwipeDirection::Left|Right|Up|Down\| ...)`, `.on_refresh(\|\| ...)`, `.on_event(EventKind, \|EventPayload\| ...)`
- Forms & Gestures: `.return_key_type(ReturnKeyType::Done|Next|Search|Send)` on `TextInput`; `.refreshing(Signal<bool>)` drives the native pull-to-refresh spinner (`UIRefreshControl` / swipe-refresh) on `ScrollView` / `LazyList`.
- Reactivity: `.reactive(\|patch: &mut NodePatch<'_>\| ...)`
- Web content: `WebViewConfig::new(url, WebViewPolicy::new(["accounts.example.com", "*.stripe.com"])?.with_callback("myapp://oauth")?)?` loads only `https` pages on those hosts. `.on_navigation(\|NavigationEvent { phase, url }\| ...)` reports `Started`, `Finished`, `Failed`, `Blocked` and `Callback` (OAuth redirects and 3-D Secure completion). Callback URLs can carry secrets, so do not log them.
- Embedded native views: register a factory (`scion_ios::register_platform_view` / `scion_android::register_platform_view`, or `register_platform_view_with(slot, PlatformViewHandlers { create, update, unmount })` for typed params and lifecycle callbacks), mount it with `cx.platform_view("slot")` / `cx.platform_view_with("slot", params_json)` and give it a size. A changed params string emits `MutationOp::UpdatePlatformView`; `.gesture_ownership(GestureOwnership::ScionFirst | HostFirst)` decides whether Scion scroll views or the native view win a touch sequence. `rt.platform_view_state(id)` gives its bounds, clip and visibility; `.on_dispose(\|\| ...)` runs when it is removed.
- E2E identity: `.test_id("checkout.pay")` sets `accessibilityIdentifier` on iOS, the view tag plus `resource-id` (`<package>:id/checkout.pay`) on Android and `data-testid` on the web, carried in `MutationOp::SetAccessibility` next to (never instead of) the spoken `.a11y_label`.
- Brownfield embedding (`scion::brownfield`): `register_screen(name, builder)` publishes a screen; `host_props()` reads the JSON props the host passed; `emit_event(name, payload_json)` sends a typed event back. Hosts mount `ScionViewController` (`scion_embed_view_controller(entry, props_json)`, `scion_embed_set_event_sink`, `scion_embed_set_crash_sink`) on iOS or `ScionFragment.newInstance(entry, propsJson)` + `setEventListener` / `ScionHost.setCrashListener` on Android. One Scion runtime per process.
- FFI panic firewall: every JNI native and UIKit callback funnel runs through `scion_core::crash::guard_mut`; a panic becomes a `CrashReport { entry_point, message, file, line, thread }` delivered to the host's crash listener instead of aborting. `scion build --release --platform <ios|android>` keeps the shipped binary stripped and writes `dist/symbols/` (`.dSYM`, unstripped `.so`, `manifest.json`) for symbolication.
- Raw OS View Escape Hatch: `.with_native_view(\|view: &mut dyn Any\| ...)` (`Retained<UIView>` on iOS)

## Native Stack, Tabs & Bottom Sheet Router (`scion_router::Router<R>`)
- Implement `Route` (`route_id`, optional `title`, optional `parse_deep_link(&str) -> Option<Self>`).
- Create once with `Router::new(&rt, Home)` or `Router::with_tabs(&rt, vec![Home, Feed])` (backed by `Store<RouterBloc<R>>`, `Copy` handle).
- Navigate cleanly: `router.push(route)`, `router.pop()`, `router.replace(route)`, `router.switch_tab(idx)`, `router.present_sheet("filters", vec![0.5, 1.0])`, `router.dismiss_sheet()`, `router.handle_deep_link("app://profile/1")`.
- Fine-grained selectors: `router.select_current()`, `router.select_tab()`, `router.select_sheet_id()`.
- Flush native transitions (`PushRoute`, `PopRoute`, `PresentSheet`, `DismissSheet`) via `router.flush_to_runtime(&mut rt)` -> `UINavigationController` / `UISheetPresentationController` on iOS and `OnBackInvokedCallback` + sheet overlay on Android.
- Auth gate: `router.gate(predicate_fn, fallback_route)` switches the active view to `fallback_route` while `predicate_fn() == false` (saving the primary stack) and restores it when `true`; re-check after sign-in/out with `router.refresh_gate()`, query with `router.is_gated()`.
- Typed deep-link patterns (no macros): `DeepLinkTable::new().link0("cart", || Cart).link1("products/{id}", |id: u64| Product(id)).link2("orders/{id}/items/{sku}", |id: u64, sku: String| ...)`; resolve with `table.resolve_url("lippie://products/42")`. Capture types via `FromSegment`: `String`, `i64`, `u64`, `bool`. `scion ship` auto-emits `CFBundleURLTypes` / `<intent-filter>` from `[links]` in `scion.toml`.

## Tier-A `scion-platform` Native APIs & Zero-Gradle Plugins (`scion-plugin.toml`)
- `scion-platform` traits + deterministic host mocks (`Mock*`): `SecureStorage`, `Clipboard`, `Haptics`, `WebAuth` (`ASWebAuthenticationSession` / Chrome Custom Tabs), `Location` (`CoreLocation` / `LocationManager`), `CameraCapture` (`AVFoundation` / `Camera2`), `Biometrics` (`LocalAuthentication` / `BiometricPrompt`), `PushToken` (APNs/FCM -> `EffectDispatcher`), `DeepLinks` (Universal/App Links -> `EffectDispatcher`).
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
- `rt.focus(node)`, `rt.blur()`, `rt.focus_next() -> Option<NodeId>`, `rt.focused_node() -> Option<NodeId>` emit `MutationOp::SetFocus(Option<NodeId>)` mapped to `becomeFirstResponder`/`resignFirstResponder` (iOS), `requestFocus` + `InputMethodManager` (Android), and `.focus()`/`.blur()` (Web). Mounted `TextInput`s auto-register into the focus traversal order.
- Keyboard-overlap avoidance math: `keyboard_avoidance_offset(field_bottom, viewport_height, keyboard_height, margin) -> f32` returns how far a `ScrollView` must scroll up so a focused field's bottom edge plus `KEYBOARD_AVOIDANCE_MARGIN` clears the keyboard top; returns `0.0` when the keyboard is hidden or the field is already clear.

## 120–200 FPS Engine, GPU Animations & Everyday Primitives
- GPU paint-only fast path: `rt.set_transform(node, Transform { translate_x, translate_y, scale_x, scale_y, rotation_rad, opacity })` emits `MutationOp::SetTransform` WITHOUT a `taffy` layout pass (`DirtyKind::PaintOnly`) -> `CALayer` `CATransform3D`/`opacity` on iOS, hardware `RenderNode` on Android. Also `.transform(Transform)` builder.
- Interruptible velocity-retaining springs: `SpringSpec { mass, stiffness, damping, initial_velocity }` (`.snappy()`, `.with_velocity(v)`, `.angular_frequency()`, `.damping_ratio()`); `.spring(SpringSpec)` on a node. A grabbed/retargeted spring keeps its instantaneous velocity.
- Interactive pan gestures: `.on_pan(|ev: PanEvent| ...)` with `PanEvent::{Began, Changed { dx, dy, vx, vy }, Ended { vx, vy }}`. Deterministic axis lock via `lock_pan_axis(dx, dy, slop) -> PanAxis::{Horizontal, Vertical, Undecided}` so horizontal carousels nested in vertical lists never drop touches.
- Shared-element hero transitions: `.shared_element("tag")` on matching nodes; `shared_element_delta(src_frame, src_radius, dst_frame, dst_radius) -> SharedElementDelta { translate_x, translate_y, scale_x, scale_y, corner_radius_delta }`.
- Keyboard-docked bars: `.keyboard_docked()` + `keyboard_docked_offset(keyboard_height, safe_bottom_inset) -> f32` tracking the IME curve at 120 Hz (no `KeyboardAvoidingView` hacks).
- GPU shimmer skeletons: `cx.shimmer()` (`WidgetKind::Shimmer`, zero per-frame CPU); staggered entrances `.entrance_stagger(index, delay_ms)`; synchronized haptics `.haptic(HapticStyle::{Light, Medium, Heavy, Selection, Success, Warning})` and `rt.perform_haptic(style)` -> `MutationOp::PerformHaptic`.
- Progress: `cx.progress_bar(ProgressValue::Determinate(f32) | Indeterminate)` (`WidgetKind::ProgressBar`); `rt.set_progress(node, value)` -> `MutationOp::SetProgress`.
- Screen lifecycle: `.on_appear(|| ...)` fires once on first mount (kick off data loads).
- Localization: `tr!("key")` -> `tr_lookup` against the active `LocaleStore`; `register_translations(locale, pairs)`, `set_locale(locale)`, `current_locale()`.

## Declarative Async Data (`Query<T>`)
- `let q = cx.use_query::<T>();` (a hook; `Query::<T>::new(&rt)` outside a build) holds a reactive `Signal<QueryState<T>>`. `QueryState<T>::{Idle, Loading, Ready(T), Stale(T), Error(String)}` (`.value()`, `.is_fetching()`).
- `q.state()` (reactive read) / `q.state_untracked()`; `q.begin_load()` / `q.refetch()` keep a prior `Ready(v)` as `Stale(v)` (stale-while-revalidate); `q.resolve(value)` -> `Ready`; `q.fail(msg)` keeps cached data as `Stale` else `Error`; `q.invalidate()` revalidates. Drive completions from an `Effect::task`.

## Persistent Storage (`scion_platform::storage`)
- Typed key-value: `storage::kv()` (app data dir; `storage::kv_at(dir)` for scoped/test stores) with `set<T: Serialize>(key, &T)`, `get<T: DeserializeOwned>(key) -> Option<T>`, `remove(key)`, `contains(key)`.
- App state snapshots: `storage::kv().save_snapshot(&StateSnapshot)` / `load_snapshot()`.
- Versioned SQLite (feature `sqlite`): `storage::open_db(name, &[migration_sql])` opens a WAL `rusqlite::Connection`, applying migrations tracked by `PRAGMA user_version`.

## OS-Native HTTP (`scion_platform::http`) & Device Capabilities
- `http::Api` trait (`fn send(&self, HttpRequest) -> Result<HttpResponse, PlatformError>`) is backed by `NSURLSession` (iOS) and `HttpURLConnection` (Android) — zero `rustls`/TLS binary bloat; the OS provides transport + trust evaluation. `send` is blocking: native adapters run it inside an `Effect::task` so decoded responses flow back into `Store<B>` via the `MainThreadWaker`. `MockHttp::new().with_response(url, status, body)/.with_failure(url, err)` scripts deterministic responses and records requests for host tests / `scion verify`.
- `HttpRequest::get(url)/.post(url, body)/.header(k, v)` builders; `HttpMethod::{Get,Post,Put,Patch,Delete,Head}`; `HttpResponse { status, headers, body }.is_success()`.
- Tier-A device capabilities (traits + deterministic `Mock*`): `QrScanner::scan()` (iOS `AVCaptureMetadataOutput` / Android ML Kit), `PhotoPicker::pick_image()` (iOS `PHPickerViewController` / Android Photo Picker), `ShareSheet::share(text, url)` (iOS `UIActivityViewController` / Android `ACTION_SEND`).

## Networking (`scion::net`, default `net` feature)
- `cx.spawn(fut)` runs `fut` on the UI-thread executor (`Runtime::spawn_local` / `cancel_task` / `live_tasks`); a task spawned in a container is dropped, cancelling its in-flight requests, when that container is removed. Wakeups go through `MainThreadWaker` (main dispatch queue / `Looper`), never the display link.
- `fetch(Request::get|post|put|patch|delete(url).header(k, v).json(&v)?.timeout(d)).await -> Result<Response, NetError>`; `Response { status, headers, body }.ok()/.header()/.text()/.json::<T>()`. `timeout` is a connect/idle limit.
- `sse(request)` -> `SseStream`; `stream.next().await -> Option<Result<SseEvent { event, data, id }, NetError>>`. `ws::connect(url)? -> WebSocket` with `send_text/send_binary` and `next().await -> Option<Result<Message, NetError>>`; dropping a stream or socket closes it.
- Transports: iOS `NSURLSession` (HTTP/2, HTTP/3 via Alt-Svc, `URLSessionWebSocketTask`), Android `ScionNet` (`HttpURLConnection` + RFC 6455 over the platform `SSLSocket`), host `http://`/`ws://` for previews and tests. OTA guests reach the same transport through `scion_net::bridge` (`host_net` / `scion_net_deliver`), so AOT and `wasmi` builds run identical code; `OtaSession::with_network(false)` turns it off.

## Hot Reload (`scion dev`, debug builds only)
- `scion dev [--device sim|ios|android|<host:port>] [--package <app>]` builds and launches the app with the `hot-reload` feature (`scion-ui/hot-reload` / `scion/hot-reload`), connects to its `DevTools` socket (port 9339) and takes single keystrokes: `r` hot reload (state kept), `R` hot restart (state reset, runs from `main()`), `p` perf HUD, `d` `DevTools` dashboard, `c` clear, `q` / `Ctrl+C` quit. Saving a `.rs` file reloads (120ms debounce); `*.tokens.json` / `tokens/*.json` (theme token names such as `accent`, `radius_card`, `l`; colors `#RRGGBB[AA]`, sizes in points) and `*.metal` (whole library, iOS) / `<preset>.agsl` (`aurora|ripple|foil|grain` `main`, Android 13+) patch live with no Rust compile. Each action prints `Hot reloaded in 640ms (compile 590ms · transfer 12ms · apply 38ms · preserved 14 signals)`. `--keys rR` runs keys non-interactively and exits (CI, agents); `--no-install` attaches to a running app; `--guest <pkg>` uses a package that already exports `scion_init` instead of the generated thin guest (`export_guest_app!(app::build_app)`, `--entry` / `scion.toml` `[dev] entry`).
- Reloads run the new code as a `wasmi` guest. State never survives as raw linear memory: every signal is keyed by `(nearest user-tagged ancestor or "app", creation order, type)` and its value captured through a codec (scalars, `String`, `Option`/`Vec` of them built in; `hot::register_codec` / `register_serde` for your own types). After the fresh build, matching values are restored before the first frame; a changed type, a value that no longer decodes, or a removed hook falls back to the initial value with one concise warning. Routers keep their tab stacks (`Route::from_route_id`, default `parse_deep_link`). The first frame is diffed against the mounted views (`hot::reconcile`): surviving views are kept and patched in place, recreated scroll containers get their offset back, so nothing flashes.
- Before a swap the old code is torn down at a frame boundary: `cx.spawn` tasks, timers and frame loops are cancelled and the old guest's network bridge cancels its open requests and sockets. A guest that fails to build or traps keeps the previous code running and shows a dismissible native error banner with the Rust file:line (panics are located through a guest panic hook); the next clean build removes it.
- Everything above is compiled only into debug builds (or `devtools` builds): release binaries have no reload transport, snapshot exports or banner. The device socket binds loopback; a physical iPhone over Wi-Fi needs `SCION_DEVTOOLS_BIND=<ip>` and a `SCION_DEV_TOKEN` of 16+ characters in the app's environment and `scion dev --host <ip> --token <token>` (USB: `iproxy`, Android: `adb forward`, both done for you).

## Scion Go — Live Device Preview (`scion go`)
- `scion go [package] [--host <ip>] [--port <n>]` builds the browser/wasm preview bundle (with the dev agent bridge) and prints a camera-scannable Unicode QR of a tokenized LAN preview URL plus USB-forwarding commands — `adb reverse tcp:P tcp:P` (Android) / `iproxy P P` (iOS) — so a physical device previews over Wi-Fi or a USB cable with zero `.ipa`/`.apk` rebuilds. `GoSession { host, port, token }` exposes `preview_url()`, `usb_preview_url()`, `qr_string()`, `android_usb_commands()`, `ios_usb_commands()`.

## Security Model & Secrets (Non-Negotiable)
- **Secrets never in plaintext storage.** Store tokens, passwords, API keys, and refresh tokens in `scion_platform::SecureStorage` (iOS Keychain / Android KeyStore / EncryptedSharedPreferences) — NOT in `storage::kv()`, which is plaintext app-data. `scion check` emits `SCION008` (error) when a sensitive key name (`token`, `secret`, `password`, `api_key`, `private_key`, `refresh_token`) is written via `storage::kv()`.
- **`Redacted<T>` (`scion_core::Redacted`)** wraps a secret so its `Debug`/`Display` render `"[REDACTED]"` while equality, ordering, hashing, and `Deref` access still operate on the inner value. Wrapping a secret in a `Store`/`Signal` state field guarantees it is masked in `scion mcp` `get_stores` and `StoreDebugSnapshot` even in debug builds; read the real value explicitly with `.expose()` / `.into_inner()`.
- **OTA trust boundary (native vs. Wasm).** Native AOT Rust (`scion-ios`/`scion-android`) is fully trusted. A `scion-ota` `.wasm` hotfix is UNTRUSTED code: it runs only inside the `wasmi` pure interpreter (zero JIT) behind three sandboxed host imports (`host_measure_text`, `host_emit_effect`, `host_log`) — never raw `objc2`, `JNIEnv`, or `.with_native_view`. A patch is accepted only after Ed25519 signature + SHA-256 + ABI-fingerprint verification AND the monotonic anti-downgrade check (version must strictly exceed `max(base_version, last_installed_version)`, blocking replay/rollback even with a valid signature).
- **`OtaLimits` sandbox caps** (`scion_ota::OtaLimits`, configurable via `OtaManager::with_limits`): `fuel_per_dispatch` (default `5_000_000` wasmi fuel units; CPU bound per frame), `memory_pages` (default `256` pages = 16 MiB linear-memory cap), and `max_ops_per_frame` (default `10_000` `MutationOp`s). On fuel/memory/op-cap exhaustion the interpreter aborts the call cleanly and the host falls back to native AOT Rust — never a freeze or OOM.
- **Loopback lock & bearer auth.** `scion mcp` and `scion web dev` bind to `127.0.0.1` by default. A non-loopback `--host` prints a random 32-byte hex `SCION_MCP_TOKEN` and rejects any request without a matching `Authorization: Bearer <token>` header (HTTP `401`). `scion web build --release` ships zero inspection/synthetic-input bridge hooks (`window.scionAgent` is gated behind debug builds / `--dev-bridge`).
- **Supply-chain integrity.** `scion-plugin.toml` / `scion.lock` artifact URLs must be `https://`; a lowercase SHA-256 digest is mandatory; runner SDKs and `.scion-pkg` archives support a detached Ed25519 `.sig`. Archive extraction (`.aar`/`.xcframework`/`.ipa`/`.apk`) rejects Zip-Slip entries (`..`, absolute/rooted paths, Windows drive prefixes, escaping symlinks) before caching under `~/.scion/cache/`.

## Pluggable Fast Dev Backend
- `scion dev` / `scion check` accept `--backend auto|flint|cranelift|llvm`. `auto` detects `flint` (LLVM-free C backend) or `rustc_codegen_cranelift` on `PATH` for sub-second host builds, else falls back to `cargo` (LLVM). `scion ship` / `scion ota build` stay strictly on LLVM (`opt-level="z"`, LTO, 16 KB Android page alignment).

## Build Cache & Disk Usage (`scion cache`)
- Every `scion` build goes to `~/.scion/cache/target/v<scion version>`, shared by all projects; wasm guests go to `~/.scion/cache/wasm-target`. Do not create per-project target directories. Opt out with `CARGO_TARGET_DIR=<dir>` or `SCION_LOCAL_TARGET=1` (project `target/`).
- `sccache` is used automatically when installed, unless a `rustc-wrapper` is already configured.
- Out of disk? Run `scion cache status`, then `scion cache prune --dry-run`, then `scion cache prune`. Never `rm -rf ~/.scion`: it holds the debug keystore and pinned plugins.
- After `scion ship` and `scion clean`, a background prune runs if `~/.scion/cache` exceeds `SCION_CACHE_MAX_GB` (default `8`; `0` disables it).

## Zero-Bridge Native AI (`scion-ai`)
- Unified `LlmEngine: Send + Sync` trait: `stream_chat(req: ChatRequest, cancel: CancelToken, on_chunk: Box<dyn FnMut(StreamChunk)+Send>) -> Result<CompletionStats, AiError>`, `embed(&[&str]) -> Vec<Vec<f32>>`, `capabilities() -> EngineCapabilities { context_window, accelerator: AppleFoundationModels|Metal|Vulkan|CpuNeon|Remote, estimated_ram_bytes, available }`.
- `ChatRequest` carries `thinking_budget: Option<u32>` (caps reasoning `<think>` tokens on reasoning models). `StreamChunk::{ThinkingDelta(String), Token(String), ToolCall { id, name, arguments_json }, Done(CompletionStats)}`; `ChatRole::{System,User,Assistant,Tool}`; `ToolSpec { name, description, schema_json }`.
- `AiEffect::stream_chat(engine: Arc<dyn LlmEngine>, req, cancel, map_chunk)` returns an `Effect<E>` built on `Effect::task` + `MainThreadWaker` so a background inference thread pushes decoded deltas straight into `Store<B>::reduce` with zero polling / zero bridge serialization. `CancelToken::cancel()` aborts mid-stream.
- `HybridRouterEngine::new(chain).with_heavy_reasoning_escalation(true)` tries engines in order (e.g. Apple FM → local llama → remote), falling back when one is unavailable and auto-routing high-`thinking_budget` requests to a `Remote` backend. `MockLlmEngine` is the deterministic host/test engine.
- Backends (Cargo features; `apple-foundation-models` + `remote-openai` are default, the local ones are opt-in): `apple-foundation-models` (iOS 26/27 shim `.xcframework`), `local-llama` (direct llama.cpp FFI; mmap + flash_attn + `n_gpu_layers=-1` + KV-cache quant), `local-candle` (pure Rust), `remote-openai` (OpenAI-compatible SSE). Native model weights + GPU inference live in the AOT host; `.wasm` OTA patches hot-update prompts/`thinking_budget`/tool schemas over `HostEffectKind::AiChatStream`/`AiEmbed` (`host_emit_effect`).
- `ModelManager`: atomic `.part` GGUF download + resume + mandatory SHA-256 verify before load (corrupt payloads rejected). `DeviceMemoryGuard` probes RAM and recommends `QuantTier::{Q4_K_M,IQ4_XS,Q3_K_M}` + safe `n_ctx` (3 GB vs 8 GB profiles), shrinking the KV cache on an OS memory warning before iOS Jetsam / Android LMK.
- `scion ai init [--backend hybrid|apple-fm|llama|candle|remote]` generates `scion-plugin.toml` (https-only, SHA-256'd archives) and injects `com.apple.developer.kernel.increased-memory-limit` into `Entitlements.plist`.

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
- `scion go [PACKAGE] [--host <ip>] [--port <n>]` serves the preview on the LAN and prints a scannable QR + USB-forwarding commands for live on-device preview (Wi-Fi or cable).
- `scion ota keygen` creates the signing and public key files. Keep the private key outside source control. Embed the public key in the native release.
- `scion ota build PACKAGE VERSION DIR` signs a screen hotfix using SCION_SIGNING_KEY_FILE against the last shipped scion-abi.lock. Use SCION_PUBLIC_KEY_FILE with `scion ota verify DIR`. Ship native capabilities, permissions, and ABI changes through store review. Interpretation and signing alone do not establish store approval.
- `scion new <name>` — scaffold minimal Safe Rust app + `.mcp.json`
- `scion doctor [--dir <path>] [--json]` — verify iOS/Android toolchains + exact fix commands, then audit the app against store rules: 16 KB ELF pages, `android:exported` and SDK levels, `Info.plist`, `PrivacyInfo.xcprivacy` required-reason APIs, entitlements. `scion ship` runs it as a gate and adds the built Mach-O's `LC_BUILD_VERSION`
- `scion docs --write` — regenerate `ARCHITECTURE.md` and `llms.txt` from the crates, plugin catalog and lints
- `scion check [path] [--strict] [--static-only] [--json]` — static guardrail & `cargo check` diagnostics. Rules: SCION001-008 (safe-Rust/no-Gradle-Xcode/assets/secrets) plus anti-slop & DDD lints SCION009 (no raw hex colors in UI modules), SCION010 (no float money / domain floats — use `i64` minor units), SCION011 (4-state `Query<T>` + pooled `LazyList` with `template_id`), SCION012 (pure `domain-*` crates: no `scion_*`/IO imports), SCION013 (`--strict` only: `ARCHITECTURE.md` / `llms.txt` match the code), SCION014-015 (`cargo check` itself), SCION016 (`--strict` only: built iOS release binaries link no `wasmi` interpreter or dynamic code loader, App Store 2.5.2), and the production-hygiene audit SCION017 (no `.unwrap()` / `.expect()` outside tests), SCION018 (`unsafe` needs a `// SAFETY:` comment), SCION019 (`#[allow]` needs a `reason`), SCION020 (no blocking calls in `async` files). Output ends with a gate receipt: git tree, tools found, every check run or skipped; status `PASS` / `FAIL` / `DEGRADED` (a missing Android SDK or Xcode never passes silently; `--require-tools` fails it)
- `scion docs --llms [--index | --topic <layout|state|navigation|data|ai|security|ota|shipping|ui-craft|ddd|ship|plugins>]` — emit this reference, the root topic index, or one topic-scoped `API`/`Rules`/`Parity`/`Migration` guide
- `scion identity [--tolerance 0.5] [--width 360.0] [--json]` — audit cross-platform frame identity (single geometry authority) and `44×44` touch targets at a normalized width
- `scion dev ... [--screen <route>]` / `scion verify [--screen <route>]` — deep-launch directly into a single screen, bypassing login/onboarding
- `scion mcp [--root <dir>] [--read-only]` — stdio JSON-RPC agent server exposing `inspect_tree`, `get_signals`, `get_stores`, `get_viewport`, `set_viewport`, `advance_clock`, `tap_node`, `type_text`, `focus_node`, `submit_input`, `long_press_node`, `swipe_node(direction)`, `trigger_refresh`, and `run_verify` for driving multi-field forms, overlays, and pull-to-refresh flows deterministically, plus the root-confined workspace tools `search`, `patch_apply`, `scion_check`, `scion_verify`, `scion_imports`, and iOS target tools `scion_ios_devices`, `scion_ios_doctor`, `scion_ios_deploy`
- `scion build --release --platform <ios|android> [--package <name>] [--dir <path>] [--abi <list>]` — release build that exports `dist/symbols/` (iOS `.dSYM`, Android unstripped `.so` per ABI, `manifest.json`) while the shipped binary stays stripped (`scion build --ios` runs the Phonycode `.app` + `.ipa` build driver)
- `scion device <list|boot|screenshot|tap>` — unified iOS (`simctl`) + Android (`emulator`/`adb`) JSON device control
- `scion devices --ios [--json]` — unified pure-Rust iOS target discovery across physical USB/Wi-Fi (`usbmuxd`), macOS Simulators (`simctl`), and virtual iPhones (`vphone`) with a `KIND` column
- `scion deploy --ios [--p12 <path> --profile <path>] [--app <bundle.app>|--package <name>] [--target <id|name|kind>] [--release] [--phonycode] [--out <ipa>] [--launch] [--logs]` — pure-Rust inside-out `apple-codesign` signing (with 2.5.2 release check), `usbmuxd`/`simctl`/`vphone` install, launch, and real-time log/stdio streaming
- `scion phonycode <doctor|devices|build|run|screenshot>` — Xcode-free cross-platform iOS build (`clang`/`lld` + user-imported `iPhoneOS.sdk`), signing, running, and screenshot driver
- `scion run --ios [--device | --target <id|vphone|usb|sim>] [--p12 <path> --profile <path>] [--phonycode]` — build and run on physical iOS hardware, Simulator, or `vphone` VM
- `scion dev [--device sim|ios|android|<host:port>]` — interactive hot reload / restart / asset patching (`--once --platform <ios|android>`: one build, package & install)
- `scion verify [path]` — Universal Device Matrix audit (`320×568` Mini/Split View, `360×800`, `375×667`, `393×852` + IME `336pt`, `430×932`, `852×393` landscape with `59pt` side cutouts, `673×841` foldable, `834×1194`, `1024×1366` tablets; light/dark; `1.0x`/`1.5x`/`2.0x` font scale; overflow, `44×44pt` touch targets, truncation, sibling overlap) + 42 parity conformance cases
- `scion ship --platform <ios|android> [--format apk|aab] [--ad-hoc] [--dry-run] [--cloud]` — pre-flight release gate, pure-Rust `apple-codesign` `.ipa` (auto-injecting `PrivacyInfo.xcprivacy`), zero-Gradle `.apk` & `.aab` with Android 16 KB ELF `PT_LOAD` page-alignment verification
- `scion ship --stage <dev|post-dev|production> --platform <ios|android> [--guest <pkg> | --wasm <file>] [--force-rebuild]` — staged release that reuses the signed native shell cached under `~/.scion/cache/ship` while nothing native changed, re-signing it around a new `app.wasm` and version; `scion ship --status [--json]` lists the cached shells
- `scion ota publish --stage <post-dev|production> --version <v> [--package <name> | --wasm <file>] [--push]` — sign a `.wasm` patch onto the stage's OTA channel without Xcode or Gradle
- `scion open ios [--package <name>] [--no-open]` — generate `.scion/ios/App.xcodeproj` from `scion.toml` and open it in Xcode
- `scion sdk <status|verify|pin|import-ios|ios-status>` — inspect/pin/validate `scion.lock` SHA-256 digests or import an external `iPhoneOS.sdk` for Phonycode cross-builds
- `scion plugin <search|info|add>` — search and install the 150-plugin catalog (see `scion docs --llms --topic plugins`)
- `scion skills install [path] [--target claude|codex|agents|all]` — install the official migration skills (see below) as `SKILL.md` files into `.claude/`, `.codex/`, and/or `.agents/`
- `scion cache status [--json]` — disk usage of `~/.scion/cache/{target,wasm-target,plugins}`, `~/.scion/sdk`, and stale local `target/` folders
- `scion cache prune [--days 7] [--max-gb 8] [--all] [--dry-run] [--json]` — LRU-evict build artifacts, always keeping the most recent build (unless `--all`) and skipping directories a build is using
- `scion clean [path]` — remove a project's local `target/` (keeps `target/ship`)
- `scion ai test [--package <name>] [--with-local-ai]` / `scion ship --with-local-ai` — add `--features local-llama` for native GGUF inference (the app crate must declare that feature)
- `scion gc [--max-age-days 7] [--dry-run]` — prune `~/.scion/cache/target` & unavailable simulators
- `scion mcp` — JSON-RPC 2.0 stdio MCP server exposing:
  - `inspect_tree`: returns every node's `node_id`, `kind`, `tag`, `text`, `hidden`, snapped `frame`, `content_size`
  - `get_signals`: returns live signal count, dirty nodes, clock timestamp, and reactive text values
  - `get_stores`: returns registered BLoC stores, debug state snapshots, and bounded transition history (`#[cfg(debug_assertions)]`)
  - `get_viewport` / `set_viewport`: read or resize viewport, dark mode, font scale, and keyboard height
  - `advance_clock`: fast-forward `VirtualClock` by `ms` milliseconds in 0ms
  - `tap_node`: dispatch `EventKind::Tap` by `node_id`, `tag`, or `(x, y)` hit-test
  - `type_text`: dispatch `EventKind::TextChanged` by `node_id` or `tag`
  - `run_verify`: run the full autonomous layout + parity audit and return JSON
  - `search`: read-only substring search over whitelisted text files under `--root` (skips `target/`, `.git/`, symlinks; max 200 hits)
  - `patch_apply`: apply a unified diff atomically (validated in full first, temp+rename writes); paths must stay inside the root (no `..`, absolute paths or symlink escapes); refused under `--read-only`
  - `scion_check` / `scion_verify` / `scion_imports`: the `scion check --strict` diagnostics + receipt, the tiered `scion verify` report (failing scenarios in full) and the compile-verified import map as compact JSON
  - Transport is stdio or `127.0.0.1` HTTP; a non-loopback `--host` requires the printed `SCION_MCP_TOKEN` bearer token

## Agent Skills (open `SKILL.md` standard, progressive disclosure)
- Seven official skills ship inside the `scion` binary (also at `skills/` in the repository, installable with `npx skills add H4D3ZS/scion-framework` into Claude Code, Cursor, Codex, OpenCode and Gemini CLI, or as the `.claude-plugin`). `scion skills list` prints them; `scion skills install [path] [--target claude|codex|agents|all] [--skill <name>|all]` (default: all skills, all targets) writes `<target>/skills/<name>/SKILL.md` + `references/*.md` and generates a lean root `AGENTS.md` (<100 lines: invariants, build/verify commands, and triggers for when to read each skill). `scion new <name> --with-skills` scaffolds with all seven pre-installed under `.claude/skills/` + `.agents/skills/` and an `AGENTS.md`.
  - `scion` (+ `references/themes/*.md`): writing an app — rules, the `cargo check` / `scion check --strict` / `scion verify` workflow, the compiler-checked error table, 16 recipes that compile as doctests, motion presets (WHEN / DO / BECAUSE) and six theme recipes (liquid glass, material crisp, editorial paper, dark forge, high-contrast utility, warm commerce). Read before generating any app code.
  - `scion-ui-craft` (+ `references/motion-and-gestures.md`): anti-slop native screens — token-only color (SCION009), 4/8pt spacing, 3-tier type, mandatory 4-state async screens + pooled `LazyList` (SCION011), thumb-zone ergonomics, 120–200 FPS GPU motion. Read before any UI screen/component.
  - `scion-rust-ddd` (+ `references/bloc-and-ports.md`): Clean Architecture / DDD — pure `domain-*` crates (SCION012), `app-ports` traits, infra `TryFrom<Dto>` ACLs, thin UI; `i64` money (SCION010), newtypes, closed enums, typed `thiserror`, zero `.unwrap()`. Read before designing crates/domain/BLoCs.
  - `scion-ai-patterns` (+ `references/mobile-memory-and-ota.md`): zero-bridge local & hybrid AI — `LlmEngine` + `AiEffect::stream_chat` + `HybridRouterEngine`, `thinking_budget`, `CancelToken`, `DeviceMemoryGuard` sizing, confirmation-gated tool calls, OTA-hot-patched prompts. Read before any AI feature.
  - `scion-ship-audit`: pre-release checklist — `scion check`/`verify`/`identity`, `Redacted<T>` + `SecureStorage` hygiene, OTA anti-downgrade, `PrivacyInfo.xcprivacy`, 16 KB Android ELF alignment. Read before cutting a release.
- The two migration workflows (also installed above):
  - `migrate-from-react-native`: port a React Native / Expo app — native SDK inventory, a strict RN→Scion mapping (`View`/`Text`/`Pressable`/`FlatList` -> Scion nodes & pooled `LazyList`, `useState` -> `Signal<T>`, Zustand/Redux -> `Store<B>` + `Effect`, Expo Router -> `Router<R>`, Expo modules -> `scion-platform` / `scion-plugin.toml`, EAS Update -> `scion-ota`), phased route-by-route porting, and the mandatory `scion verify` + `scion mcp` parity gates.
  - `migrate-from-flutter`: port a Flutter app — `pubspec.yaml` plugin inventory, a strict Flutter→Scion mapping (`Column`/`Row`/`Stack`/`Expanded` -> `VStack`/`HStack`/`ZStack`/`.flex_grow`, Bloc/Cubit -> `Store<B>` + `store.select(..)`, `ThemeData` -> `ThemeStyle::Unified` + bundled fonts, GoRouter -> `Router<R>`, Shorebird -> `scion-ota`), phased porting, and the same `scion verify` + `scion mcp` gates.
"#
    .to_string()
}
