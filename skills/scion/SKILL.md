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

1. `scion new feature <name>` makes a crate with a screen, its test and a tab; `scion new screen <name> --feature <feature>` a screen in one
   that is there. The UI lints run on `screens/` and `components/`.
2. Start from the closest recipe; keep its imports and structure. Check a name no recipe shows with
   `scion api show <name>` (MCP: `scion_api`): exit code 1 means it does not exist, and the message
   lists the nearest real names. `scion api platforms` lists what each platform lacks.
3. `cargo check` until it compiles with no warnings.
4. `scion check --strict`: static guardrails SCION001-SCION028. Fix every diagnostic.
5. `scion verify --summary`: layout, contrast and accessibility of every screen in `Route::every_route`, on 24
   device scenarios each.
6. `cargo test` (recipe 18 below). `scion verify --gate` runs 4 to 6 at once and gives one short answer: repeat it until nothing fails. `not executed` names what this computer lacks, which no change to the app removes: tell the person. A green one does not include the audit of release binaries: `scion ship` does that.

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

## References

Open only the one your task needs; `scion docs --task` picks it for you.

| File | For |
| --- | --- |
| `references/state.md` | State, derived values, effects |
| `references/form.md` | Inputs, validation, submit |
| `references/region.md` | Amounts, dates, hours, today: written and read as here |
| `references/lists.md` | Long lists: `VirtualList` |
| `references/saved-list.md` | Saved list (`storage::kv`) with a detail view |
| `references/responsive.md` | Grids and phone / tablet layout rules |
| `references/text-fit.md` | Text that is cut off, large type, small phones |
| `references/tabs.md` | Bottom tabs |
| `references/navigation.md` | Typed routes: `Router` |
| `references/signing-in.md` | Sign in and out: the form, the router's gate, the token |
| `references/starting-again.md` | What the user left is there again after the system ended the app |
| `references/theme.md` | Theme tokens, dark mode |
| `references/glass-and-shaders.md` | Glass, shaders |
| `references/bloc-store.md` | Business logic in a `Bloc` store |
| `references/fetch.md` | JSON over HTTP into a `Query` |
| `references/sse.md` | Live updates (SSE) |
| `references/websocket.md` | WebSocket |
| `references/sheets-and-dialogs.md` | Sheets, dialogs, toasts, banners |
| `references/native-capabilities.md` | `scion add`: camera, location, haptics, secure storage, 20 more |
| `references/notifications.md` | Reminders and notifications: permission, schedule, tap |
| `references/purchases.md` | A paywall, subscriptions, restore: `scion plugin add store` |
| `references/widgets.md` | Home screen widgets, Live Activities, share sheet, Siri |
| `references/platform-view.md` | A native SDK view (maps, video) in a screen |
| `references/brownfield.md` | A Scion screen in an existing app |
| `references/motion.md` | Entrances, exits, gestures, springs; rebuild and state |
| `references/testing.md` | Find a node and tell whether it is visible in a test |
| `references/markdown-and-composer.md` | Markdown, diffs, chat composer, reconnecting sockets |
| `references/ios-deploy.md` | Devices, signing, `phonycode`, `vphone` |
| `references/checks-and-tools.md` | `scion check` / `verify` tiers, MCP tools |
| `references/errors-and-fixes.md` | rustc, SCION and verify errors, and their fixes |
| `references/themes/*.md` | Six looks: liquid glass, material crisp, editorial paper, dark forge, high-contrast utility, warm commerce |
