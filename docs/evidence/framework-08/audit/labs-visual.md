# Visual acceptance of the Finance Lab and the Travel Lab — FRAMEWORK-08.3 P7

What was **seen rendered**, what the **headless audit asserted**, and what **could not be checked at
all**, kept apart on purpose. The directive makes these two labs a gate on any further reference
application, so a soft yes here is more expensive than a hard no.

## 0. The evidence boundary, restated for this workstream

§2 of `docs/SCION_FRAMEWORK_08_3_ACCEPTANCE_REPORT.md` sets the milestone's boundary and this
document is held to it. Narrower still for P7:

| Tier | Available here | What it is worth |
|---|---|---|
| iOS simulator / device | **No.** No iOS device exists on this host and the owner's standing machine constraint forbids creating one | Nothing in this document is iOS visual acceptance |
| Android emulator | **Not to P7.** `scion_accept_api36` is held by P2 for the whole of its run | Nothing here is Android visual acceptance either |
| Headless layout audit (`scion verify`) | Yes — primary instrument | Geometry, contrast, labels, targets, truncation. No pixels |
| Web host (`scion web build`) | Yes — the only place these screens can be looked at | A browser DOM render, not a UIKit or Android one |
| Reading the mounters | Yes | What a host *will* do with a node |

Everything below labelled "web host" is a browser render. Everything labelled "headless" is a
computed layout tree with a mock text measurer. Neither is device evidence and neither is presented
as any.

**Both are also debug-build evidence.** The per-screen audit depends on `asked_to_open_on`, which is
`#[cfg(debug_assertions)]` in both labs and returns `None` in release — deliberately, because a
shipped ledger must not unlock past its passcode for an environment variable. Per-screen coverage
and release-configuration coverage are therefore mutually exclusive on this mechanism.

---

## 1. The first finding: `scion verify` was auditing one screen of twenty-six

P5 recorded that "`scion verify` was confirmed for Finance but not checked for Travel". Closing that
gap was the cheapest open item in the milestone, and doing so showed the Finance result was much
narrower than it reads.

`scion verify --dir examples/scion-travel` and `--dir examples/scion-finance` both exit 0 with
`passed: true`, 22 scenarios, 0 violations. But every scenario in each report carries a **constant
`node_count`** — Finance 77, Travel 81:

```
$ scion verify --dir examples/scion-travel   # → passed: true, 22 scenarios, 0 violations
$ python3 -c "...sorted({s['node_count'] for s in d['scenarios']})"
[81]                                          # one screen, 22 times
```

That is the launch screen — the introduction — and nothing else. The other 25 screens were never
laid out, so no detector, proven-firing or not, ever saw them. Both clean reports were true and
nearly empty.

### Why `--screen` did not fix it

`scion verify --screen <route>` resolves the route, puts it in `SCION_INITIAL_SCREEN`, and sets it
on the harness process (`verify.rs:2044-2046`). At `431a793` a repo-wide grep for that name found
**three mentions and no reader**: the constant in `verify.rs:737`, the forwarding in `dev.rs:189`,
and a doc comment. Nothing in the framework or in any application consumed it, while
`resolve_initial_screen` recorded the route in the report's `booted_screen` field regardless. The
flag moved a value from the command line to an environment variable on a process that ignored it,
and the report described the journey as if it had arrived.

