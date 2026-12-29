# FRAMEWORK-07.2 — premium UI system and the complex application challenge

Running record of 07.2, accepted from `9dae474`. Every number was produced by a command in this
repository; nothing is estimated. Production readiness stays **NO-GO** until physical-device and
distribution acceptance. The motion, navigation and performance record stays in
[`FRAMEWORK_07_MOTION_REPORT.md`](FRAMEWORK_07_MOTION_REPORT.md); this file is the UI system, the
reference application and what building it costs.

## P0 — premium component audit

Read on 2026-12-28 against `9dae474` with `scion api`, the generated API digest (`llms.txt`), the
capability matrix (`docs/FRAMEWORK_07_MATRIX.md`) and the component sources themselves. Nothing was
rebuilt for the audit; everything below names the file or the command it came from.

### What is already there

`scion-ui` exports **322 public items** across 31 modules (15,049 lines in `src/*.rs` plus 4,388 in
`kit/` and `blocks/`). Measured against the component list 07.2 asks for, the catalog is not the gap:

| 07.2 asks for | Status | Where it lives |
|---|---|---|
| Buttons with animated press feedback | implemented | `button`, `ButtonVariant`/`ButtonSize`, `Pressable`, `press_down`/`press_up`, `motion::PRESS_SCALE`, ripple and bloom feedback styles |
| Cards and expandable surfaces | implemented | `card`, `MediaCard`, `data_list_card`, `kit::accordion`, `expand`/`collapse` |
| Text fields and form validation | **partial at `9dae474`**, closed in `b7fa376` | `text_field`, `text_area`, `password_field`, `otp_pin_input`, `FormField` + `form_field` render an error signal — at the time of the audit **nothing validated, and nothing aggregated a form's validity**; `scion_ui::validate` (`Rule`, `Field`, `Form`) is the fix, and P1/P2 below records it |
| Search bars | implemented | `SearchBar`, `search_field`, `command_palette` with `filter_commands` |
| Segmented controls | implemented | `segmented_control`, animated thumb |
| Tabs and navigation bars | implemented | `tab_dock`, `kit::navigation_bar`, `app_bar`, `app_bar_with_back`, `large_title_bar`, `nav_rail`, `adaptive_nav` |
| Interactive bottom sheets | implemented | `BottomSheet` with normalized `detents`, drag between detents, velocity-projected dismissal, backdrop policy |
| Dialogs | implemented | `AlertDialog`, `Modal`, `action_sheet`, `popover`, `dropdown_menu` |
| Virtualized lists | implemented | `virtual_list`, `virtual_list_variable`, `sectioned_virtual_list` (sticky header), `virtual_grid`, `virtual_list_with_end_reached`, native `BindListTemplate`/`UpdateListItem` |
| Swipe actions | implemented | `swipe_action_row`, `SwipeAction`, `swipeable_conversation_row` |
| Sticky headers | implemented | `sticky-section-header` in `virtualize.rs:618`, `sticky_bar`, `parallax_scroll_header` |
| Carousels | implemented | `carousel`, `hero_carousel`, paged snapping on all three hosts |
| Skeleton loaders | implemented | `skeleton` (native `scion.shimmer` on iOS) |
| Toasts | implemented | `toast`, `toast_host`, `ToastQueue` with its own timer |
| Progress indicators | implemented | `progress_bar`, `progress_ring` (`MotionKind::Arc`), native spinner |
| Image and media presentation | implemented | `media_card`, `media_collage`, `media_lightbox`, `ImageLoader` + cache + `SetImagePlaceholder` |
| Charts and sparklines | implemented | `bar_chart`, `line_chart` (`MotionKind::VectorPath`), `donut_chart`, `blocks::dashboard::sparkline_*` |
| Date and calendar controls | implemented | `calendar_picker`, `date_picker_row`, `time_picker`, `booking_slot_picker` |

One component family in that list is genuinely incomplete, and it is the one the reference
application needs most: **form validation**. `form_field(cx, label, error: Signal<Option<String>>,
…)` draws whatever error a screen puts in a signal; deciding *what* the error is, when to check it,
and whether a form may be submitted is left entirely to application code. Every form in a 26-screen
application would hand-roll it. This was the first P1/P2 deliverable, and it is now done.

### Defects, and the two classes that were closed first

