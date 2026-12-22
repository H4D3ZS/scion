---
name: scion
description: Write and verify native iOS/Android screens and apps with Scion Framework (100% Safe Rust, authentic UIKit / Android views, taffy layout, Copy signals). Use when generating, editing or fixing Scion Framework app code; themes in references/themes/.
---

# Writing Scion Framework apps

Scion Framework apps are plain Rust. `build_app(rt: &mut Runtime)` builds a flat tree of native views
(`UILabel`, `UIButton`, `TextView`, ...) through `UiContext` builders; `taffy` lays them out;
`Signal<T>` handles re-run only the closures that read them. Every recipe below compiles and runs
as a doctest of the `scion` crate (warnings denied), so the API shown here is the real one.

## Rules

1. One import: `use scion::prelude::*;` (it also brings `fetch`, `sse`, `ws` and `Request`).
2. App code is 100% Safe Rust: no `unsafe`, no Swift/Kotlin/ObjC files, no proc-macros, no custom
   canvas drawing of standard widgets. Native views only.
3. Entry point: `pub fn build_app(rt: &mut Runtime)` in `src/lib.rs` plus
   `scion::android_entry!(build_app);`; `src/main.rs` calls `run_app(build_app)`. (Recipes put
   `main` in the same file for brevity.)
4. Build inside `rt.build(|cx| { ... })`. Containers take a child closure:
   `cx.vstack(|cx| ...)`, `Row::new(cx, |cx| ...)`, `PageScaffold::new(theme).mount(cx, |cx| ...)`.
   Widgets are free functions, `name(cx, ..., theme)` (`button`, `app_bar`, `tab_dock`,
   `stat_tile`, `status_banner`, `toast`); a `Name::new(..)` builder exists only for optional
   settings (`BottomSheet::new(theme).title(..)`, `StatusBanner::info(..).title(..)`) and ends in
   `.mount(cx, ..)`. Long lists: `VirtualList::builder(..)` / `VirtualGrid::builder(..)` only.
5. State: `let n = cx.use_state(0);` gives a `Copy` handle. Read with `.get()` (tracked) or
   `.get_untracked()`, write with `.set(v)` / `.update(|v| ...)`. Capture it in `move` closures; no
   `Rc`, no `clone()`. Derived: `cx.use_derived(move || ...)`. Side effects: `cx.use_effect`.
   Async data: `cx.use_query::<T>()`. Every hook takes `&mut cx`, so call it on its own `let` line.
6. Reactive UI: `cx.reactive_text(move || ...)` for text, `.reactive(move |patch| ...)` for any
   other property (`patch.set_hidden`, `set_opacity`, `set_text_color`, ...).
7. Colors, spacing, radii and type come from the `Theme` (`Preset::X.resolve(cx)`): `theme.ink`,
   `theme.accent`, `theme.m`, `theme.radius_card`, `TextStyle::title(theme)`. Never write hex color
   literals in screens.
8. Layout is flexbox (`taffy`): `.gap`, `.padding(Theme::inset(v))`, `.flex_grow(1.0)`,
   `.align_items(Align::Center)`, `.justify_content(Justify::SpaceBetween)`,
   `.width(Dimension::Percent(100.0))`. Never hard-code a phone width; let rows wrap or grow.
9. Interactive controls need a 44pt target (`.min_height(theme.min_hit)`) and a label
   (`.a11y_label(..)` when the control shows no text).
10. Async work runs in `cx.spawn(async move { ... })` on the UI thread: await `fetch`, `sse`,
    `ws::connect` and write the result straight into signals. The task is cancelled when its view
    is removed.
11. Money and domain values are integers (`i64` cents), never `f32`/`f64`.
12. Production code has no `.unwrap()` / `.expect()` (SCION017), no `unsafe` (SCION006), no
    `#[allow]` without a `reason` (SCION019) and no blocking calls in `async` code (SCION020).
13. Copy is real: no "Lorem ipsum", "TODO", "Click here" or "Oops! Something went wrong"
    (`scion verify` flags them); one example card, not four identical ones.

## Motion (WHEN / DO / BECAUSE)

Springs come from `Spring::{landing, exit, tactile, snappy, bouncy, gentle, sheet}`; every
built-in control already uses the right one, and `reduced_motion` (the OS setting) collapses
all of them to an instant step, so never hand-roll durations.