Same defect class as the `verified = passed || not_run` hole recorded at line 736 of the acceptance
report, and of a piece with the worse instance the coordinator found at `verify.rs:743-747`
(`run_verify_hello_lippie_on_screen` auditing the bundled reference app and then asserting a deep
launch into a screen of the user's app that was never built, with a green test pinning it). The
framework side of that — `booted_screen` removed, `requested_screen` documented as the request and
not the outcome — is the coordinator's work, not P7's.

### What P7 changed, and why it is not flattering a result

Both labs now read the variable the framework was already forwarding:

- `examples/scion-finance/src/lib.rs` — `asked_to_open_on()`, `#[cfg(debug_assertions)]`
- `examples/scion-travel/src/lib.rs` — the same

Each trims the value, strips a leading `/`, resolves it through the `Route::from_route_id` both labs
already implement with round-trip tests, grants the access gate, and pushes the route. This is lab
code, added to make the instrument measure what it claims to measure — not to improve a number. It
is recorded here rather than buried because the distinction is the whole point of the milestone.

The release branch returns `None`. That is deliberate and is the reason §0 marks every per-screen
figure as debug-build evidence.

---

## 2. What the headless audit asserted

### 2.1 Coverage, before and after

| | Screens | Scenarios per screen | Font scales | Detectors |
|---|---|---|---|---|
| `scion verify --dir` at `431a793` | 1 of 26 | 22 | 1.0, 1.5, 2.0 | 11 |
| Each lab's own `tests/screens.rs` | 26–27 | 4 widths × light/dark | 1.0, some at 1.5 | 4 (overflow, 44pt targets + names, contrast, real symbols) |
| **This sweep** | **27** | **22** | **1.0, 1.5, 2.0** | **11** |

The labs' own suites were never the weak part — Travel's
`tests/persistence.rs::every_screen_opens_on_an_empty_document` walks all 27 routes in light and
dark over a **damaged** save file and asserts the "could not be read" alert reaches the screen. What
no instrument covered was the cross-product: every screen against the full device matrix, at
`font_scale` 2.0, at 320×568 and 1024×1366, through `scion verify`'s eleven detectors.

### 2.2 Which detectors stand behind a clean result

P6 established that five of the eleven had never been shown to fire, and
`crates/scion-cli/tests/p6_every_verify_check_fires.rs` now pairs each with a scene **and a near
miss**, so the test says the predicate looks at the right thing rather than merely that it fires.
The eleven, and what backs each here:

| Detector | Tier | Shown to fire from a built tree |
|---|---|---|
| `zero_area` | floor | yes — scene + near miss |
| `sibling_overlap` | floor | yes — scene + near miss |
| `interactive_overlap` | floor | yes — scene + near miss |
| `placeholder_copy` | reflex | yes — scene + near miss (and `todo` only as whole text) |
| `horizontal_overflow` | floor | yes |
| `text_truncation` | floor | yes |
| `low_contrast` | floor | yes |
| `touch_target_too_small` | reflex | yes |
| `duplicated_boilerplate` | reflex | yes |
| `missing_a11y_label` | floor | yes (kind passed through a variable) |
| `redundant_a11y_hint` | finish | yes (kind passed through a variable) |
| `release_links_interpreter` | floor | **not from a scene** — reads a built binary's symbols; covered by `ship_tests.rs` / `hot_release_audit.rs` |

The three a visual verdict leans on hardest — `zero_area` and the two overlap detectors — are all in
the proven column.

### 2.3 What the audit declines to judge, and why it matters most for these two labs

Every report in this sweep carries a `not_judged` entry:

> horizontal overflow inside sideways scrollers: *N* nodes over all scenarios were not checked for
> their width; look at them on a narrow screen

`verify.rs:707-712` excludes any node under a sideways scroller from the width check, because
content past the edge of a horizontal scroller is reachable by scrolling and is not a defect. That
is correct in general and unfortunate here: **both labs put their best content inside horizontal
rails and carousels** — Travel's discovery rails, highlight carousels and the paged introduction;
Finance's accounts strip, upcoming strip and month switcher. On the launch screen alone the counts
were 528 nodes (Travel) and 330 (Finance). The detector most relevant to these two applications is
the one that does not run, and the report says so rather than reporting nothing. Credit where due:
declaring the blind spot is what lets this paragraph exist.

### 2.4 Results

Travel 25 of 27 routes pass, Finance 19 of 26, each route over all 22 scenarios. The tables are in
§5.1 and §5.2, the per-route JSON in `labs-verify/`, and the reason most of the failing count is not
a defect in §5.3.

---

## 3. The design constraint: "use native materials selectively"

> "Use native materials selectively. Do not apply glass indiscriminately to content cards."

**Neither lab puts glass on a content card.** Checked three ways:

1. No call to `NativeChrome::glass`, `glass_blur`, `GlassBlur` or `GLASS_DOCK_TAG` exists anywhere
   under `examples/scion-finance` or `examples/scion-travel`. The only `.glass()` in the whole
   `examples/` tree is `scion-gallery/src/lib.rs:874`.
2. The card both labs use is `scion_ui::components::card`, which is
   `.elevated(theme, Elevation::Card)` → `background(theme.surface_elevated)`. Every
   `surface_elevated` in every preset and in `Theme::light`/`dark` ends in `FF`: fully opaque, no
   exceptions.
3. Each lab's media surfaces are opaque **on purpose**, with the reasoning written down.
   `screens/mod.rs:90` on Travel's round control over photography: *"Opaque on purpose. A
   translucent chrome button over a photograph is only legible where the photograph happens to be
   dark, and the headless contrast audit cannot prove a photograph."* `ui.rs:106` on the hero
   caption band: *"The caption band is opaque, and the strip above it fades into it, so the image
   appears to dissolve into the words rather than having a box dropped on top."*

So the prohibition is satisfied, and not by accident.

**The other half of the instruction is barely exercised.** Each lab has exactly one native material
surface: the tab dock, which `scion_ui::components::tab_dock` tags `GLASS_DOCK_TAG` at
`components.rs:843`. That is chrome over content and is precisely where glass belongs. But both labs
take the default `TabBarStyle::Docked`, which places the dock *under* the screens rather than over
them, so on iOS a `UIVisualEffectView` blurs a backdrop that nothing is behind.
`TabBarStyle::Floating` — the style whose own doc says the screens "show through its glass" — is
used by neither. "Use native materials selectively" is currently satisfied by using one, in the one
configuration where its material does not show.

This is a judgement, not a defect, and the fix is one call per lab rather than a framework change.
It belongs to 08.4's Liquid Glass work; P7 did not make it, because changing a tab bar's style
changes `dock_clearance` and every screen's bottom inset, and that is not a change to land on a
visual verdict taken from a browser.

### No standard widget is rasterized

Checked, because the guardrail is absolute. Neither lab draws a widget into a bitmap. The only
`cx.image` calls are genuine pictures: Travel's generated plates and gallery pages
(`ui.rs:96`, `places.rs:407`) and the category symbol in Finance's recycled transaction cell
(`ui.rs:204`), which is a system symbol asset. Finance's charts are the framework's `donut_chart`,
`bar_chart` and `line_chart`, and the donut is **real views** — one `cx.view` per segment carrying
`MotionKind::Arc`, rotated into place (`charts.rs:406-456`) — not a canvas. No crate in the
workspace depends on `wgpu`, and `MetalSurface` appears in neither lab.

---

## 4. The things a layout audit cannot judge

### 4.1 Do the two look like one framework without looking like one app

Yes, and the mechanism is visible in the code rather than asserted.

Both resolve every piece of text through the same six semantic roles —
`TextStyle::{display, headline, title, body, label, caption}` — and `TextStyle::new`
(`typography.rs:87-118`) derives the whole ladder from two theme numbers:
`display = round(title × 1.3)`, `title-role = round((title + body) / 2)`, with line height and
letter spacing attached to the role. So the *system* is identical and the *scale* differs by intent:

| | `theme.title` | `theme.body` | display | title-role | caption | `radius_card` |
|---|---|---|---|---|---|---|
| Finance — `Preset::Fintech` | 24 | 15 | 31 | 20 | 11 | 14 |
| Travel — `Preset::Warm` | 26 | 16 | 34 | 21 | 11 | 20 |

Identical ratios, ~8% apart in absolute size, with Fintech's own preset doc calling for a "dense
type scale". That is the right kind of difference: a reader would not mistake one for the other, and
a developer would not mistake them for two frameworks.

They diverge further where it counts. Travel sets its hero and editorial titles in
`family("serif")` (`ui.rs:164`, `:201`, `:289`, `discover.rs:166`) — and this is real on every host,
not a browser nicety: iOS maps it to `UIFontDescriptorSystemDesignSerif` (`fonts.rs:82`) and Android
to its `serif` typeface (`ScionText.java:214`). Finance uses the system face throughout with
`.tabular()` on every figure. An editorial serif against tabular sans is a genuine voice difference,
chosen once and applied consistently.

### 4.2 Visual hierarchy

Present, and built from data rather than from decoration. Travel's city screen
(`places.rs:121-200`) opens on a 360pt collapsing hero, then prose, then a three-cell facts strip,
then an interest row, then a highlights carousel whose stage height is computed as
`rail × 2/3 + 108 × font_scale` — with a comment recording *why* that number and not a larger one:
*"A stage taller than that is a band of nothing between the cards and the dots, which is what the
emulator showed."* Finance's dashboard (`dashboard.rs:16-67`) is greeting → net-worth hero at
`Elevation::Raised` → month ring → accounts strip → budgets glance → upcoming → recent activity:
one hero, then decreasing weight. Both use `section_heading` in small shouted caps with an optional
action on the right, consistently.

### 4.3 Does anything read as a generic template

No. The copy is written, not placed. Travel's introduction: *"Pick a feeling, not a pin"*, *"A trip
you can actually walk"*, *"Saved places, lists and journeys are written here. No account, no server,
nothing to leak."* Finance's: *"A budget knows how far into the month it is, so you see trouble
before the month ends."* Empty states say what to do about them — *"Set a limit on a category and
this screen keeps score."*, *"A journey is a name, some dates and the places you want in between."*
Travel's settings explains its own construction: *"Light and dark are both drawn from the same
tokens; the whole screen is built for whichever is on."* `placeholder_copy` is a proven-firing
detector and found nothing, which here is corroboration rather than the whole case.

Two shared-scaffold notes, neither a defect: both labs' `screens/mod.rs` define `screen`, `pushed`
and `root` with the same shape and the same `dock_clearance(96.0)`, and both shout section headings
at the call site while Travel *also* has an `eyebrow` helper that uppercases internally — two ways
to the same small caps inside one lab.

### 4.4 Empty, loading and error states — for 08.4

Asked for by the coordinator, since P7 is the only workstream to walk all 27 routes of each lab.

**Error states exist and are exercised.** `super::missing(cx, app, "city")` covers every
parameterised Travel route whose id resolves to nothing; Finance uses an inline `nothing_here`
("Gone", "This budget was deleted."). A damaged save surfaces as a synthetic alert on the
notifications screen plus a toast, and Travel's `every_screen_opens_on_an_empty_document` asserts it
reaches the screen. Finance's lock has real refusal states (`Refusal::Wrong`,
`Refusal::Unreadable`), and its three forms have per-field validation.

