# Documentation claims against the code

- **Baseline:** commit `fe66e23`, branch `feat/scion-stability-04`. All `file:line` references are to that commit, read from an exported copy, because other workstreams were editing the checkout.
- **Method:** reading the source and searching it. No cargo command was run, and nothing ran on a simulator, emulator or device.
- **Short paths:** `core/` = `crates/scion-core/src/`, and likewise `layout/`, `ui/`, `ios/`, `android/`, `cli/`, `ota/`, `platform/`, `plugin/`. `*.java` is in `templates/android-runner/src/dev/scion/runner/`.
- **Verdicts:** TRUE; FALSE (never so, or the thing does not exist); OUTDATED (partly right, or replaced); UNVERIFIED.

## 1. `AGENTS.md` (and `CLAUDE.md`, a symlink to it)

**51 claims: 14 true, 17 false, 18 outdated, 2 unverified.** Rows 1 to 14 are the claims in `repo-quality.md` 6.3. Each was checked again, and its result holds: 5 true, 5 false, 4 outdated. The other 37 are new.

| # | Claim | Verdict | Evidence | Change |
|---|---|---|---|---|
| 1 | LazyList is `UICollectionView` / `RecyclerView` | FALSE | `ios/mounter.rs:1375` makes a `ScionScrollView`; `ScionViewMounter.java:1273-1286` a `ScrollView`; `core/mutation.rs:28-29` | Said so in the diagram, the widget list and both mappings. Added that `cx.lazy_list` shows no rows |
| 2 | Core crates precompiled in `~/.scion/sdk`: "planned, not built" | TRUE | The file already says it is planned. The runner cache it names is real: `cli/android_package.rs:25,57-65` | None |
| 3 | `scion dev` builds a cdylib and swaps function pointers through a jump table | FALSE | `cli/hot_dev.rs:1-15`: a wasm32 guest over the DevTools socket | Rewritten |
| 4 | `scion dev` compiles with Cranelift | OUTDATED | Only `--once`, only iOS, only if nightly has it: `cli/main.rs:837`, `cli/dev.rs:77-91,159` | Rewritten |
| 5 | Android flush crosses as three primitive buffers | OUTDATED | One direct `ByteBuffer`, one call: `android/jni_bridge.rs:295-346`. The three tables exist, but only on the Rust side before encoding | Rewritten; tables kept |
| 6 | `Text` is `UILabel` | OUTDATED | `ios/mounter.rs:1348`, `ios/mounter/async_text.rs:1-24` | Rewritten |
| 7 | Text is measured with `UILabel::sizeThatFits` | OUTDATED | Plain and rich text only; other settings use CoreText: `ios/measure.rs:52-92` | Rewritten |
| 8 | Views are in an `FxHashMap` | FALSE | `HashMap`: `ios/mounter.rs:563`; no `rustc-hash` in any `Cargo.toml` | Corrected |
| 9 | Android secrets use `EncryptedSharedPreferences` | FALSE | `ScionSecureStorage.java:16-26` | Corrected |
| 10 | `scion ship` runs `cargo audit` and `cargo deny` | FALSE | Only `cargo audit`, only if installed, blocking only with `--strict`: `cli/ship.rs:805-884`. `cargo deny` is in CI | Corrected |
| 11 | Pixel snapping formula | TRUE | `core/viewport.rs:292-297` | None |
| 12 | `auto_grid` is CSS Grid auto-fit | TRUE | `layout/style.rs:111-118` | Type name fixed (`RepetitionCount`). See 15 |
| 13 | `scion gc`: 7 days, removes unavailable simulators | TRUE | `cli/main.rs:1430-1432`, `cli/dev.rs:54-74` | None. See 16 |
| 14 | Shared target directory | TRUE | `cli/build_cache.rs:45-70`; the path was incomplete | Versioned path, wasm path and overrides added |
| 15 | `auto_grid` gives 1 column at 375 pt and 2 to 4 at 834 pt | FALSE | It depends on `min_item_width`: at 160 with no padding, 375 pt fits two | Column counts removed |
| 16 | `scion gc` keeps the machine under about 1 GB | FALSE | Default ceiling 8 GB: `cli/cache.rs:33` | Corrected |
| 17 | `.with_native_view` hands over a `&JObject` on Android | FALSE | At `fe66e23` nothing in `android/` or the runner calls `invoke_native_view_hooks` (`core/runtime.rs:1423`). The audit did not list this | Corrected, worded for the change now in progress |
| 18 | `scion mcp` lets an agent drive the UI flows of the app | FALSE | It loads the bundled reference app: `cli/main.rs:919`, `cli/mcp.rs:78-86` | Corrected |
| 19 | `scion mcp` has a `trigger_hot_reload` tool | FALSE | Not in the tool list, `cli/mcp.rs:1094-1307`, or anywhere in the source | Removed |
| 20 | `scion mcp` speaks SSE | FALSE | stdio, or one JSON response per HTTP request: `cli/mcp.rs:137,181,1053` | Corrected |
| 21 | `scion mcp` is embedded and gated by `debug_assertions` | FALSE | It is a CLI command. Only the store dump inside it is gated: `cli/mcp.rs:502-507` | Corrected |
| 22 | Insets come from `WindowInsetsCompat` | FALSE | Platform `View.setOnApplyWindowInsetsListener`: `ScionHost.java:186,678-695`; no androidx | Corrected; added that the keyboard height is 0 before Android 11 |
| 23 | The root view is `ScionRootView` | FALSE | No such class; `new FrameLayout`: `ScionActivity.java:67` | Corrected |
| 24 | `VulkanSurface` leaf node, `wgpu` inside it | FALSE | No such type; `wgpu` is in no `Cargo.toml` and not in `Cargo.lock` | Rule kept word for word, status note added |
| 25 | `unsafe` is only in scion-ios, scion-android and scion-cli | FALSE | scion-cli forbids it (`cli/lib.rs:6`). It is also in `scion-ai/src/ffi/` and `scion-wasm-abi/src/guest.rs:302-390` | Rule kept, status note added |
| 26 | Hot-reload sockets are compiled under `debug_assertions` | OUTDATED | `any(debug_assertions, feature = "devtools")`: `core/devtools/mod.rs:21-57` | Rule kept, status note added. **Owner decision:** is the wider gate accepted? |
| 27 | All framework timers and transition clocks read `VirtualClock` | OUTDATED | Timers do. Motion is stepped by display-frame time: `ios/app.rs:309-326`, `android/jni_bridge.rs:577-585` | Corrected |
| 28 | `scion verify` runs headlessly or in a simulator, at two sizes and 1.5x | OUTDATED | Headless only, nine sizes, three font scales: `cli/verify.rs:238-430` | Corrected |
| 29 | `scion ship` makes an `.xcodeproj` in `/tmp` for `-exportArchive` | FALSE | `generate_ephemeral_xcodeproj` (`cli/ship.rs:1239`) is called only by `ship_tests.rs:198`; `--export-archive` is refused (`ship.rs:1653`). Xcode runs with `--stage`, in the cache: `cli/release.rs:604-690` | Corrected |
| 30 | `apple-codesign` is 0.29.0 from crates.io | OUTDATED | In-tree fork: root `Cargo.toml` | Corrected |
| 31 | Android artifacts are signed with "Play/Developer Verification keys" | OUTDATED | The developer's keystore, by `apksigner` or `jarsigner`: `cli/ship.rs:2255-2269` | Corrected |
| 32 | `scion new` writes `Cargo.toml`, `src/main.rs` and `.mcp.json` | OUTDATED | A workspace with three member crates: `cli/scaffold.rs:85-95` | Corrected |
| 33 | scion-platform provides clipboard, haptics and lifecycle hooks | OUTDATED | The old traits have only a mock; `sdk::*` has the backends (`ios/sdk/clipboard.rs:10`, `android/sdk/mod.rs:291,563`). Lifecycle is `core/lifecycle.rs` | Corrected |
| 34 | `TextInput` is `UITextField` | OUTDATED | `UITextView` when multiline: `ios/mounter.rs:1353-1376` | Corrected |
| 35 | `MutationOp` has 11 variants | OUTDATED | 41: `core/mutation.rs:437` | Marked as abridged |
| 36 | `WidgetKind` has 8 kinds | OUTDATED | 17: `core/mutation.rs:14-54` | Nine added |
| 37 | `Viewport` has 7 fields | OUTDATED | `direction` is missing: `core/viewport.rs:212-229` | Added |
| 38 | The workspace has 8 members, 7 crates and 1 example | OUTDATED | 32 members, 19 crates: root `Cargo.toml` | Tree rewritten, member list replaced by the count |
| 39 | The `[profile.*]` blocks | OUTDATED | Missing `incremental = true` and `panic = "abort"` | Added |
| 40 | `ios-shell.app` is a pre-built bundle | OUTDATED | It holds one `Info.plist`; `cli/dev.rs:265-294` assembles the bundle | Corrected |
| 41 | `NodeId`, `SignalId`: 64-bit generational keys; `Signal<T>` is `Copy` | TRUE | `core/id.rs:5-17`, `core/signal.rs:30-35` | None |
| 42 | `TaffyTree<NodeId>` is synchronised one to one | TRUE | `layout/engine.rs:29,105,253` | None |
| 43 | `Screen` pads by safe area and keyboard as described | TRUE | `layout/style.rs:419-450`. Bars and the `scion:*` tags add cases | None |
| 44 | Auto Layout is off for every view | TRUE | `ios/mounter.rs:1448` | None |
| 45 | `UIApplicationMain` from Rust; no Swift or Objective-C files | TRUE | `ios/app.rs:1497`; no `.swift`, `.m` or `.kt` file in the tree | None |
| 46 | Buttons use the `ScionActionTarget` trampoline on `TouchUpInside` | TRUE | `ios/mounter.rs:255,2641`; the button is a `UIButton` subclass | Subclass named |
| 47 | iOS observes keyboard, text size and dark mode | TRUE | `ios/observers.rs:99,105`, `ios/app.rs:1052` | None |
| 48 | `scion dev` stages `~/.scion/cache/ios-shell.app` and installs it without Xcode's build system | TRUE | `cli/dev.rs:265-294`, `cli/hot_dev.rs:820-827` | None |
| 49 | `scion dev` builds the APK without Gradle | TRUE | `cli/dev.rs:202-220` | None |
| 50 | Hot reload takes under 300 ms | UNVERIFIED | No measurement found in `docs/`, the README or the website | Labelled a target |
| 51 | The six milestones and their gates | UNVERIFIED | No gate was run for this audit | Text kept; one line says it is the original plan |