| WHEN | DO | BECAUSE |
| --- | --- | --- |
| Something arrives (toast, sheet, row, dialog) | `.transition(Spring::landing().transition())` on the container that shows it | Arrivals decelerate (ease-out) and settle; the eye tracks the landing. |
| Something leaves | `Spring::exit()` on the node that animates out | Exits accelerate (ease-in) and are shorter than entrances; nothing lingers. |
| A control answers a touch (switch, tab, segment, chevron) | `Spring::tactile()` (built in to `toggle_switch`, `segmented_control`, `tab_dock`; `accordion` grows with `Spring::spatial()`) | A hint of overshoot reads as physical; more than a hint reads as a toy. |
| Moving anything every frame (drag, parallax) | `animate_to(node, MotionTransform, spring)` or `.transform(..)`; never animate `width` / `padding` | Transforms are paint-only on the compositor; layout props force a taffy pass. |
| Showing a changed number | `animated_counter` (odometer roll) with `.tabular()` type | Digits roll instead of flashing; tabular numerals keep the width stable. |
| A list appears | `.entrance(index, DEFAULT_STAGGER_MS)` on each item | A 35 ms cascade reads as one gesture, not a pop. |
| Fading | Prefer a transform (scale `0.97 → 1.0` plus the fade) over opacity alone | Pure opacity fades look like loading; motion carries intent. |
| The OS asks for reduced motion | Nothing: springs and queued effects already collapse | Accessibility is the default, not an option. |

## Workflow

1. Put screens in `src/screens/<name>.rs` (the UI lints run on `screens/` and `components/`)
   and expose `pub fn build_app(rt: &mut Runtime)` from `src/lib.rs`.
2. Start from the closest recipe below; keep its imports and structure.
3. `cargo check` until it compiles with no warnings.
4. `scion check --strict` (static guardrails SCION001-SCION020 plus `cargo check`; prints a gate
   receipt and `PASS`, `FAIL` or `DEGRADED` when an SDK is missing). Fix every diagnostic using
   the table below.
5. `scion verify` renders the app in the current project on 22 device/theme/font-scale
   scenarios (`run_verify_with_builder` from a harness does the same). Findings have a tier:
   **floor** blocks (`zero_area`, `horizontal_overflow`, `text_truncation`, `sibling_overlap`,
   `interactive_overlap`, `missing_a11y_label`, `low_contrast`, `release_links_interpreter`),
   **reflex** blocks unless the node carries a `.tag("justify:<reason>")`
   (`touch_target_too_small`, `placeholder_copy`, `duplicated_boilerplate`), **finish** never
   blocks (`redundant_a11y_hint`).
6. Repeat until all three pass with zero diagnostics.
   From an agent, the same gates are MCP tools: `scion mcp --root <project>` exposes
   `scion_check`, `scion_verify`, `scion_imports`, a read-only `search` and an atomic
   `patch_apply` (unified diff) confined to the project root, next to the live-runtime tools
   (`inspect_tree`, `tap_node`, `type_text`, `advance_clock`, ...). `--read-only` disables
   `patch_apply`; the transport is stdio or `127.0.0.1` HTTP.
7. Picking a look: `references/themes/` has six material recipes (liquid glass, material crisp,
   editorial paper, dark forge, high-contrast utility, warm commerce) built from real tokens.

## Errors and fixes

