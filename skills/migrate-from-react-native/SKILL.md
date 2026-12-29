---
name: migrate-from-react-native
description: Port a React Native / Expo app to Project Scion — audit native SDKs, map RN concepts to Scion nodes, Signal<T>, Store<B>, and Router<R>, then migrate route-by-route behind mandatory scion verify + scion mcp parity gates.
---

# Migrate from React Native / Expo to Project Scion

Project Scion is a direct-runtime native UI framework in 100% Safe Rust: every
standard widget mounts an authentic OS view (`UIView`/`UILabel`/`UIButton`/...
on iOS, `FrameLayout`/`TextView`/`Button`/... on Android), `taffy 0.16.1` is the
single geometry authority, and there is no Swift/Kotlin transpilation, no
JavaScript bridge, and no proc-macros in user code. Migration is a *rewrite of
the view and state layers in Rust*, not a transpile. Reuse the RN app only as
the behavioral specification.

Read the repo root `AGENTS.md` (symlinked as `CLAUDE.md`) before writing code
and obey its invariants: user code is 100% Safe Rust, nodes live in a flat
`SlotMap<NodeId, UiNode>` arena, builders return concrete `NodeBuilder<'_>`, and
all `unsafe` FFI stays quarantined inside `scion-ios`/`scion-android`. Run
`scion docs --llms` for the authoritative widget, `Signal<T>`, `Store<B>`,
`Router<R>`, and MCP reference.

## Phase 0 — Read-only inventory (never edit the RN repo)

Produce a written inventory before touching Scion. Do not modify the source app.

- **`package.json` native SDK audit.** List every dependency that reaches a
  native module (`react-native-*`, `expo-*`, `@react-native-*`,
  `react-native-reanimated`, `react-native-gesture-handler`, maps, camera,
  payments, push). Classify each as: (1) covered by a Tier-A `scion-platform`
  trait, (2) needs a `scion-plugin.toml` wrapping a prebuilt `.xcframework`/`.aar`,
  or (3) pure-JS logic that becomes plain Rust.
- **Navigation tree.** Enumerate Expo Router file routes (`app/`) or React
  Navigation navigators (stacks, tabs, modals), their params, and deep-link /
  universal-link schemes.
- **State stores.** Catalog every Zustand store, Redux slice, Jotai atom, and
  React Context provider — their state shape, actions/reducers, selectors,
  async thunks, and side effects (timers, debounced search, network).
- **Persistence keys.** List all `AsyncStorage`, `expo-secure-store`,
  `MMKV`, and `expo-sqlite` keys and their value shapes. Secure keys map to
  `scion-platform` `SecureStorage`; never land tokens in plain JSON.
- **i18n.** Locate locale files (`i18n/*.json`, `expo-localization`) and the
  active-locale resolution rule.
- **`.env` endpoints.** Record every API base URL, feature flag, and build-time
  constant (`app.config.*`, `expo-constants`), noting dev/staging/prod split.

Deliver the inventory as a checklist; each item is a migration work unit.

## Phase 1 — Concept & architecture mapping (strict)

Translate every RN concept through this table. Do not invent a Scion API that
`scion docs --llms` does not list.

