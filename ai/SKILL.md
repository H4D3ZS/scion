---
name: scion
description: Write and verify native iOS/Android screens and apps with Scion Framework (100% Safe Rust, authentic UIKit / Android views, taffy layout, Copy signals). Use when generating, editing or fixing Scion Framework app code; themes in references/themes/.
---

# Writing Scion Framework apps

Scion Framework apps are plain Rust. `build_app(rt: &mut Runtime)` builds a flat tree of native views
(`UILabel`, `UIButton`, `TextView`, ...) through `UiContext` builders; `taffy` lays them out;
`Signal<T>` handles re-run only the closures that read them. Every recipe here and in `references/`
is compiled and tested with warnings denied, so the API shown is the real one.

## Start here

```sh
scion docs --task task.md --have rules,test      # or --task "a signup form with validation", or - for stdin
```

It prints what this task needs, from the framework's own source: the closest compiled recipe, exact
signatures, platform limits, and what Scion does not have. It names what it left out.
`--budget <tokens>` sets the size (default 3000), `--error <log>` adds the fix for a failure,
`--section <name>` prints one part of the guide and `--guide` prints all of it. MCP: `scion_context`.

- Edit files with your edit tool. On macOS `sed -i` needs an empty argument: `sed -i '' 's/a/b/' file`.
- A new project's `tests/app.rs` tests the template's counter. Replace that test when you replace the
  screen, or it fails.
- Quote globs (`grep -r x --include='*.rs' src`): zsh stops when an unquoted one matches nothing.
- In a test, a node's fields are `text`, `test_id`, `frame` (an `Option<Frame>`) and
  `visibility.hidden`. There is no `node.hidden` and no `node.x`.
- Nearly every screen uses `cx.text_input(signal)`, `.placeholder`, `.a11y_label`, `.test_id`,
  `.min_height(theme.min_hit)`, `signal.with`, `.get_untracked`, `cx.use_derived` and `form_field`.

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
14. Look names up with `scion docs --task`, `scion api search <words>` and `scion api show <name>`,
    never by searching `~/.cargo` or the framework source: that takes minutes and finds less.

## Workflow

1. Put screens in `src/screens/<name>.rs` (the UI lints run on `screens/` and `components/`)
   and expose `pub fn build_app(rt: &mut Runtime)` from `src/lib.rs`.
2. Start from the closest recipe; keep its imports and structure. Check a name no recipe shows with
   `scion api show <name>` (MCP: `scion_api`): exit code 1 means it does not exist, and the message
   lists the nearest real names. `scion api platforms` lists what each platform lacks.
3. `cargo check` until it compiles with no warnings.
4. `scion check --strict`: static guardrails SCION001-SCION028. Fix every diagnostic.
5. `scion verify --summary`: layout, contrast and accessibility of every screen in `Route::every_route`, on 24
   device scenarios each.
6. `cargo test` (recipe 18 below), then repeat until everything passes.

A failure you do not recognise: `scion docs --task task.md --error fail.log`, or
`references/errors-and-fixes.md`. `references/checks-and-tools.md` explains the tiers and MCP tools.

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

### 18. Test a screen without a device

The runtime runs headless, so a screen is tested as plain Rust: build it, send events to nodes by
`test_id` (or `tag`), read the text back. In an app the last function is a `#[test]` in
`tests/app.rs`; `cargo test` runs it. The layout pass fills in each node's `frame`,
an `Option<Frame>` in screen coordinates. `node.visibility.hidden` says whether that node itself is
hidden; a node inside a hidden parent still reads `false`. When the
app saves with `storage::kv()`, run `SCION_APP_DATA_DIR=$(mktemp -d) cargo test` to keep tests away
from real data; setting it inside a test needs `unsafe`, which `scion check` rejects (SCION006).

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let taps = cx.use_state(0);
        cx.screen(move |cx| {
            cx.reactive_text(move || format!("Taps: {}", taps.get())).test_id("taps");
            button(cx, "Add", ButtonVariant::Primary, theme)
                .test_id("add")
                .on_tap(move || taps.update(|n| *n += 1));
        });
    });
}

fn settle(rt: &mut Runtime) {
    rt.flush_mutations();
    LayoutEngine::new().compute(rt, &mut MockTextMeasurer::new());
}

fn find(rt: &Runtime, test_id: &str) -> NodeId {
    let found = rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(test_id));
    found.map(|(id, _)| id).unwrap_or_else(|| panic!("no node `{test_id}`"))
}

/// Taps a button, a row or a switch. `rt.enter_text(id, "..")` fills a field or moves a slider.
fn tap(rt: &mut Runtime, test_id: &str) {
    let id = find(rt, test_id);
    assert!(rt.tap(id), "`{test_id}` takes no taps");
    settle(rt);
}

fn shows(rt: &Runtime, text: &str) -> bool {
    rt.nodes().any(|(_, node)| node.text.as_deref() == Some(text))
}

fn adding_counts_the_tap() {
    let mut rt = Runtime::with_viewport(Viewport { width: 375.0, height: 812.0, ..Viewport::default() });
    build_app(&mut rt);
    settle(&mut rt);
    assert!(shows(&rt, "Taps: 0"));
    tap(&mut rt, "add");
    assert!(shows(&rt, "Taps: 1"));
}