Both defects found by looking at a running app rather than at a test are already fixed and are in
the motion report's RSI table (`962fec2`, `d895c56`): symbol names that do not exist drew nothing
and nothing said so, and a live system appearance switch did not reach an app that never reads the
dark-mode signal.

**Every bundled icon and symbol is now validated** (07.2 P1 asks for this explicitly). Three checks,
all of which pass at this commit:

| Check | Method | Result |
|---|---|---|
| Symbol-shaped literals anywhere in the repository | scan every `.rs` file for `"word.word…"` literals and look each up in `SYMBOL_NAMES` | 754 symbols in the table; **0** absent symbols referenced (the only miss is `no.such.symbol`, the negative test) |
| Literals at icon call sites, including single words | scan arguments of `Icon::system`, `icon_button`, `.icon(…)`, `MediaTile::new`, … | **0** bad names (the 34 hits are shell command names and command ids, hand-checked) |
| Names that arrive through a variable or a table | the gallery's headless audit fails on any **mounted** `sf:` asset absent from the table | 24 gallery tests pass; restoring one bad name produces 281 violations |

### Platform-specific limitations (read from host source; `scion api platforms`)

`wired` means the host has the code, not that a device ran it.

| Capability | iOS | Android | Web |
|---|---|---|---|
| All 41 mutation opcodes | wired | wired | 10 ignored (list templates, routes, sheets, platform views, haptics, content size) |
| `DismissOverlay` | ignored — an iOS overlay is an ordinary view the core destroys | wired | wired |
| `EventKind::Pan` as a UI event | unsupported | unsupported | unsupported — pan reaches Rust through the **motion wire** (`motion_wire::MotionInput`), not the event queue |
| `EventKind::Refresh` (pull to refresh) | wired | **unsupported** | unsupported — `SetRefreshing` can show the spinner on Android, but nothing tells Rust the user pulled |
| `EventKind::{FocusChanged, Scroll, Submit, LongPress, Swipe, Navigation}` | wired | wired | unsupported |
| Glass and blur | yes | **no** | no |
| Shared-element transitions | yes | yes | **no** |
| All 20 native SDK modules | yes | yes | **none** |
| Typography on the wire | size, weight, colour, line height, tracking, alignment, line limit | same | same (corrected 18:50: tracking, alignment and `max_lines` all reach both native hosts; the earlier reading of this row was wrong) |
| Pinch gesture | **missing everywhere** | | |

### What this audit changes about the plan

The catalog is broad and mostly finished, so 07.2 is not a component-count problem. The work that
actually raises the framework's quality, in order:

1. **Form validation** — the one genuinely missing piece of the P2 list (below).
2. **Build the reference application** and let it name the gaps. A 26-screen application exercises
   combinations no gallery page does, and the brief asks for the friction to be recorded rather
   than papered over in application code.
3. **Device evidence and distributions**, which no amount of host work can substitute for.

## P1 and P2 — the design system, and the component family that was missing

P1 asks for a complete design system that styles well by default without preventing customisation;
P2 asks for premium interactive components built on the existing motion API and no new dependencies.
Everything in this table is a public API at this commit, and the "where" column is the file that
holds it.

| P1 asks for | Where | Note |
|---|---|---|
| Design tokens | `Theme` — 26 colour tokens and 5 container tints, 4 type sizes, 6 spacing steps, 2 radii, hairline width, minimum hit size | `scion-ui/src/theme.rs`; `Preset` resolves a whole palette per appearance, and every field is public, so an app can override one token or build a `Theme` of its own |
| Typography | `TextStyle` + the `Typography` trait: `title`, `headline`, `body`, `caption`, `weight`, `capped`, `tabular`, `letter_spacing`, `line_height`, and `max_lines` on the node | `scion-ui/src/typography.rs`; all of size, weight, colour, line height, tracking, alignment and line limit reach both native hosts (the wire row in P0) |
| Custom fonts | `TextStyle::font_family` and `MutationOp::RegisterFont` | registered with CoreText on iOS (`scion-ios/src/fonts.rs`) and `Typeface.createFromFile` on Android (`ScionText.java`), keyed by family and weight, and the same bytes are not loaded twice |
| Spacing, radii, elevation | `theme.xs`…`theme.xxl`, `radius_card`, `radius_pill`, `Elevation::{Card, Raised, Overlay}` | shadows come from the elevation, not from a per-call guess |
| Gradients, borders, blur | `Gradient` (`scion-core/src/surface.rs`), border width and colour on `SetBackground`, glass and blur | blur is iOS-only and the P0 platform table says so rather than faking it elsewhere |
| Light and dark | `Preset::resolve`, and **SCION009** — `scion check` fails on a raw hex colour in a UI module | the live-appearance defect (an app that never reads the dark-mode signal was not restyled) was found by looking at a device and fixed in `d895c56`; token-only colour is what makes a live switch work at all |
| Responsive | `SizeClass`, `auto_grid`, `ResponsiveGrid`, `MasterDetail`, `PageScaffold` | the Finance Lab's acceptance gate builds every screen at 320 / 375 / 430 / 768pt |
| Accessibility | `a11y_label`, `a11y_role`, `AnnounceScreen`, `Theme::min_hit` of 44pt | the app's gate fails on an unnamed control, a tap target under 44pt, or contrast under 4.5:1 against the composited backdrop |
| Dynamic type | `Viewport::font_scale`, `TextStyle::capped(scale)`, `max_lines` | shot on the emulator at the largest setting (2.5×) in `docs/evidence/framework-07/android-Home-dark-max-text.png` |

