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
- The tasks and the tools were made by one person. The tasks were fixed first, except where a fact turned out to be missing from the count:
  what a link opens, and the untrue sentence about it, were added after the first change and raised both columns.

# Part 2: the user's own app, and one command that proves a change

**Measured on the same old template as part 1,** the work before against the work after. No figure describes the template of `scion new` as it is since it
declares its screens; counting both sides again there is work of its own. The twenty tasks are Scion's own. What a coding assistant spends: **not executed**.

The base is the public head `86a08218`, which has part 1 and a longer recipe for saved lists, counted with its own `scion`. So recipe and template are the same on both
sides. The figures of part 1 stay above, under their own tree, and are not compared with these.

| | Public head `86a08218` | Part 2 |
|---|---:|---:|
| Bytes read | 257,256 | 247,320 |
| Files and answers read | 81 | 80 |
| Commands | 135 | 94 |
| Failures | 2 | 0 |

| Task | Bytes | Reads | Commands | Failures |
|---|---:|---:|---:|---:|
| `signup` | 11,255 → 10,908 | 2 → 2 | 5 → 3 | 0 → 0 |
| `orders` | 17,057 → 16,710 | 4 → 4 | 6 → 4 | 0 → 0 |
| `offline` | 11,882 → 11,346 | 5 → 5 | 8 → 6 | 1 → 0 |
| `paywall` | 11,500 → 10,806 | 6 → 6 | 9 → 7 | 0 → 0 |
| `chart` | 6,491 → 6,144 | 3 → 3 | 6 → 4 | 0 → 0 |
| `widget` | 11,843 → 11,325 | 4 → 4 | 8 → 6 | 0 → 0 |
| `cut-text` | 12,963 → 12,419 | 3 → 3 | 5 → 3 | 0 → 0 |
| `feature` | 14,109 → 13,407 | 3 → 3 | 5 → 3 | 0 → 0 |
| `settings` | 20,261 → 20,191 | 6 → 6 | 8 → 6 | 0 → 0 |
| `delete-undo` | 9,819 → 9,784 | 6 → 6 | 9 → 7 | 0 → 0 |
| `search` | 11,468 → 10,289 | 4 → 4 | 7 → 5 | 0 → 0 |
| `filter-sheet` | 10,055 → 10,041 | 3 → 3 | 6 → 4 | 0 → 0 |
| `sign-in` | 19,164 → 17,073 | 5 → 4 | 8 → 5 | 0 → 0 |
| `deep-link` | 17,385 → 17,312 | 4 → 4 | 4 → 2 | 0 → 0 |
| `photo` | 13,571 → 13,309 | 5 → 5 | 9 → 7 | 0 → 0 |
| `reminder` | 12,923 → 11,416 | 4 → 4 | 8 → 6 | 0 → 0 |
| `checkout` | 12,721 → 12,705 | 5 → 5 | 8 → 6 | 1 → 0 |
| `expand` | 12,049 → 11,814 | 3 → 3 | 6 → 4 | 0 → 0 |
| `tablet` | 12,151 → 11,916 | 3 → 3 | 6 → 4 | 0 → 0 |
| `brand` | 8,589 → 8,405 | 3 → 3 | 4 → 2 | 0 → 0 |

Every task needs fewer bytes and two or three commands less. Reads moved for `sign-in` alone.

- **Of the 41 commands saved, 40 are one change:** `scion verify --gate` runs the tests, `scion check` and `scion verify` and answers once. The machine does the
  same work as before; there is one round trip where there were three. What did not run is "not executed" in its answer and never "passed".
- **The answers of `scion docs --task` got a little shorter:** 104,995 to 99,599 bytes. They listed 250 names for the twenty tasks, and the finished files use about 23. An item
  is listed now when the task asks for half of its name or for enough of what it does; names that a recipe's own text mentions stay.
- **On twelve tasks that the rule was not made with** (`heldout.json`) the answers went from 40.1 to 25.7 KB, **and one task lost the name it needs:** "a round picture with the
  initials of the user" found `avatar` before. Eight of twelve had theirs, seven have it now, and four never had it. The rule was not changed after that was seen, because
  these tasks are there to judge it.
