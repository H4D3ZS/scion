# `scion::prelude` freeze checklist

Audit of the public surface an app (and a `scion-dev` LoRA) is written against, taken from the
source on `main` at 8cdef8f (workspace 0.3.0). Every name below was checked against the code;
names in the **Stable** tables also compile in `ai/imports.rs` (`cargo test -p scion --test
ai_imports`) or in a recipe of `ai/SKILL.md` (doctests, warnings denied).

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
| Events | `on_tap`, `on_long_press`, `on_text_changed`, `on_submit`, `on_swipe`, `on_pan`, `on_refresh` + `refreshing(Signal<bool>)`, `on_appear`, `on_dispose`, `on_navigation`, `on_event` |
| Reactivity | `reactive(|patch: &mut NodePatch| ..)` with `set_hidden`, `set_opacity`, `set_text`, `set_text_color`, `set_background_color`, `set_font_size`, `set_a11y_label`, `set_a11y_disabled`, ... |
| Accessibility | `a11y_label`, `a11y_role(A11yRole)`, `a11y_hint`, `semantics(SemanticsNode)` |
| Misc | `tag`, `id()`, `transition(TransitionSpec)`, `transform`, `shared_element`, `haptic`, `keyboard_docked`, `with_native_view` |

### State

| API | Notes |
| --- | --- |
| `cx.use_state(v) -> Signal<T>` | `Signal<T>` is `Copy`: `get` (tracked, `T: Clone`), `get_untracked`, `with`, `with_untracked`, `set`, `set_if_changed`, `update`. |
| `cx.use_derived(move || ..) -> Signal<T>`, `cx.use_effect(move || ..)` | Dependencies are tracked automatically; no dependency arrays. |
| `Bloc` (`type State`, `type Event`, `fn reduce(&mut State, Event) -> Effect<Event>`), `cx.create_store::<B>(init)`, `store.dispatch`, `store.select(|s| ..) -> Selector<T>`, `Effect::{none, emit, batch, custom, task}` | `scion-core/src/store.rs`. |
| `cx.spawn(async move { .. }) -> TaskId` | Runs on the UI thread; cancelled with its view. |

### UI facade (`scion-ui`, all in the prelude)

| Group | Names |
| --- | --- |
| Containers | `Row`, `Column`, `Stack`, `Spacer::{new, fixed}`, `Pressable`, `ScrollView::{vertical, horizontal}`, `Modal`, `BottomSheet`, `PageScaffold::{mount, mount_with_footer, mount_with_header, mount_with_chrome}`, `ResponsiveGrid::{with_min_width, columns, mount, mount_items}`, `MasterDetail` |
| Lists | `VirtualList::builder(count, extent).gap(..).build(cx, |cx, index: Signal<usize>| ..)`, `VirtualGrid::builder(..)` |
| Widgets | `button`, `text_field`, `password_field`, `text_area`, `search_field`, `form_field`, `toggle_switch`, `checkbox`, `segmented_control`, `card`, `app_bar`, `list_row`, `divider`, `avatar`, `badge`, `empty_state`, `skeleton`, `status_banner`, `toast`, `alert_dialog`, `bottom_sheet`, `tab_dock`, `stat_tile`, `sticky_bar` (signature convention: `cx` first, `theme` last, state as `Signal<T>`) |
| Theme | `Theme` tokens (`ink`, `ink_muted`, `ink_secondary`, `surface`, `surface_elevated`, `accent`, `accent_ink`, `danger`, `success`, `warning`, `hairline`, `xs..xxl`, `radius_card`, `radius_pill`, `hairline_width`, `min_hit`, ...), `Theme::inset`, `Preset::{Editorial, Social, Fintech, Warm, Midnight, Shadcn, Material3}.resolve(cx)` |
| Type | `TextStyle::{display, headline, title, body, label, caption}(theme)` + `.tabular()`, `.color(..)`, `.weight(..)`, `.size(..)`; `.text_style(..)` via the `Typography` trait |
| Motion / glass / shaders | `Kinetic::{interactive_press, entrance}`, `Tactile::touch_feedback`, `Heroic::hero`, `animate_to(node, MotionTransform, Spring)`, `NativeChrome::{glass, glass_blur(GlassBlur)}`, `Shaded::shader(Shader::{aurora_from, touch_ripple_from, specular_foil_from, noise_grain_from}(&theme))` |
| Navigation | `Route` trait (`route_id`, optional `title`, `parse_deep_link`), `Router::create(cx, root)`, `push`, `pop`, `replace`, `switch_tab`, `present_sheet`, `dismiss_sheet`, `handle_deep_link`, `gate`, `select_current() -> Selector<R>` |

