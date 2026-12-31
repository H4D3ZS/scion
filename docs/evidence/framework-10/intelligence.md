# What a task costs before a line of it is written

Twenty tasks of one app, done by hand with Scion's own tools by somebody who used only what those tools said, then counted by a
script. `benchmarks/context/README.md` says what is counted and what the numbers do not say. No model was asked.

## The count

| | Before (`d5d6976a`) | After part 1 |
|---|---:|---:|
| Bytes read | 591,541 | 255,869 |
| Files and answers read | 193 | 81 |
| Commands | 205 | 135 |
| Failures: untrue answers, dead ends, facts that no tool gives | 14 | 2 |

The twenty tasks are Scion's own, not an outside benchmark.

What a coding assistant spends on the same tasks, in tokens, money, failed builds and repairs: **not executed**. No inference server is
available. Fewer bytes are no proof of fewer mistakes.

**Where the bytes went.** Two guides that `AGENTS.md` made everybody read are 297,700 of the bytes before and none after; `AGENTS.md` itself
grew from 64,260 to 104,460 over the twenty. **So 77 % of the saving is one changed instruction,** and whoever opens both guides all the same
has none of it: then it is about 3 %. The other parts: look-ups 58,543 to 18,102, sections and documents 37,621 to 2,379, the answers of
`scion docs --task` 107,068 to 104,579, which is nearly nothing.

Measured on a Mac with the same counter, each version with its own binary. The first figure noted for the old tree was 588,227: the counter took
`//` in an address for a comment and missed names. That was corrected, with a test, and both sides counted again.

| Task | Bytes | Reads | Commands | Failures |
|---|---:|---:|---:|---:|
| `signup` | 26,925 → 11,255 | 6 → 2 | 7 → 5 | 0 → 0 |
| `orders` | 34,195 → 16,846 | 10 → 4 | 10 → 6 | 0 → 0 |
| `offline` | 26,730 → 11,881 | 9 → 5 | 10 → 8 | 1 → 1 |
| `paywall` | 34,586 → 11,500 | 11 → 6 | 11 → 9 | 4 → 0 |
| `chart` | 21,787 → 6,491 | 6 → 3 | 7 → 6 | 0 → 0 |
| `widget` | 35,435 → 11,843 | 8 → 4 | 9 → 8 | 3 → 0 |
| `cut-text` | 28,287 → 12,968 | 7 → 3 | 7 → 5 | 0 → 0 |
| `feature` | 28,134 → 14,109 | 5 → 3 | 5 → 5 | 0 → 0 |
| `settings` | 30,975 → 19,289 | 8 → 6 | 8 → 8 | 0 → 0 |
| `delete-undo` | 27,951 → 9,819 | 19 → 6 | 20 → 9 | 2 → 0 |
| `search` | 29,272 → 11,260 | 11 → 4 | 12 → 7 | 0 → 0 |
| `filter-sheet` | 25,612 → 10,055 | 7 → 3 | 8 → 6 | 0 → 0 |
| `sign-in` | 42,197 → 19,164 | 16 → 5 | 17 → 8 | 0 → 0 |
| `deep-link` | 32,508 → 17,385 | 8 → 4 | 6 → 4 | 1 → 0 |
| `photo` | 33,882 → 13,571 | 15 → 5 | 17 → 9 | 1 → 0 |
| `reminder` | 27,475 → 12,923 | 14 → 4 | 16 → 8 | 1 → 0 |
| `checkout` | 28,845 → 12,721 | 12 → 5 | 13 → 8 | 1 → 1 |
| `expand` | 27,257 → 12,049 | 8 → 3 | 9 → 6 | 0 → 0 |
| `tablet` | 26,722 → 12,151 | 8 → 3 | 9 → 6 | 0 → 0 |
| `brand` | 22,766 → 8,589 | 5 → 3 | 4 → 4 | 0 → 0 |

Every task needs fewer bytes and fewer reads. `feature`, `settings` and `brand` need as many commands as before. `offline` and `checkout` keep their failure.

## What stopped the person, most often first

