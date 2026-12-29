---
name: migrate-from-flutter
description: Port a Flutter app to Project Scion — audit pubspec plugins, map widgets and Bloc/Cubit state to Scion nodes, Signal<T>, Store<B>, and Router<R>, then migrate route-by-route behind mandatory scion verify + scion mcp parity gates.
---

# Migrate from Flutter to Project Scion

Project Scion is a direct-runtime native UI framework in 100% Safe Rust. Unlike
Flutter it does **not** rasterize its own widgets on a Skia/Impeller canvas:
every standard widget mounts an authentic OS view (`UIView`/`UILabel`/`UIButton`
on iOS, `FrameLayout`/`TextView`/`Button` on Android), with `taffy 0.16.1` as the
single geometry authority and no Dart, no `BuildContext`, and no proc-macros in
user code. Migration is a *rewrite of the widget and state layers in Rust*, not a
transpile. Treat the Flutter app as the behavioral specification only.

Read the repo root `AGENTS.md` (symlinked as `CLAUDE.md`) before writing code and
obey its invariants: user code is 100% Safe Rust, nodes live in a flat
`SlotMap<NodeId, UiNode>` arena, builders return concrete `NodeBuilder<'_>`, and
all `unsafe` FFI stays quarantined inside `scion-ios`/`scion-android`. Run
`scion docs --llms` for the authoritative widget, `Signal<T>`, `Store<B>`,
`Router<R>`, and MCP reference.

## Phase 0 — Read-only inventory (never edit the Flutter repo)

Produce a written inventory before touching Scion. Do not modify the source app.

- **`pubspec.yaml` plugin audit.** List every dependency with a platform channel
  or native side (`url_launcher`, `shared_preferences`, `flutter_secure_storage`,
  `geolocator`, `camera`, `local_auth`, `firebase_*`, `google_maps_flutter`,
  payments). Classify each as: (1) covered by a Tier-A `scion-platform` trait,
  (2) needs a `scion-plugin.toml` wrapping a prebuilt `.xcframework`/`.aar`, or
  (3) pure-Dart logic that becomes plain Rust.
- **State machines.** Catalog every `Bloc`/`Cubit` (events, states, `on<Event>`
  handlers, `emit` transitions), `ChangeNotifier`/`Notifier`/Riverpod provider,
  `ValueNotifier`, and any `Stream`/`Timer`-driven side effects.
- **Routes.** Enumerate `GoRouter` routes (paths, params, `ShellRoute` tab
  shells, redirects) or `Navigator 2.0` pages, plus deep-link schemes.
- **Theme tokens.** Extract `ThemeData` — `ColorScheme`, `TextTheme`, spacing,
  radii, elevation — and the light/dark variants. Record bundled font families.
- **l10n.** Locate ARB files (`lib/l10n/*.arb`), the `@@locale` keys, and the
  active-locale resolution rule.
- **Endpoints / config.** Record API base URLs, flavors (`--dart-define`), and
  feature flags per environment (dev/staging/prod).

Deliver the inventory as a checklist; each item is a migration work unit.

## Phase 1 — Concept & architecture mapping (strict)

Translate every Flutter concept through this table. Do not invent a Scion API
that `scion docs --llms` does not list.