**Routes with no empty, loading or error state at all:**

| Lab | Route | Data-dependent? |
|---|---|---|
| Travel | `welcome`, `taste`, `filters`, `settings` | no — fixed content or controls only |
| Travel | `compare` | **yes** — needs two cities; falls back to `unwrap_or(1)` silently if the atlas has fewer |
| Finance | `welcome`, `profile-setup`, `security-setup`, `filters` | no — fixed content or controls only |
| Finance | `cash-flow` | **yes** — six months of zeroes draws three `0` tiles and a flat chart with nothing saying the ledger is empty |

So two real gaps, one per lab: `compare` and `cash-flow`.

**Neither lab has a loading state anywhere**, because neither has asynchronous data — both are
offline by specification. The nearest thing is the image placeholder fill behind a decoding plate.
08.4 asking for loading states to be verifiable will need either an artificial delay or an
acknowledgement that these two applications have nothing to load.

### 4.5 Icon names and Finance's category colours in the domain crates

P5 left this layering smell deliberately and asked whether it shows up as a visual inconsistency.

**It does not, and I would leave it.** `Category::symbol()` and `Category::color()` live in
`finance-domain`, which depends only on `serde`. The colours are used exactly twice —
`ui.rs::category_badge` tints a disc with `theme.tint_on_surface(category.color(), 0x24)` and
`chip_tint` falls back to `theme.ink` whenever the raw colour fails 4.5:1 against its own tint, with
the reason written down: *"Using the raw category colour on a tint of itself fails WCAG at 2.9:1,
which the headless audit catches."* So the domain supplies a hue and the theme decides whether it is
ever ink. Nothing in the domain names a theme token, and no screen renders a domain colour directly
on a domain background. The audit's `low_contrast` detector is proven to fire and reported nothing across
the sweep.

The symbols are likewise names of system symbols, resolved by the host, and each lab's own test
suite checks that every symbol it names exists — an unknown one "draws nothing and merely looks
empty". Moving either would buy a cleaner dependency diagram and cost a hue that currently round-trips
through a contrast gate. Not worth it on visual grounds.