**The one gap was form validation**, exactly as the P0 audit predicted. `scion_ui::validate` closed
it: `Rule` (nine kinds), `Field` (a `Copy` handle holding the text, the rules and whether its message
is being shown) and `Form` (submit, and whether every field passes). Nothing else in the P2 list was
missing, so P2's work was to deepen what existed rather than add to the count — a progress ring that
reads its own value, a donut legend that does not clip, a calendar that marks the days something
falls due, a large title that shrinks as the page scrolls. Each is built on the existing motion API
(`MotionKind::Arc`, `MotionKind::VectorPath`, `PageScaffold::track_scroll`); **no dependency was
added to any crate** for any of it, and the application that uses all of them depends on two crates.

## P6 — the Scion Finance Lab

Twenty-six screens, built against the frozen `docs/FINANCE_LAB_SPEC.md`, in 100% Safe Rust
(`#![deny(unsafe_code)]`), over generated synthetic data kept in `scion::storage`.

| | |
|---|---|
| Screens in the specification | 26 |
| Screens built and reachable | 26 |
| Application source | 5,573 lines in `examples/scion-finance/src`, 448 lines of tests |
| Application tests | 33 (20 unit, 9 screen acceptance, 3 shell acceptance, 1 composed screen) |
| Release APK | 1,233,426 bytes |
| Incremental release build of the app crate | 14.3 s (`cargo build -p scion-finance --release` after touching `lib.rs`) |
| `scion check` | PASS, 633 Rust files, 0 diagnostics |

The headless acceptance gate builds every screen at 320 / 375 / 430 / 768pt in both appearances and
at font scale 1.5, and fails on horizontal overflow, a tap target under 44pt, an unnamed control, a
contrast ratio under 4.5:1 against the actual composited backdrop, or a system symbol that does not
exist. One documented exemption survives: a calendar day cell is 39pt wide on a 320pt phone, because
seven columns cannot each be 44pt in a 288pt content column. It is asserted to be exactly 42 cells on
one screen, so the exemption cannot quietly widen.

### Framework defects the application found

Each of these was found by running the application, not by a test, and each was fixed in the
framework rather than worked around in the app — which is what the brief asks for. The test that now
covers it is named, and each was checked to fail without the fix.