| Flutter | Project Scion |
| --- | --- |
| `Column` / `Row` / `Stack` | `cx.vstack(..)` / `cx.hstack(..)` / `cx.zstack(..)`. |
| `Expanded` / `Flexible` | `.flex_grow(f32)` / `.flex_shrink(f32)` on the child `NodeBuilder`. |
| `Container` / `SizedBox` / `Padding` | `cx.view(..)` with `.width`/`.height` (`Dimension`), `.padding_all`/`.padding`, `.background`, `.corner_radius`, `.border`. |
| `Scaffold` / `SafeArea` | `cx.screen(..)` — injects safe-area + IME insets automatically (no `SafeArea`/`MediaQuery.padding`). |
| `Text` | `cx.text(&str)` (static) or `cx.reactive_text(\|\| String)` (derived); native measurement, no manual overflow clipping. |
| `TextField` / `TextFormField` | `cx.text_input(signal).on_text_changed(\|s\| ...)` bound to a two-way `Signal<String>`; it runs after the signal updates. |
| `ElevatedButton` / `TextButton` / `InkWell` / `GestureDetector` | `cx.button(label).on_tap(..)`, or `.on_tap(..)` on any node. |
| `Image` / `Image.network` | `cx.image(ImageSource::Asset / Bytes / Url)` with `.content_mode(..)`. |
| `SingleChildScrollView` | `cx.scroll_view(ScrollAxis::Vertical \| Horizontal \| Both, ..)`. |
| `ListView.builder` / `GridView.builder` | `virtual_list(cx, count, row_h, gap, height, \|cx, i\| ..)` or `VirtualList::builder(..)` — a Rust ring of recycled cells inside a native scroll view (`UIScrollView`/`ScrollView`). `GridView` reflow → `cx.auto_grid(min_item_width, ..)`. |
| `setState` / `StatefulWidget` field | `Signal<T>` (`rt.create_signal` / `cx.create_signal`); `Copy`, `.get()` tracks, `.set()`/`.update()` mark only subscribed `NodeId`s dirty. |
| `Bloc` / `Cubit` | `Store<B>` implementing `Bloc` (`reduce(&mut State, Event) -> Effect<Event>`); `cx.create_store::<B>(initial)` once, `cx.use_store::<B>()` anywhere. Cubit methods become `Event` variants. |
| `BlocBuilder` / `context.select` / `BlocSelector` | `store.select(\|s\| s.field)` → `Copy` `Selector<T>`, `PartialEq`-diffed (unrelated field writes mark zero nodes dirty). Read the whole state with `store.with_state(\|s\| ..)`. |
| `Stream` / async in a Bloc / `emit` after `await` | `Effect` from `reduce`: `Effect::task(\|handle\| ...)` runs background-thread work and feeds events back via `handle.dispatch(ev)` + the `MainThreadWaker` (requires `Event: Send`); `Effect::custom(\|ctx\| ...)` is the same-thread escape hatch (`ctx.dispatcher()` / `ctx.dispatch(ev)`). |
| `Timer` / `debounce` / `Future.delayed` | `Effect::delay(ms, ev)` / `Effect::debounce(key, ms, ev)` on the `VirtualClock` — never `std::thread::sleep` or wall-clock `sleep`. |
| `GoRouter` / `Navigator 2.0` | `Router<R>` (`scion_router`) over a `Route` impl: `router.push/pop/replace`, `router.switch_tab(i)` (`ShellRoute` tabs), `router.handle_deep_link(url)`. Render from `router.select_current()`; use `BottomSheet` for sheets. |
| `ThemeData` / `Theme.of(context)` | Rust token constants + `ThemeStyle::Unified` (default cross-OS parity) and bundled fonts (iOS and Android; the web does not load them); use `ThemeStyle::PlatformNative` only when you *want* OS-idiomatic look. |
| `RefreshIndicator` (pull-to-refresh) | `.on_refresh(\|\| store.dispatch(Event::Reload))` on a `cx.scroll_view(..)`, with `.refreshing(signal)` driving `UIRefreshControl`. iOS only: add a refresh button for Android and web. |
| Platform channel plugins (`geolocator`, `camera`, `local_auth`, secure storage, push) | `scion::sdk::*`. The `scion-platform` traits are interfaces only (debug mock). Sign-in: `cx.web_view` with a callback URL. Secrets: `SecureStorage`. |
| `shared_preferences` | app-owned persistence via `serde`; **secrets →** `SecureStorage` (Keychain / Android KeyStore), never plain JSON. |
| Plugin with no `sdk` module | `scion-plugin.toml` with `[ios]` `xcframework_url` + `xcframework_sha256` / `[android]` `aar_url` + `aar_sha256`, permissions, `Info.plist`/manifest keys (pure-Rust merge; zero Gradle/Xcode). |
| Shorebird code push | `scion-ota`: `scion ota keygen` → `scion ota build PKG VERSION DIR` (signed against the shipped `scion-abi.lock`) → `scion ota verify`. Interpreted screen logic only; native/ABI/permission changes go through store review. Release builds hold no interpreter to run it (SCION016), so this is for debug builds and development hosts: do not promise a like-for-like replacement for updates to a store app. |