fn main() {
    adding_counts_the_tap();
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

`Field` holds the text and the rules it has to meet; `Form` says whether the whole thing may be
submitted. Errors stay hidden until the user leaves a field or presses the button, so a form does
not open red. Every rule except `Rule::required` passes on empty text, so say `required` when a
field has to be filled in.

`PageScaffold` keeps the fields above the keyboard; on a plain `cx.screen(..)` add
`.avoid_keyboard(KeyboardBehavior::PadBottom)`. `.return_key_type(ReturnKeyType::Next)` names the
return key and `.on_submit(..)` runs when it is pressed (iOS and Android, single-line inputs).

```rust
use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Fintech.resolve(cx);
        let email = Field::new(cx, "", vec![
            Rule::required("Enter your email"),
            Rule::email("Enter a valid email"),
        ]);
        let password = Field::new(cx, "", vec![
            Rule::required("Choose a password"),
            Rule::min_len(8, "At least 8 characters"),
        ]);
        let form = Form::new(cx, vec![email, password]);
        let sent = cx.use_state(false);
        PageScaffold::new(theme).mount(cx, move |cx| {
            app_bar(cx, "Create account", theme);
            email.mount(cx, "Email", "you@example.com", theme);
            password.mount_password(cx, "Password", "At least 8 characters", theme);
            button(cx, "Sign up", ButtonVariant::Primary, theme)
                .reactive(move |patch| patch.set_opacity(if form.is_valid() { 1.0 } else { 0.5 }))
                .on_tap(move || {
                    if form.submit() {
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

`field.value` is the `Signal<String>` to read when it is valid, `field.number()` parses it, and
`field.set_error("…")` puts an error on a field that no rule could know about (a name already
taken). For a control that is not a text box, keep the `Field` for its rules and draw it with
`form_field(cx, label, …)` yourself.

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
                cx.reactive_text(move || orders.get(index.get()).cloned().unwrap_or_default())
                    .text_style(TextStyle::body(theme));
            });
        });
    });
}

fn main() {
    run_app(build_app);
}
```

### 19. Saved list with a detail view and an entrance

`storage::kv().get` returns `Result<Option<T>, StorageError>`. The crate that derives `Serialize`
needs `serde = { version = "1", features = ["derive"] }` in its own `Cargo.toml`.

```rust,no_run
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Trip {
    pub id: u32,
    pub name: String,
}

const KEY: &str = "trips.v1";

fn load() -> Vec<Trip> {
    storage::kv().get(KEY).ok().flatten().unwrap_or_default()
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let trips = cx.use_state(load());
        let open = cx.use_state(None::<Trip>);
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.vstack(move |cx| {
                app_bar(cx, "Trips", theme);
                button(cx, "Add trip", ButtonVariant::Primary, theme).on_tap(move || {
                    trips.update(|list| {
                        let id = list.last().map_or(1, |trip| trip.id + 1);
                        list.push(Trip { id, name: format!("Trip {id}") });
                    });
                    if let Err(err) = trips.with(|list| storage::kv().set(KEY, list)) {
                        eprintln!("trips not saved: {err}");
                    }
                });
                VirtualList::builder(move || trips.with(Vec::len), 56.0).build(cx, move |cx, index| {
                    let trip = move || trips.with(|list| list.get(index.get()).cloned());
                    cx.reactive_text(move || trip().map(|t| t.name).unwrap_or_default())
                        .text_style(TextStyle::body(theme))
                        .entering(scion::motion::Preset::FadeInUp(16.0))
                        .on_tap(move || open.set(trip()));
                });
            })
            .gap(theme.m)
            .reactive(move |patch| patch.set_hidden(open.get().is_some()));
            cx.vstack(move |cx| {
                app_bar_with_back(cx, "Trip", theme, move || open.set(None));
                cx.reactive_text(move || open.get().map(|t| t.name).unwrap_or_default())
                    .text_style(TextStyle::title(theme));
            })
            .reactive(move |patch| patch.set_hidden(open.get().is_none()));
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
  `.entering(scion::motion::Preset::FadeInUp(16.0))` (the prelude's `Preset` is the theme one),
  `.exiting(scion::motion::Preset::FadeOutDown(24.0))`,
  `.layout_transition(SpringConfig::snappy())`, with a `.tag(..)` of its own on each list
  item. All of it collapses automatically under OS Reduce Motion. See "Motion" above.

### Words stay whole at every type size (rules)

`scion verify` fails on an amount without its end (`value_cut`) and on a word broken inside (`word_broken`). A small phone at
the usual size and a large one at 1.5x are the same problem, so decide by what fits and never by a type size.

- **A row does it by itself.** `.flex_grow(1.0)` on the text is all it needs. Where a word would break, the long text takes more
  lines beside its neighbour, and where the words do not fit beside each other the row wraps. `.flex_wrap(false)` forbids it,
  for a row that is one line by its nature: tabs, the days of a week, the columns of a table. A row with a height is left alone
  too, so give it `.min_height(..)` instead.
- **`.flex_wrap(true)` is for a row of many**, such as chips and tiles: each asks for its whole line first. Add
  `.min_width(Dimension::Px(0.0))` to a growing child and it asks for its longest word only, and equal children stay equal.
- **`Fit` answers it while you build**, for two forms that are not the same nodes:
  `Fit::of(cx.viewport()).in_card(theme).beside(gap, &[a, b])`, with `fit.line(text, style)` and `fit.word(text, style)` for
  the widths. `row_or_column(cx, beside, gap, |cx| ..)` puts two `button(..)`s beside or below each other.
- **The components do it already**: `segmented_control` becomes a group in several lines, `swipe_action_row` keeps the symbols
  and drops the words, `key_value_row`, `select_picker`, `date_picker_row` and `ListRow` put the value below the label,
  `alert_dialog` puts its buttons below each other. Names, roles, state and order stay the same.
- **`link_button(cx, "See all", theme)`** is the action beside a heading. A text with `.min_height(theme.min_hit)` stands at
  the top of its 44 points, beside nothing.
- **Type stops growing only where the place cannot grow**: a day in the seven columns of a month, a figure in a ring, a label
  under its bar. `fixed_place(style, widest, width)` lets it grow until it fills the place. Not for a label, a body text or a
  button.
- A bar's title and `empty_state` grow until their longest word fills the page; `title_that_fits` does it for a title of your own.
- **Wide windows:** `two_columns(cx, theme, |cx| .., |cx| ..)` is two columns where both hold about 28 letters in a line, and one below
  the other everywhere else, so a phone needs no code of its own. `MasterDetail` keeps a list beside what is chosen in it. Both tell
  `Fit` how much room there is; a `cx.dynamic` inside says it again with `in_room`.
- `edge_to_edge(strip, Fit::of(cx.viewport()).margin())` lets a strip that scrolls sideways reach both edges of the window.
- `chevron_forward(cx.viewport())` and `chevron_back(..)` point the way one reads.
- Write a figure of two parts with a space that does not break (`"1h\u{a0}30m"`).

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

`RouterHost` mounts one screen builder per route: it keeps each tab's stack and scroll position
alive, disposes a popped screen's signals, animates the platform's own push, pop, present and
dismiss, and wires the back gesture (a leading-edge drag on iOS, predictive back on Android, a card
pulled down to dismiss a modal). Screens are plain functions of `(cx, route)`.

```rust
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    Home,
    Product(u32),
    Cart,
}

