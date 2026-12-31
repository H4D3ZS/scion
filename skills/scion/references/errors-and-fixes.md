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
| E0277 `Rc<..>` / `NodeId` cannot be sent between threads, in a callback of `scion::sdk` | The system answers on another thread. Take `let post = cx.ui_poster();` while you build, and in the callback `post(Box::new(move \|\| answer.set(..)))`. A `Signal` may cross, `cx` and `Rc` may not. |
| E0599 / E0277 `Failure` or `NativeFailure` doesn't implement `Display` | On purpose: "no answer" must not read like "no". In a function that returns `Result<_, Failure>`, `?` takes both. For the user: `match` the kind, or `why.message()`. |
| E0433 `scion::sdk` or one of its modules not found | The module is off: `scion add <module>` turns it on for the whole app. |
| E0433 unresolved `serde` | Add `serde = { version = "1", features = ["derive"] }` to the `Cargo.toml` of the crate that derives. |
| E0599 no variant `FadeInUp` found for enum `Preset` | The prelude's `Preset` is the theme; write `scion::motion::Preset::FadeInUp(16.0)`. |
| Panic: index out of bounds inside a `VirtualList` row | Spare rows are built past the end of the list. Use `items.get(index.get())`, not `items[index.get()]`. |
| Panic: `update() on a Signal inside its own with()` | Read what you need first (`let v = s.get();`), then call `update`. |
| SCION006 `unsafe` outside the FFI modules | Remove it; app code never needs `unsafe`. |
| SCION008 secret stored with `storage::kv()` | `scion add secure-store`, then `scion::sdk::secure_store::set("session", &token)`: the Keychain or the Keystore. Never `kv()`. |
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
| verify `value_cut` / `word_broken` | An amount without its end is another amount, and a word in two pieces is hard to read. A row gives way by itself, so something forbids it: a `.height(..)` on the row or on a card around it (use `.min_height(..)`), `.flex_wrap(false)`, or a width of the text's own. Buttons: `row_or_column` with `Fit`. See `text-fit.md`. |
| verify `sibling_overlap` / `interactive_overlap` | Remove fixed sizes or negative margins in `Row`/`Column`; overlap only inside `Stack` (ZStack). |
| verify `zero_area` | Look for a 100% wide sibling, such as `button(..)`, and give it `.width(Dimension::Auto)`. Give empty decorative views a size or remove them. A text that is empty on purpose needs `.a11y_hidden(true)`. |
| verify `missing_a11y_label` | `.a11y_label("Close")` on icon-only controls. |
| `error: test failed ... could not execute process (never executed)` / `No such file or directory (os error 2)`, with no `test result:` line | Something deleted the test binaries before they ran. The reproduced cause is the Cargo fork's `build.gc`, run by another project's build: set `[build.gc] enabled = false` and `[env] CARGO_BUILD_GC_ENABLED = "false"` in `.cargo/config.toml`. Run cargo through `scion build-lock run -- <command>` when other Scion builds or cleanups may overlap. See `scion knowledge show 0003`. |
| Artifacts for another target vanished, or an unrelated build triggers full recompiles | The Cargo fork's automatic `build.gc` sweeps every triple. Keep `[build.gc] enabled = false` in `.cargo/config.toml` and bound disk with `scion storage clean --cargo` / `scion storage budget` instead. |
| Free disk falling during development | `scion storage inspect` attributes it. `scion storage clean --build` removes the units earlier versions of the sources left behind, which the Cargo fork keeps after every edit; `scion storage clean --cargo` removes the incremental cache and test sandboxes, and the next build is slower. Never delete `shared-deps` or the registry. |
