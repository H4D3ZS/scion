# What `scion verify` establishes, and what it does not

This is the design of the comprehensive run: every screen an app declares, opened one at a time and
confirmed from what was mounted. It also covers two neighbouring checks that had the same defect, test
receipts and SCION021. What was run, and what was not, is in [§8](#8-evidence).

## 1. The problem, in one line each

| Instrument | What it reported | What it had looked at |
|---|---|---|
| `scion verify` | `passed: true` | the launch screen, 1 of 26 in each lab |
| `scion verify --screen x` | the request, and `passed: true` | the launch screen again, unless the app read an environment variable |
| `zero_area` | 1,751 findings on two labs, 902 of them blanks | blanks and missing words, under one name |
| `ReceiptStore::passing` | proof that a test passes | the newest pass, whatever failed before it on the same commit |
| SCION021 | "nothing to check" | nothing, in the one configuration that fails on a phone |

## 2. The seam

```
Route::every_route() -> Vec<RouteFixture<Self>>        what an app says about its screens (data only)
        │
scion_router::probe                                    debug builds only: the same, without the route type
        │     record(build) -> the routers the app created
        │     RouterProbe::{declared, open, open_id, follow, lift_gate}
        │
scion_cli::verify                                      opens each one, reads the tree, audits it
```

It extends the existing router. There is no second route table, macro or registry. A `Router` that is
created while `record` runs hands out a probe, and nothing in `scion-core` changed.

**The mounted route is read from the tree.** `RouterHost` already tags the container of every screen it builds
with `scion:route:<id>`. A route is *observed* when that container is visible and has an area, in every
scenario. The router's own state is never used as evidence: the test
`a_router_that_moved_is_no_evidence_that_the_screen_did` has a router that moves and an app that does not
follow, and every route of it is inconclusive.

**What an app can declare**

| Required | How |
|---|---|
| Tab roots | nothing to say: the router knows its tabs, and they are opened by selecting the tab |
| Nested screens | `Self::Goals.into()` |
| Modal routes | `.modal()` |
| Parameterised routes | the values are in the route: `Self::Goal(1).into()` |
| Authentication | `.signed_out()` for what is seen without access; everything else is opened with the gate out of the way |
| Deep links | `.deep_link("shop://order/1")`: it must lead there, and must not lead past a closed gate |
| Empty, loading, error | `.state(..)`, brought about by the parameters or by `.prepare(\|rt\| ..)` |
| Needs a device | `.unsupported("needs a camera")` |

**It cannot become a way past a sign-in.** `every_route()` is data. What acts on it is `probe`, whose code to
open a route and to lift a gate is under `#[cfg(debug_assertions)]`. In a release build `record` returns no
probe, whatever the app declares; `a_release_build_hands_out_no_way_to_open_a_declared_route` is compiled
only there. The labs' own `asked_to_open_on` readers are unchanged and still debug-only. `scion verify` no
longer uses them.

## 3. What a run says

`routes` in the report has six lists: `requested`, `observed`, `verified`, `failed`, `unsupported` and
`inconclusive`, with one entry per route in `details`. A route that was not opened is in none but `requested`
and the one that says why.

| Command | Screens | An app that declares no routes |
|---|---|---|
| `scion verify`, and `scion ship`'s preflight | the launch screen and every declared route | passes on its launch screen; `routes.outcome` is `not-executed`, `not_judged` and stderr say it was one screen |
| `scion verify --all-screens` | the same | **fails** |
| `scion verify --screen <id>` | that route | opens it by its id if the app knows it, and fails unless it was seen |

**Why the default covers everything.** The honest number has to be the one a user gets without asking. So
`scion ship` now stops for a fault on any declared screen, with no change to `ship.rs`.

**Why an app without a list still passes by default.** Every app written so far is one, the scaffold included.
Failing them all would say that something is wrong with them, and nothing was found. The report says
`not-executed` instead. This is a choice, and the strict one is one flag away. It should be revisited once
the scaffold declares its routes.

**Each screen starts from a first launch.** The harness gives the app a data directory of its own and empties
it before each route. Before, a run read and wrote `~/.scion/app-data`, so the result depended on what had
been run there. A directory chosen through `SCION_APP_DATA_DIR` is used and never deleted.

**A repeated warning.** `--screen` used to be answered with an audit of the launch screen and `passed: true`,
also for the bundled reference app. It is now `unsupported` there, and does not pass.

## 4. Six states, detector by detector

| State | In `verify` |
|---|---|
| Passed | the route was seen in all 24 scenarios, has no blocking finding, and its frames are in budget |
| Failed | it was seen and has one, or another route was seen in its place |
| Unsupported | the app says it needs a device; or the app has no `Router` |
| Not executed | the app has a router and declares nothing |
| Blocked | the verifier was built without debug assertions, so it cannot open anything |
| Inconclusive | no route container is visible; two routes share an id; a state that nothing brings about, or that shows exactly what the content shows |

| Detector | Tier | Failed when | What a silence can also mean |
|---|---|---|---|
| `zero_area` | floor | a text or control has no area, or a text without an area is empty and does not say so | an empty text that its container makes wide has an area; counted in `not_judged` |
| `empty_by_design` | finish | never: it is told | — |
| `horizontal_overflow` | floor | past the usable width | *not executed* inside a sideways scroller; counted in `not_judged` |
| `touch_target_too_small` | reflex | under 44×44, and for a `Switch` the room around it, see below | a small control whose neighbour covers part of it |
| `text_truncation` | floor | needs more height than it has | measured with a mock, so *inconclusive* about a real font |
| `low_contrast` | floor | under WCAG AA | *inconclusive* for text over a picture, a scrim or no fill at all; counted in `not_judged`, which it was not before |
| `missing_a11y_label`, `redundant_a11y_hint` | floor, finish | no name; name said twice | says nothing about whether the name is right |
| `placeholder_copy`, `duplicated_boilerplate` | reflex | a known phrase; four equal siblings | a phrase nobody listed |
| `sibling_overlap`, `interactive_overlap` | floor | two frames meet | siblings in a `ZStack` are left out on purpose |
| `route_not_shown` | floor | another route is on the screen | — |
| `blank_screen` | floor | the route's container holds no text, picture or control | a screen of plain coloured views is reported too |
| `deep_link_misroutes`, `deep_link_passes_gate` | floor | the URL leads elsewhere; it shows a gated screen | *not executed* for a route that declares no URL |
| `release_links_interpreter` | floor | the symbol is in a built binary | *not executed* when no release was built. Not said here; `scion check --strict` says it |

`ViolationKind` is an enum now, with name and tier in one table, so a kind without a fix in
`scion diagnose` does not compile and the test that every kind has a scene goes through `ViolationKind::ALL`.
It did not ripple: comparisons with a string still work, and one test had to change.

### An empty text

A text with nothing in it measures nothing, and only the app knows whether that is a blank passcode slot or a
name that did not arrive. So it has to be said: hidden from screen readers, or a `justify:` tag. Said, it is
`empty_by_design`, reported and not blocking. Not said, it stays `zero_area` and blocks.

An empty string alone is **not** taken as intent, which is what `labs-visual.md` §5.3 proposed: that would
have hidden the missing name with the blanks. The calendar's blank days already said it. The passcode slots
did not, and `otp_pin_input` now hides its boxes from screen readers. That is also right in itself: a reader
that lands on them reads a passcode out digit by digit.

**An empty text in a column is not found.** A column makes its children as wide as itself, so an empty text there has
an area, and `zero_area` passes it. It can be a line that waits for an error to show, which is common and right, so
it is no finding. `not_judged` counts them. The test and the plant for this were first written with a text in a
column, and failed when they were run.

### A switch

A switch is about 52×32, and both hosts take touches around it, up to 44 points. So it used to be left out. But the room
ends where the container ends (`native-ui/android.md` §2, and `hitTest:` on iOS asks the parents first), and a
switch in a row of 32 has none. `touch_room` grows the frame to 44 and cuts it at every container up to the nearest
scroller. A switch that lies against the edge of a row of 44 is found as well.

This is what the design of both hosts says. On this branch Android still grows the frame itself, over the edge of the
row (`ScionViewMounter.setFrame`), until A3's `ScionTouchRoom` lands. Until then the finding is right for iOS and early for Android.

## 5. The matrix: 24 scenarios

| Size | Light | Dark | More |
|---|---|---|---|
| 320×568 | 1.0×, 2.0× | 1.5× | |
| 360×800 | 1.0× | 1.5× | |
| 375×667 | 1.0× | 1.5× | |
| 393×852 | 1.0×, **3.1×** | **1.0×**, 1.5×, 2.0× | light at 1.0× with the keyboard up; light at 1.5× from right to left |
| 430×932 | 1.0× | 1.5× | |
| 852×393, 59 pt cutouts | 1.0× | 1.5× | |
| 673×841 | 1.0× | 1.5× | |
| 834×1194 | 1.0× | 1.5× | |
| 1024×1366 | 1.0× | 2.0× | |

It was 22. The two in bold were added.

**Dark at the default text size** was never audited, and is how a great many people hold their phone. The other
combinations of size, appearance and text size stay out: a colour does not depend on the text size, so one pass per appearance finds a bad
one, and the enlarged sizes are for the layout. What is missed is a fault at one size *and* one appearance only, such as
a layout an app builds for dark.

**3.1× is the largest text an iPhone has**: body text goes from 17 points to 53. It is in the matrix, and it blocks,
because

- a person who needs that size sees that screen on every launch, and nothing else here looks at it;
- faults at 3.1× are not those at 2.0× made larger. It fails five lab screens that pass everywhere else (`accounts`, `account/1`,
  `budget/1` and `recurring` in Finance, `documents` in Travel), and what fails is that a text is squeezed to no width at all, or, on
  `budget/1`, runs off the screen;
- it costs one scenario of 24. One size is enough to ask whether the layout gives way, and 393×852 is the commonest.

The iOS host's table (`content_size_category_to_font_scale`) ends there too: it has Apple's own sizes since step 7, and stopped at
2.35 before. Android ends at 2.0. On a 320 point phone at 3.1× nothing is checked.

## 6. What it still cannot establish

- **Anything inside a sideways scroller, for width.** Rails and carousels are where both labs put their best
  content. The report counts the nodes and does not judge them.
- **Two of the terms in `passed` are constants.** `parity` and `interaction` are given no app. They test Scion on
  built-in scenes, and each now says so in `about`. So **nothing here tests an app's own keyboard
  avoidance or overlays**, beyond laying each screen out once with a keyboard up.
- **Host behaviour.** Nothing is drawn. The tree and the frames are right or wrong; whether UIKit or Android
  shows them is not asked. This is headless evidence from a debug build, always.
- **Whether a control does anything.** A Back button that is named, large and dead passes everything.
- **A route that is missing from the list.** Nothing can see it from outside. Each lab has a test whose `match`
  has no wildcard, so a new screen does not compile until it is numbered, and then has to be declared.
- **A fixture that is wrong about itself.** `.state(Error)` on a screen that shows something else, but not its
  content, is believed.
- **An overlay over the router.** A full-screen layer beside `RouterHost` covers a route that is still counted as
  shown.
- **Loading states in the labs.** Neither has one, because neither waits for anything. `not_judged` says that
  no route is declared as empty or loading.
- **A receipt that was deleted.** The failing run is a file. Removing it removes the memory of it.

## 7. The other interfaces that were asked about

**`--all-flows`: designed, not built.** For each declared route, tap every visible control on one viewport, each
on a fresh build, and compare. A tap after which nothing changed is a dead control. A tap that leads to a
route outside the list is an undeclared one, which closes the gap in §6. `scion-travel`'s
`every_screen_can_be_reached_from_another_one` already does the second half for one app, so the mechanism is
known. It is not here because a tap can do anything (erase, send, open a browser), so it needs the isolated
data directory of §3 for every tap and a rule for what must not be tapped. It is the next thing to build: it
is the only one of these that would have found Finance's dead Back control.

**`--visual --all-screens`: not built, and not proposed as part of `verify`.** Nothing headless draws a view, and
drawing one here would be the canvas `AGENTS.md` forbids. The web host draws, but it is a browser: a picture
from it is no evidence for a phone, and attaching it to a `passed` report would suggest that it is. It
belongs with the web preview, labelled as that.

## 8. Evidence

Built and run on 2026-12-29 on the content of this commit alone, in a worktree without the uncommitted work of others.
Everything here is **headless, from a debug build**. Nothing was run on a phone, a simulator or an emulator.

| Executed | Result |
|---|---|
| `cargo test -p scion-cli -p scion-router -p scion-ui -p scion-finance -p scion-travel` | 1,067 passed, 8 ignored, **1 failed**: `committed_docs_match_this_repository`, which waits for the one `scion docs --write` at the end |
| `cargo check` of both labs for `aarch64-apple-ios-sim` and `aarch64-linux-android` | no error, no warning |
| 14 planted faults on screens other than the launch screen (`verify_every_screen.rs`) | the full run finds each on its own screen, 13 of them blocking (a repeated hint does not block); the launch screen alone finds none and says `not-executed` |
| `scion verify`, Finance | 33 requested, 33 observed, 25 verified, **8 failed** |
| `scion verify`, Travel | 40 requested, 40 observed, 37 verified, **3 failed** |
| `scion check --strict --require-tools` here | **FAIL, for SCION013 alone.** SCION004, 005 and 021 pass, the last with a warning: `scion-remote` compiles `sdk-filesystem` through the camera and does not declare it. `cargo_check` and the release binary audit did not run |
| The same with faults planted | SCION004 for `Package.swift`, SCION005 for Swift in a crate that is no plugin and for Java, SCION021 for an emptied `[sdk]`. Swift in `native/ios/` of a crate with a `scion-plugin.toml` is let through |

No route of either lab was unsupported or inconclusive. What failed:

| Route | Finding | In |
|---|---|---|
| Finance `dashboard` | text squeezed to no width, text past the edge | 320 pt at 2.0×; 3.1× |
| `analytics` | text squeezed to no width | 320 pt at 1.5× and 2.0× |
| `goal/1` | a row past both edges | 320 pt at 2.0×; 3.1× |
| `calendar` | days 25 to 42 points wide | 320 pt at every size; 360 pt at 1.5×; 393 pt at 2.0× and 3.1× |
| `accounts`, `account/1`, `recurring` | text squeezed to no width | 3.1× only |
| `budget/1` | text past the edge | 3.1× only |
| Travel `journey-form`, `journey-form/1` | days 26 to 43 points wide | as `calendar` |
| `documents` | text squeezed to no width | 3.1× only |

These are faults of the labs and of `calendar_picker`, and none was repaired here. Until they are, `scion ship` refuses both labs.

Seen failing before the change, and passing after it: the router at a switch to dark, a switch without room, native
sources in and out of a plugin. `.java` was not refused anywhere before.

**What of the written code did not survive its first run:** one method was private to the wrong module; the plants for a small
target, for two controls and for an empty text each made another fault or none; and `every_kind_has_a_test` looked for names in
quotes after the names had become an enum.