## Phase 2 — Phased, screen-by-screen porting order

Migrate in this order, gating each step on a green build + unit tests. Do not
port a widget before the state it renders exists and is tested.

1. **Scaffold.** `scion new <app>` (or `scion new <app> --with-skills`). Confirm
   `scion check` passes — zero `.swift`/`.kt`/`.gradle`/`.xcodeproj`, zero Dart.
2. **Blocs first.** Port each `Bloc`/`Cubit` to a Scion `Bloc` with its
   `State`/`Event` enums and `reduce`; async handlers become `Effect::custom`,
   timers become `Effect::delay`/`Effect::debounce`. Write `cargo test` per
   store *before* any widget: dispatch events, advance time with
   `rt.advance_clock(ms)`, assert state and `Selector` diffs.
3. **Theme tokens & fonts.** Port `ThemeData` to Rust constants, bundle the exact
   fonts, and set `ThemeStyle::Unified` for a matching look on iOS and Android.
4. **Screens, one route at a time.** Build each `cx.screen(..)` tree, bind reads
   to `Signal<T>`/`store.select(..)`, wire callbacks to `store.dispatch(..)`,
   register the route on `Router<R>`, and verify it with `scion mcp` before the
   next.
5. **Wire `scion-platform`.** Replace each inventoried plugin with its Tier-A
   trait (or a `scion-plugin.toml` plugin), `Mock*` doubles in tests; move
   secrets to `SecureStorage`.
6. **Full audit.** Run `scion verify` across the 21-scenario Universal Device
   Matrix and confirm behavioral parity via `scion mcp`.

## Phase 3 — Common Flutter→Scion pitfalls

- **No `MediaQuery.of(context)` branching.** Replace responsive `MediaQuery`
  reads with `cx.adaptive_stack(breakpoint_w, ..)`, `cx.readable_container(max_w, ..)`,
  the `.on_compact/.on_medium/.on_expanded` rules, and
  `FluidValue { min, vw_percent, max }`. The framework recomputes the `Viewport`
  before every layout pass — no manual width math.
- **No `BuildContext` lookups.** There is no context tree to walk. Reach shared
  state with `cx.use_store::<B>()` (zero provider nesting) and local state with
  `Copy` `Signal<T>` handles `move`d into closures — no `InheritedWidget`,
  `Provider`, or `context.read<T>()`.
- **No manual keyboard insets.** `cx.screen(..)` + `.avoid_keyboard(KeyboardBehavior::PadBottom)`
  handles IME + safe-area insets from live OS observers; delete `MediaQuery.viewInsets`
  padding and `resizeToAvoidBottomInset` juggling.
- **Keep native plugins out of the `scion-ota` `.wasm` boundary.** OTA ships
  interpreted screen logic across the WASM ABI; native capabilities, new
  permissions, and ABI changes must ship through a store build.
- **Determinism over `Future.delayed`.** All timing uses `Effect::delay`/
  `Effect::debounce` + `VirtualClock` so `scion verify` and `scion mcp`
  `advance_clock` can fast-forward it in 0ms.

## Phase 4 — Mandatory parity gates

A route is not "migrated" until both gates pass:

- **`scion verify`** — autonomous layout + parity audit across the 21-scenario
  Universal Device Matrix (phones, foldable, tablets; light/dark; `1.0x`/`1.5x`/
  `2.0x` font scale). It must report zero clipped nodes, zero horizontal
  overflow, zero sub-`44×44pt` touch targets, and zero missing a11y labels.
- **`scion mcp`** — drive the ported flow deterministically: `inspect_tree`
  for snapped `(x,y,w,h)` + text, `tap_node`/`type_text` to replay the Flutter
  user journey, `advance_clock` for timers, and `get_stores`/`get_signals` to
  assert the `Bloc` state matches the Flutter app's. Any divergence from the
  recorded behavior is a migration bug, not an acceptable difference.