| React Native / Expo | Project Scion |
| --- | --- |
| `<View>` / `<SafeAreaView>` | `cx.view(..)` / `cx.vstack(..)` / `cx.hstack(..)` / `cx.zstack(..)`; `cx.screen(..)` injects safe-area + IME insets automatically (no `SafeAreaView`). |
| `<Text>` | `cx.text(&str)` (static) or `cx.reactive_text(\|\| String)` (derived). Native `UILabel`/`TextView` measurement — no manual `numberOfLines` clipping. |
| `<Pressable>` / `<TouchableOpacity>` / `<Button>` | `cx.button(label).on_tap(\|\| ...)` (native `UIButton`/`Button`). For tappable containers use `.on_tap(..)` on any node. |
| `<TextInput>` | `cx.text_input(signal).on_text_changed(\|s\| ...)` with a two-way `Signal<String>`; it runs after the signal updates. |
| `<Image>` | `cx.image(ImageSource::Asset / Bytes / Url)` with `.content_mode(..)`. |
| `<ScrollView>` | `cx.scroll_view(ScrollAxis::Vertical \| Horizontal \| Both, ..)`. |
| `<FlatList>` / `<SectionList>` / `<FlashList>` | `virtual_list(cx, count, row_h, gap, height, \|cx, i\| ..)` or `VirtualList::builder(..)` — a Rust ring of recycled cells inside a native scroll view (`UIScrollView`/`ScrollView`). |
| `StyleSheet` flex props | `NodeBuilder` layout modifiers (`.flex_grow`, `.flex_shrink`, `.align_items`, `.justify_content`, `.gap`, `.padding_all`, `.width`/`.height` via `Dimension`). |
| `Dimensions` / `useWindowDimensions` breakpoints | `cx.adaptive_stack(breakpoint_w, ..)`, `cx.readable_container(max_w, ..)`, `.on_compact/.on_medium/.on_expanded`, `FluidValue { min, vw_percent, max }` — no manual listeners. |
| `useState` / `useReducer` (local) | `Signal<T>` (`rt.create_signal` / `cx.create_signal`). `Copy` even for `Signal<String>`; `.get()` tracks, `.set()`/`.update()` mark only subscribed `NodeId`s dirty. |
| Zustand store / Redux slice / Jotai | `Store<B>` implementing `Bloc` (`reduce(&mut State, Event) -> Effect<Event>`). `cx.create_store::<B>(initial)` once, `cx.use_store::<B>()` anywhere (zero provider nesting). |
| Redux selector / `useSelector` | `store.select(\|s\| s.field)` → `Copy` `Selector<T>`, `PartialEq`-diffed (unrelated field writes mark zero nodes dirty). |
| Redux Thunk / Saga / async action | `Effect` from `reduce`: prefer `Effect::task(\|handle\| ...)` for **background-thread** work (runs off the UI thread, calls `handle.dispatch(event)` to feed results back via the `MainThreadWaker`; requires `Event: Send`). Use `Effect::custom(\|ctx\| ...)` for same-thread async wiring (`ctx.dispatcher()` / `ctx.dispatch(ev)`), plus `Effect::delay` / `Effect::debounce` on the `VirtualClock`. |
| `setTimeout` / debounced search | `Effect::delay(ms, ev)` and `Effect::debounce(key, ms, ev)` on the `VirtualClock` — never `std::thread::sleep`. |
| Expo Router / React Navigation | `Router<R>` (`scion_router`) over a `Route` impl: `router.push/pop/replace`, `router.switch_tab(i)`, `router.handle_deep_link(url)`. Render from `router.select_current()`; use `BottomSheet` for sheets. |
| `Linking` / universal links | `Route::parse_deep_link(&str) -> Option<Self>` + `router.handle_deep_link(..)`. |
| Expo modules (camera, location, biometrics, auth, push, haptics, clipboard) | `scion::sdk::*`. The `scion-platform` traits are interfaces only (debug mock). Sign-in: `cx.web_view` with a callback URL. |
| `AsyncStorage` / `MMKV` | app-owned persistence (serialize via `serde`); **secrets/tokens →** `scion-platform` `SecureStorage` (Keychain / Android KeyStore). |
| Third-party native SDK with no `sdk` module | `scion-plugin.toml` declaring `[ios]` `xcframework_url` + `xcframework_sha256` / `[android]` `aar_url` + `aar_sha256`, permissions, and `Info.plist`/manifest keys (pure-Rust merge; zero Gradle/Xcode). |
| EAS Update (`expo-updates`) | `scion-ota`: `scion ota keygen` → `scion ota build PKG VERSION DIR` (signed against the shipped `scion-abi.lock`) → `scion ota verify`. OTA ships *interpreted screen logic only*; ABI/permission/native-capability changes still go through store review. Release builds hold no interpreter to run it (SCION016), so this is for debug builds and development hosts: do not promise a like-for-like replacement for updates to a store app. |

## Phase 2 — Phased, screen-by-screen porting order