---

## 5. The sweep

§5.1 to §5.8 are the state **before** the fixes, kept as measured. §5.9 is the re-audit after them.

Fifty-three routes — Travel's 27 and Finance's 26 — each audited over the full 22 scenarios (nine
viewports from 320×568 to 1024×1366, light and dark, font scales 1.0 / 1.5 / 2.0). The reports are
in `labs-verify/travel/` and `labs-verify/finance/`, one JSON per route, named for the route.

Until this sweep, both labs "passed `scion verify`" — on their introduction screen, one of
twenty-six. Nine screens that nobody had ever laid out fail today. That is not the labs getting
worse between yesterday and today; it is the instrument finally looking at them. Every single
failure is on a **non-entry** screen, which is exactly what you would predict if the entry screen
were the only thing that had ever been measured.

### 5.1 Results

| Lab | Routes | Pass | Fail |
|---|---|---|---|
| Travel | 27 | 25 | `journey-form`, `journey-form/1` |
| Finance | 26 | 19 | `lock`, `security-setup`, `dashboard`, `transactions`, `analytics`, `goal/1`, `calendar` |

### 5.2 Every failure, by where it comes from

| Route | Total | Breakdown | Whose code |
|---|---|---|---|
| Travel `journey-form`, `journey-form/1` | 376 each | 242 `zero_area`, 134 `touch_target_too_small` | `scion-ui::calendar_picker_marked` |
| Finance `calendar` | 376 | 242 `zero_area`, 134 `touch_target_too_small` | `scion-ui::calendar_picker_marked` |
| Finance `lock`, `security-setup` | 88 each | 88 `zero_area` | `scion-ui::otp_pin_input` |
| Finance `transactions` | 370 | 370 `missing_a11y_label` | **the lab** |
| Finance `dashboard` | 66 | 44 `missing_a11y_label`, 12 `text_truncation`, 3 `touch_target_too_small`, 3 `horizontal_overflow`, 4 `zero_area` | **the lab** |
| Finance `analytics` | 8 | 8 `zero_area` | not yet pinned |
| Finance `goal/1` | 3 | 3 `horizontal_overflow` | not yet pinned |

1,751 findings in total, over both labs and all 53 routes, in five of the eleven detector kinds:

| Kind | Count | Of which a real defect |
|---|---|---|
| `zero_area` | 914 | 12 — the rest is §5.3 |
| `missing_a11y_label` | 414 | 414 — all Finance's; fix written, re-audit pending |
| `touch_target_too_small` | 405 | 405 — 402 `scion-ui`, 3 Finance |
| `text_truncation` | 12 | 12 — Finance's badge |
| `horizontal_overflow` | 6 | 6 — Finance, 3 of them not yet pinned |

The other six detectors — `sibling_overlap`, `interactive_overlap`, `placeholder_copy`,
`low_contrast`, `duplicated_boilerplate`, `redundant_a11y_hint` — reported nothing on any route of
either lab. §2.2 establishes which of them can fire at all, because a detector that reports nothing
and a detector that cannot run look identical from the outside.

**Travel's own code produced no finding on any of its 27 screens.** Both of its failures are the
shared calendar component, and they are identical to Finance's `calendar` failure down to the count —
376, in the same 242/134 split — which is what you would expect from one component and not from two
screens that happen to be wrong.

### 5.3 902 of the 1,751 findings are a component at rest, not a defect

The arithmetic settles it rather than an opinion about it:

- `lock` and `security-setup`: 4 empty passcode slots × 22 scenarios = **88**, exactly the count.
  `otp_pin_input` builds each slot as `cx.reactive_text(move || code().get(i)...unwrap_or_default())`
  (`controls.rs:308`). With no digits typed, four `Text` nodes measure 0×0.
- `calendar`, `journey-form`, `journey-form/1`: 11 blank leading slots in December 2026 × 22 =
  **242**, exactly the count. `calendar_picker_marked` renders a blank day cell as
  `cell_date().map_or_else(String::new, ...)`.

That is 88 + 88 + 242 + 242 + 242 = **902** `zero_area` findings, every one an empty-string `Text`
in a component's normal resting state. A four-digit passcode field that nobody has typed into is not
a defect; neither is the first week of a month that starts on a Tuesday. The detector's predicate
(`verify.rs:1110-1130`) flags any text-bearing leaf measuring zero, and does not exempt a leaf whose
text is deliberately empty. **This is a framework-side false positive and it is the single largest
contributor to the failing count in this milestone.** Fixing it belongs in `verify.rs`, which this
workstream does not own; the fix is to exempt a `Text` leaf whose content is the empty string, since
a node that is empty on purpose is reporting its state correctly.

The 134 `touch_target_too_small` findings per calendar screen are a different matter and are real:
`calendar_picker_marked` lays day cells out in seven columns with `.flex_grow(1.0)` and
`.min_width(Dimension::Px(0.0))`, so at 320pt each cell is about 41pt wide against a 44pt minimum.
That is a genuine framework-component defect, it is not the labs', and it reproduces on any screen
that embeds the component.

### 5.4 What the web host showed that the headless audit could not

The web host is the only place these screens can be looked at. It is not iOS acceptance and not
Android acceptance, and nothing below should be read as either.

**Seen rendered (web host, tier 2):** Travel — `welcome`, `discover`, `city/1` light and dark at
375×812, `journeys` light at 375×812, and `discover` light at 834×1194. Finance — `welcome`,
`profile-setup`, `security-setup` dark at 375×812, plus `security-setup` in light. Nine images, in
`labs-web-host/`, each named
`web-host-<lab>-<route>-<size>-<theme>.png`. Every one is a browser render. None of them is iOS
acceptance and none is Android acceptance.

