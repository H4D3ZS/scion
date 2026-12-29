# Framework convenience backlog: where building a Scion app still needs Scion's internals

2026-12-26, from the Lane C and Lane F reports (`agentic-05/lanes/laneCF-incremental-and-convenience.md`)
and the measured failures of the local-model benchmark (`docs/LOCAL_MODEL_FAILURE_ANALYSIS.md`). Each row is a
situation where a developer or an agent had to know something about the framework that the tooling did not tell
them first. "Bites" is the evidence that it happens; "Correction" is the kind of fix the brief allows (framework
fix, deterministic diagnostic, validated compose operation, source-backed capability declaration, improved API,
or an explicit unsupported response). No application-level workaround is proposed anywhere.

Status after `a1c0f73` and `8320de7`: **done** means shipped on this branch with a test; **next** is the
recommended order for what remains.

| # | Situation | Bites (measured) | Correction type | Status / next |
| --- | --- | --- | --- | --- |
| 1 | `cx` is a build-time borrow: hooks on their own `let`, chains end before `cx` is used again, closures capture `Copy` signals only | E0505/E0521 in 2 of 21 answers, "every answer that got past names" (0034); E0499 is the SKILL table's first row | diagnostic | **done**: `app.cx-inside-closure`, `app.cx-borrowed-twice`; compose hoists state (P501). Next: a `screens/` lint for `cx.use_*` inside another call's arguments |
| 2 | `Signal::get()` returns `T`; `*n` only inside `update` | E0614 ×12 in one item | diagnostic | **done** as probable with a confirm step; compose refuses the shape. Next: verified when the quoted line ends in `.get()`, plus a one-regex lint |
| 3 | Names and arities (`on_tap` 0-arg, `button` 4 args; no `column`, `child`, `label`, `Grid::new`, `ButtonVariant::Filled`) | E0599 21/21, E0061 4, E0425 3 | diagnostic + compose | **done**: `app.handler-name`, `api.unknown-method`, compose renders every call from the real signature. Next (1): `api.arity` on E0061 printing the real signature from the API index; `api.unknown-function` on E0425 with the nearest real free functions |
| 4 | Closures that outlive the build need `move`; a captured `Vec`/`String` needs a clone per closure; `Fn` handlers may not move captures out | 3 SKILL rows, no count in the run | diagnostic | next (2): three pattern signatures with the SKILL fixes verbatim |
| 5 | The prelude's `Preset` is the theme; motion presets are `scion::motion::Preset` | knowledge 0007; the docs example did not compile | diagnostic now, API later | next (4): `api.preset-clash`; after the API freeze, a distinct prelude name for motion presets |
| 6 | A `button` is full width; inside an `hstack` each needs `.width(Dimension::Auto).flex_grow(1.0).min_width(Dimension::Px(0.0))` | `scion verify` after the build; the scaffold carries the boilerplate | diagnostic (lint) | next (3): `screens/` lint for `button(` directly under a row without `.width(Dimension::Auto)`; compose rows already emit it |
| 7 | Signal state does not survive `request_rebuild()` | knowledge 0016, 0005 | diagnostic (lint, may over-warn) | next (6) |
| 8 | `VirtualList` builds spare rows: index with `.get(i)` | knowledge 0007; panic at runtime | diagnostic (lint + panic signature) | next (5) |
| 9 | `update` inside the same signal's `with` panics | knowledge 0007 | diagnostic (panic signature + lint) | next (5) |
| 10 | Extension-trait methods (`cx.responsive`, `.text_style`, `.entering`) are absent from `scion api show UiContext` | measured with the binary | source-backed capability declaration | next (2): fold trait impls into `members` with the trait named |
| 11 | The scaffold's `home.rs` is not compose-owned, so the first `compose --out` is refused (P600) | measured, `compose.rs` test | compose operation | **done**: compose replaces the starter screen while it is untouched, and warns about its test |
| 12 | A plan's state is one of 14 types; `Vec<i32>`, `Option<i32>` refused | P204; `counter-extend` needs `Vec<i32>` | compose operation | next (1): accept any type for `state`, keep the control checks (P301) |
| 13 | A plan may not name generator internals (`n`, `i`, `item`, `rows`, `no_error`, `patch`) | the holdout author hit it | compose operation | next (3): rename the internals to names nobody chooses; shrink `RESERVED` to keywords and `cx`/`theme` |
| 14 | `form_field` always takes an error signal | compose emits `no_error`; by hand E0061 | API later; recipe now | next (6): a one-line "field without an error" recipe; after the freeze, `Option<Signal<..>>` |
| 15 | `.tag` (motion, verify) versus `.test_id` (tests) | acceptance tests miss the node | diagnostic (info lint) | low |
| 16 | Unstyled text is `#111111` and fails `low_contrast` in dark mode | `scion verify` after the build | diagnostic (lint) | next (4): `cx.text(` chain without `.text_style`/`.text_color`; compose always styles |
| 17 | `scion verify` on code that does not compile is slow to say so | knowledge 0007 | framework fix (CLI order) | next (5): `verify` runs `cargo check` first and stops with SCION014 |
| 18 | `Query` is a hook (`cx.use_query::<T>()`), every `QueryState` matched | SKILL rows; SCION011 exists | diagnostic | next (6): the hook hint in the E0599 fix for `Query` |

Also from Lane C, the four things the one "extend an existing app" task in the repository needs and a plan
cannot express: a `Vec<i32>` state (#12), a screen parameter, a shell-owned shared signal, and a reactive
button label. Rows 11–13 and the parameter/shared-signal pair are the incremental-development work of
AGENTIC-05.5 P6, to be designed after the benchmark run shows which of them a model actually needs.

Already deterministic before this backlog, so not listed: hex colours (SCION009), money as floats
(SCION010), lazy lists without a template and unmatched `QueryState` (SCION011), `unwrap` (SCION017),
`#[allow]` without reason (SCION019), blocking in async (SCION020), fixed width > 360 (SCION022), orientation
lock (SCION023), unknown Scion method with rustc suggestions, missing trait import, and the plan-level codes
P1xx–P6xx (now 40 checks).