impl Route for AppRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Product(id) => format!("product/{id}"),
            Self::Cart => "cart".into(),
        }
    }

    // Saved navigation and deep links are rebuilt through this.
    fn from_route_id(id: &str) -> Option<Self> {
        match id {
            "home" => Some(Self::Home),
            "cart" => Some(Self::Cart),
            other => other.strip_prefix("product/").and_then(|n| n.parse().ok()).map(Self::Product),
        }
    }
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Shadcn.resolve(cx);
        let router = Router::create(cx, AppRoute::Home);
        RouterHost::new(router).mount(cx, move |cx, route| match route {
            AppRoute::Home => {
                cx.vstack(move |cx| {
                    app_bar(cx, "Shop", theme);
                    for id in [7u32, 42] {
                        list_row(cx, "bag", format!("Product {id}"), theme)
                            .on_tap(move || router.push(AppRoute::Product(id)));
                    }
                    button(cx, "Cart", ButtonVariant::Primary, theme).on_tap(move || router.present(AppRoute::Cart));
                })
                .gap(theme.s);
            }
            AppRoute::Product(id) => {
                let id = *id;
                cx.vstack(move |cx| {
                    app_bar_with_back(cx, "Product", theme, move || router.pop());
                    cx.text(format!("Product {id}")).text_style(TextStyle::title(theme));
                })
                .gap(theme.s);
            }
            // Presented with `present`, so a finger pulls this one down to dismiss it on iOS.
            AppRoute::Cart => {
                cx.vstack(move |cx| {
                    app_bar_with_back(cx, "Cart", theme, move || router.dismiss());
                })
                .gap(theme.s);
            }
        });
    });
}

fn main() {
    run_app(build_app);
}
```

`router.push`, `pop`, `present`, `dismiss`, `replace`, `switch_tab`, `pop_to_root` and
`push_for_result` move the app; `select_current()` and `store().select(..)` read it reactively.
Every move tells a screen reader to start reading the screen that arrived.

List every screen in `Route::every_route`, and `scion verify` opens each one. Without it only the screen the
app launches on is verified, and the report says so (`routes.outcome` is `not-executed`).

```rust
# use scion::prelude::*;
# #[derive(Clone, Debug, PartialEq, Eq)]
# enum AppRoute { SignIn, Home, Product(u32), Cart, Scanner }
impl Route for AppRoute {
#     fn route_id(&self) -> String { "home".into() }
    // ...
    fn every_route() -> Vec<RouteFixture<Self>> {
        vec![
            RouteFixture::new(Self::SignIn).signed_out(), // opened with the gate closed
            Self::Home.into(),
            RouteFixture::new(Self::Product(7)).deep_link("shop://product/7"),
            RouteFixture::new(Self::Product(0)).state(ScreenState::Error), // a product that is gone
            RouteFixture::new(Self::Cart).modal(),
            RouteFixture::new(Self::Scanner).unsupported("needs a camera"),
        ]
    }
}
# assert_eq!(AppRoute::every_route().len(), 6);
```

`.prepare(|rt| ...)` puts the app's stores in the state a fixture is about, such as `ScreenState::Empty`.

#### Starting again where the user left off

You do nothing. After the system ended the app in the background, the router has its tabs, its stacks and its modal screens
again as soon as it is made, and each screen has what the user left in it. `Route::from_route_id` has to know every id that
`route_id` gives: a screen it does not know is left out, with what was opened from it, and so is one whose `comes_back`
says no, or that was opened for a result. The ids are written down, so an id is no place for data. A `router.gate(..)`
covers what came back until it opens.

```rust
# use scion::prelude::*;
# let mut rt = Runtime::new();
rt.build(|cx| {
    let picked = cx.use_state(None::<u32>);
    // Fields, switches, choices and sheets come back by themselves. A row of your own does with this,
    // right after the hook:
    cx.restores(picked);
});
```

A screen comes back whole or not at all: when one of its values does not fit any more, all of it starts afresh, and
`cx.started_afresh()` says so. A signal made in a `for` has no name of its own and does not come back, so build rows with
`cx.keyed`. A setting that you store yourself is `cx.never_restores(..)`.

A field that masks its text, or asks for a password, a code or a card, is left out. Mark another secret with
`Field::private(..)` or `.private()`. This is for development only until it has been read a second time: see the note in
`docs/STATE.md`.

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

Icons are SF Symbols names on every platform: iOS draws the system symbol, Android and the web a bundled
drawing of the names in `scion_core::SYMBOL_NAMES`. `scion check` flags a name only iOS can draw (SCION025).

```rust
# use scion::prelude::*;
# Runtime::new().build(|cx| {
# let theme = Preset::Midnight.resolve(cx);
Icon::system("heart.fill", 20.0, theme.accent).mount(cx);
# });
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
                    cx.text("Frosted glass").text_style(TextStyle::body(theme));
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