| Symptom | Fix |
| --- | --- |
| E0499 `cannot borrow *cx as mutable more than once` | A `NodeBuilder` borrows `cx`. End the chain with `;` (or keep `.id()`) before calling `cx` again. Hooks take `&mut cx` too: `let name = cx.use_state(..);` on its own line, never inline in another call's arguments. |
| E0597 `count` does not live long enough / E0373 closure may outlive the current function | The closure borrows a signal: add `move` to it and to every enclosing child closure (`.mount(cx, move \|cx\| ..)`). Signals and `Theme` are `Copy`. |
| E0382 use of moved value (a `Vec` / `String` captured by two closures) | `let rows2 = rows.clone();` per closure, or keep the data in a `Signal<Vec<T>>`. |
| E0599 no method named `text_style` found for `NodeBuilder` (also `glass_blur`, `shader`, `hero`, `interactive_press`) | These are trait methods (`Typography`, `NativeChrome`, `Shaded`, `Heroic`, `Kinetic`); import `scion::prelude::*`. |
| E0599 no method named `new` found for `Query` taking `cx` | Queries are hooks: `let q = cx.use_query::<T>();` inside the build. |
| E0507 cannot move out of `label`, a captured variable in an `Fn` closure | Handlers and `reactive_text` run many times: clone inside (`sink.set(label.clone())`) or read a signal. |
| E0277 the trait bound `T: Clone` is not satisfied (on `signal.get()`) | Borrow with `.with(\|v\| v.title.clone())`, or derive `Clone` for `T`. |
| SCION006 `unsafe` outside the FFI modules | Remove it; app code never needs `unsafe`. |
| SCION008 secret stored with `storage::kv()` | Never persist tokens in `kv()`; keep them in memory (see the freeze checklist about `SecureStorage`). |
| SCION009 raw hex color literal in a UI module | Use theme tokens: `theme.accent`, `theme.ink`, `theme.surface`, `theme.danger`, ... |
| SCION010 money field typed as float | `price_cents: i64`; format at the edge: `format!("${}.{:02}", c / 100, c % 100)`. |
| SCION011 `.lazy_list(..)` without `.template_id(..)` | Use `VirtualList::builder(..)` (pooled), or add `.template_id(1)`. |
| SCION011 `Query` view misses `QueryState::Loading` / `QueryState::Error` | `match` every state: `Idle`, `Loading`, `Ready`, `Stale`, `Error`. |
| SCION014 `cargo check failed` | Read the embedded rustc errors and fix them with the rows above. |
| SCION017 `.unwrap()` in production code | `?` in a function returning `Result`, `match`, `unwrap_or_else`; keep unwraps under `#[cfg(test)]`. |
| SCION019 `#[allow(..)]` without a reason | `#[allow(clippy::too_many_arguments, reason = "mirrors the op")]`, or fix the lint. |
| SCION020 blocking call in an async file | `cx.spawn` + `scion::net` for I/O; `Effect::task` for CPU work; never `thread::sleep`. |
| verify `low_contrast` | Use `theme.ink` / `theme.ink_secondary` on `theme.surface*`; never a custom tint on text. |
| verify `placeholder_copy` / `duplicated_boilerplate` | Write the real string; render one example instead of four copies, or `.tag("justify:<why>")` when it is intentional. |
| verify `horizontal_overflow` | Drop fixed widths; use `.width(Dimension::Percent(100.0))`, `.flex_grow(1.0)` with `.min_width(Dimension::Px(0.0))`, or `.wrap()` on rows. |
| verify `touch_target_too_small` | `.min_height(theme.min_hit)` (and `.min_width` for icon buttons). |
| verify `text_truncation` | Never fix a text node's height; let it measure (2.0x Dynamic Type is audited). |
| verify `sibling_overlap` / `interactive_overlap` | Remove fixed sizes or negative margins in `Row`/`Column`; overlap only inside `Stack` (ZStack). |
| verify `zero_area` | Give empty decorative views a size (`.width(..)` + `.height(..)`) or remove them. |
| verify `missing_a11y_label` | `.a11y_label("Close")` on icon-only controls. |
| `error: test failed ... could not execute process (never executed)` / `No such file or directory (os error 2)`, with no `test result:` line | Two cargo invocations raced over one artifact store. Never pipe a long cargo command into `head` — the shell returns while cargo keeps writing; redirect to a file and filter that. Run `cargo clippy --all-targets` and `cargo test` strictly one after the other. See `ai/knowledge/0001-build-artifact-lifecycle.json`. |
| Artifacts for another target vanished, or an unrelated build triggers full recompiles | The Cargo fork's automatic `build.gc` sweeps every triple. Keep `[build.gc] enabled = false` in `.cargo/config.toml` and bound disk with `scion storage clean --cargo` / `scion storage budget` instead. |
| Free disk falling during development | The incremental cache, not the compiled units: `scion storage inspect` attributes it, `scion storage clean --cargo` reclaims only pure cache and test sandboxes. Never delete `shared-deps` or the registry. |

## Recipes

### 1. App skeleton

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        PageScaffold::new(theme).mount(cx, move |cx| {
            app_bar(cx, "Home", theme);
            cx.text("Welcome back").text_style(TextStyle::headline(theme));
            cx.text("Native views, laid out by taffy.").text_style(TextStyle::body(theme));
        });
    });
}

scion::android_entry!(build_app);

