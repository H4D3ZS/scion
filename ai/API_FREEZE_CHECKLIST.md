# `scion::prelude` freeze checklist

**Status: FROZEN for dataset generation (2026-12-11, branch `feat/day1-p0-and-api-freeze`).**
Every item under "Before freeze" is either resolved in code or explicitly accepted below; the
stable tables, `ai/imports.rs` (prelude and nested-path blocks) and the 16 recipes of
`skills/scion/` (`ai/SKILL.md` is the same text as one file) compile with warnings denied. Changing a
frozen name after generation invalidates the trajectories that used it: re-run
`tools/scion-dataset/generate_traces.py` instead of patching samples.

Audit of the public surface an app (and a `scion-dev` LoRA) is written against, taken from the
source on `main` at 8cdef8f (workspace 0.3.0), updated on this branch. Every name below was
checked against the code; names in the **Stable** tables also compile in `ai/imports.rs`
(`cargo test -p scion --test ai_imports`) or in a recipe of the skill (doctests, warnings denied).

Decision rule: train only on what is in **Stable**. Each **Before freeze** item either changes a
signature an app calls, or would teach the model something wrong; fix or explicitly accept it
before generating the dataset, because a renamed API makes every trajectory that used it
negative training signal.

## Stable (ready to freeze)

### Entry and arena

| API | Source | Notes |
| --- | --- | --- |
| `pub fn build_app(rt: &mut Runtime)` + `run_app(build_app)` + `scion::android_entry!(build_app)` | `scion-ui/src/lib.rs` | `run_app` takes `impl Fn(&mut Runtime) + Send + Sync + 'static`; on a desktop host it runs a headless layout pass. |
| `Runtime::new`, `Runtime::with_viewport`, `rt.build(|cx| ..)`, `rt.viewport()`, `rt.create_signal` | `scion-core/src/runtime.rs` | |
| `UiContext` containers: `screen`, `vstack`, `hstack`, `zstack`, `view`, `scroll_view(ScrollAxis, ..)`, `auto_grid(min_w, ..)`, `adaptive_stack(bp, ..)`, `readable_container(max_w, ..)`, `overlay(Signal<bool>, dismiss, ..)` | `runtime.rs` | All return `NodeBuilder<'_>`. |
| `UiContext` leaves: `text`, `reactive_text`, `button`, `text_input(Signal<String>)`, `image(ImageSource)`, `web_view`, `platform_view`, `metal_surface`, `shimmer` | `runtime.rs` | |

### `NodeBuilder` modifiers (`scion-core/src/runtime.rs`)

| Group | Methods |
| --- | --- |
| Layout (taffy) | `padding(Insets)`, `padding_all`, `padding_start/end`, `margin`, `margin_start/end`, `gap`, `width/height/min_*/max_*(impl Into<Dimension>)` (`Dimension::{Auto, Px, Percent}`, `From<f32>`), `width_pct`, `height_pct`, `aspect_ratio`, `flex_grow`, `flex_shrink`, `flex_wrap(bool)`, `wrap()`, `align_items(Align)`, `align_self`, `justify_content(Justify)`, `layout(LayoutStyle)` |
| Responsive | `on_compact`, `on_medium`, `on_expanded`, `on_compact_narrow`, `on_landscape`, `on_portrait`, `responsive_rule`, `fluid_font/padding/gap(min, vw%, max)`, `ignore_safe_area`, `avoid_keyboard(KeyboardBehavior)` |
| Style | `background(u32)`, `corner_radius`, `border(w, rgba)`, `text_color`, `font_size`, `font_weight`, `font_family`, `opacity`, `hidden`, `placeholder`, `placeholder_color`, `content_mode`, `min_lines`, `return_key_type` |
| Events | `on_tap`, `on_long_press`, `on_text_changed`, `on_submit`, `on_swipe` (system back gesture only), `on_pan` (hears the drag of a node with `on_pan_motion`, which is what moves it), `on_refresh` + `refreshing(Signal<bool>)` (iOS only), `on_appear`, `on_dispose`, `on_navigation`, `on_event` |
| Reactivity | `reactive(|patch: &mut NodePatch| ..)` with `set_hidden`, `set_opacity`, `set_text`, `set_text_color`, `set_background_color`, `set_font_size`, `set_a11y_label`, `set_a11y_disabled`, `content_size()` (read), ... |
| Accessibility | `a11y_label`, `a11y_role(A11yRole)`, `a11y_hint`, `semantics(SemanticsNode)` |
| Misc | `tag`, `id()`, `transition(TransitionSpec)`, `transform`, `haptic`, `with_native_view` |