Also added to `AGENTS.md`, because it was missing: iOS does not push a view controller for a route. The one `UINavigationController` has a hidden bar and only presents sheets (`ios/app.rs:1328-1335`, `ios/mounter.rs:2214-2285`), and `PushRoute` / `PopRoute` are ignored on purpose (`ios/mounter.rs:1242-1247`).

**For the owner.** Two guardrails do not match the code. The rules were left as written, with a status note beside each:

1. "Never rasterize text": a plain iOS `Text` node is drawn by UIKit's text stack into an image that becomes the layer's contents (row 6).
2. The DevTools socket is also compiled with the `devtools` feature (row 26).

**Rows that will go out of date.** Other workstreams have uncommitted work that adds Android `with_native_view` hooks (row 17) and makes `scion ship` verify the app being shipped (`AGENTS.md`, `scion ship`: "At fe66e23 its verify step audits the bundled reference app"). Update both lines when that work lands.

`docs/TESTING.md`: the ignored-test table lacked `what_a_with_and_a_delivery_cost` (`core/ingress.rs:672`), although `repo-quality.md` 6.4 calls the list exact. It is added, and so is a section on the shared harness.

### Wrong statements in files this audit does not own

| Where | Says | Correct |
|---|---|---|
| `core/mutation.rs:590-591` | iOS pushes an empty view controller for `PushRoute` | iOS ignores it |
| `core/mutation.rs:605-606` | `PresentSheet` presents an empty native sheet | On iOS it holds the node tagged `scion:sheet`; Android only logs it |
| `core/runtime.rs:4133-4135` | `with_native_view` gives `&mut UIView` on iOS and `&mut JObject` on Android | `Retained<UIView>` on iOS; nothing on Android at `fe66e23` |
| `core/runtime.rs:4014,4022,4030` | `.spring`, `.shared_element`, `.keyboard_docked` have effects | They only store a value |
| `core/runtime.rs:3101` | `lazy_list` is a virtualized list | No host builds its rows |
| `core/runtime.rs:483-484` | Platform wakers and `scion verify` call `poll_images` | Nothing calls it |
| `ios/app.rs:1360-1361` | `nav` is for pushes and sheets | Sheets only |
| `scion-router/src/lib.rs:232` | `UINavigationController` shows the route title | The bar is hidden; Android sets the activity title |
| `android/jni_bridge.rs:1931` | DevTools names a `LazyList` `androidx.recyclerview.widget.RecyclerView` | `android.widget.ScrollView` |
| `android/lib.rs:1`, `README.md:105` | 3-buffer bridge | One direct `ByteBuffer`. `ARCHITECTURE.md:122` is generated from the first; run `scion docs --write` after changing it |
| `skills/scion-ui-craft/SKILL.md:14-15,33,47,63` and `references/motion-and-gestures.md:21,41-48` | The names in E1 to E4 and E7 | As in those edits |
| `skills/migrate-from-react-native/SKILL.md:62,119`, `skills/migrate-from-flutter/SKILL.md:63` | Port long lists to `cx.lazy_list` | `VirtualList::builder` |
| `cli/check.rs:1522-1541` (SCION011) | A `lazy_list` with a `template_id` is correct | The lint steers people to a list that shows nothing. It should warn on any `lazy_list` until a host builds the rows |