**Travel reflows at tablet width rather than stretching.** At 834×1194 the Collections grid goes
from one column to three — `auto_grid` doing what §4 says it does — the discovery cards grow from
278pt to 340pt, and the tab dock centres itself at 520pt instead of spanning the full width. That is
a tablet layout, not an enlarged phone. One inconsistency: on the same screen the "Somewhere new"
rail grows its cards to 340pt while the "Near you" rail keeps them at 240pt, so two rails one
scroll apart are visibly different sizes. Cosmetic, Travel's own code, not worth blocking on, and
worth tidying when someone is next in that file.

**Could not be reached on the web host at all:** Finance's remaining 23 routes, including every
screen the gate actually cares about — `dashboard`, `transactions`, `analytics`, `budgets`, `goals`.
Finance cannot get past its own onboarding in a browser, for the reason in §5.6. Travel's remaining
24 routes were simply not walked for budget, not blocked.

Four things the sweep could not have told me:

1. **Travel's parallax collapse is real, not merely present.** Scrolling the city scroller to 420
   took the compact title bar from `opacity: 0` to `opacity: 1`, measured on the live tree. This is
   the one motion claim in this report verified by watching it happen rather than by reading that it
   exists.
2. **Finance's passcode row is a solid white rectangle in dark mode.** Framework, not lab — §5.5.
3. **Finance's Back control does nothing on either onboarding screen** — §5.6.
4. **Finance's storage failure is handled well.** When the save fails, the lab shows
   "This phone could not keep the passcode" and refuses to advance, instead of pretending. That is
   the correct behaviour and it is worth saying so in a document that is otherwise a list of faults.

### 5.5 Framework findings from the web-host pass (reported, not patched)

None of these is in the labs' code, and this workstream changed none of them.

1. **The web host's theme toggle is a no-op for both labs.** It relabels itself "Theme: Dark",
   calls `scion_on_viewport` with the new flag, and nothing restyles. Neither lab watches
   `cx.dark_mode()`, and the wasm guest is the only one of the three hosts that does not compensate:
   iOS issues `request_rebuild()` for a non-watching app at `scion-ios/src/app.rs:604-609`, Android
   at `scion-android/src/jni_bridge.rs:670-671`, while `Guest::on_viewport`
   (`scion-wasm-abi/src/guest.rs:146-154`) sets the viewport and flushes — even though
   `flush_encoded` already honours a rebuild request at `:311`.
   **Consequence for evidence: a dark screenshot taken by clicking that toggle is a light screenshot
   with a dark label on it.** Every dark render in this report was produced by setting the browser's
   `prefers-color-scheme` and reloading, which is the only method that works.
2. **`Theme::watch` / `Preset::watch` / `cx.dark_mode()` are dead across all twelve examples.** Zero
   callers in `examples/`; the only caller of `cx.dark_mode()` in the workspace is `Theme::watch`
   itself (`scion-ui/src/theme.rs:215`), and the only mentions of `Theme::watch` outside its own
   definition are a doc comment and one test. Both labs' comments state the consequence plainly —
   "the whole tree is built for one appearance", "the appearance applies from the next launch".
3. **An unstyled `TextInput` paints the browser's default white box.** Finance's passcode row renders
   as one opaque rectangle covering its four slots. The capture input carries the inline style the
   component asked for — `color: rgba(0, 0, 0, 0)`, so the typed digits show through the slots — but
   no background, so the UA default `background-color: white; border: 2px inset` applies. `UITextField`
   is clear by default, which is why `otp_pin_input` never sets one. The web mounter has to neutralise
   the UA background and border. Affects every `otp_pin_input` on the web host.
   **In both themes, not just dark.** The computed value is `rgb(255, 255, 255)` with a
   `2px inset` border either way. Against the dark card it is a glaring white block; against the
   light card it merely looks like a single bordered text field, which is the wrong control drawn
   convincingly — the worse of the two failures, because nobody screenshotting the light theme would
   think to question it. Both renders are in `labs-web-host/`.
4. **`SaveFile` has no wasm backend.** `scion-platform/src/storage/save_file.rs` is `std::fs`
   throughout with no `target_family` branch, so on `wasm32-unknown-unknown` every write fails and
   every launch is a first launch. Demonstrated: a name typed into Finance's profile form does not
   survive a reload. This is a web-host limitation rather than a lab defect — the labs ship to iOS
   and Android — but it is why Finance's onboarding cannot complete in a browser, and it makes the
   labs' own copy ("The ledger is written to this device only") false on that one host.

### 5.6 Finance: the Back control does nothing on either onboarding screen

Observed on the web host, and narrowed as far as a browser allows:

- On `security-setup`, tapping Back leaves the node count at 163 and the screen unchanged.
- On `profile-setup`, one push deep, tapping Back leaves it at 130 and the screen unchanged.
- The same gesture in Travel works: `city/1` → Back took the tree from 444 nodes to 307.

So `router.pop()` is functional on this host, and the dead control is specific to Finance. The
likely mechanism is Finance's `router.gate(access_granted, fallback)`: with access not yet granted,
the onboarding pushes appear not to accumulate a back stack, so there is nothing to pop. **I have
not confirmed that mechanism** — the test that would settle whether the fault is the lab's use of
the gate or the router's implementation of it is a headless one, and is listed in §6.3.

What is confirmed, and is enough for a verdict, is the symptom: Finance presents a Back control on
both onboarding screens that is labelled, hit-target sized, reachable, and inert. **No detector in
`scion verify` can see this.** The audit checks geometry, contrast and labels; it has no notion of
whether a handler does anything. A control that looks perfect and does nothing passes every one of
the eleven detectors, on all 22 scenarios, which is the defect class this milestone is named for.