### Networking (`scion::net`, feature `net`, on by default)

| API | Notes |
| --- | --- |
| `fetch(Request) -> impl Future<Output = Result<Response, NetError>>` | `Request::{get, post, put, patch, delete}(url).header(..).body(..)`, `Request::json(&T) -> Result<Request, NetError>`. |
| `Response { status, headers, body }`, `.ok()`, `.header(name)`, `.text()`, `.json::<T>()` | |
| `sse(Request) -> SseStream`, `stream.next().await -> Option<Result<SseEvent, NetError>>` | `SseEvent { event, data, id }`. |
| `ws::connect(url) -> Result<WebSocket, NetError>`, `send_text`, `send_binary`, `next().await -> Option<Result<ws::Message, NetError>>` | Closed when dropped. |
| `NetError::{Unsupported, Transport, Timeout, Cancelled, Decode}` | |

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

## Before freeze (fix or explicitly accept)

### Blockers for the dataset generator

1. **`scion verify` cannot audit a user project.** `cmd_verify` (`scion-cli/src/main.rs`) always
   runs `run_verify_hello_lippie()`; on any other project it still reports the reference app. The
   real audit is `scion_cli::verify::run_verify_with_builder(name, builder)`, which
   `tools/scion-dataset` calls from a harness crate. Add `scion verify --project <dir>` (build a
   harness against the project's `build_app`) so the CLI command the skill names means the same
   thing everywhere.
2. **`SecureStorage` and the Tier-A capability traits have no device implementation.** Only
   `MockSecureStorage`, `MockBiometrics`, `MockLocation`, `MockCameraCapture`, `MockWebAuth`,
   `MockPhotoPicker`, `MockShareSheet` and `MockQrScanner` implement them, yet SCION008 tells apps
   to use `SecureStorage`. Exclude auth-token storage, biometrics, location and camera prompts
   from the seed bank (done) until real backends land, or the model learns to ship mocks.
3. **`llms.txt` "Public API by crate" flattens nested modules.** It lists `scion-core` items like
   `serve`, `sha1`, `text`, `string`, `post`, `pump` as if they were root exports; none of them is
   in `scion::prelude` (checked). Agents reading that list will call functions that don't
   resolve. Emit module paths (`devtools::serve`) or list only root/prelude exports.

### Inconsistent signatures

4. `cx.use_state(&self)` but `cx.use_derived(&mut self)`, `cx.use_effect(&mut self)`,
   `cx.spawn(&mut self)`: hooks differ in receiver for no semantic reason, so code that works for
   one fails with E0499 for another inside the same expression. Pick `&mut self` for all (or
   `&self` for all).
5. `Query::new(rt: &Runtime)` has no `UiContext` constructor, unlike `Router::create(cx, ..)`,
   `cx.use_state`, `cx.create_store`. Queries must be created before `rt.build`, which is the most
   common thing a generated screen gets wrong. Add `cx.use_query::<T>()`.
6. Three list APIs: `cx.lazy_list` / `cx.lazy_list_templated` (core; SCION011 errors without a
   template id), `virtual_list(cx, count, row_h, gap, viewport_h, cell)` (fn) and
   `VirtualList::builder(..).build(..)` (builder). Keep one public spelling for apps
   (`VirtualList`), move the others out of the prelude.
7. Duplicate function / builder pairs: `tab_dock(..)` vs `TabDock::new(..).mount(..)`,
   `status_banner(..)` vs `StatusBanner::info(..).title(..).mount(..)`, `stat_tile(..)` vs
   `StatTile::new(..).caption(..).mount(..)`, `bottom_sheet(..)` vs `BottomSheet::new(..).mount(..)`,
   `progress_bar(cx, f32, theme)` vs `cx.progress_bar(ProgressValue)`. Decide which form is
   canonical; the scaffold (`scion new`) and the cookbook currently teach different ones.
8. `app_bar(cx, title, theme, on_back: Option<impl Fn()>)` forces `None::<fn()>` (E0283 without
   it). Split into `app_bar` and `app_bar_with_back`, or take `Option<Box<dyn Fn()>>`.
9. Static vs reactive parameters: `chip(.., selected: bool, ..)` and `progress_bar(.., fraction:
   f32, ..)` take plain values while siblings (`toggle_switch`, `segmented_control`) take
   `Signal<T>`; `stepper` accepts only `Signal<u8>`. Make value-bearing widgets take signals and
   widen `stepper` to an integer generic or `i64`.
10. Two spring types: `NodeBuilder::spring(SpringSpec)` (core) and `animate_to(.., Spring)`
    (`scion-layout`); two entrance APIs: `NodeBuilder::entrance_stagger(i, ms)` and
    `Kinetic::entrance(i, ms)`. Keep one of each.

### Name collisions inside the prelude

11. `TextStyle`: the prelude's is `scion_ui::typography::TextStyle` (explicit export shadows the
    `scion_core::*` glob), but `NodePatch::set_text_style` takes `scion_core::TextStyle`, so
    `patch.set_text_style(TextStyle::title(theme))` fails with E0308. Rename one
    (`TextStyleSpec` / `TypeStyle`) or make `set_text_style` take the UI type.