## 2. Generated documentation (`cli/docs.rs`)

`scion docs --llms` and its topics print `generate_llms_txt` and the `*_TOPIC` strings. `scion docs --write` writes only `ARCHITECTURE.md` and the root `llms.txt`, which contains `generate_llms_index`. None of the edits below touch the index, so they do not make the root `llms.txt` stale (SCION013).

**How the names were checked.** Every code-formatted identifier was looked up in the Rust, Java and JavaScript sources. Every `UiNode` and `LayoutStyle` field was checked for a reader. Every `MutationOp` was checked for a handler on iOS, Android and the web. Every `--flag`, subcommand and `SCION_*` variable was looked up in the CLI; none is missing.

### 2.1 Documented, with no implementation or a wrong one

| Edit | API | State |
|---|---|---|
| E1 | `.shared_element(tag)`, `shared_element_delta` | Stored, never read; the helper has no caller |
| E2 | `.keyboard_docked()`, `keyboard_docked_offset` | Stored, never read; the helper has no caller |
| E3 | `.spring(SpringSpec)` on a node | Stored, never read |
| E4 | `cx.lazy_list`, `cx.lazy_list_templated` | Mounts an empty scroll view |
| E5 | `.template_id`, `rt.update_list_item` | Hosts keep records; nothing is shown |
| E6 | `rt.set_image_fetcher`, `rt.request_image`, `rt.poll_images`, `.fallback_asset` | No host drives them; native image loading ignores them |
| E7 | `ThemeStyle::PlatformNative`; tokens `ink_primary`, `border_hairline` | No reader; the two tokens do not exist |
| E8 | `--backend` | Printed, then dropped |
| E9 | `EncryptedSharedPreferences` | Not used |
| E10 | `secure.set(.., &Redacted::new(..))` | Does not match the signature |
| E11 | Native route transitions | No host pushes anything |
| E12 | 3-buffer bridge; `UILabel` for `Text` | Replaced |
| E13 | `scion mcp` UI tools | Reference app only |
| E14 | `keyboard_avoidance_offset` | Works, but nothing applies it |
| E15 | `.with_native_view` on Android | Never called at `fe66e23` |