### 5.7 Lab-side defects to fix

Confirmed as the labs' own code, all in Finance. **Fixes for 1–4 and 8 are written and are in the
diff; none had been re-audited when this was written. Items 5, 6 and 7 are not fixed.** The re-audit
has since run and its results are in §5.9. The machine was handed to another workstream for an exclusive
window partway through this workstream, and re-running `scion verify` needs it. Until
that run, every fix below was a claim about code and not a measured result; read this table with
§5.9 beside it.

| # | Route | Finding | Count |
|---|---|---|---|
| 1 | `transactions` | `transaction_cell` sets `A11yRole::Button` and `on_tap` but no `.a11y_label` | 370 |
| 2 | `dashboard` | two `stat_tile` calls unlabelled | 44 |
| 3 | `dashboard` | unread badge truncates at font scale 1.5 and 2.0 (`.height(Px(18.0))` with a fixed 10pt caption) | 12 |
| 4 | `dashboard` | "Accounts" text link below the 44pt minimum, and overflowing | 3 + 3 |
| 5 | `goal/1` | horizontal overflow, source not yet pinned | 3 |
| 6 | `analytics` | `zero_area`, source not yet pinned | 8 |
| 7 | both onboarding screens | the dead Back control (§5.6) | not detectable |
| 8 | `dashboard`, `transactions`, `accounts` ×2, `budgets`, `goals` | `.capped(N)` called with a point size where a Dynamic Type multiplier belongs | 6 sites |

Items 5 and 6 need the node-naming diagnostic to run; it was killed rather than left queued inside
another workstream's exclusive machine window, and is the first thing to re-run when that window closes.

### 5.8 One misread argument, six times, in one lab

`TextStyle::capped(cap)` sets `max_scale`, and `TextTraits::effective_font_scale` applies it as
`font_scale.min(cap)` (`scion-layout/src/traits.rs:205-211`) — a cap on the **Dynamic Type
multiplier**, not on a point size. `scion-ui` uses it correctly: `capped(1.2)` in `controls.rs:195`,
`capped(1.3)` in `components.rs:803`.

The Finance Lab called it with a point size at six sites — `capped(44.0)`, `capped(40.0)` twice,
`capped(38.0)` twice, `capped(36.0)` — on its largest figures: the dashboard net worth, the
transactions total and its detail amount, the accounts total and each account balance, the budget
projection and the goals monthly. A cap of 44 is never reached by a multiplier that tops out at 2.0,
so every one of those calls was inert in the direction intended. Worse, each **overwrote** the cap
the display role already carried (`DISPLAY_SCALE_CAP = 1.35`), so the exact figures the author was
trying to hold still were the only text in the lab scaling the full 2.0×.

The fix is to delete the six calls and let the role's own cap stand, which is what the author meant.

**The Travel Lab calls `capped` nowhere.** That is consistent with the headline result: the lab with
six misread calls to a Dynamic Type API is the lab with Dynamic Type findings, and the lab with none
has no finding in its own code on any screen. The API is easy to misread — it takes a bare `f32`
whose two plausible meanings differ by a factor of thirty, and `capped(44.0)` is accepted in silence.
A debug assertion that `cap <= 4.0`, or a named type, would have caught all six at the first run.

### 5.9 Re-audit after the fixes

Every route of both labs was audited again on 2026-12-29 with the fixes of §5.7 in the tree: the same
53 routes, the same 22 scenarios, the same detectors. The reports are in `labs-verify/after/finance/`
and `labs-verify/after/travel/`. Finance ran at 10:57–10:58; Travel's `welcome` ran at 10:58 and its
other 26 routes at 14:51–14:52. No commit in between touched `crates/` or `examples/`.

**The tier has not moved.** This is headless evidence from a debug build: a computed layout tree with
a mock text measurer, reached through the debug-only `SCION_INITIAL_SCREEN` readers P7 added to the
labs (§6.4). It is not iOS, Android, browser or release-build evidence.

"Unexplained" is the raw count less the empty-string `zero_area` findings of §5.3. The detector was
not changed, so those findings still count in the raw total and still fail their routes.

| Lab | Pass before | Pass after | Raw before | Raw after | Unexplained before | Unexplained after |
|---|---|---|---|---|---|---|
| Travel | 25 of 27 | **25 of 27** | 752 | 752 | 268 | 268 |
| Finance | 19 of 26 | **20 of 26** | 999 | 567 | 581 | 149 |
| Both | 44 of 53 | **45 of 53** | 1,751 | 1,319 | 849 | 417 |

| Route | Before | After | Raw | Unexplained | What is left |
|---|---|---|---|---|---|
| Finance `transactions` | fail | **pass** | 370 → 0 | 370 → 0 | nothing |
| Finance `dashboard` | fail | fail | 66 → 4 | 66 → 4 | 1 `horizontal_overflow`, 3 `zero_area` |
| Finance `goal/1` | fail | fail | 3 → 3 | 3 → 3 | 3 `horizontal_overflow` |
| Finance `analytics` | fail | fail | 8 → 8 | 8 → 8 | 8 `zero_area`, all on text with words in it |
| Finance `calendar` | fail | fail | 376 → 376 | 134 → 134 | 134 `touch_target_too_small`; 242 explained |
| Finance `lock` | fail | fail | 88 → 88 | 0 → 0 | 88 explained |
| Finance `security-setup` | fail | fail | 88 → 88 | 0 → 0 | 88 explained |
| Travel `journey-form` | fail | fail | 376 → 376 | 134 → 134 | 134 `touch_target_too_small`; 242 explained |
| Travel `journey-form/1` | fail | fail | 376 → 376 | 134 → 134 | 134 `touch_target_too_small`; 242 explained |