Migrate in this order, gating each step on a green build + unit tests. Do not
port UI before the state it renders exists and is tested.

1. **Scaffold.** `scion new <app>` (or `scion new <app> --with-skills` to drop
   these skills into the new repo's `.claude/skills/`). Confirm `scion check`
   passes on the empty project — zero `.swift`/`.kt`/`.gradle`/`.xcodeproj`.
2. **Domain models & stores first.** Port each Zustand/Redux store to a `Bloc`
   with its `State`/`Event` enums and `reduce`, and port async thunks to
   `Effect::custom`. Write `cargo test` unit tests per store *before* any view:
   dispatch events, drive timers with `rt.advance_clock(ms)`, assert state and
   `Selector` diffs. This is the migration's correctness backbone.
3. **Shared design tokens & fonts.** Port the color palette, type scale, spacing,
   and radii to Rust constants. Bundle the exact font files the RN app used and
   set `ThemeStyle::Unified` for cross-OS visual parity.
4. **Screens, one route at a time.** For each route: build the node tree with
   `cx.screen(..)`, bind reads to `Signal<T>`/`store.select(..)`, wire
   callbacks to `store.dispatch(..)`, and register the route on `Router<R>`.
   Verify the single route with `scion mcp` before moving on.
5. **Wire `scion-platform`.** Replace each inventoried Expo module with its
   Tier-A trait (or a `scion-plugin.toml` plugin), using `Mock*` doubles in
   tests. Move all secrets to `SecureStorage`.
6. **Full audit.** Run `scion verify` across the 21-scenario Universal Device
   Matrix and confirm behavioral parity with the RN app via `scion mcp`.

## Phase 3 — Common RN→Scion pitfalls

- **Delete `KeyboardAvoidingView` hacks.** `cx.screen(..)` + `.avoid_keyboard(KeyboardBehavior::PadBottom)`
  injects live IME + safe-area insets from OS observers. Remove all manual
  keyboard-offset math and `KeyboardAvoidingView` wrappers.
- **No `Rc::clone` / closure capture gymnastics.** `Signal<T>` and `Store<B>`
  are `Copy` handles. Just `move` them into `.on_tap`/`.on_text_changed`
  closures — no `Rc`/`Arc`/`useCallback`/`useRef` dance, no stale-closure bugs.
- **No manual breakpoint listeners.** Replace `Dimensions.addEventListener` /
  `useWindowDimensions` branches with `adaptive_stack`, `readable_container`,
  the `.on_compact/.on_medium/.on_expanded` rules, and `FluidValue`. The
  `Viewport` is recomputed by the framework before every layout pass.
- **Keep native SDKs out of the `scion-ota` `.wasm` boundary.** OTA updates ship
  *interpreted screen logic* across the WASM ABI. Native capabilities, new
  permissions, and ABI changes must ship through a store build — never smuggle a
  native dependency into an OTA payload.
- **Virtualize long lists.** Port `FlatList`/`FlashList` to `virtual_list` with
  `.template_id` pooling; never render thousands of children eagerly.
- **Determinism over `sleep`.** Any timing (debounce, retry backoff, splash)
  uses `Effect::delay`/`Effect::debounce` + `VirtualClock`, so `scion verify`
  and `scion mcp` `advance_clock` can fast-forward it in 0ms.

## Phase 4 — Mandatory parity gates

A route is not "migrated" until both gates pass:

- **`scion verify`** — autonomous layout + parity audit across the 21-scenario
  Universal Device Matrix (phones, foldable, tablets; light/dark; `1.0x`/`1.5x`/
  `2.0x` font scale). It must report zero clipped nodes, zero horizontal
  overflow, zero sub-`44×44pt` touch targets, and zero missing a11y labels.
- **`scion mcp`** — drive the ported flow deterministically: `inspect_tree`
  (snapped `(x,y,w,h)` + text), `tap_node`/`type_text` to replay the RN user
  journey, `advance_clock` for timers, `get_stores`/`get_signals` to assert the
  `Bloc` state matches the RN app's. Compare against the inventory's recorded
  behavior; any divergence is a migration bug, not an acceptable difference.