### State

| API | Notes |
| --- | --- |
| `cx.use_state(v) -> Signal<T>` | `Signal<T>` is `Copy`: `get` (tracked, `T: Clone`), `get_untracked`, `with`, `with_untracked`, `set`, `set_if_changed`, `update`. Every hook takes `&mut cx`: call it on its own `let` line. |
| `cx.use_query::<T>() -> Query<T>` | `state()` (tracked), `state_untracked`, `begin_load`, `refetch`, `resolve`, `fail`, `invalidate`; `QueryState::{Idle, Loading, Ready, Stale, Error}`. |
| `cx.use_derived(move || ..) -> Signal<T>`, `cx.use_effect(move || ..)` | Dependencies are tracked automatically; no dependency arrays. |
| `Bloc` (`type State`, `type Event`, `fn reduce(&mut State, Event) -> Effect<Event>`), `cx.create_store::<B>(init)`, `store.dispatch`, `store.select(|s| ..) -> Selector<T>`, `Effect::{none, emit, batch, custom, task}` | `scion-core/src/store.rs`. |
| `cx.spawn(async move { .. }) -> TaskId` | Runs on the UI thread; cancelled with its view. |

### UI facade (`scion-ui`, all in the prelude)

| Group | Names |
| --- | --- |
| Containers | `Row`, `Column`, `Stack`, `Spacer::{new, fixed}`, `Pressable`, `ScrollView::{vertical, horizontal}`, `Modal`, `BottomSheet`, `PageScaffold::{mount, mount_with_footer, mount_with_header, mount_with_chrome}`, `ResponsiveGrid::{with_min_width, columns, mount, mount_items}`, `MasterDetail` |
| Lists | `VirtualList::builder(count, extent).gap(..).build(cx, |cx, index: Signal<usize>| ..)`, `VirtualGrid::builder(..)` |
| Widgets | `button`, `text_field`, `password_field`, `text_area`, `search_field`, `form_field`, `toggle_switch`, `checkbox`, `segmented_control`, `card`, `app_bar`, `app_bar_with_back`, `list_row`, `divider`, `avatar`, `badge`, `empty_state`, `skeleton`, `status_banner`, `toast`, `alert_dialog`, `bottom_sheet`, `tab_dock`, `stat_tile`, `sticky_bar` (signature convention: `cx` first, `theme` last, state as `Signal<T>`) |
| Theme | `Theme` tokens (`ink`, `ink_muted`, `ink_secondary`, `surface`, `surface_elevated`, `accent`, `accent_ink`, `danger`, `success`, `warning`, `hairline`, `xs..xxl`, `radius_card`, `radius_pill`, `hairline_width`, `min_hit`, ...), `Theme::inset`, `Preset::{Editorial, Social, Fintech, Warm, Midnight, Shadcn, Material3}.resolve(cx)` |
| Type | `TextStyle::{display, headline, title, body, label, caption}(theme)` + `.tabular()`, `.color(..)`, `.weight(..)`, `.size(..)`; `.text_style(..)` via the `Typography` trait; `patch.set_text_style(TextStyle::..)` in a reactive closure (the arena's own type is `ResolvedTextStyle`) |
| Motion / glass / shaders | `Spring::{landing, exit, tactile, snappy, bouncy, gentle, sheet, spatial, effects}` + `.transition()` (collapses under the OS reduced-motion setting), `Kinetic::{interactive_press, entrance}`, `Tactile::touch_feedback`, `Heroic::hero`, `animate_to(node, MotionTransform, Spring)`, `NativeChrome::{glass, glass_blur(GlassBlur)}`, `Shaded::shader(Shader::{aurora_from, touch_ripple_from, specular_foil_from, noise_grain_from}(&theme))` |
| Navigation | `Route` trait (`route_id`, optional `title`, `parse_deep_link`), `Router::create(cx, root)`, `push`, `pop`, `replace`, `switch_tab`, `present_sheet`, `dismiss_sheet`, `handle_deep_link`, `gate`, `select_current() -> Selector<R>` |

### Networking (`scion::net`, feature `net`, on by default)

| API | Notes |
| --- | --- |
| `fetch(Request) -> impl Future<Output = Result<Response, NetError>>` | `Request::{get, post, put, patch, delete}(url).header(..).body(..)`, `Request::json(&T) -> Result<Request, NetError>`. |
| `Response { status, headers, body }`, `.ok()`, `.header(name)`, `.text()`, `.json::<T>()` | |
| `sse(Request) -> SseStream`, `stream.next().await -> Option<Result<SseEvent, NetError>>` | `SseEvent { event, data, id }`. |
| `ws::connect(url) -> Result<WebSocket, NetError>`, `send_text`, `send_binary`, `next().await -> Option<Result<ws::Message, NetError>>` | Closed when dropped. |
| `NetError::{Unsupported, Transport, Timeout, Cancelled, Decode, Unreachable}` | `Unreachable` added 2026-12-29 with the owner's approval: nothing was sent. A `match` on `NetError` needs an arm for it. **Changed 2026-12-30, by the coordinator, for the owner to confirm:** `NetError` no longer implements `Display` or `std::error::Error`; `.text()` prints it, `.outcome(method)` and `?` turn it into a `Failure` of the same state. With `Display`, `?` made a timeout a `Failed`, and `load_with_retry` sent the request again. |
| `Client::new(base)`, `.get(path)` and the other methods, `.set_header(name, value)`, `.json::<T>(Request)`, `.send(Request)` | Answers with `Failure`, and knows the method: an unreadable answer to a read is `Failed`, to a write `Inconclusive`. `?` on a `NetError` keeps its state too, read as for a write. |

## Fixed on this branch

Found by running the skill's recipes and the `scion new` scaffold through the real audit
(`run_verify_with_builder`): before these fixes the scaffold itself failed `scion verify`, so the
strict acceptance filter would have rejected every app with tabs, sheets or form fields.

- `scion verify` audited the children of hidden containers (inactive tabs, closed sheets and
  dialogs, hidden routes) and reported them as `zero_area` / `touch_target_too_small`. It now
  skips a node when it or any ancestor is hidden (`hidden_in_tree`, `scion-cli/src/verify.rs`).
- `text_truncation` measured text at the raw Dynamic Type scale while layout honors the text's
  cap (`DISPLAY_SCALE_CAP` for display / headline / title styles) and its traits; every capped
  heading was a false positive at 1.5x / 2.0x. The audit now measures exactly like the layout
  engine (`TextTraits::effective_font_scale`, `measure_with_traits`, rich runs).
- `text_field`, `password_field`, `text_area` and `search_field` never put an accessibility
  label on their native input, so VoiceOver / TalkBack announced an unnamed field (a real a11y
  bug, flagged as `missing_a11y_label`). The input now carries the field label (or the
  placeholder when there is none).
- `run_hello_lippie_parity` read the wasm guest from `~/.scion/cache/wasm-fixture` even when
  cargo ignored `CARGO_TARGET_DIR` and built into the checkout's `target/`, so `scion verify`
  always failed with this toolchain. It now falls back to the checkout's own `target/`.

Regression test: `verify_skips_hidden_subtrees_and_honors_the_display_type_cap`
(`scion-cli/tests/cli_tests.rs`).

## Before freeze: resolved on this branch

1. **`scion verify` audits the user project.** `scion verify` in an app directory builds a
   harness crate in `~/.scion/cache/verify` against the root package's `build_app` and prints
   the same JSON report; `--reference` (or running inside the framework checkout) audits
   hello-lippie. `run_verify_with_builder` is unchanged for `tools/scion-dataset`.
   Test: `scaffold_passes_scion_check_strict_and_scion_verify` (opt-in, slow).
2. **Mocks cannot ship.** `MockSecureStorage`, `MockBiometrics`, `MockLocation`,
   `MockCameraCapture`, `MockWebAuth`, `MockPushToken`, `MockDeepLinks`, `MockQrScanner`,
   `MockPhotoPicker`, `MockShareSheet` and `MockHttp` exist only under `debug_assertions`, and so
   do their prelude re-exports; a release build that names one does not compile. The seed bank
   still excludes auth-token storage, biometrics, location and camera prompts until device
   backends land (accepted: the traits stay in the prelude, the mocks are off the training path).
3. **`llms.txt` names items by path.** `scion docs --write` lists a root export by name and an
   item that stays in its module by path (`devtools::server::serve`, `devtools::ws::sha1`),
   skipping private modules; `ai/imports.rs` compiles a nested-path block
   (`scion::virtualize`, `scion::scion_layout::motion`, `scion::scion_core::display`).
4. **Hooks share one receiver:** `use_state`, `use_derived`, `use_effect`, `spawn`,
   `create_store` and `use_query` are all `&mut self` (`Router::create` takes `&mut cx` too).
   The E0499 row of the error table tells agents to keep each hook on its own `let`.
5. **`cx.use_query::<T>()`** creates a query inside the build (recipe 11).
6. **One list API for apps:** `VirtualList::builder` / `VirtualGrid::builder`. The
   `virtual_list` / `virtual_grid` functions left the prelude (still at `scion::virtualize`);
   `cx.lazy_list` is **deprecated**: no host ever ran its row builder, so such a list was always
   empty. `virtual_list` / `VirtualList::builder` do not compile to it; they keep their own ring of
   recycled cells. SCION011 still names it, which is a defect in the rule.
7. **Canonical widget form:** free functions `name(cx, .., theme)`; a `Name::new(..)` builder
   exists only for optional settings (`BottomSheet::title`, `StatusBanner::title`,
   `StatTile::caption`) and ends in `.mount(cx, ..)`. The scaffold and the skill both say so;
   `TabDock` left the import map in favor of `tab_dock`.
8. **`app_bar(cx, title, theme)` and `app_bar_with_back(cx, title, theme, on_back)`** replace
   the `Option<impl Fn()>` parameter.
11. **`ResolvedTextStyle`** is the arena's type; `NodePatch::set_text_style` takes
    `impl Into<ResolvedTextStyle>` and the prelude's `TextStyle` converts into it.
13. **`MATERIAL3_BASELINE_SEED`** is in the prelude.

## Before freeze: accepted as is (frozen)

9. `chip(.., selected: bool, ..)`, `progress_bar(.., fraction: f32, ..)` and `stepper(Signal<u8>)`
   keep their signatures. Reactive variants exist (`ProgressBar::determinate(..).mount` inside a
   `.reactive` closure, `chip_colors(theme, selected)` with a signal); the skill shows the free
   functions only with static values. Changing them now would churn every template.
10. `NodeBuilder::spring(SpringSpec)` (physical) and `Spring` (designer units, `.physical()` /
    `.transition()`) both stay; the skill teaches `Spring` only. `Kinetic::entrance` is the
    documented entrance API; `entrance_stagger` is what it calls.
12. `scion_core::HapticStyle` / `scion_platform::HapticStyle` (bridged with `From`) and
    `scion_core::devtools::server::Command` / the kit's `Command`: the prelude exports one of
    each and the other is reachable only by path, so no app code collides.
14. `with_native_view(|view: &mut dyn Any| ..)` stays an escape hatch, out of the training data.
15. `Signal::get` requires `T: Clone`; collections are read with `.with(|v| ..)` (error table
    row E0277).
16. No `router.outlet` helper; recipe 7 is the canonical "hide inactive routes" pattern.
17. SCION009-SCION011 still scan `screens/` / `components/` / `crates/ui-*`; the scaffold puts
    screens under `crates/features/<name>/src/screens/`, and the dataset harness under
    `src/screens/generated.rs`, so generated code is always linted. SCION017-SCION020 scan every
    non-test file.

## What the dataset pipeline assumes

- Generated code is one Rust file exposing `pub fn build_app(rt: &mut Runtime)`, placed at
  `src/screens/generated.rs` so the UI lints apply, behind a fixed `lib.rs` that denies warnings
  and forbids `unsafe`.
- Acceptance = `cargo check` clean (warnings denied) + `scion check --strict` with zero
  diagnostics + `run_verify_with_builder` with zero violations.
- Any change to an item in **Stable** after generation invalidates the trajectories that used it:
  re-run `tools/scion-dataset/generate_traces.py` instead of patching samples.