fn main() {
    run_app(build_app);
}
```

### 2. State, derived values and effects

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Editorial.resolve(cx);
        let qty = cx.use_state(1u8);
        let unit_cents: i64 = 2_400;
        let total = cx.use_derived(move || i64::from(qty.get()) * unit_cents);
        cx.use_effect(move || println!("quantity is now {}", qty.get()));
        PageScaffold::new(theme).mount(cx, move |cx| {
            Row::new(cx, move |cx| {
                stepper(cx, qty, 1, 9, theme);
                Spacer::new(cx);
                cx.reactive_text(move || {
                    let c = total.get();
                    format!("${}.{:02}", c / 100, c % 100)
                })
                .text_style(TextStyle::title(theme).tabular());
            })
            .align_items(Align::Center)
            .gap(theme.s);
            button(cx, "Reset", ButtonVariant::Ghost, theme).on_tap(move || qty.set(1));
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 3. Form with validation

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Fintech.resolve(cx);
        let email = cx.use_state(String::new());
        let password = cx.use_state(String::new());
        let sent = cx.use_state(false);
        let email_error = cx.use_derived(move || {
            email.with(|e| (!e.is_empty() && !e.contains('@')).then(|| "Enter a valid email".to_string()))
        });
        let valid = cx.use_derived(move || {
            email.with(|e| e.contains('@')) && password.with(|p| p.chars().count() >= 8)
        });
        PageScaffold::new(theme).mount(cx, move |cx| {
            app_bar(cx, "Create account", theme);
            form_field(cx, "Email", email_error, theme, move |cx| {
                cx.text_input(email)
                    .placeholder("you@example.com")
                    .a11y_label("Email")
                    .min_height(theme.min_hit)
                    .width(Dimension::Percent(100.0));
            });
            password_field(cx, "Password", "At least 8 characters", password, theme);
            button(cx, "Sign up", ButtonVariant::Primary, theme)
                .reactive(move |patch| patch.set_opacity(if valid.get() { 1.0 } else { 0.5 }))
                .on_tap(move || {
                    if valid.get_untracked() {
                        sent.set(true);
                    }
                });
            toast(cx, StatusKind::Success, "Check your inbox", sent, theme);
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 4. Long lists with `VirtualList`

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Editorial.resolve(cx);
        let orders: Vec<String> = (1..=5_000).map(|i| format!("Order #{i}")).collect();
        let count = orders.len();
        PageScaffold::new(theme).scrollable(false).mount(cx, move |cx| {
            app_bar(cx, "Orders", theme);
            // Only visible rows exist as native views; each row reads its recycled `index`.
            VirtualList::builder(move || count, 52.0).gap(1.0).build(cx, move |cx, index| {
                let orders = orders.clone();
                cx.reactive_text(move || orders[index.get()].clone())
                    .text_style(TextStyle::body(theme));
            });
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 5. Responsive grid that reflows from phone to tablet

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Warm.resolve(cx);
        let columns = cx.responsive("1 column", "2 columns", "3+ columns");
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.text(columns).text_style(TextStyle::caption(theme));
            // `with_min_width` compiles to a CSS-grid auto-fit track: no breakpoint code.
            ResponsiveGrid::with_min_width(160.0).gap(theme.m).mount_items(
                cx,
                &[("Status", "Online"), ("Latency", "42 ms"), ("Uptime", "99.9%")],
                |cx, _, (label, value)| {
                    stat_tile(cx, *label, *value, theme);
                },
            );
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### Responsive & Fluid by Default (rules)

Every screen must adapt and animate without per-screen hand-wiring. `scion check --strict`
enforces the width rule (SCION022) and the orientation rule (SCION023).

- **Never hardcode a fixed width `> 360.0`** (clips on 320–375pt phones). Use flex/`Fill`,
  a `ReadableContainer` / `PageScaffold` `max_width`, or `scion::responsive` helpers
  (`ResponsiveValue::by_width`, `columns_for_min_width`, `column_width`, `fluid_font`).
- **Never lock orientation or set `resizeableActivity="false"`** — it breaks Android 16+
  large-screen compliance. Keep activities resizeable and orientation-agnostic.
- **Reach for the adaptive widgets** instead of manual breakpoints: `AdaptiveScaffold`
  (bottom bar → nav rail → drawer by `WidthClass`), `ListDetailPane` (single column on
  Compact, split pane on Expanded+), `ResponsiveGrid` (auto columns from `min_item_width`),
  and `ReadableContainer` (centers content at a `max_width`, default `680`).
- **Classify with the canonical model**: `WindowSizeClass::from_viewport(&cx.viewport())`
  → `WidthClass` (`Compact <600`, `Medium 600..840`, `Expanded 840..1200`, `Large
  1200..1600`, `ExtraLarge ≥1600`) and `HeightClass` (`Compact <480`, `Medium 480..900`,
  `Expanded ≥900`). Use `fluid_font(base, min, max, &metrics)` so type honors Dynamic Type
  without clipping.
- **Motion is built in**: reactive-visibility overlays (`Toast`, `Dialog`, `BottomSheet`)
  already animate via a calibrated `Spring` transition, and `ListDetailPane` carries a
  `.layout_transition` by default. For nodes that actually mount/unmount — list add/remove,
  FLIP reorder, dynamically shown cards — reach for the `scion::motion` presets directly:
  `.entering(Preset::FadeInUp(16.0))`, `.exiting(Preset::FadeOutDown(24.0))`,
  `.layout_transition(SpringConfig::snappy())`. All of it collapses automatically under OS
  Reduce Motion.

### 6. Bottom tabs

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Social.resolve(cx);
        let tab = cx.use_state(0usize);
        PageScaffold::new(theme).mount_with_footer(
            cx,
            move |cx| {
                // Every tab stays mounted; hide the inactive ones so state survives switches.
                for (i, title) in ["Home", "Search", "Profile"].into_iter().enumerate() {
                    cx.vstack(move |cx| {
                        app_bar(cx, title, theme);
                        cx.text(format!("{title} content")).text_style(TextStyle::body(theme));
                    })
                    .gap(theme.m)
                    .width(Dimension::Percent(100.0))
                    .reactive(move |patch| patch.set_hidden(tab.get() != i));
                }
            },
            move |cx| {
                tab_dock(
                    cx,
                    &[("house", "Home"), ("magnifyingglass", "Search"), ("person", "Profile")],
                    theme,
                    move |i| tab.get() == i,
                    move |i| tab.set(i),
                );
            },
        );
    });
}

fn main() {
    run_app(build_app);
}
```