The page already says that `.on_pan` fires nowhere, that `.on_swipe` fires only for the back gesture, and that pull-to-refresh is iOS only. Those lines are right.

### 2.2 The edits

There are 35 replacements. Each "find" text occurs exactly once in `docs.rs` at `fe66e23`, and no two overlap, so they can be applied in any order. With all of them applied, every token that `scion_docs_llms_covers_all_widgets_signals_clock_and_mcp_tools` requires is still in the page. This was checked by text search; the test itself was not run.

E1 to E3 were still open at `a70bcea`: that commit deprecates `press_spring`, which `docs.rs` does not mention, and leaves the three fields unread. If B1 implements an API in E1 to E3, skip the edits that name it and cite the acceptance scenario that shows it working. The first edit of E1 removes two names at once, so split it if B1 decides them differently.

#### E1. `.shared_element(tag)`, `shared_element_delta`

Apply: **after B1 decides**. `UiNode.shared_element` is written at `core/runtime.rs:4023` and read by nothing. `shared_element_delta` (`core/perf.rs:155`) is called only by `crates/scion-core/tests/engine_tests.rs:81`. What works is `.hero(key)` with `hero::morph(from, to)` (`ui/hero.rs:61`, `ios/mounter/motion.rs:586`).

Line 422, find:

````text
`.on_pan_motion(..)`, `.shared_element("tag")`, `.keyboard_docked()`, `.haptic(..)`
````

replace with:

````text
`.on_pan_motion(..)`, `.hero("key")` + `hero::morph(from, to)`, `.haptic(..)`
````

Line 431, find:

````text
`Hero` -> `.shared_element`.
````

replace with:

````text
`Hero` -> `.hero("key")` + `hero::morph(from, to)`.
````

Line 694, find:

````text
- Shared-element hero transitions: `.shared_element("tag")` on matching nodes; `shared_element_delta(src_frame, src_radius, dst_frame, dst_radius) -> SharedElementDelta { translate_x, translate_y, scale_x, scale_y, corner_radius_delta }`.
````

replace with:

````text
- Shared-element hero transitions: `.hero("key")` on both nodes, then `scion_ui::hero::morph("from-key", "to-key")` right after the state change that shows the destination, and with the keys swapped on the way back. iOS and Android.
````

#### E2. `.keyboard_docked()`, `keyboard_docked_offset`

Apply: **after B1 decides**. `UiNode.keyboard_docked` is written at `core/runtime.rs:4031` and read by nothing. `keyboard_docked_offset` (`core/perf.rs:177`) is called only by `engine_tests.rs:92-93`. What works is `Screen` padding: `layout/style.rs:435-444`. The first edit of E1 also removes this name from line 422.

Line 427, find:

````text
CTAs in the thumb zone with `.keyboard_docked()` when inputs exist.
````

replace with:

````text
CTAs in the thumb zone, on a `Screen` with `.avoid_keyboard(KeyboardBehavior::PadBottom)` when inputs exist.
````

Line 695, find:

````text
- Keyboard-docked bars: `.keyboard_docked()` + `keyboard_docked_offset(keyboard_height, safe_bottom_inset) -> f32` tracking the IME curve at 120 Hz (no `KeyboardAvoidingView` hacks).
````

replace with:

````text
- Bars above the keyboard: put the bar last in a `Screen` with `.avoid_keyboard(KeyboardBehavior::PadBottom)`. The screen pads its bottom by the larger of the safe-area inset and the keyboard height, so the bar moves up in one layout pass; it does not follow the keyboard's animation curve.
````

#### E3. `.spring(SpringSpec)` on a node

Apply: **after B1 decides**. `UiNode.spring` is written at `core/runtime.rs:4015` and read by nothing (`ui/motion.rs:143-145` says so). `SpringSpec` itself is real: `SpringConfig::from_spec` turns it into what the engine uses (`core/motion.rs:242`). `.interactive_press()` works since `fe66e23`; it no longer depends on this field.

Line 692, find:

````text
`.damping_ratio()`); `.spring(SpringSpec)` on a node. A grabbed/retargeted spring keeps its instantaneous velocity.
````

replace with:

````text
`.damping_ratio()`) describes a spring; `SpringConfig::from_spec(spec)` converts it for the engine. Attach one with `.layout_transition(..)`, `.on_pan_motion(..)` or `animate(node)`; `.spring(..)` on a node stores it and animates nothing. A grabbed or retargeted spring keeps its instantaneous velocity.
````

#### E4. `cx.lazy_list`, `cx.lazy_list_templated`

Apply: **now**. No host builds rows: `Runtime::build_lazy_item` (`core/runtime.rs:1153`) is the only code that runs the builder, and only tests call it (`core_tests.rs:482`, `keyed_tests.rs:357`). `VirtualList::builder` works (`ui/ergonomics.rs:186-219`, `ui/virtualize.rs:139`).

Line 268, find:

````text
Populated (pooled `LazyList` with explicit `template_id`).
````

replace with:

````text
Populated (a recycled `VirtualList::builder`).
````

Line 421, find:

````text
pooled `cx.lazy_list(..).template_id(..)` (Populated).
````

replace with:

````text
`VirtualList::builder(count, row_height).build(cx, row)` (Populated).
````