Deriving needs `serde = { version = "1", features = ["derive"] }` in the crate's own `Cargo.toml`.

```rust,no_run
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct User {
    pub name: String,
}

pub fn build_app(rt: &mut Runtime) {
    rt.build(move |cx| {
        let api = net::Client::new("https://api.example.com");
        let theme = Preset::Shadcn.resolve(cx);
        let user = cx.use_query::<User>();
        PageScaffold::new(theme).mount(cx, move |cx| {
            cx.reactive_text(move || match user.state() {
                QueryState::Idle | QueryState::Loading => "Loading…".to_string(),
                QueryState::Ready(u) | QueryState::Stale(u) => format!("Hello, {}", u.name),
                QueryState::Error(e) => format!("Could not load: {e}"),
            })
            .text_style(TextStyle::title(theme));
            // Always ends: in `Ready` or in `Error`. `user.failure()` says which kind, and a request that got no
            // answer is `Inconclusive` and not `Failed`. With a plain `fetch` and `?` it would be `Failed`.
            user.load(cx, move || api.json(api.get("/me")));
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
                            price.set(format!("offline: {}", e.text()));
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
                    Err(e) => return log.update(|l| l.push(format!("cannot connect: {}", e.text()))),
                };
                socket.send_text("hello");
                while let Some(msg) = socket.next().await {
                    match msg {
                        Ok(ws::Message::Text(text)) => log.update(|l| l.push(text)),
                        Ok(ws::Message::Binary(_)) => {}
                        Err(e) => {
                            log.update(|l| l.push(format!("closed: {}", e.text())));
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

### 17. Native OS capabilities (`scion::sdk::*`)

Twenty modules have native iOS and Android backends; none has a web backend. Opt in with `scion add` (never hand-edit Info.plist / AndroidManifest / PrivacyInfo — they are generated from `scion.toml` `[sdk]`):

```bash
scion add camera photos location haptics notifications    # idempotent; --list shows all of them
```

```toml
# scion.toml (written by `scion add`)
[sdk]
enabled = ["camera", "photos", "location", "haptics", "notifications"]
[sdk.usage]
NSCameraUsageDescription = "Scan receipts."
NSLocationWhenInUseUsageDescription = "Show nearby stores."
```

Then call the portable API (100% Safe Rust); a module links its OS framework only when enabled, so a default app links none:

```rust,ignore
use scion::prelude::*;
use scion::sdk;