### 7. Stack navigation with typed routes

```rust
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    Home,
    Product(u32),
}

impl Route for AppRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Product(id) => format!("product/{id}"),
        }
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let router = Router::create(cx, AppRoute::Home);
        let current = router.select_current();
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.vstack(move |cx| {
                app_bar(cx, "Shop", theme);
                for id in [7u32, 42] {
                    list_row(cx, "bag", format!("Product {id}"), theme)
                        .on_tap(move || router.push(AppRoute::Product(id)));
                }
            })
            .gap(theme.s)
            .reactive(move |patch| patch.set_hidden(current.get() != AppRoute::Home));

            cx.vstack(move |cx| {
                app_bar_with_back(cx, "Product", theme, move || router.pop());
                cx.reactive_text(move || match current.get() {
                    AppRoute::Product(id) => format!("Product {id}"),
                    AppRoute::Home => String::new(),
                })
                .text_style(TextStyle::title(theme));
            })
            .gap(theme.s)
            .reactive(move |patch| patch.set_hidden(current.get() == AppRoute::Home));
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 8. Theme tokens and dark mode

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        // Seven curated, contrast-checked systems; `resolve` follows the OS dark mode.
        let theme = Preset::Midnight.resolve(cx);
        // A second system for one accent action. Custom brand seeds (`Theme::material3(seed)`)
        // belong in a `theme.rs` module: screens may not contain raw color literals.
        let brand = Preset::Material3.resolve(cx);
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.text("Account").text_style(TextStyle::headline(theme));
            card(cx, theme, move |cx| {
                cx.text("Balance").text_style(TextStyle::label(theme));
                cx.text("$1,204.50").text_style(TextStyle::display(theme).tabular());
            });
            cx.vstack(move |cx| {
                cx.text("Danger zone").text_style(TextStyle::title(theme).color(theme.danger));
                button(cx, "Delete account", ButtonVariant::Destructive, theme);
            })
            .padding(Theme::inset(theme.m))
            .background(theme.surface_elevated)
            .corner_radius(theme.radius_card)
            .border(theme.hairline_width, theme.hairline)
            .gap(theme.s);
            button(cx, "Brand action", ButtonVariant::Primary, brand);
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 9. Glass and live shader surfaces

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Midnight.resolve(cx);
        PageScaffold::new(theme).mount(cx, move |cx| {
            // A GPU shader (Metal / AGSL) behind native text; standard widgets stay native views.
            cx.vstack(move |cx| {
                cx.text("Aurora").text_style(TextStyle::display(theme));
                cx.hstack(|cx| {
                    cx.text("Frosted glass");
                })
                .padding(Theme::inset(theme.m))
                .corner_radius(theme.radius_card)
                .glass_blur(GlassBlur::Clear);
            })
            .padding(Theme::inset(theme.xl))
            .corner_radius(28.0)
            .shader(Shader::aurora_from(&theme));
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 10. Business logic in a `Bloc` store

```rust
use scion::prelude::*;

/// Cart state; money in integer cents.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cart {
    pub items: u32,
    pub total_cents: i64,
}

pub enum CartEvent {
    Add { price_cents: i64 },
    Clear,
}

pub struct CartBloc;

impl Bloc for CartBloc {
    type State = Cart;
    type Event = CartEvent;