| | Tasks | What happened | Now |
|---|---:|---|---|
| 1 | 20 | `AGENTS.md` sent everybody to two guides, 14.9 KB, before the first screen. It and the second guide taught tokens that do not exist (`ThemeStyle`, `ink_primary`, `border_hairline`), and that guide's query screen never left its loading state. Every answer of `scion docs --task` repeated the same 2 KB | `AGENTS.md` has the rules, the shape and the names that every task needs, and the answers leave out what is in it. A guide is opened for a reason. The wrong names are corrected, and a test holds the ones in `AGENTS.md` against the API |
| 2 | 5 | Untrue: "Scion has no API for" home screen widgets; a paywall is "not in Scion"; notifications are "unsupported" on iOS and Android, as transfers and the file system on Android were; "deep links are rebuilt through" a function that no link reaches | Compiled recipes for purchases, notifications and widgets, and the recipe for links corrected. The support table looks for the call and not for one spelling of its path. `scion api`, `scion plugin info` and `search` lead to the package |
| 3 | 14 | Names were looked up one by one, up to thirteen for a task | `scion api show` takes several and gives a line for each |
| 4 | 1, and every module that calls back | The photo picker answers on another thread. The recipe was cut to its other half, and what it had was thirty lines with a store | The recipe is `cx.ui_poster()` and a signal, and it comes when any module of the task calls back |
| 5 | 4 | `scion add` and `scion plugin add` left lines for `Cargo.toml` to be written by hand, or wrote them where no screen is | Both write them where every crate of the app can take them |
| 6 | 2 | `ToastQueue::mount` is not there, and the answer was five other types that have a `mount` | What the type has, and the functions that take it |

## Defects found on the way, counted nowhere

The four numbers above are the cost of context: what is read and asked. These three are defects that the twenty tasks exposed, and no number
above has any part of them. Each is corrected and has a test. (Seen to fail first: the text for a box, in three finished tasks, and the card, in
`scion verify`. The tests for `Cargo.toml` were written with the correction and not run without it.)

- `scion add` and `scion plugin add` write the lines of `Cargo.toml` (row 5).
- `Runtime::enter_text` for the box around a field goes to the field. The `test_id` of a form field or a search bar is on the box, and the text
  went nowhere: three of the twenty tests failed by it.
- The title of `ProductCard` takes taps and was 20 points high. `scion verify` found 46 of these in the Explore tab that `scion new`
  writes, once the routes were declared. The template did not declare them then, so nobody had been told. The card is taller now. The workstream *architecture*
  found the same defect independently on the same day.

## What ran

The twenty finished tasks as one app: compiled, 25 tests passed, `scion check` without a finding, `scion verify` passed over 480 scenarios (headless). Their
recipes: 9 tests passed. `scion-core`, `scion-ui` and `scion-router`: 754 passed, 5 ignored. `scion-cli`: 488 unit tests passed, 8 ignored; ten of its other
suites 142 passed, 1 ignored. Lints: the workspace, and the crates of the browser. **Not executed:** the other suites of `scion-cli`, the whole workspace, any
phone, simulator or picture of the taller card, the widget in a build with Xcode, a purchase, a notification.

## Mistakes that the compiler or a check found on the way

Each was made with the documentation as it was: `Paywall::link` takes a closure and not an address; `NodePatch::set_image` takes a content
mode; `browser::open` takes options; `Failure` is not `Display`, which nothing said; the store is cloned and not copied; a system symbol is no
`ImageSource::Asset` (SCION007); a query that is drawn needs its loading state (SCION011). The recipes and the table of errors say these now.

## Still open

- **When the twenty tasks were measured, a scaffolded app declared no routes,** so `scion verify` looked at its first screen only, and the 46 findings in the
  Explore tab stayed hidden. Since the commit "fix(new): a new app tells `scion verify` of every screen it has" it declares the tabs it is born with. The
  measurement was not repeated against that template: no figure here describes it, before or after.
- **`scion api show format_cents`** and `ErrorState` lead nowhere useful. There is no function for money in the API; `AGENTS.md` has the line.
- **Signing in is the dearest task** (`count.py sign-in`): no recipe has the form, the gate and the safe place for the token together.
- `scion docs --task` lists names that share a word with the task and nothing else: `ProductDetail` for "product".
- The tasks and the tools were made by one person. The tasks were fixed first, except where a fact turned out to be missing from the count:
  what a link opens, and the untrue sentence about it, were added after the first change and raised both columns.
