//! `scion docs --llms` — Compact, machine-readable `llms.txt` API & widget reference
//! for AI coding agents (Codex, Claude Code, ACP clients).

/// Generates Project Scion's machine-readable `llms.txt` reference covering every
/// `scion-ui` widget, `NodeBuilder` layout/style prop, `Copy` `Signal<T>` API,
/// `VirtualClock` rule, and `scion mcp` JSON-RPC tool.
pub fn generate_llms_txt() -> String {
    r#"# Project Scion — Machine-Readable API Reference (llms.txt)

## Architecture Invariants (Non-Negotiable)
- 100% standard Safe Rust user code (`use scion_ui::prelude::*;`). Full Rust syntax (`format!`, closures, iterators, traits, arbitrary Cargo crates).
- ZERO Swift/Kotlin transpilation, ZERO `.swift`/`.kt`/`.xcodeproj`/`build.gradle` files in user repos, ZERO proc-macros (`syn`/`quote`) in user code, ZERO nested generic widget types.
- Flat `SlotMap<NodeId, UiNode>` arena in `scion-core`; concrete `NodeBuilder<'_>` returned by every builder method.
- Single geometry authority: `scion-layout` (`taffy 0.16.1`) with physical DPI pixel snapping (`(v * scale_factor).round() / scale_factor`).
- Direct runtime OS views: UIKit (`objc2-ui-kit`) on iOS; single-call 3-buffer packed-array JNI (`FrameLayout`/`TextView`/`Button`/`EditText`/`ScrollView`/`SurfaceView`) on Android.

## Entry Points
```rust
use scion_ui::prelude::*;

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
- Accessibility (VoiceOver / TalkBack): `.a11y_label(&str)`, `.a11y_role(A11yRole::Button | Header | Text | Image | Input | Link | Tab | Switch | None)` (`scion verify` enforces labels & `44×44pt` hit targets on interactive controls)
- `LazyList` View Pooling: `.template_id(u32)` + `rt.update_list_item(list_id, slot_index, item_index)` emitting `MutationOp::BindListTemplate` / `MutationOp::UpdateListItem`
- Surface: `.background(u32 /* 0xRRGGBBAA */)`, `.corner_radius(f32)`, `.border(f32, u32)`, `.hidden(bool)`, `.opacity(f32)`
- Events: `.on_tap(\|\| ...)`, `.on_text_changed(\|String\| ...)`, `.on_submit(\|\| ...)`, `.on_long_press(\|\| ...)`, `.on_swipe(\|SwipeDirection::Left|Right|Up|Down\| ...)`, `.on_refresh(\|\| ...)`, `.on_event(EventKind, \|EventPayload\| ...)`
- Forms & Gestures: `.return_key_type(ReturnKeyType::Done|Next|Search|Send)` on `TextInput`; `.refreshing(Signal<bool>)` drives the native pull-to-refresh spinner (`UIRefreshControl` / swipe-refresh) on `ScrollView` / `LazyList`.
- Reactivity: `.reactive(\|patch: &mut NodePatch<'_>\| ...)`
- Raw OS View Escape Hatch: `.with_native_view(\|view: &mut dyn Any\| ...)` (`Retained<UIView>` on iOS)

## Native Stack, Tabs & Bottom Sheet Router (`scion_router::Router<R>`)
- Implement `Route` (`route_id`, optional `title`, optional `parse_deep_link(&str) -> Option<Self>`).
- Create once with `Router::new(&rt, Home)` or `Router::with_tabs(&rt, vec![Home, Feed])` (backed by `Store<RouterBloc<R>>`, `Copy` handle).
- Navigate cleanly: `router.push(route)`, `router.pop()`, `router.replace(route)`, `router.switch_tab(idx)`, `router.present_sheet("filters", vec![0.5, 1.0])`, `router.dismiss_sheet()`, `router.handle_deep_link("app://profile/1")`.
- Fine-grained selectors: `router.select_current()`, `router.select_tab()`, `router.select_sheet_id()`.
- Flush native transitions (`PushRoute`, `PopRoute`, `PresentSheet`, `DismissSheet`) via `router.flush_to_runtime(&mut rt)` -> `UINavigationController` / `UISheetPresentationController` on iOS and `OnBackInvokedCallback` + sheet overlay on Android.

## Tier-A `scion-platform` Native APIs & Zero-Gradle Plugins (`scion-plugin.toml`)
- `scion-platform` traits + deterministic host mocks (`Mock*`): `SecureStorage`, `Clipboard`, `Haptics`, `WebAuth` (`ASWebAuthenticationSession` / Chrome Custom Tabs), `Location` (`CoreLocation` / `LocationManager`), `CameraCapture` (`AVFoundation` / `Camera2`), `Biometrics` (`LocalAuthentication` / `BiometricPrompt`), `PushToken` (APNs/FCM -> `EffectDispatcher`), `DeepLinks` (Universal/App Links -> `EffectDispatcher`).
- Declarative `scion-plugin.toml` manifests (in project root or `plugins/*/scion-plugin.toml`) declare `[ios.info_plist]`, `[ios.entitlements]`, `xcframework_url`+`xcframework_sha256`, and `[android]` `permissions`, `activities`, `aar_url`+`aar_sha256`, cached in `~/.scion/cache/plugins/` and merged into `Info.plist` / `AndroidManifest.xml` in pure Rust during `scion dev` and `scion ship`.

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
- `let q = Query::<T>::new(&rt);` holds a reactive `Signal<QueryState<T>>`. `QueryState<T>::{Idle, Loading, Ready(T), Stale(T), Error(String)}` (`.value()`, `.is_fetching()`).
- `q.state()` (reactive read) / `q.state_untracked()`; `q.begin_load()` / `q.refetch()` keep a prior `Ready(v)` as `Stale(v)` (stale-while-revalidate); `q.resolve(value)` -> `Ready`; `q.fail(msg)` keeps cached data as `Stale` else `Error`; `q.invalidate()` revalidates. Drive completions from an `Effect::task`.

## Persistent Storage (`scion_platform::storage`)
- Typed key-value: `storage::kv()` (app data dir; `storage::kv_at(dir)` for scoped/test stores) with `set<T: Serialize>(key, &T)`, `get<T: DeserializeOwned>(key) -> Option<T>`, `remove(key)`, `contains(key)`.
- Versioned SQLite (feature `sqlite`): `storage::open_db(name, &[migration_sql])` opens a WAL `rusqlite::Connection`, applying migrations tracked by `PRAGMA user_version`.

## Security Model & Secrets (Non-Negotiable)
- **Secrets never in plaintext storage.** Store tokens, passwords, API keys, and refresh tokens in `scion_platform::SecureStorage` (iOS Keychain / Android KeyStore / EncryptedSharedPreferences) — NOT in `storage::kv()`, which is plaintext app-data. `scion check` emits `SCION008` (error) when a sensitive key name (`token`, `secret`, `password`, `api_key`, `private_key`, `refresh_token`) is written via `storage::kv()`.
- **`Redacted<T>` (`scion_core::Redacted`)** wraps a secret so its `Debug`/`Display` render `"[REDACTED]"` while equality, ordering, hashing, and `Deref` access still operate on the inner value. Wrapping a secret in a `Store`/`Signal` state field guarantees it is masked in `scion mcp` `get_stores` and `StoreDebugSnapshot` even in debug builds; read the real value explicitly with `.expose()` / `.into_inner()`.
- **OTA trust boundary (native vs. Wasm).** Native AOT Rust (`scion-ios`/`scion-android`) is fully trusted. A `scion-ota` `.wasm` hotfix is UNTRUSTED code: it runs only inside the `wasmi` pure interpreter (zero JIT) behind three sandboxed host imports (`host_measure_text`, `host_emit_effect`, `host_log`) — never raw `objc2`, `JNIEnv`, or `.with_native_view`. A patch is accepted only after Ed25519 signature + SHA-256 + ABI-fingerprint verification AND the monotonic anti-downgrade check (version must strictly exceed `max(base_version, last_installed_version)`, blocking replay/rollback even with a valid signature).
- **`OtaLimits` sandbox caps** (`scion_ota::OtaLimits`, configurable via `OtaManager::with_limits`): `fuel_per_dispatch` (default `5_000_000` wasmi fuel units; CPU bound per frame), `memory_pages` (default `256` pages = 16 MiB linear-memory cap), and `max_ops_per_frame` (default `10_000` `MutationOp`s). On fuel/memory/op-cap exhaustion the interpreter aborts the call cleanly and the host falls back to native AOT Rust — never a freeze or OOM.
- **Loopback lock & bearer auth.** `scion mcp` and `scion web dev` bind to `127.0.0.1` by default. A non-loopback `--host` prints a random 32-byte hex `SCION_MCP_TOKEN` and rejects any request without a matching `Authorization: Bearer <token>` header (HTTP `401`). `scion web build --release` ships zero inspection/synthetic-input bridge hooks (`window.scionAgent` is gated behind debug builds / `--dev-bridge`).
- **Supply-chain integrity.** `scion-plugin.toml` / `scion.lock` artifact URLs must be `https://`; a lowercase SHA-256 digest is mandatory; runner SDKs and `.scion-pkg` archives support a detached Ed25519 `.sig`. Archive extraction (`.aar`/`.xcframework`/`.ipa`/`.apk`) rejects Zip-Slip entries (`..`, absolute/rooted paths, Windows drive prefixes, escaping symlinks) before caching under `~/.scion/cache/`.

## Pluggable Fast Dev Backend
- `scion dev` / `scion check` accept `--backend auto|flint|cranelift|llvm`. `auto` detects `flint` (LLVM-free C backend) or `rustc_codegen_cranelift` on `PATH` for sub-second host builds, else falls back to `cargo` (LLVM). `scion ship` / `scion ota build` stay strictly on LLVM (`opt-level="z"`, LTO, 16 KB Android page alignment).

## Zero-Bridge Native AI (`scion-ai`)
- Unified `LlmEngine: Send + Sync` trait: `stream_chat(req: ChatRequest, cancel: CancelToken, on_chunk: Box<dyn FnMut(StreamChunk)+Send>) -> Result<CompletionStats, AiError>`, `embed(&[&str]) -> Vec<Vec<f32>>`, `capabilities() -> EngineCapabilities { context_window, accelerator: AppleFoundationModels|Metal|Vulkan|CpuNeon|Remote, estimated_ram_bytes, available }`.
- `ChatRequest` carries `thinking_budget: Option<u32>` (caps reasoning `<think>` tokens on reasoning models). `StreamChunk::{ThinkingDelta(String), Token(String), ToolCall { id, name, arguments_json }, Done(CompletionStats)}`; `ChatRole::{System,User,Assistant,Tool}`; `ToolSpec { name, description, schema_json }`.
- `AiEffect::stream_chat(engine: Arc<dyn LlmEngine>, req, cancel, map_chunk)` returns an `Effect<E>` built on `Effect::task` + `MainThreadWaker` so a background inference thread pushes decoded deltas straight into `Store<B>::reduce` with zero polling / zero bridge serialization. `CancelToken::cancel()` aborts mid-stream.
- `HybridRouterEngine::new(chain).with_heavy_reasoning_escalation(true)` tries engines in order (e.g. Apple FM → local llama → remote), falling back when one is unavailable and auto-routing high-`thinking_budget` requests to a `Remote` backend. `MockLlmEngine` is the deterministic host/test engine.
- Backends (Cargo features): `apple-foundation-models` (iOS 26/27 shim `.xcframework`), `local-llama` (direct llama.cpp FFI; mmap + flash_attn + `n_gpu_layers=-1` + KV-cache quant), `local-candle` (pure Rust), `remote-openai` (OpenAI-compatible SSE). Native model weights + GPU inference live in the AOT host; `.wasm` OTA patches hot-update prompts/`thinking_budget`/tool schemas over `HostEffectKind::AiChatStream`/`AiEmbed` (`host_emit_effect`).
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
- `scion ota keygen` creates the signing and public key files. Keep the private key outside source control. Embed the public key in the native release.
- `scion ota build PACKAGE VERSION DIR` signs a screen hotfix using SCION_SIGNING_KEY_FILE against the last shipped scion-abi.lock. Use SCION_PUBLIC_KEY_FILE with `scion ota verify DIR`. Ship native capabilities, permissions, and ABI changes through store review. Interpretation and signing alone do not establish store approval.
- `scion new <name>` — scaffold minimal Safe Rust app + `.mcp.json`
- `scion doctor [--json]` — verify iOS/Android toolchains + exact fix commands
- `scion check [path] [--static-only] [--json]` — static guardrail & `cargo check` diagnostics
- `scion docs --llms` — emit this machine-readable reference
- `scion mcp` — stdio JSON-RPC agent server exposing `inspect_tree`, `get_signals`, `get_stores`, `get_viewport`, `set_viewport`, `advance_clock`, `tap_node`, `type_text`, `focus_node`, `submit_input`, `long_press_node`, `swipe_node(direction)`, `trigger_refresh`, and `run_verify` for driving multi-field forms, overlays, and pull-to-refresh flows deterministically
- `scion device <list|boot|screenshot|tap>` — unified iOS (`simctl`) + Android (`emulator`/`adb`) JSON device control
- `scion dev --platform <ios|android> [--once]` — shared-cache incremental build, package & hot-reload
- `scion verify [path]` — Universal Device Matrix audit (`320×568` Mini/Split View, `360×800`, `375×667`, `393×852` + IME `336pt`, `430×932`, `852×393` landscape with `59pt` side cutouts, `673×841` foldable, `834×1194`, `1024×1366` tablets; light/dark; `1.0x`/`1.5x`/`2.0x` font scale; overflow, `44×44pt` touch targets, truncation, sibling overlap) + 42 parity conformance cases
- `scion ship --platform <ios|android> [--format apk|aab] [--ad-hoc] [--dry-run] [--cloud]` — pre-flight release gate, pure-Rust `apple-codesign` `.ipa` (auto-injecting `PrivacyInfo.xcprivacy`), zero-Gradle `.apk` & `.aab` with Android 16 KB ELF `PT_LOAD` page-alignment verification
- `scion sdk <status|verify|pin>` — inspect, pin, and validate `scion.lock` SHA-256 digests for `ios-shell.app` and `ScionActivity.aar`
- `scion skills install [path] [--target claude|codex|agents|all]` — install the official migration skills (see below) as `SKILL.md` files into `.claude/`, `.codex/`, and/or `.agents/`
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

## Migration Skills (open `SKILL.md` standard)
- Two official agent workflows ship inside the `scion` binary and install with `scion skills install [path] [--target claude|codex|agents|all]` (default `all`) into `<target>/skills/<name>/SKILL.md`:
  - `migrate-from-react-native`: port a React Native / Expo app — native SDK inventory, a strict RN→Scion mapping (`View`/`Text`/`Pressable`/`FlatList` -> Scion nodes & pooled `LazyList`, `useState` -> `Signal<T>`, Zustand/Redux -> `Store<B>` + `Effect`, Expo Router -> `Router<R>`, Expo modules -> `scion-platform` / `scion-plugin.toml`, EAS Update -> `scion-ota`), phased route-by-route porting, and the mandatory `scion verify` + `scion mcp` parity gates.
  - `migrate-from-flutter`: port a Flutter app — `pubspec.yaml` plugin inventory, a strict Flutter→Scion mapping (`Column`/`Row`/`Stack`/`Expanded` -> `VStack`/`HStack`/`ZStack`/`.flex_grow`, Bloc/Cubit -> `Store<B>` + `store.select(..)`, `ThemeData` -> `ThemeStyle::Unified` + bundled fonts, GoRouter -> `Router<R>`, Shorebird -> `scion-ota`), phased porting, and the same `scion verify` + `scion mcp` gates.
- `scion new <name> --with-skills` scaffolds a project with both skills pre-installed under `.claude/skills/`.
"#
    .to_string()
}