    fn reduce(cart: &mut Cart, event: CartEvent) -> Effect<CartEvent> {
        match event {
            CartEvent::Add { price_cents } => {
                cart.items = cart.items.saturating_add(1);
                cart.total_cents = cart.total_cents.saturating_add(price_cents);
            }
            CartEvent::Clear => *cart = Cart::default(),
        }
        Effect::none()
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Editorial.resolve(cx);
        let cart = cx.create_store::<CartBloc>(Cart::default());
        // A selector re-runs readers only when the selected value changes.
        let items = cart.select(|c| c.items);
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.reactive_text(move || format!("{} items", items.get()))
                .text_style(TextStyle::title(theme));
            button(cx, "Add sneakers", ButtonVariant::Primary, theme)
                .on_tap(move || cart.dispatch(CartEvent::Add { price_cents: 13_900 }));
            button(cx, "Clear", ButtonVariant::Ghost, theme)
                .on_tap(move || cart.dispatch(CartEvent::Clear));
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 11. Fetch JSON into a `Query` with every state handled

```rust,no_run
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct User {
    pub name: String,
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(move |cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let user = cx.use_query::<User>();
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.reactive_text(move || match user.state() {
                QueryState::Idle => "Pull to load".to_string(),
                QueryState::Loading => "Loading…".to_string(),
                QueryState::Ready(u) | QueryState::Stale(u) => format!("Hello, {}", u.name),
                QueryState::Error(e) => format!("Could not load: {e}"),
            })
            .text_style(TextStyle::title(theme));
            user.begin_load();
            cx.spawn(async move {
                let res = fetch(Request::get("https://api.example.com/me")).await;
                match res.and_then(|r| r.json::<User>()) {
                    Ok(u) => user.resolve(u),
                    Err(e) => user.fail(e.to_string()),
                }
            });
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 12. Live updates over Server-Sent Events

```rust,no_run
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Fintech.resolve(cx);
        let price = cx.use_state(String::from("—"));
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.text("BTC / USD").text_style(TextStyle::label(theme));
            cx.reactive_text(move || price.get())
                .text_style(TextStyle::display(theme).tabular());
            cx.spawn(async move {
                let mut stream = sse(Request::get("https://api.example.com/ticker"));
                while let Some(event) = stream.next().await {
                    match event {
                        Ok(e) => price.set(e.data),
                        Err(e) => {
                            price.set(format!("offline: {e}"));
                            break;
                        }
                    }
                }
            });
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 13. WebSocket chat

```rust,no_run
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Social.resolve(cx);
        let log = cx.use_state(Vec::<String>::new());
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.reactive_text(move || log.with(|lines| lines.join("\n")))
                .text_style(TextStyle::body(theme));
            cx.spawn(async move {
                let mut socket = match ws::connect("wss://chat.example.com/room/1") {
                    Ok(socket) => socket,
                    Err(e) => return log.update(|l| l.push(format!("cannot connect: {e}"))),
                };
                socket.send_text("hello");
                while let Some(msg) = socket.next().await {
                    match msg {
                        Ok(ws::Message::Text(text)) => log.update(|l| l.push(text)),
                        Ok(ws::Message::Binary(_)) => {}
                        Err(e) => {
                            log.update(|l| l.push(format!("closed: {e}")));
                            break;
                        }
                    }
                }
            });
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 14. Sheets, dialogs and feedback

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Material3.resolve(cx);
        let (filters, confirm, saved) = (cx.use_state(false), cx.use_state(false), cx.use_state(false));
        PageScaffold::new(theme).mount(cx, move |cx| {
            button(cx, "Filters", ButtonVariant::Secondary, theme).on_tap(move || filters.set(true));
            button(cx, "Delete draft", ButtonVariant::Destructive, theme).on_tap(move || confirm.set(true));
            BottomSheet::new(theme).title("Filters").mount(cx, filters, move |cx| {
                toggle_switch(cx, "In stock only", saved, theme);
            });
            alert_dialog(cx, "Delete draft?", "This cannot be undone.", "Delete", confirm, theme, move || {
                saved.set(false);
            });
            status_banner(cx, StatusKind::Info, "Drafts sync when you are online.", theme);
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 15. Native SDK view inside a Scion screen (`PlatformView`)

```rust
use scion::prelude::*;

// Register once at startup, per platform (any UIView / android.view.View):
// scion_ios::register_platform_view_with("map", PlatformViewHandlers { create, update, unmount })
// scion_android::register_platform_view_with("map", PlatformViewHandlers { .. })
pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Material3.resolve(cx);
        Column::new(cx, move |cx| {
            cx.text("Store map").text_style(TextStyle::title(theme));
            // Typed params travel as a JSON string; a changed string emits `UpdatePlatformView`.
            cx.platform_view_with("map", r#"{"lat":14.59,"lng":120.98,"zoom":12}"#)
                .height(Dimension::Px(240.0))
                .width(Dimension::Percent(100.0))
                .corner_radius(theme.radius_card)
                // The map pans itself; Scion's scroll views must not steal the gesture.
                .gesture_ownership(GestureOwnership::HostFirst)
                .test_id("store.map")
                .on_dispose(|| {});
        })
        .gap(theme.m);
    });
}