Line 426, find:

````text
SCION011: every `Query<T>` screen handles all four states; `lazy_list` declares a `template_id`.
````

replace with:

````text
SCION011: every `Query<T>` screen handles all four states. It also asks `lazy_list` for a `template_id`, but use `VirtualList` instead: no platform host builds the rows of a `lazy_list`.
````

Line 430, find:

````text
`FlatList` -> pooled `lazy_list`;
````

replace with:

````text
`FlatList` -> `VirtualList::builder`;
````

Line 431, find:

````text
`ListView.builder` -> `lazy_list`;
````

replace with:

````text
`ListView.builder` -> `VirtualList::builder`;
````

Line 438, find:

````text
QueryState::Ready(v) | QueryState::Stale(v) => cx.lazy_list(v.len(), row).template_id(1),
````

replace with:

````text
QueryState::Ready(v) | QueryState::Stale(v) => VirtualList::builder(move || v.len(), 72.0).build(cx, row),
````

Line 605, find:

````text
| `cx.lazy_list(count, \|cx, i\| NodeId)` | `LazyList` | `UIScrollView` (pooled) | `ScrollView` (pooled) |
| `cx.lazy_list_templated(template_id, count, \|cx, i\| NodeId)` | `LazyList` | `UIScrollView` (pooled) | `ScrollView` (pooled) |
````

replace with:

````text
| `VirtualList::builder(count, row_height).build(cx, \|cx, index: Signal<usize>\| ...)` | `ScrollView` | `UIScrollView` (recycled rows) | `ScrollView` (recycled rows) |
| `cx.lazy_list(count, \|cx, i\| NodeId)` | `LazyList` | empty `UIScrollView`: do not use, no host builds the rows | empty `ScrollView`: same |
````

#### E5. `.template_id(..)`, `rt.update_list_item(..)`

Apply: **now**. `update_list_item` (`core/runtime.rs:1127`) has no caller. The hosts only keep books: iOS stores a blank `UIView` that is never added to a view (`ios/mounter.rs:1228-1241`), Android the same (`ScionViewMounter.java:4247-4259`).

Line 627, find:

````text
- `LazyList` View Pooling: `.template_id(u32)` + `rt.update_list_item(list_id, slot_index, item_index)` emitting `MutationOp::BindListTemplate` / `MutationOp::UpdateListItem`
````

replace with:

````text
- Recycled lists: `VirtualList::builder` / `VirtualGrid::builder` keep a fixed pool of rows and rebind them as you scroll. `.template_id(u32)` and `rt.update_list_item(..)` on a `LazyList` emit `MutationOp::BindListTemplate` / `MutationOp::UpdateListItem`, which show nothing.
````

#### E6. `rt.set_image_fetcher`, `rt.request_image`, `rt.poll_images`, `.fallback_asset`

Apply: **now**. No host calls any of the three (`core/runtime.rs:458,469,480`). Real `ImageSource::Url` images are fetched by the hosts: `NSURLSession` with its own caches (`ios/images.rs:1-18`), `HttpURLConnection` (`ScionViewMounter.java:3863`). `.fallback_asset` is read only inside `poll_images` (`core/runtime.rs:494`), so on a native image it does nothing. `scion verify` does not use `MockImageFetcher` either.

Line 620, find:

````text
`.placeholder_color(u32 | Rgba)`, `.fallback_asset(&str)`
````

replace with:

````text
`.placeholder_color(u32 | Rgba)` (also what stays on screen when a load fails)
````

Line 621, find:

````text
- Remote `ImageSource::Url` is loaded through an injectable `ImageFetcher` (`MockImageFetcher` for tests / `scion verify`) feeding a bounded LRU `ImageCache` (default 32 MiB): `rt.set_image_fetcher(Arc<dyn ImageFetcher>)`, `rt.request_image(node, url) -> ImageLoadState::{Idle,Loading,Ready,Failed}`, `rt.poll_images()`. Concurrent requests for one URL are deduplicated; completions for unmounted nodes are cancelled; decoded bytes are delivered on the UI thread via the `MainThreadWaker`.
````

replace with:

````text
- Remote `ImageSource::Url` is fetched, decoded and cached by the platform host. `ImageFetcher`, `ImageCache` and `rt.set_image_fetcher(..)` / `rt.request_image(..)` / `rt.poll_images()` are a separate loader that no host drives: it runs only if your own code calls all three, and `.fallback_asset(..)` works only through it.
````

#### E7. `ThemeStyle::PlatformNative`; tokens on `ThemeStyle`

Apply: **now**. `theme_style()` has no reader outside tests, so `PlatformNative` changes nothing (`core/runtime.rs:882-894`). `ThemeStyle` is a two-value enum with no colours (`core/viewport.rs:199-206`). The tokens are fields of `Theme` (`ui/theme.rs:13-53`), and `ink_primary` and `border_hairline` do not exist: they are `ink` and `hairline`.

Line 420, find:

````text
`ThemeStyle` semantic colors (`surface`, `surface_elevated`, `ink_primary`, `ink_secondary`, `accent`, `success`, `danger`, `border_hairline`)
````

replace with:

````text
`Theme` semantic colors (`surface`, `surface_elevated`, `ink`, `ink_secondary`, `accent`, `success`, `danger`, `hairline`)
````

Line 430, find:

````text
StyleSheet/NativeWind tokens -> `ThemeStyle`;
````

replace with:

````text
StyleSheet/NativeWind tokens -> `Theme`;
````

Line 431, find:

````text
`ThemeData`/`ColorScheme` -> `ThemeStyle`;
````

replace with:

````text
`ThemeData`/`ColorScheme` -> `Theme`;
````

Line 662, find:

````text
- `ThemeStyle::Unified` (default cross-OS visual parity) | `ThemeStyle::PlatformNative` on `Runtime` / `UiContext`
````

replace with:

````text
- `ThemeStyle::Unified` (the default) | `ThemeStyle::PlatformNative` can be set on `Runtime` / `UiContext`, but nothing reads it: both look the same. Style with `Theme` tokens.
````

Line 831, find:

````text
`ThemeData` -> `ThemeStyle::Unified` + bundled fonts
````

replace with:

````text
`ThemeData` -> `Theme` + bundled fonts
````

#### E8. `--backend auto|flint|cranelift|llvm`

Apply: **now**. The value is printed and dropped (`cli/main.rs:511,845`). `DevOptions` has no such field (`cli/dev.rs:38-50`); `run_dev` decides by itself (`dev.rs:91`).

Line 739, find:

````text
- `scion dev` / `scion check` accept `--backend auto|flint|cranelift|llvm`. `auto` detects `flint` (LLVM-free C backend) or `rustc_codegen_cranelift` on `PATH` for sub-second host builds, else falls back to `cargo` (LLVM). `scion ship`
````

replace with:

````text
- `scion dev --once --platform ios` builds with Cranelift when the nightly toolchain has it; every other build uses LLVM. `--backend` is accepted, but only changes a line that is printed. `scion ship`
````

#### E9. `EncryptedSharedPreferences`

Apply: **now**. `ScionSecureStorage.java:16-26`: AES-256-GCM with an Android Keystore key over a private `SharedPreferences` file.

Line 316, find:

````text
- `scion_platform::SecureStorage` (iOS Keychain / Android KeyStore / EncryptedSharedPreferences).
````

replace with:

````text
- `scion_platform::SecureStorage` (iOS Keychain / Android: AES-256-GCM with a Keystore key).
````

Line 731, find:

````text
in `scion_platform::SecureStorage` (iOS Keychain / Android KeyStore / EncryptedSharedPreferences) — NOT
````

replace with:

````text
in `scion_platform::SecureStorage` (iOS Keychain / Android: AES-256-GCM with a Keystore key) — NOT
````

#### E10. `secure.set("refresh_token", &Redacted::new(token))`

Apply: **now**. `SecureStorage::set` takes `&[u8]` (`crates/scion-platform/src/lib.rs:103`). A `&Redacted<String>` does not coerce to it, so the example should not compile (read from the signatures; not compiled). `sdk::secure_store::set(&str, &str)` exists (`crates/scion-platform/src/sdk/secure_store.rs:19`).

Line 330, find:

````text
secure.set("refresh_token", &Redacted::new(token))?;
````

replace with:

````text
scion::sdk::secure_store::set("refresh_token", token.expose())?; // token: Redacted<String>
````

#### E11. Native route transitions

Apply: **now**. iOS ignores `PushRoute` / `PopRoute` (`ios/mounter.rs:1242-1247`). Android slides the root container and sets the title (`ScionViewMounter.java:4261-4288`). `PresentSheet` on iOS presents a sheet holding the node tagged `scion:sheet` if one is mounted (`ios/mounter.rs:2214-2262`); Android only logs it (`:954`). An overlay is a view in Scion's own tree (`ios/mounter.rs:1301`, `ScionViewMounter.java:1010`).

Line 243, find:

````text
- Route transitions emit native `MutationOp`s -> `UINavigationController` / Android back stack; no custom pixel canvas.
````

replace with:

````text
- A route change swaps screens inside Scion's own view tree. No platform host pushes a view controller or an activity for it; no custom pixel canvas.
````

Line 647, find:

````text
which carry no content: iOS pushes an empty view controller, the native sheet is empty, and the web ignores them.
````

replace with:

````text
which carry no content. iOS and the web ignore the route operations; Android plays a short slide and sets the title. `PresentSheet` shows a native sheet on iOS only, holding the mounted node tagged `scion:sheet`, if there is one.
````

Line 611, find:

````text
| `UIView` (above `UINavigationController`) | `FrameLayout` (above back stack) |
````

replace with:

````text
| `UIView` (in front, in the same view tree) | `FrameLayout` (in front, in the same view tree) |
````

#### E12. Android bridge and native view names

Apply: **now**. One direct `ByteBuffer` per frame (`android/jni_bridge.rs:295-346`). `Text` is `ScionTextView` (`ios/mounter.rs:1348`, `ios/mounter/async_text.rs:1-24`); `Button` is a `UIButton` subclass, so its row is right.

Line 565, find:

````text
single-call 3-buffer packed-array JNI (`FrameLayout`
````

replace with:

````text
one JNI call per frame over a direct `ByteBuffer` (`FrameLayout`
````

Line 597, find:

````text
| `cx.text(str)` | `Text` | `UILabel` | `TextView` |
````

replace with:

````text
| `cx.text(str)` | `Text` | `ScionTextView` (`UIView`; a `UILabel` inside for rich text) | `TextView` |
````

Line 598, find:

````text
| `cx.reactive_text(\|\| String)` | `Text` | `UILabel` | `TextView` |
````

replace with:

````text
| `cx.reactive_text(\|\| String)` | `Text` | `ScionTextView` | `TextView` |
````

#### E13. `scion mcp` UI tools

Apply: **now**. The server always starts with the bundled reference app (`cli/main.rs:919`, `cli/mcp.rs:78-86`), and `run_verify` audits it too (`mcp.rs:359`). `docs/AGENT_WORKFLOW_AUDIT.md:33` records this as open.

Line 785, find:

````text
for driving multi-field forms, overlays, and pull-to-refresh flows deterministically, plus
````

replace with:

````text
for driving multi-field forms, overlays, and pull-to-refresh flows deterministically in the bundled hello-lippie reference app (not in yours: drive your own screens from `cargo test`), plus
````

Line 814, find:

````text
  - `run_verify`: run the full autonomous layout + parity audit and return JSON
````

replace with:

````text
  - `run_verify`: run the full autonomous layout + parity audit of the reference app and return JSON (`scion_verify` audits the project at `--root`)
````

#### E14. `keyboard_avoidance_offset`

Apply: **now**. Its only production caller is the `scion verify` audit (`cli/verify.rs:830`). No host scrolls a focused field into view for you: a search of `ios/` and the runner for `scrollRectToVisible` and the Android equivalents finds nothing.

Line 688, find:

````text
returns `0.0` when the keyboard is hidden or the field is already clear.
````

replace with:

````text
returns `0.0` when the keyboard is hidden or the field is already clear. It only computes the number: no host scrolls for you.
````

#### E15. `.with_native_view(..)` on Android

Apply: **after that change is settled**. At `fe66e23` nothing in `crates/scion-android` or the runner calls `invoke_native_view_hooks` (`core/runtime.rs:1423`). `MetalSurface` on Android therefore gives an app no way to reach its `SurfaceView`. An uncommitted change in this checkout adds the call and hands over a `Global<JObject<'static>>`.

Line 640, find:

````text
`.with_native_view(\|view: &mut dyn Any\| ...)` (`Retained<UIView>` on iOS)
````

replace with:

````text
`.with_native_view(\|view: &mut dyn Any\| ...)` (`Retained<UIView>` on iOS; does not run on Android)
````

### 2.3 Implemented, but no test calls it

No integration test, unit test, compiled recipe or acceptance app calls these by name. That does not mean they are broken: several run inside components that are tested. The search is by name, so an API that shares its name with a tested one is missed. No `docs.rs` edit is proposed; each needs a test.

| API | Defined | Used by |
|---|---|---|
| `a11y_modal` | `core/runtime.rs:3806` | none; `cx.overlay` sets the same state |
| `cancel_task` | `core/runtime.rs:966` | none |
| `configure_patch` | `ota/lib.rs:263` | re-export |
| `current_locale` | `core/locale.rs:46` | re-export |
| `entrance_stagger` | `core/runtime.rs:4039` | components, Finance |
| `fluid_gap` | `core/runtime.rs:3413` | reference app, so `scion verify` lays it out |
| `fluid_padding` | `core/runtime.rs:3404` | reference app, so `scion verify` lays it out |
| `height_pct` | `core/runtime.rs:3305` | Scion Go |
| `load_snapshot` | `platform/storage.rs:142` | none |
| `save_snapshot` | `platform/storage.rs:133` | none |
| `on_compact_narrow` | `core/runtime.rs:3436` | reference app, so `scion verify` lays it out |
| `on_medium` | `core/runtime.rs:3449` | gallery |
| `on_expanded` | `core/runtime.rs:3454` | gallery |
| `on_portrait` | `core/runtime.rs:3464` | none |
| `responsive_rule` | `core/runtime.rs:3422` | none |
| `open_db` | `platform/storage.rs:178` | plugin queue |
| `register_font` | `core/runtime.rs:555` | none outside the hosts |
| `set_default_font` | `core/runtime.rs:573` | none |
| `register_platform_view` | `ios/embed.rs:60` | none; the `_with` form is covered by `native-input` |
| `register_serde` | `core/hot/codec.rs:75` | re-export |
| `repeat_times` | `ui/motion_compose.rs:406` | gallery |
| `return_key_type` | `core/runtime.rs:3734` | command palette |
| `set_control_value` | `core/node.rs:1083` | through `cx.slider` and `cx.switch` |
| `text_align` | `core/runtime.rs:3578` | Finance, Travel |
| `with_base_url` | `plugin/rest.rs:105` | generated plugins |

The APIs in 2.1 are left out. `with_native_view` and `metal_surface` are tested only with a mock `String` as the view (`crates/scion-core/tests/core_tests.rs:451-485`), which is why the Android gap passed.

### 2.4 Not checked

Numbers and device behaviour in the reference: frame rates, the 30 Hz shader cap, reload times, cache budgets, HTTP/3, foldables. Also the OTA, AI and plugin chapters beyond the existence of their names.

## 3. The shared test harness

### 3.1 What is there

| Path | In this checkout | In Git at `fe66e23` |
|---|---|---|
| `examples/scion-gallery/tests/common/mod.rs` | inode 88784584, 2 links | file, blob `1ed3d38c` |
| `examples/scion-travel/tests/common/mod.rs` | the same inode | a second file, same blob |
| `examples/scion-finance/tests/common` | symlink to `../../scion-gallery/tests/common` | symlink (mode 120000) |

The audit is right. Tested in throwaway clones:

- In a fresh clone the gallery and Travel files have different inodes. Appending a line to the gallery's leaves Travel's unchanged, and Finance follows the gallery.
- With `core.symlinks=false`, `examples/scion-finance/tests/common` becomes a 32-byte text file, so `mod common;` has nothing to load.
- Git breaks the hard link by itself: switching to a branch where the contents differ rewrote two linked files as separate ones. A merge or branch switch in this checkout can do that without a warning.

`rustfmt` was not run. It follows that formatting one file in a fresh clone leaves the other as it was. The two blobs were still identical at the time of writing. `crates/scion-net/tests/common` is unrelated.

### 3.2 Options

| Option | For | Against |
|---|---|---|
| **Dev-dependency crate** | One file by construction; no symlinks; compiled once, not in every test binary; no `#![allow(dead_code)]`; can have its own tests; the natural place for the shared auditor of `repo-quality.md` 1.7 | One more workspace member; `Cargo.lock`, `ARCHITECTURE.md` and `llms.txt` change |
| `#[path = "../../support/audit.rs"] mod common;` | Smallest change; no symlinks | The path is repeated in every test file; compiled into each; keeps `dead_code` allowed; a new app can still copy it |
| Symlink in Travel as well | One command; the repository has 96 symlinks already | Fails where Git does not create symlinks; one app silently owns the other apps' rules |

**Recommendation: the dev-dependency crate**, at `examples/app-audit`, package `scion-app-audit`, `publish = false`. Under `examples/` rather than `crates/`, `scion check` treats it as test code (`cli/check.rs:1184-1190`), so its two `.expect(..)` calls are allowed. If the harness must be fixed before that wave, use the symlink: it takes one commit and matches Finance.

### 3.3 Migration plan

Start only when nobody is editing tests in the three apps.

1. **Record the baseline.** `cmp` the gallery and Travel files; they must match. If not, merge them by hand first. Save the summary line of `scripts/run-tests.py -- -p scion-gallery -p scion-finance -p scion-travel`.
2. **Create the crate.** `examples/app-audit/Cargo.toml`: workspace version, edition and licence, `publish = false`, and dependencies `scion.workspace = true`, `scion-ui.workspace = true`, `scion-layout.workspace = true`. All three are needed: the harness uses `scion::scion_core::has_symbol`, `scion_ui::prelude` and `scion_layout::rich`.
3. **Move the file.** `git mv examples/scion-gallery/tests/common/mod.rs examples/app-audit/src/lib.rs`. Remove `#![allow(dead_code)]` and add `#![forbid(unsafe_code)]`. Change no rule in this commit.
4. **Remove the other two.** `git rm examples/scion-travel/tests/common/mod.rs examples/scion-finance/tests/common`. The second is the symlink itself: no trailing slash.
5. **Root `Cargo.toml`.** Add `"examples/app-audit"` to `members` and `scion-app-audit = { path = "examples/app-audit" }` to `[workspace.dependencies]`.
6. **The three apps' `Cargo.toml`.** Add `scion-app-audit.workspace = true` under `[dev-dependencies]`. Keep `scion-layout` and `scion-ui`: the tests use them directly.
7. **The test files.** Find them with `grep -rln '^mod common' examples/*/tests`. Now there are eleven:
   - gallery: `multi_viewport.rs`, `templates.rs`, `virtual_list.rs`
   - Finance: `persistence.rs`, `screens.rs`, `shell.rs`, `workflows.rs`
   - Travel: `persistence.rs`, `screens.rs`, `shell.rs`, `workflows.rs`

   In each, delete `mod common;` and any attribute on it, and change `use common::` to `use scion_app_audit::`. The gallery's `multi_viewport.rs` and both `persistence.rs` also use `common::` inline; change those too.
8. **Test the harness itself.** In `examples/app-audit/tests/`, one planted fault per rule: overflow, a 43 pt target, an unnamed control, low contrast, an unknown symbol. Each must be reported.
9. **Regenerate.** `cargo run -p scion-cli -- docs --write`, or SCION013 fails: both documents list every workspace member (`cli/project_docs.rs:106-149`). Commit `Cargo.lock` too.
10. **Update `docs/TESTING.md`.** Replace "The harness the example apps share" with one sentence that names the crate.

**Check in a fresh clone**, not in this checkout:

```sh
git clone --no-hardlinks <repo> /tmp/scion-fresh && cd /tmp/scion-fresh
git ls-files -s | grep 'examples/.*/tests/common'      # prints nothing
grep -rn 'mod common\|common::' examples/*/tests       # prints nothing
scripts/run-tests.py -- -p scion-app-audit -p scion-gallery -p scion-finance -p scion-travel
cargo clippy -p scion-app-audit -p scion-gallery -p scion-finance -p scion-travel --all-targets --no-deps -- -D warnings
cargo run -p scion-cli -- check --strict
```

- The three apps must run as many tests as in step 1, and pass.
- Clone again with `-c core.symlinks=false` and run the three apps' tests. They must pass there too. `scion-cli` is broken in that clone, because `crates/scion-cli/bundled/` is made of symlinks; that is a separate problem.

The plan has not been compiled.