| # | Defect | Fix | Test |
|---|---|---|---|
| 1 | `large_title_bar` needed a scroll offset and no scaffold could supply one | `PageScaffold::track_scroll` | doctest on `track_scroll` |
| 2 | A calendar day cell lost its name to VoiceOver when blank | `set_a11y_hidden` on empty slots | gallery audit |
| 3 | A safe-area spacer was squeezed by its siblings, so a page started under the status bar | spacers take the live inset as their minimum and never shrink | `shell.rs::the_dock_sits_in_the_window…` |
| 4 | The routed stage could not shrink, so a tab dock under it was pushed off the window | stage keeps a zero minimum height | same |
| 5 | `ABOVE_BAR_TAG` claimed a bar below a container even when the dock was hidden, so a login screen lost its bottom inset | the claim is checked against the tree | `router_host::a_hidden_tab_dock_does_not_own_the_bottom_inset` |
| 6 | A gated launch built the tab root behind the gate and reused that stale subtree afterwards | a closed gate visits no tab | `router_host::a_closed_gate_builds_nothing_behind_it` |
| 7 | `large_title_bar` put its inline bar inside the scrolling body, so the bar scrolled away with the title | `PageScaffold::mount_with_large_title` pins one half and scrolls the other | doctest |
| 8 | A donut legend wrapped labels mid-word in the column beside the ring | one line each, ellipsised, share pinned beside it | gallery audit |
| 9 | Android chose system-bar icon colours from the *system* appearance, so a light app under a dark system had white icons on a white page | the host is told which appearance the app paints | device evidence (`android-Home-light.png`) |
| 10 | `progress_ring` inset its contents so far that "100%" broke in two on a 56pt ring | the inset is capped against the ring's size | device evidence (`android-goals-dark.png`) |
| 11 | `calendar_picker` could not mark a day | `calendar_picker_marked`, dot plus a spoken "marked" | device evidence (`android-calendar-dark.png`) |
| 12 | A `stat_tile` figure wrapped after its thousands digit at large text | figures are one line | device evidence (`android-Home-dark-max-text.png`) |
| 13 | `tab_dock` labels wrapped into their icons at font scale 2.5 | dock labels follow Dynamic Type to 1.3 and stay on one line | same |

Two application-level defects are worth recording because the *framework* let them happen quietly:
`letter_spacing` takes ems and the application passed points (its doc comment now says what a usable
range is), and a `Signal`-driven picker stored an ISO currency code where the formatter wanted a
symbol.

## P3 — native visual acceptance

Fifteen screenshots in [`evidence/framework-07/`](evidence/framework-07), taken from the running
APK on an Android 16 emulator (393×851pt, 2.75×, 49pt status bar, 48pt navigation bar) through the
device tooling — not rendered, not mocked:

| Evidence | Shows |
|---|---|
| `android-{Home,Spending,Insights,Budgets,You}-{light,dark}.png` | the five tab roots in both appearances |
| `android-transaction-dark.png` | a pushed detail screen, inset dividers, destructive action |
| `android-goals-dark.png` | progress rings, one reading each |
| `android-calendar-dark.png` | a month grid with the due days marked |
| `android-transaction-form-dark.png` | a form: text fields, a segmented control, a wrapping chip grid, pickers, a toggle |
| `android-Home-dark-max-text.png` | the dashboard at font scale 2.5, Android's maximum |

Verified from the evidence: safe areas on both edges, the dock above the navigation bar, light and
dark including a live appearance switch, system-bar icon
contrast in both, typography and spacing, 4.5:1 contrast (asserted headlessly on every screen), an
accessibility tree in which every control is named — swipe actions on a transaction row are exposed
as named actions — and text scaling to the platform maximum.

**Keyboard avoidance is not in this evidence.** The device tooling focuses a field without raising
the IME, so no screenshot here shows a raised keyboard. What is proven is one layer down: the
Android runner feeds `WindowInsetsCompat.Type.ime()` into `Viewport::keyboard_height`, and
`scion-layout` pads a `Screen` by `safe_insets.bottom.max(keyboard_height)` under
`KeyboardBehavior::PadBottom` — covered by `layout_tests::screen_injects_safe_area_and_ime_keyboard_pad_bottom`
and `hardening_tests::a_screen_above_a_bar_leaves_the_bottom_edge_and_the_keyboard_to_it`. The
end-to-end behaviour on a device is still unphotographed.

**Not yet evidenced**: iOS. The iOS host compiles, but this milestone has produced no screenshot from
a simulator or a device, and this machine is not to boot one. Physical-device behaviour (real
rasterisation, real scroll physics, real frame pacing) remains unevidenced on both platforms.

### Known limitations, stated rather than hidden

- At font scale 2.5 large figures truncate (`$2.…`) rather than shrinking to fit. Truncating beats
  wrapping a number in half, but a fluid figure that shrinks to its box would be better, and the
  framework has no such type role yet.
- Changing the appearance in settings rebuilds the tree and returns to the first tab, because every
  colour in a built tree was resolved for one appearance.
- An emulator renders through a software GPU. No performance claim in this file comes from it.

## P7 — the twenty-four-hour challenge, so far

The requirements were frozen first, in `docs/FINANCE_LAB_SPEC.md` at `a28e871` (2026-12-28T16:08:26
+08:00), before any screen was written. Elapsed at `f9673b0`: **3 h 17 min**, in bands the brief asks
to be kept apart. Lines are what each band added and removed, from `git diff --shortstat`.