fn main() {
    run_app(build_app);
}
```

Scion owns the frame, clip, z-order and visibility of the slot (`rt.platform_view_state(id)`);
the host owns the view inside it. `GestureOwnership::ScionFirst` (default) lets Scion scroll
views and pressables win; `HostFirst` gives the native view the touch sequence.

### 16. Embedding a Scion screen in an existing app (brownfield)

```rust
use scion::prelude::*;
use scion::brownfield::{emit_event, host_props, register_screen};

// Called from the Rust library the host app links. Props come in as JSON, events go out typed.
pub fn register() {
    register_screen("checkout", |rt| {
        rt.build(|cx| {
            let theme = Preset::Material3.resolve(cx);
            let props: serde_json::Value = serde_json::from_str(&host_props()).unwrap_or_default();
            let order_id = props["order_id"].as_str().unwrap_or("").to_string();
            Column::new(cx, move |cx| {
                cx.text(format!("Order {order_id}")).text_style(TextStyle::title(theme));
                let paid_id = order_id.clone();
                button(cx, "Pay", ButtonVariant::Primary, theme)
                    .test_id("checkout.pay")
                    .on_tap(move || emit_event("paid", format!(r#"{{"order_id":"{paid_id}"}}"#)));
            })
            .gap(theme.m);
        });
    });
}

fn main() {
    register();
}
```

Host side: iOS `ScionViewController` via `scion_embed_view_controller("checkout", props_json)`
with `scion_embed_set_event_sink` / `scion_embed_set_crash_sink`; Android
`ScionFragment.newInstance("checkout", propsJson)` with `setEventListener` and
`ScionHost.setCrashListener`. One Scion runtime per process is the Day-1 limit.

`.test_id("checkout.pay")` becomes `accessibilityIdentifier` (XCUITest), the Android view tag
and `resource-id` (`<package>:id/checkout.pay`, Espresso / UIAutomator / Appium) and
`data-testid` on the web. It never replaces the spoken `.a11y_label`. Every FFI entry runs
behind a panic firewall: a Rust panic becomes a structured `CrashReport` for the host instead
of a process abort, and `scion build --release --platform ios|android` writes the matching
dSYM / unstripped `.so` under `dist/symbols/`.

### 17. Native OS capabilities (`scion::sdk::*`)

Twenty Wave 1 capabilities ship with **real** native iOS + Android backends behind one Safe-Rust surface. Opt in with `scion add` (never hand-edit Info.plist / AndroidManifest / PrivacyInfo — they are generated from `scion.toml` `[sdk]`):

```bash
scion add camera photos location haptics push    # idempotent; --list shows all 20
```

```toml
# scion.toml (written by `scion add`)
[sdk]
enabled = ["camera", "photos", "location", "haptics", "push"]
[sdk.usage]
NSCameraUsageDescription = "Scan receipts."
NSLocationWhenInUseUsageDescription = "Show nearby stores."
```

Then call the portable API (100% Safe Rust); a module links its OS framework only when enabled, so a default app links none:

```rust,ignore
use scion::sdk;

// Sync capabilities return immediately.
let _ = sdk::permissions::request(sdk::permissions::Permission::Camera);
sdk::haptics::impact(sdk::haptics::ImpactStyle::Medium);
sdk::clipboard::set_string("copied");
let dev = sdk::device::info();
let net = sdk::network::status();
sdk::secure_store::set("token", "s3cr3t")?;
let mut db = sdk::sqlite::Database::open("app.db")?;

// Camera / video previews are PlatformViews; capture/transport go through the controller.
cx.platform_view(sdk::camera::CAMERA_PREVIEW_SLOT).width_pct(100.0).height(Dimension::Px(220.0));
sdk::camera::capture_photo(Box::new(|res| { let _ = res; }));   // async -> callback
sdk::camera::toggle_torch(true);

// Async capabilities deliver on an OS callback thread — route results through your own
// Send-safe channel/Mutex and update Signals on the UI thread (never set a Signal from the
// callback thread directly).
sdk::biometrics::authenticate(opts, Box::new(|res| { let _ = res; }));
sdk::location::current_position(Default::default(), Box::new(|res| { let _ = res; }));
sdk::push::on_token(|t| { /* lowercase hex APNs token / FCM id */ let _ = t; });
let _ = sdk::push::register();
```

Full catalogue (module → `scion::sdk::` path → framework/permission) and copy-pasteable snippets per module: `website/.../guides/sdk-reference.mdx`. The 20 modules: `permissions`, `push`, `haptics`, `secure_store`, `filesystem`, `sqlite`, `clipboard`, `device`, `network`, `biometrics`, `location`, `share`, `browser`, `system_ui`, `document_picker`, `camera`, `photos`, `media_library`, `audio`, `video`. See `apps/scion-go` → **SDK Lab** for a live driver of every one.

Honest caveats (degrade to typed errors / documented no-ops, never silent stubs): Android `camera::start_recording` → `SdkError::Unavailable` (photo/preview/torch/zoom/switch/QR work); Android `video::set_muted` is a no-op; Android local-notification delay is process-lived (`Handler.postDelayed`); iOS remote push tokens need a signed `.mobileprovision` with `aps-environment` (never Simulator/ad-hoc).

### Cross-platform iOS deployment, Phonycode & virtual iOS (`vphone`)

Deploy to physical iOS hardware, macOS Simulators, and external `vphone` virtual iPhones across macOS, Linux, and Windows without Xcode or macOS Keychain:

- `scion devices --ios [--json]` aggregates all available targets with a `KIND` column (`usb`, `wifi`, `sim`, `vphone`); pass `--target <id|name|kind>` to `scion run --ios`, `scion deploy --ios`, or `scion phonycode`.
- `scion sdk import-ios <path-to-iPhoneOS.sdk>` / `scion sdk ios-status` registers a user-supplied external `iPhoneOS.sdk` in `~/.scion/sdks.toml` (never copied into project repos) and verifies `aarch64-apple-ios`, `clang`, and `lld`.
- `scion phonycode <doctor|devices|build|run|screenshot>` cross-compiles `aarch64-apple-ios` via `clang` + `lld` + minimal `xcrun` shim (auto-enabled on Linux/Windows or with `--phonycode`), signs, packages `.ipa`, runs, screenshots, and streams logs.
- `scion deploy --ios --p12 <path> --profile <path> [--app <bundle.app>|--package <name>] [--target <id|name|kind>] [--release] [--launch] [--logs]` signs inside-out via `apple-codesign` (password from `SCION_IOS_P12_PASSWORD`), installs via AFC/`installation_proxy` (`usbmuxd`), `simctl`, or `vphoned`, launches, and streams logs in real time.
- `scion mcp` exposes `scion_ios_devices`, `scion_ios_doctor`, and workspace-confined `scion_ios_deploy` (refused in `--read-only`).
- Official Apple Developer signing only (`.p12` + `.mobileprovision`) for physical hardware and all `--release` builds (which enforce App Store Guideline 2.5.2 and reject `vphone` / ad-hoc-only release deploys); never bundle Apple SDKs/firmware or commit credentials. `vphone` is for functional/foldable iteration, not frame-pacing benchmarks. See `docs/IOS_DEPLOY.md`.

### Streaming Markdown, Collapsible Diffs, Composer & Platform Bridges

```rust
use scion::prelude::*;

pub fn render_reply(rt: &mut Runtime) {
    let draft = rt.create_signal(String::new());
    let model = rt.create_signal(0usize);
    let voice = rt.create_signal(false);
    let streaming = rt.create_signal(false);
    rt.build(move |cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let hunks = parse_diff_hunks("@@ -1,1 +1,1 @@\n-old\n+new\n");
        cx.screen(move |cx| {
            markdown_view(cx, "Uses ~15 MB RAM vs ~~95 MB~~.", theme, |_| {});
            diff_view(cx, "src/lib.rs", &hunks, theme);
            composer_dock(
                cx,
                ComposerConfig {
                    draft,
                    models: vec!["Claude Sonnet".into(), "GPT-5 Codex".into()],
                    active_model: model,
                    voice_active: voice,
                    is_streaming: streaming,
                    placeholder: "Message agent...".into(),
                    on_send: Box::new(|_| {}),
                    on_stop: Box::new(|| {}),
                    on_voice_toggle: Box::new(move || voice.update(|v| *v = !*v)),
                },
                theme,
            );
        });
    });
}

fn main() {
    render_reply(&mut Runtime::new());
}
```

- `scion_ui::markdown`: `parse_markdown` / `markdown_view` (`pulldown-cmark`, GFM tables, strict double-tilde strikethrough only so single `~` prose like `"~15 MB"` never breaks, copyable code blocks) and collapsible `diff_view`.
- `scion_ui::composer`: keyboard-aware `composer_dock` with model selector pills, voice trigger, and Send/Stop toggle.
- `scion_net::reconnect`: `ReconnectingWebSocket` and `ReconnectingSse` with exponential backoff, auth headers, `Last-Event-ID`, and `pause()`/`resume()` lifecycle hooks.
- `scion_platform`: `secure::FileFallbackStorage` (host tests), `qr::QR_SCANNER_SLOT` + pure-Rust `qr::decode_qr_luma` (`rqrr`, zero MLKit/Play Services), `browser::open_in_app` (`SFSafariViewController` / Android Custom Tabs), and `speech::open` (`SFSpeechRecognizer` / Android `SpeechRecognizer` with graceful permission fallback).