/// Sync capabilities return immediately.
pub fn sync_capabilities() -> Result<(), PlatformError> {
    let camera = sdk::permissions::request(sdk::permissions::Permission::Camera);
    sdk::haptics::impact(sdk::haptics::ImpactStyle::Medium);
    sdk::clipboard::set_string("copied");
    println!("{camera:?} {:?} {:?}", sdk::device::info(), sdk::network::status());
    sdk::secure_store::set("token", "s3cr3t")?;
    let db = sdk::sqlite::Database::open("app.db")?;
    db.execute("CREATE TABLE IF NOT EXISTS note (body TEXT)", &[])?;
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Receipt {
    pub path: Option<String>,
    pub error: Option<String>,
}

pub struct ReceiptBloc;

impl Bloc for ReceiptBloc {
    type State = Receipt;
    type Event = Result<String, String>;

    fn reduce(state: &mut Receipt, event: Self::Event) -> Effect<Self::Event> {
        *state = match event {
            Ok(path) => Receipt { path: Some(path), error: None },
            Err(error) => Receipt { path: None, error: Some(error) },
        };
        Effect::none()
    }
}

/// Async capabilities (`biometrics::authenticate`, `location::current_position`, `push::on_token`,
/// photos, documents, camera) call back on an OS thread. Never set a `Signal` there: dispatch
/// through a `TaskHandle`, which is `Send` and reduces the event on the UI thread.
pub fn build_app(rt: &mut Runtime) {
    let receipt = rt.create_store::<ReceiptBloc>(Receipt::default());
    let done = rt.async_task_handle(receipt);
    rt.build(move |cx| {
        let theme = Preset::Shadcn.resolve(cx);
        PageScaffold::new(theme).mount(cx, move |cx| {
            // Camera and video previews are PlatformViews.
            cx.platform_view(sdk::camera::CAMERA_PREVIEW_SLOT)
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(220.0));
            button(cx, "Take photo", ButtonVariant::Primary, theme).on_tap(move || {
                let done = done.clone();
                sdk::camera::capture_photo(Box::new(move |result| {
                    done.dispatch(match result {
                        Ok(photo) => Ok(photo.path.display().to_string()),
                        Err(error) => Err(error.to_string()),
                    });
                }));
            });
            let shown = receipt.select(|r| r.error.clone().or_else(|| r.path.clone()).unwrap_or_default());
            cx.reactive_text(move || shown.get()).test_id("receipt");
        });
    });
}
```

Frameworks, permissions and a snippet per module: `website/.../guides/sdk-reference.mdx`. The 25 modules: `permissions`, `notifications` (what the phone shows by itself; no entitlement), `push` (from a server; brings `notifications`), `background_push`, `haptics`, `secure_store`, `filesystem`, `sqlite`, `clipboard`, `device`, `network`, `biometrics`, `location`, `share`, `browser`, `system_ui`, `document_picker`, `camera`, `photos`, `media_library`, `audio`, `video`, `background_tasks`, `transfers`, `app_group`.

Platform gaps:
- Android returns an error: `camera::start_recording`, and `push::device_token` without the `fcm` plugin.
- Does nothing: Android `push::set_badge` and `video::set_muted`; iOS `set_brightness(None)`; Android `browser::dismiss`.
- Android `browser::open` opens the default browser, and passcode fallback needs API 30.
- `background_tasks`: name the function that registers handlers in `android_entry!(build_app, launch = on_launch)`, and list the identifiers for iOS under `[sdk.usage]` as `BGTaskSchedulerPermittedIdentifiers = ["..."]`. A handler has storage and the network, `push`, `app_group` and `filesystem`, and no signals. The iOS Simulator runs no tasks.
- Notifications, widgets, Live Activities, the share sheet and Siri: `docs/NOTIFICATIONS.md`. Register categories, channels and `push::on_response` in `on_launch`; await `push::authorize`, `push::schedule` and `push::device_token` in `cx.spawn`; a tap opens the `link` in the router by itself, so never navigate in `on_tap`.
- iOS gives a token only to a build signed with a profile that has Push Notifications. Nobody writes `aps-environment` down: it comes from that profile.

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

On Android the host app's own backup rules decide what a new phone gets. Leave out `scion_secure.xml` and
`scion_permissions.xml` (`<exclude domain="sharedpref" ../>`) in both `android:fullBackupContent` and
`android:dataExtractionRules`: the secrets cannot be decrypted there. Apps that Scion packages have these rules.

`.test_id("checkout.pay")` becomes `accessibilityIdentifier` (XCUITest), the Android view tag
and `resource-id` (`<package>:id/checkout.pay`, Espresso / UIAutomator / Appium) and
`data-testid` on the web. It never replaces the spoken `.a11y_label`. Every FFI entry runs
behind a panic firewall: a Rust panic becomes a structured `CrashReport` for the host instead
of a process abort, and `scion build --release --platform ios|android` writes the matching
dSYM / unstripped `.so` under `dist/symbols/`.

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
| The OS asks for reduced motion | Nothing: springs and queued effects already collapse, and an entrance or an exit only fades | Accessibility is the default, not an option. |
| A card must follow the finger and keep its momentum | `.on_pan_motion(PanMotionConfig::new(axis).bounds_x(..).snap_x(vec![..]))` | One engine decides rubber-banding, the snap detent and the release on iOS, Android and the web; a touch-down catches an in-flight card where it is. |
| A picture must be zoomed (for development only yet: `docs/MOTION_PARITY.md`) | `zoomable_image(cx, source, label, ZoomMotionConfig::new())` from `scion_ui::gestures`, with a size. On another node `.on_zoom_motion(..)`; `.turns()` lets two fingers turn it | Pinch, double tap and the drag of what is zoomed in are one gesture: the point between the fingers stays there, and a finger scrolls the page until it is zoomed in. VoiceOver and TalkBack offer "Zoom in" and "Zoom out", in your words with `.actions(..)`. iOS and Android. |
| Rows must be dragged to another place (for development only yet: `docs/MOTION_PARITY.md`) | `ReorderableList::new(row_height, height).mount(cx, keys, move \|key, onto\| items.update(\|i\| move_onto(i, \|item\| item.id, key, onto)), cell)`, where `keys()` is the `Vec` of the ids, and a menu or button that moves an item too | A long press lifts the row, the others make room, and the list scrolls at its edges. An item that a sync takes away or puts in does not confuse it. iOS and Android; in a browser the list only scrolls. Not everybody can drag. |
| A header must collapse as a list scrolls | `.on_scroll_motion(ScrollMotionBinding::new(target, axis, vec![ScrollStop::new(channel, input, output)]))`, once for each target. Add `.decorative()` to a parallax | The offset drives channels directly with no re-render, clamped past the last stop. Under reduced motion only what is not decorative still moves. |
| Something must move with a sheet, a card or a drag | `.follows(source, channel, vec![ScrollStop::new(..)])` on the node that follows | It is computed from the source in the same frame, under the finger and on the spring after it, so the two never drift apart. |
| A node must animate *out* when it is removed | `.tag(id).exiting(scion::motion::Preset::FadeOutDown(24.0))`, then change the state the builder reads and call `request_rebuild()` | The departed view stays where it was, inert and hidden from screen readers, until its exit ends; the rows below close the gap if they have `.layout_transition(..)`. |

Give every list item with `.entering(..)`, `.exiting(..)` or `.layout_transition(..)` its own
`.tag(..)`, from an id that stays with the item (never its index). A rebuild matches old rows to new
by tag; without one it matches by position, so removing the first row animates the last one away.
Content that stayed does not enter again. At most 64 exits play at once.

State that must survive a rebuild lives **outside** the runtime — a `thread_local!` the builder
reads, not a `Signal`. `request_rebuild` re-runs the root builder on a fresh runtime with fresh
signals, so a count kept in a signal resets every time. This now behaves identically on iOS,
Android and the web; before this milestone the web runtime ignored rebuild requests entirely.

### Motions by name

`scion::motion_recipes` is the shortest way to the animations apps actually ask for. Each one is a
`Motion`: play it alone, or compose it with `sequence`, `parallel` and `stagger`.

| Ask | Call |
| --- | --- |
| Fade in or out | `fade_in(node)`, `fade_out(node)` |
| Come in from an edge | `slide_in(node, Side::Trailing, 24.0)`, `slide_out(node, Side::Bottom, 24.0)` |
| Grow into place | `scale_in(node)`, `scale_out(node)` |
| The framework's own entrance | `spring_entrance(node)` |
| A list arriving as a wave | `stagger_entrance(nodes, 80)` |
| Press feedback | `.interactive_press()` on the builder (native touch), or `press_down(node)` / `press_up(node)` |
| Something just happened | `bounce(node)` |
| What was typed is refused | `shake(node)` |
| A section opening | `expand(node)` / `collapse(node)`, with `.layout_transition(..)` on the container |
| A sheet | `sheet_in(node, height)` / `sheet_out(node, height)` |
| Screens, when an app drives its own | `push_in`, `push_under`, `pop_out`, `pop_back` — `RouterHost` already plays these |

```rust
# use scion::prelude::*;
# Runtime::new().build(|cx| {
# let badge = cx.vstack(|_| {}).id();
# let card = cx.vstack(|_| {}).id();
sequence([slide_in(badge, Side::Trailing, 24.0), bounce(badge)]).play();
let flight = parallel([fade_in(card), spring_entrance(card)]).play();
flight.cancel(); // or .finish() to snap to the end