The other 44 routes passed before and pass now, 0 → 0:

- **Finance (19):** `welcome`, `profile-setup`, `pin`, `alerts`, `search`, `accounts`, `account/1`,
  `account-form`, `filters`, `transaction/1`, `transaction-form`, `category/Groceries`, `cash-flow`,
  `budgets`, `budget/1`, `budget-form`, `goals`, `recurring`, `profile`.
- **Travel (25):** `welcome`, `taste`, `discover`, `search`, `filters`, `collection/1`, `compare`,
  `country/1`, `city/1`, `attraction/1`, `gallery/1`, `map/1`, `saved`, `lists`, `list/1`, `journeys`,
  `journey/1`, `journey/1/day/0`, `journey/1/day/0/add`, `journey/1/packing`, `journey/1/budget`,
  `documents`, `alerts`, `settings`, `traveller`.

By kind, over both labs:

| Kind | Before | After |
|---|---|---|
| `zero_area` | 914 | 913 — the same 902 explained, 11 real |
| `missing_a11y_label` | 414 | **0** |
| `touch_target_too_small` | 405 | 402 — all `scion-ui`'s calendar |
| `text_truncation` | 12 | **0** |
| `horizontal_overflow` | 6 | 4 |

**What the fixes did.** All 432 findings that went are Finance's: 414 missing labels, 12 truncations,
3 touch targets, 2 overflows and 1 zero-area. Items 1, 2 and 3 of §5.7 are closed by measurement.
Item 4 is closed for the "Accounts" link, but the pill beside it still overflows. Item 8 (`capped`)
has no detector of its own; what is measured is that none of its screens gained a finding.
No route got worse. Travel's numbers are unchanged because its two lab edits fix no audit finding.

**The nodes that still fail, pinned.** The diagnostic lays the same screen out at 320×568 and names
each offender, which settles items 5 and 6 of §5.7:

| Route | Scenario | Node | Source |
|---|---|---|---|
| `dashboard` | 320×568 @ 2.0× | `Text("+$2,237.24 this month")`, x 32 to 339 on a 320pt screen | the lab: the `status_pill` in `net_worth_card`, `dashboard.rs:103` |
| `dashboard` | 320×568 @ 2.0× | `Text("Entertainment")` 0×487.5, `Text("Transport")` 0×337.5, `Text("Dining")` 0×225 | the lab: the category name in `budgets_glance`, `dashboard.rs:260`, squeezed to nothing by the "x of y" figure beside it |
| `goal/1` | 320×568 @ 2.0× | `Text("Emergency fund")`, x −2.5 to 344.5, with its row (−24.5 to 344.5) and icon (−24.5 to −6.5) | the lab: the symbol-and-name row in `goal_detail`, `goals.rs:128`, which has no width bound |
| `analytics` | 320×568 @ 2.0× (6), @ 1.5× (2) | legend names at zero width: "Housing" and "Transport" at both, plus "Entertainment", "Groceries", "Dining", "Everything else" at 2.0× | `scion-ui`: the `donut_chart` legend, `charts.rs:490`, starved by the 180pt ring the lab asks for at `analytics.rs:63` |

These eleven zero-area texts have words in them, so they are **not** the false positive of §5.3:
a person on a small phone with large type does not see which budget or category a figure belongs to.
Every finding in this table is on the narrowest viewport at enlarged type. The three routes are clean
in every other scenario.

The diagnostic's log also lists account cards running off the right edge under `dashboard`, for
example `Text x=896.5 w=39.5 say="•••• —"`. Those are inside the sideways accounts strip, which
`scion verify` exempts on purpose (§2.3); they are not among the four findings. `transactions` has no
offender listed.

**A correction to §5.3 on the 134.** The reports give the split. At 320pt all 42 calendar cells are
39.0pt wide, not about 41pt, in 3 scenarios: 126 findings. The other 8 are two narrower targets in
each of 4 scenarios at enlarged type, 29.0 to 42.7pt wide. By elimination those are the
previous/next month buttons, which carry a 44pt width but no `flex_shrink(0.0)`; the diagnostic did
not cover the calendar, so that is read from source and not pinned. Of the 126, 11 × 3 = 33 are the
blank slots outside the month, which `calendar_picker_marked` makes inert and hides from a screen
reader. That leaves 93 dated cells and 8 buttons per route that a person can actually miss. The 134
is left whole in "unexplained", because a blank slot is a day in another month at the same width.

**Lab tests on the same sources:** 246 passed, 0 failed, 1 ignored, over 17 non-empty suites
(`finance-domain` 37, `scion-finance` 88, `scion-travel` 94, `travel-domain` 27), from
`~/.scion-gate/logs/p7-finish-tests.log`. The ignored one is `launch` in Travel's `cold_launch.rs`,
which the tests beside it run in a process of its own. The gate's own exit line for that run was not
kept on disk, so this cites the suites' result lines and not the gate.

**What this does to the verdicts: nothing.** Travel stays a pass on the same 25 of 27. Finance stays
a no: 6 of 26 routes still fail, two of them (`dashboard`, `goal/1`) in the lab's own code; the dead
Back control of §5.6 is not fixed and no detector can see it; and its main screens have still not been
looked at on any host.

---

## 6. Verdicts

### 6.1 The Travel Lab — **pass, with the two caveats below**