| Band | Commits | Elapsed | `examples/scion-finance` | `crates/` + `templates/` |
|---|---|---|---|---|
| Framework work before the app (form validation) | `b7fa376` | 23 min | — | +496 −6 |
| The application itself, 26 screens | `566a113` | 69 min | +5,805 −1 | — |
| Framework fixes the application forced, with device verification | `1a9fe73`, `52aeed0`, `32ce887`, `e4789d7` | 66 min | +233 −42 | +382 −43 |
| The reports and the native evidence | `7abe193`, `cbf0552`, `de90787` | 10 min | — | — |
| Framework work after the app (the plan vocabulary of P8) | `f9673b0` | 30 min | +53 | +422 −11 |

**One hour fifty-nine of the three hours seventeen is framework work**, not application work: 23
minutes before the app, 66 on the thirteen repairs it forced — which is also the time the app was
being read on the device — and 30 on the plan vocabulary. The application itself, twenty-six screens
and 5,805 lines, took 69 minutes; the 233 lines added to it afterwards are the app-side half of the
repairs, and the ten minutes left are the reports.

Failed builds during the app work were compile errors against APIs that do not exist
(`on_scroll`, `ToastItem::error`, `AlertKind::LowBalance`), each resolved inside one edit; no build
failed for a reason that needed investigation.

The 24-hour target is **not claimed**: the agreed scope includes device acceptance on iOS and a
physical phone, which has not happened. What can be said at 3 h 17 min is that twenty-six screens
pass their functional and accessibility gate on one platform's emulator.

## P5 — developer convenience, measured on the application that was just built

Everything here is counted from `examples/scion-finance`, which is a real 26-screen application
rather than a sample.

| Measure | Value |
|---|---|
| Dependencies of the application crate | **two**: `scion` and `serde` |
| Platform crates, `cfg(target_os)` branches, `unsafe` blocks in the app | **zero** (the one `unsafe` match is `#![deny(unsafe_code)]` itself) |
| Lines that connect the app to a platform | **one**: `scion::android_entry!(build_app)` — no `main.rs`, no Gradle file, no Xcode project, no manifest, no `Info.plist` in the repository |
| Screen code | 2,900 lines for 26 screens — **112 lines per screen** |
| Domain code (data, store, formatting, routes) | 2,198 lines |
| Application-shared UI (handle, rows, tints) | 475 lines |
| Framework API named by the whole application | **68 of `scion-ui`'s 327 public items (21%)** |
| Incremental release build of the app crate | 14.3 s |
| Diagnostic codes with a stated fix | 29 (`SCION001`–`SCION025`), surfaced by `scion check`; the Finance Lab trips none |

Two findings worth stating rather than scoring:

- **Minimal configuration held.** The things that usually need configuration in a mobile app —
  safe areas, the keyboard, dark mode, Dynamic Type, the tab dock's own inset, list recycling —
  are defaults here. The application never computes an inset; the three places where it did go
  wrong were framework bugs, listed above, and all three were fixed in the framework.
- **Where naming cost time.** Five of the compile errors during the build were calls to APIs that
  do not exist but read as though they should: `NodeBuilder::on_scroll`, `ToastItem::error`,
  `ToastQueue::push`, `HapticStyle::Success`, `AlertKind::LowBalance`. Four were a wrong guess at a
  name that exists under a different one; the fifth (`on_scroll`) was a real gap and became
  `PageScaffold::track_scroll`. That is the cost of a broad catalog, and it is the strongest
  argument for the P8 work of exposing the catalog through `scion compose`, which is the section below.

## P8 — the premium components, reachable from a plan

The P5 finding above is that the cost of a broad catalog is recall: four of the five compile errors
in the Finance Lab build were a plausible name that does not exist. A plan removes recall, because
the generator writes the names and the schema enumerates the vocabulary. What was missing was the
one pattern the application needed most — a validated form. A plan could describe `form_field` with
an error worked out by hand, one field at a time; it could not describe a form that submits.

**What was added.** A `field` node in both plan versions, with `required`, `min_len`, `max_len`,
`email`, `number` and `same_as` rules, and a `passes` condition that is the form's submit. A field's
`name` is the name its text is read by anywhere else in the plan. Both versions render the same file:
`scion compose --example validated_form` and `--v2` are byte for byte identical, which the suite
checks (`every_example_renders_the_shape_of_its_first_version`).