// Parts keep their own repeats, and a stop can say how the value comes to it.
sequence([
    animate(badge).scale(1.1).repeat_times(2).auto_reverse(),
    animate(badge).keyframe_track(
        scion::motion::Channel::TranslateY,
        &[Keyframe::new(0.0, 0.0), Keyframe::new(0.4, -24.0), Keyframe::new(1.0, 0.0).spring(scion::motion::SpringConfig::bouncy())],
        500,
    ),
])
.play();
# });
```

Every recipe is an `animate(..)` call with the defaults Apple's and Material's guidance settled on:
write it out by hand when an app wants something else. Reduced motion, cancellation, interruption
and property ownership are the engine's, not yours.

### Find a node and tell whether it is visible in a test

What a test reads from a node: `text` is `Option<String>`, `frame` is `Option<Frame>` (`None` until
the layout pass; `x` and `y` are screen coordinates, so do not add up the parents), and `visibility.hidden` is the hidden flag. A hidden parent hides its children without
setting theirs, so walk up. `text(..)` and `test_id(..)` take `impl Into<String>`: inside
`for name in &names`, where `names` holds `&str`, pass `*name`.

```rust
use scion::prelude::*;

/// The node with this `test_id`, or `None`.
fn find<'a>(rt: &'a Runtime, test_id: &str) -> Option<(NodeId, &'a UiNode)> {
    rt.nodes().find(|(_, node)| node.test_id.as_deref() == Some(test_id))
}

/// Whether the node and every parent are shown.
fn visible(rt: &Runtime, id: NodeId) -> bool {
    let mut at = Some(id);
    while let Some(node) = at.and_then(|id| rt.get_node(id)) {
        if node.visibility.hidden {
            return false;
        }
        at = node.parent;
    }
    true
}