Twenty-five of 27 routes clean over all 22 scenarios, and **not one finding in Travel's own code on
any screen**. Both failures are `scion-ui::calendar_picker_marked`, embedded unchanged, and one of
them is the framework's empty-cell false positive rather than a defect at all. What was seen
rendered holds up: the editorial serif, the generated plates, the opaque caption band over media, a
parallax header whose collapse genuinely fires. The lab reads as a hospitality product, not as a
template.

Caveats, neither of them Travel's fault and neither blocking:

1. The sub-44pt calendar day cells are a real accessibility defect that Travel inherits on two
   screens. It has to be fixed in `scion-ui` before either lab can claim a clean touch-target
   record.
2. Twenty-three of Travel's 27 routes were audited headlessly but not looked at. The four that were
   looked at were clean; that is evidence about four screens, not twenty-seven.

What the four showed, for the record: `discover` leads on a full-bleed plate with an opaque caption
band and reflows to three grid columns at tablet width; `city/1` carries a parallax header whose
compact bar genuinely fades in; `journeys` is laid out differently again — an accent CTA above
countdown-led cards with budget and packing progress — so the tab roots do not read as one template
with the nouns swapped. That is the specific thing the directive asks about, and on four screens
Travel passes it.

### 6.2 The Finance Lab — **no**

Not because it is ugly. What was seen rendered is well made: a distinct teal-and-graphite identity
that could not be mistaken for Travel's while obviously sharing a framework, a sensible type scale,
real form validation, and an honest failure message when the device refuses a write. The problem is
that the evidence does not support a pass, in three compounding ways:

1. **Seven of 26 routes fail the headless audit, and three of those failures are the lab's own
   code** — 370 unlabelled interactive cells on `transactions`, 66 findings on `dashboard`
   including Dynamic Type truncation and a sub-minimum touch target, and two routes whose causes are
   not yet pinned. `transactions` and `dashboard` are the two screens a person uses most.
2. **A Back control on both onboarding screens does nothing**, and no detector in the suite can see
   it. A gate that passes an application with a dead primary navigation control is not measuring
   what the gate exists to measure.
3. **Twenty-three of 26 routes could not be looked at on any host.** Finance cannot complete its own
   onboarding in a browser, so `dashboard`, `transactions`, `analytics`, `budgets` and `goals` have
   never been seen rendered by anyone — on the web host, on iOS, or on Android. The screens with the
   most findings are precisely the screens nobody has looked at.

The directive forbids building another reference application until these two demonstrate the
required visual standard. A soft yes here would license that work on the strength of three
onboarding screens. **Finance is a no until items 1–7 of §5.7 are fixed and its main screens have
actually been seen.**

The three points above are the state before the fixes. After them (§5.9) six of 26 routes fail, not
seven: `transactions` is clean and `dashboard` is down from 66 findings to 4. Points 2 and 3 have not
moved, so neither has the verdict.

### 6.3 What is still unchecked, stated rather than omitted

Three categories, kept separate on purpose:

**Seen rendered:** seven screens total — Travel `welcome`, `discover`, `city/1`, `journeys`;
Finance `welcome`, `profile-setup`, `security-setup`. Web host only. Travel in light and dark and
once at tablet width, Finance in dark apart from one screen.

**Asserted headlessly, never seen:** the other 46 routes, over 22 scenarios each. Geometry,
contrast, labels and truncation only.

**Not checked at all, by anything:**

- **Both labs on iOS and on Android.** No screen of either lab has been rendered on a device or a
  simulator in this workstream. Every statement above is headless or browser.
- **Tablet width, except one screen.** One render at 834×1194 exists — Travel's `discover`. Every
  other route of both labs is covered at that width by the headless geometry and by nothing else.
  Finance has no tablet render at all.
- **Finance in light, apart from one screen.** Only `security-setup` was rendered light. The rest
  of Finance's light theme has been audited headlessly and never looked at.
- **Finance's 23 unreachable routes**, as above.
- **Live appearance switching**, which cannot be exercised on the web host at all (§5.5 item 1) and
  which both labs are written not to support (§5.5 item 2).
- **Two of the four terms in `passed`.** `parity` and `interaction` take no builder, so they say
  nothing about the application under audit; a green `passed` is two real terms and two constants.
- **Anything inside a horizontal scroller**, which `verify.rs:707-712` excludes by design and which
  is where both labs put their best content (§2.3).

### 6.4 Changes made by this workstream

Disclosed so that no result above can be read as self-certified:

1. `examples/scion-travel/src/lib.rs` and `examples/scion-finance/src/lib.rs` — a debug-only reader
   for `SCION_INITIAL_SCREEN`, so that `scion verify --screen` audits the screen it was asked for.
   Without it the sweep in §5 is not possible; with it, §1's finding is what it is. Release builds
   ignore the variable, so a shipped ledger does not unlock for an environment variable.
2. `examples/scion-travel/src/media.rs` — one name for a plate, whether a guest asks a page for it
   or `plate_in` writes it, so a host cannot serve every plate under a name nothing asks for and
   look right doing it. Without this the Travel Lab renders every hero, card and gallery as a flat
   fill on the web host.
3. The fixes in §5.7, all in `examples/scion-finance`: `.a11y_group()` on `transaction_cell` and on
   the two `stat_tile` calls, a badge that grows with Dynamic Type and text capped at 1.3×, a
   wrapping summary row whose "Accounts" link keeps its 44pt target, and the six `capped` calls of
   §5.8 deleted.

**No framework default was changed to make a lab look better.** The framework-side findings in §5.3
and §5.5 are reported for their owners and left in place, including the two that make the labs look
worse than they are.