12. `HapticStyle` exists in `scion_core` and `scion_platform` (the prelude exports the platform one,
    bridged with `From`); `Command` is both `scion_core::devtools::Command` and the kit's command
    palette `Command` (the prelude has the kit's). Rename the internal ones.

### Gaps and still-moving pieces

13. `MATERIAL3_BASELINE_SEED` and other preset constants are not in the prelude (E0425 when a
    recipe uses them); either export them or keep them out of docs.
14. `NodeBuilder::with_native_view(|view: &mut dyn Any| ..)` hands out `&mut dyn Any`, while the
    architecture spec promises `&UIView` / `&JObject`. Fine as an escape hatch, but keep it out of
    training data until the downcast story is documented.
15. Signal ergonomics: `Signal::get` requires `T: Clone`; large collections in signals are read
    with `with(|v| ..)`. Document it in the API (the skill does) or add `get_ref`-style helpers
    before freezing.
16. `Router` tab/stack rendering has no built-in "show the current route" container: screens
    hide inactive routes with `.reactive(|p| p.set_hidden(current.get() != R))` (recipe 7). A
    `router.outlet(cx, |cx, route| ..)` helper would remove the most repeated boilerplate.
17. `scion check` lints SCION009-SCION011 only scan `screens/` and `components/` paths (and
    `crates/ui-*`). An app that keeps everything in `src/lib.rs` is never linted for hex colors,
    unpooled lists or partial `Query` handling. The skill tells agents to use `src/screens/`;
    consider linting every non-theme module.

## What the dataset pipeline assumes

- Generated code is one Rust file exposing `pub fn build_app(rt: &mut Runtime)`, placed at
  `src/screens/generated.rs` so the UI lints apply, behind a fixed `lib.rs` that denies warnings
  and forbids `unsafe`.
- Acceptance = `cargo check` clean (warnings denied) + `scion check --strict` with zero
  diagnostics + `run_verify_with_builder` with zero violations.
- Any change to an item in **Stable** after generation invalidates the trajectories that used it:
  re-run `tools/scion-dataset/generate_traces.py` instead of patching samples.