fn main() {
    let mut rt = Runtime::new();
    rt.build(|cx| {
        cx.text("Saved").test_id("note");
        cx.vstack(|cx| {
            cx.text("Failed").test_id("problem");
        })
        .hidden(true);
    });
    let shown = |test_id| find(&rt, test_id).is_some_and(|(id, _)| visible(&rt, id));
    assert!(shown("note"));
    assert!(!shown("problem"));
}
```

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
            markdown_view(cx, "Tap a link, or ~~skip it~~.", theme, |_| {});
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
- `scion_platform`: `secure::FileFallbackStorage` (host tests), `qr::QR_SCANNER_SLOT` + pure-Rust `qr::decode_qr_luma` (`rqrr`, zero MLKit/Play Services), `browser::open_in_app` (`SFSafariViewController` on iOS; Android opens the default browser), and `speech::open` (dictation: **not implemented** on iOS or Android; starting it returns an unavailable error).

### iOS deployment and Phonycode (on a Mac), and what is blocked

Deploy to physical iOS hardware and macOS Simulators from a Mac, without Xcode's build system or the macOS Keychain:

- `scion devices --ios [--json]` lists targets with a `KIND` column (`usb`, `wifi`, `sim`); pass `--target <id|name|kind>` to `scion run --ios`, `scion deploy --ios`, or `scion phonycode`. Without `--target`: the single USB iPhone, else the single booted Simulator, else the single target.
- `scion sdk import-ios "$(xcrun --sdk iphoneos --show-sdk-path)"` / `scion sdk ios-status` registers this Mac's `iPhoneOS.sdk` in `~/.scion/sdks.toml` (never copied into project repos) and verifies `aarch64-apple-ios`, `clang`, and `lld`; `ios-status` and `scion phonycode doctor` exit non-zero, saying what is missing, when a build could not run.
- `scion phonycode <doctor|devices|build|run|screenshot>` cross-compiles `aarch64-apple-ios` via `clang` + `lld` + minimal `xcrun` shim (with `--phonycode` or `SCION_IOS_PHONYCODE=1`; never turned on by the host), signs, packages `.ipa`, runs, screenshots a Simulator, and streams logs.
- `scion deploy --ios --p12 <path> --profile <path> [--app <bundle.app>|--package <name>] [--target <id|name|kind>] [--release] [--launch] [--logs]` signs inside-out via `apple-codesign` (password from `SCION_IOS_P12_PASSWORD`), installs via AFC/`installation_proxy` (`usbmuxd`) or `simctl`, launches, and streams logs in real time.
- `scion mcp` exposes `scion_ios_devices`, `scion_ios_doctor`, and workspace-confined `scion_ios_deploy` (refused in `--read-only`).
- Official Apple Developer signing only (`.p12` + `.mobileprovision`) for physical hardware and all `--release` builds (which enforce App Store Guideline 2.5.2); ad-hoc signing is for non-release Simulator builds. Never bundle Apple SDKs/firmware or commit credentials.
- **Blocked, on every attempt, with nothing tried first:** linking or signing an iOS app, or `scion sdk import-ios`, on a computer that is not a Mac (Apple's SDK agreement; bringing your own SDK does not change it); and anything on a virtual iPhone (`--target vphone`), on every host including a Mac (reason `virtual-ios-not-authorized`). Do not suggest either to a user. Off a Mac, `scion check`, `scion verify` and `cargo test` work, and an `.ipa` a Mac signed installs with `--no-sign`. An operation that did not happen is reported as `blocked`, `unsupported`, `not executed` or `inconclusive` and never exits 0. See `docs/IOS_DEPLOY.md`.

## Checks and MCP tools

- `scion check --strict` runs the static guardrails SCION001-SCION028 plus `cargo check`; it prints a
  gate receipt and `PASS`, `FAIL`, or `DEGRADED` when a check that was asked for could not run because an SDK, a tool
  or a built iOS release binary is missing (`NOT RUN` in the receipt; exits 0 unless `--require-tools`). Fix every diagnostic using
  the table in "Errors and fixes".
- `scion verify` renders every screen the app in the current project lists in `Route::every_route`, on 24
  device/theme/font-scale scenarios each (`run_verify_with_builder` from a harness does the same). `routes`
  says which were requested, observed, verified, failed or unsupported; `--screen <id>` takes one, and
  `--all-screens` fails an app that lists none. Findings have a tier:
  **floor** blocks (`zero_area`, `horizontal_overflow`, `text_truncation`, `value_cut`, `sibling_overlap`,
  `interactive_overlap`, `missing_a11y_label`, `low_contrast`, `release_links_interpreter`,
  `route_not_shown`, `blank_screen`, `deep_link_misroutes`, `deep_link_passes_gate`),
  **reflex** blocks unless the node carries a `.tag("justify:<reason>")`
  (`touch_target_too_small`, `word_broken`, `placeholder_copy`, `duplicated_boilerplate`), **finish** never
  blocks (`redundant_a11y_hint`, and `empty_by_design` for a text that says it is blank). `--summary` prints passing scenarios by name only.
- From an agent, the same gates are MCP tools: `scion mcp --root <project>` exposes
  `scion_check`, `scion_verify`, `scion_imports`, a read-only `search` and an atomic
  `patch_apply` (unified diff) confined to the project root. The live-runtime tools
  (`inspect_tree`, `tap_node`, `type_text`, `advance_clock`, `run_verify`, ...) drive the bundled
  hello-lippie demo, not your app: use recipe 18 for yours. `--read-only` disables
  `patch_apply`; the transport is stdio or `127.0.0.1` HTTP.
- Picking a look: `references/themes/` has six material recipes (liquid glass, material crisp,
  editorial paper, dark forge, high-contrast utility, warm commerce) built from real tokens.
- Before using a name no recipe shows, run `scion api search <words>` and `scion api show <name>`
  (MCP: `scion_api`): signature, example, iOS / Android / Web support.

## Errors and fixes

For a failure that is not listed, run `scion diagnose --log <file>` (MCP `scion_diagnose`). `verified`
means the log proves the cause; treat `probable` as a lead to confirm. `scion knowledge search
"<symptom>"` finds past investigations.

| Symptom | Fix |
| --- | --- |
| A list driven by `request_rebuild` resets its count every tap | The count is in a `Signal`. A rebuild runs the builder on a fresh runtime, so keep it in a `thread_local!` the builder reads. |
| A browser guest fails to boot with `LinkError: scion_host.host_net` | Rebuild the bundle: loaders generated before this milestone omit that import. The loader now names any unsatisfied host import instead. |
| Removing one row animates a different one away | The rows have no `.tag(..)`, or it is their index. Tag each with an id that stays with the item. |
| Parts of the UI disappear shortly after a rebuild | A host is feeding a rebuild's teardown to `MotionHost::observe`. Those ops name old ids the new tree reuses: apply what `begin_rebuild` returns unobserved, then observe the new tree's ops, then apply `finish_rebuild`. |
| A drag does nothing on Android | The recognizer is attached from the frame that registers the config. If the node is destroyed and recreated, Rust re-binds; a steady UI re-attaches nothing, by design. |
| E0499 `cannot borrow *cx as mutable more than once` | A `NodeBuilder` borrows `cx`. End the chain with `;` (or keep `.id()`) before calling `cx` again. Hooks take `&mut cx` too: `let name = cx.use_state(..);` on its own line, never inline in another call's arguments. |
| E0597 `count` does not live long enough / E0373 closure may outlive the current function | The closure borrows a signal: add `move` to it and to every enclosing child closure (`.mount(cx, move \|cx\| ..)`). Signals and `Theme` are `Copy`. |
| E0382 use of moved value (a `Vec` / `String` captured by two closures) | `let rows2 = rows.clone();` per closure, or keep the data in a `Signal<Vec<T>>`. |
| E0599 no method named `text_style` found for `NodeBuilder` (also `glass_blur`, `shader`, `hero`, `interactive_press`) | These are trait methods (`Typography`, `NativeChrome`, `Shaded`, `Heroic`, `Kinetic`); import `scion::prelude::*`. |
| E0599 no method named `new` found for `Query` taking `cx` | Queries are hooks: `let q = cx.use_query::<T>();` inside the build. |
| E0507 cannot move out of `label`, a captured variable in an `Fn` closure | Handlers and `reactive_text` run many times: clone inside (`sink.set(label.clone())`) or read a signal. |
| E0277 the trait bound `T: Clone` is not satisfied (on `signal.get()`) | Borrow with `.with(\|v\| v.title.clone())`, or derive `Clone` for `T`. |
| E0433 unresolved `serde` | Add `serde = { version = "1", features = ["derive"] }` to the `Cargo.toml` of the crate that derives. |
| E0599 no variant `FadeInUp` found for enum `Preset` | The prelude's `Preset` is the theme; write `scion::motion::Preset::FadeInUp(16.0)`. |
| Panic: index out of bounds inside a `VirtualList` row | Spare rows are built past the end of the list. Use `items.get(index.get())`, not `items[index.get()]`. |
| Panic: `update() on a Signal inside its own with()` | Read what you need first (`let v = s.get();`), then call `update`. |
| SCION006 `unsafe` outside the FFI modules | Remove it; app code never needs `unsafe`. |
| SCION008 secret stored with `storage::kv()` | Never persist tokens in `kv()`; keep them in memory (see the freeze checklist about `SecureStorage`). |
| SCION009 raw hex color literal in a UI module | Use theme tokens: `theme.accent`, `theme.ink`, `theme.surface`, `theme.danger`, ... |
| SCION010 money field typed as float | `price_cents: i64`; format at the edge: `format!("${}.{:02}", c / 100, c % 100)`. |
| SCION011 `.lazy_list(..)` or `.lazy_list_templated(..)` in a screen | Use `virtual_list(..)` or `VirtualList::builder(..)`. A `.template_id(1)` no longer silences it, and never fixed it: `cx.lazy_list` is deprecated and draws no rows on any host. |
| SCION011 `Query` view misses `QueryState::Loading` / `QueryState::Error` | `match` every state: `Idle`, `Loading`, `Ready`, `Stale`, `Error`. |
| SCION014 `cargo check failed` | Read the embedded rustc errors and fix them with the rows above. |
| SCION017 `.unwrap()` in production code | `?` in a function returning `Result`, `match`, `unwrap_or_else`; keep unwraps under `#[cfg(test)]`. |
| SCION019 `#[allow(..)]` without a reason | `#[allow(clippy::too_many_arguments, reason = "mirrors the op")]`, or fix the lint. |
| SCION020 blocking call in an async file | `cx.spawn` + `scion::net` for I/O; `Effect::task` for CPU work; never `thread::sleep`. |
| verify `low_contrast` | Use `theme.ink` / `theme.ink_secondary` on `theme.surface*`; never a custom tint. Text without a color is #111111. |
| verify `placeholder_copy` / `duplicated_boilerplate` | Write the real string; render one example instead of four copies, or `.tag("justify:<why>")` when it is intentional. |
| verify `horizontal_overflow` | Drop fixed widths; use `.width(Dimension::Percent(100.0))`, `.flex_grow(1.0)` with `.min_width(Dimension::Px(0.0))`, or `.wrap()` on rows. `button(..)` is 100% wide: in a row, give it `.width(Dimension::Auto)`. |
| verify `touch_target_too_small` | `.min_height(theme.min_hit)` (and `.min_width` for icon buttons). A `switch` takes touches around it, inside its container only: give the row 44pt and centre it. |
| verify `text_truncation` | Never fix a text node's height; let it measure (Dynamic Type is audited up to 3.1x). |
| verify `value_cut` / `word_broken` | An amount without its end is another amount, and a word in two pieces is hard to read. A row gives way by itself, so something forbids it: a `.height(..)` on the row or on a card around it (use `.min_height(..)`), `.flex_wrap(false)`, or a width of the text's own. Buttons: `row_or_column` with `Fit`. See "Words stay whole" in `responsive.md`. |
| verify `sibling_overlap` / `interactive_overlap` | Remove fixed sizes or negative margins in `Row`/`Column`; overlap only inside `Stack` (ZStack). |
| verify `zero_area` | Look for a 100% wide sibling, such as `button(..)`, and give it `.width(Dimension::Auto)`. Give empty decorative views a size or remove them. A text that is empty on purpose needs `.a11y_hidden(true)`. |
| verify `missing_a11y_label` | `.a11y_label("Close")` on icon-only controls. |
| `error: test failed ... could not execute process (never executed)` / `No such file or directory (os error 2)`, with no `test result:` line | Something deleted the test binaries before they ran. The reproduced cause is the Cargo fork's `build.gc`, run by another project's build: set `[build.gc] enabled = false` and `[env] CARGO_BUILD_GC_ENABLED = "false"` in `.cargo/config.toml`. Run cargo through `scion build-lock run -- <command>` when other Scion builds or cleanups may overlap. See `scion knowledge show 0003`. |
| Artifacts for another target vanished, or an unrelated build triggers full recompiles | The Cargo fork's automatic `build.gc` sweeps every triple. Keep `[build.gc] enabled = false` in `.cargo/config.toml` and bound disk with `scion storage clean --cargo` / `scion storage budget` instead. |
| Free disk falling during development | `scion storage inspect` attributes it. `scion storage clean --build` removes the units earlier versions of the sources left behind, which the Cargo fork keeps after every edit; `scion storage clean --cargo` removes the incremental cache and test sandboxes, and the next build is slower. Never delete `shared-deps` or the registry. |