- Two failures are gone with `money(cents, "$")` in `scion-ui` and with `ErrorState`, which leads to `empty_state` now. The pattern that the counter looks for after
  `format_cents` was changed to the name of that function, for both sides.

## `scion mcp` on the user's own app

The UI tools drove a headless copy of the reference app. In a project they drive the project now. **The counter does not see this:** it counts the command line, and no
number above has any part of it.

- The app is compiled into the program that `scion verify` generates, and runs in a process of its own. A panic ends that process and not the server, and its last words
  are in the answer.
- `open_app` builds it and opens a route or a link. After an edit it builds again and keeps the screen and what was entered (`Runtime::snapshot_state`). A compile error names
  file and line, and the app that ran goes on. An answer from an older build says that it is stale.
- `inspect_tree` is what can be seen; what is hidden cannot be tapped. Nodes are found by tag, `test_id`, label or text.
- `audit_screen` says what `scion verify` says of the screen as it is, and where its words stand in the source. That is a search for the text of the node, not a position
  from the compiler: a text that is put together from parts is found by a name around it, or not at all.
- `native_picture` shows a route in UIKit on a Mac, opened afresh.
- **Secrets:** a masked field is masked in its process. What was typed into one is taken out of every later answer, also of what the app prints; one shorter than four
  characters is not looked for. A password in the environment of the server is taken out as before. What the app saves is in a folder of its own.
- **Confined:** a read-only server lists none of these tools and runs nothing. The test that keeps the tools away from the release code watches the two new files too. It
  failed on the first version of this, for a helper that lived beside the release code; the helper has a file of its own now.
- It is the real app: a request to a server goes out.

`cli_tests::mcp_drives_a_scaffolded_app_to_a_verified_change` does the whole of it over standard input and output, as an editor does: launch, tap, a route, an audit, a
mistake with its file and line, the correction, a new build with the state kept, and the gate.

**Not executed:** `native_picture` in a test, `scion mcp` with the app over HTTP, an app with a plugin that has a native half, any run with a model.

## What ran for part 2

On the tree of these commits, all headless. The lint of the whole workspace with `--keep-going`, to its end; the lint of the crates of the browser. `scion-cli`: 501 unit tests and 175 in
sixteen of its suites passed, 10 ignored. `scion-ui`, `scion-core` and `scion-router`: 778 passed, 6 ignored. The recipes: 11. The scaffolded app over `scion mcp`, from launch to a
verified change. The twenty finished tasks as one app, by `scion verify --gate`: 25 tests, a check without a finding, 480 scenarios on 20 routes.

**Not executed:** the other suites of `scion-cli`, the whole workspace, the lints of iOS and Android (no host was touched), a phone, a simulator.

## Found by other people's work

The recipe for saved lists was corrected on the public head: an error while reading was taken for an empty list. The new recipe for signing in had the same fault: it remembered
"signed out" when the Keychain could not be read yet. So had the settings screen among the finished tasks. Both ask again now, or do not save.

## Finding N1: the rule for names loses a name

**A regression, open.** "A round picture with the initials of the user" found `avatar` before the rule of part 2 and does not find it after. Of the twelve held-out tasks, eight had the name
they need before, and seven have it now. The rule asks for half of an item's own name or for enough of its first sentence, and the task has one word of `avatar`'s. The answers to the
twenty tasks got 5,396 bytes shorter with this rule and the other changes of part 2; the share of the rule was not measured. Its correction belongs to the work on the names that held-out tasks do not find, and is judged by tasks that are written for it, not by these.

## Still open after part 2

- Four of the twelve held-out tasks find no name they need, and one lost it. Words such as "time" are ignored by the search.
- The place of a finding in the source is a search for its words.
- `settings` is the dearest task now: it reads the recipe for saved lists in full, and the whole shell of the app.

# An app is packaged as itself, and a tap on "Pay" does not pay

Five defects, none of them counted above. Three were found by people who package the two labs, two in the review of part 2.

## The identity of an app came from where the command was typed

`--package <app>` chose what is compiled. The identifier, the name, the assets and the plugin settings came from the directory of the command. From the root of this repository
`scion-travel` was built as `com.scion.scion_travel` with this repository's pictures, and its own `scion.toml` was not read.