**The generated screen is compiled, not just rendered.** `examples/scion-finance/tests/composed_form.rs`
holds the output verbatim and mounts it in the headless runtime; a second test pins the example to
that file, so the two cannot drift. This is the evidence that the vocabulary produces a screen that
builds and runs, rather than text that looks right.

**The saving is not in bytes.** Measured on this example:

| | bytes | lines |
|---|---|---|
| version 2 plan (`--json`) | 1,871 | 94 |
| version 1 plan (`--json`) | 1,893 | 94 |
| generated screen | 1,491 | 31 |

The plan is **larger than the file it writes**. Source-code reduction is not the argument, and this
report does not make it. What a plan buys is that the mistakes are caught before the compiler, with
the place and a fix. Nine plans were written with the mistakes a model makes at this task; each was
put through `scion compose --plan`:

| mistake | answer |
|---|---|
| `field` without `rules` | P709 `children[0]` — add `rules` |
| a rule whose `message` is missing | P709 — the field of the right type |
| an unknown rule (`min` instead of `min_len`) | P709, listing the six that exist |
| `same_as` naming a state | P316 — the name of another field, with the fields listed |
| a field named like an existing state | P313 — rename the field, or drop the state |
| a `test_id` used twice | P303 — keep the id on one node |
| `passes` in a `show_when` instead of a handler | P709 — put it in an `on_tap` |
| a field read as `{ "state": "email" }` | accepted; it reads the field's text, which is what it says |
| fields that no handler submits | accepted with a warning: their messages would never be shown |

Seven of the nine are refused before any compile, one is a spelling the generator accepts because it
is unambiguous, and the ninth is the only one a compiler could never catch — a form that validates
nothing — which is now a warning. The last of those is new in this work.

**The pointer follows the task.** `scion docs --task "a sign-up screen with an email and a password
that are checked …"` named `scion compose --example counter` before; it now names
`validated_form`, and the `form` recipe it brings is the one with `Field`, `Rule` and `Form` in
compiled source. Changing the pointer cost one function and a test that every name it can give is an
example that exists.

**The components answer to plain language already.** `scion docs --task` was asked for four of the
premium pieces the way a person would ask, at the default budget, and each came back named:

| asked | named |
|---|---|
| "a savings goal with a progress ring" | `progress_ring` |
| "a spending donut chart by category" | `donut_chart` |
| "a calendar that marks the days a bill is due" | `calendar_picker_marked` |
| "a screen with a large title that shrinks as it scrolls" | `mount_with_large_title`, `large_title_compact`, `large_title_display` |

So the catalog side of P8 was already in place; what was missing was the plan side, which is the
work above. The theme stays the caller's: a generated screen takes `theme: Theme`, so a preset is
chosen by the application, not written into the plan.

**The frozen benchmark is untouched.** `field` and `passes` came after the second-interpreter
measurement of 2026-12-27 and are not counted in it; the operation contract says so in
*What this does not show*, and the 81 driven plans and the AGENTIC-06 totals were not re-run. The
local-model benchmark's five generation tasks are still the five earlier examples;
`validated_form` is the sixth and is not one of them. The cost on the agent side is the tool list
every request carries: 12,307 bytes for 29 tools, 18 of them this example's name, against a budget
the suite holds between 12,000 and 12,400.

## P9 — gates after the plan vocabulary

| Gate | Result |
|---|---|
| `cargo clippy` workspace (host), `-D warnings` | clean |
| Cross-target clippy: `scion-ios` on `aarch64-apple-ios` (plain and with `hot-reload,ota`), `scion-android` on `aarch64-linux-android` (plain and with `ota`), core/layout/wasm-abi/web/`hello-lippie-wasm` on `wasm32-unknown-unknown` | 5 of 5 clean |
| `cargo check -p scion-finance --target aarch64-apple-ios` | clean (compile only; no Simulator on this host) |
| Library tests | 739 passed, 0 failed, 5 ignored |
| CLI tests | 565 passed, 0 failed, 2 ignored |
| Doc tests (`-p scion-framework --features full`) | 48 passed, 0 failed |
| Finance Lab | 33 passed, 0 failed |
| `scion check` | PASS, 633 files, 0 diagnostics |
| `scion docs --write` / committed-docs test | in sync |

Still open from the brief: iOS visual evidence, which this machine cannot produce, and the
physical-device and distribution acceptance that production readiness waits on. **NO-GO stands.**