**The wrong default hid a second defect.** Both labs had an identifier with a hyphen, which Android does not take. The fallback made a valid one from the name of the package, so nobody saw it
until the identity was right. A wrong default gives a wrong answer and hides the question: where two directories disagree, the commands refuse and name both.

- `scion dev --once` uses the directory of the package, or refuses.
- `scion ship` and `scion build --release` only refuse. They read the check, the dependency audit, the accepted advisories and the release profile from the same directory as the identity. In the
  app's own they would read less, and a build for a store would be held to less.
- `scion check` is to name an identifier that Android or iOS does not take (SCION036). Packaging already refused it. The rule is written and waits for SCION035 of another workstream, because the
  codes have no gap. It is an error where `scion.toml` has a table for the system that refuses it, and a warning otherwise: an id is only wrong for a system that the app is for.

**Open, by design for now:** an app inside a workspace with a `scion.toml` of its own (both labs, `scion-go`, `scion-remote`) cannot be shipped to a store. From the root it is refused, and with `--dir` the
audit has no `Cargo.lock`, which was so before. The full fix gives `scion ship` two directories, in about thirty places, the fingerprint of the release cache among them. It comes after the
component contracts, and before them once there are accounts for the stores. Until then every store path is *blocked* anyway.

**Open, the same cause:** `scion dev` with hot reload takes the root of the workspace even when it is started in the app's directory; `scion bench` and `scion open ios` take the directory of the
command; `scion deploy --ios --package` looks in `apps/<name>` and `<name>`, and then takes the current one without a word. Found by reading, not by a run.

## `scion mcp` could pay

Part 2 had an agent tap the user's real app, and its requests went to the real server. The guide said so in half a sentence, and driving was the default. On a Mac the app runs without the right
to reach another computer now, whatever library asks, and `scion mcp --allow-network` is the developer's to give. Linux and Windows have nothing that holds it, and the first answer about the app and the
server's standard error say `OPEN` there. `scion verify` and `native_picture` are not held: they tap nothing, but what a screen requests as it opens goes out.

## A public signature got narrower, and nothing saw it

`run_harness` asked for a `'static` builder after part 2. It has its old signature again, and a test that only has to compile gives it a builder that borrows.

**Open finding: bounds and signatures of public functions have no guard in any crate.** The index of `scion api` leaves out `scion-cli`, and compares the other crates with the source that it was made from,
never with a release. Nothing published promises a frozen API, so this is a gap to fill and no promise to take back.

## A package without `build_app`

`scion verify` and the tools of `scion mcp` name it in their own words. They gave the compiler's error about a generated file, which reads like an app that does not build. `scion verify --native` still does:
its compiler writes to the terminal itself, through a function that packaging shares, so that is an item of its own.

## What ran for these five

On the whole series from part 2 on, as it lands on `529b88a5`. The lint of `scion-cli` and `scion-ui`. `scion-cli`: 504 unit tests and 189 in thirteen of its suites passed, 15 ignored. The scaffolded app over
`scion mcp`, from launch to a verified change. `scion docs --guide` is the same text as `ai/SKILL.md`, and `scion check --static-only` passes on this repository.

Each old behaviour was put back once, and its test turned red for the reason it is there:

| Put back | What the test says |
| --- | --- |
| the identity of the directory the command was typed in | `left: "com.scion.travel"`, `right: "dev.example.travel"` |
| `scion ship` does not ask whose app it is | the command `went through` and made `"bundle_id": "com.scion.travel"` |
| the app's requests are not held | `connect: Operation timed out`, where it has to be refused at once |
| `build_app` is not looked for | `pub fn serve() {}` `is left to the compiler`, with the compiler's own words |
| `run_harness` wants `'static` | does not compile, which is the result here: `borrowed data escapes outside of function`, at the builder that borrows |

Two earlier runs were red or ended early. The first found that the test of the packaging fix named two invented pictures in full, which `scion check` takes for files that have to be there, and that a wrong
`--build-number` got an answer about the package. The second was ended by a full disk, before a test ran.

**Not executed:** the generated documents against the code (`committed_docs_match_this_repository`), which are written again after the landing; the tests of `scion-ui` on that head; the other suites of `scion-cli`; the
whole workspace; a lint for iOS or Android; a phone or a simulator; a real app packaged by the corrected command; Linux and Windows, where nothing holds the app's requests.
