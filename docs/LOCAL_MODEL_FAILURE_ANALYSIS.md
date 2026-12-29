# Why a 7B model wrote no buildable Scion app, and what removes the cause

2026-12-25. Model: Qwen2.5-Coder-7B-Instruct, GGUF Q3_K_M (3.8 GB), `llama-server` b12977, context 17,408, one
slot, on the reference host (MacBook Air M1, 8 GB). Benchmark: `~/.scion/evidence/stability-04-2026-12/model/bench`,
24 items in 8 categories, four guidance conditions, graded by fixed rules and, for 7 items, by the compiler and the
acceptance suites of `benchmarks/agentic`. Run `qwen7b-q3-17k` (96 answers) and a 12-answer repeat
(`qwen7b-q3-17k-again`). Every number below is from `grades.jsonl` and `summary.json` of those runs; nothing is
estimated unless it says so.

## 1. Result by condition

| Condition | Guidance in the system prompt | Median prompt tokens | Passed / 24 | Application generation |
| --- | --- | ---: | ---: | --- |
| none | nothing | 161 | 6 | 0 / 3 |
| compact | `compact.md`, 1,367 words | 3,097 | 8 | 0 / 3 |
| full | `full.md`, 6,036 words (the skill file) | 14,000 (per item; 340,519 in all) | 9 | 0 / 3 |
| retrieval | a per-item pack from `scion docs --task` (3,000-token budget) | 1,874 | 9 | 0 / 3 |

Guidance moved the total from 6 to 9. Nothing moved the whole-file items: the three generation items, the
responsive-cards layout item and the repair item failed to build in every condition, 21 answers of 21
(`gen-counter` under `none` ran out of its 1,200-token budget before closing the code block; the other 20
reached the compiler). The repeat run gave the same verdict on every repeated item.

## 2. What the compiler said

Error codes over the 21 build-failing answers (an answer usually has several):

| Code | Count | What it was |
| --- | ---: | --- |
| E0599 | 21 | a method or associated item that does not exist: `label` 7, `child` 4, `on_click` 2, `on_press` 2, `node` 2, `size` 2, `list` 2, `Grid::new`, `visible`, `padding`, `text_input` on `Theme`, `ButtonVariant::Filled`, `Theme::colors` |
| E0614 | 12 | `type i32 cannot be dereferenced`: `*score.get()`, `*best.get()`, `best.set(*score.get())` |
| E0609 | 4 | a field that does not exist |
| E0277 | 4 | a trait bound (`String: From<&&str>`, …) |
| E0061 | 4 | wrong number of arguments (`button(cx, label, variant, theme)` given five; `use_derived` given two) |
| E0425 | 3 | a free function that does not exist (`column`, `card`) |
| E0505 / E0521 | 2 | `cannot move out of cx because it is borrowed`; `cx escapes the closure body` |
| E0689 | 1 | `saturating_sub` on an ambiguous integer |
| E0308 | 1 | mismatched types |

Three habits produce almost all of it:

1. **The signal is treated as a reference.** `Signal::get()` returns `T`; the model writes `*score.get()` as other
   frameworks' `*state.borrow()` would need. Twelve errors in one item alone.
2. **`cx` is kept inside closures.** `cx.use_state(0)` inside `on_tap`, `cx.text(..)` inside a handler. The
   build context is a mutable borrow that ends when the tree is built; closures run later and may only capture
   `Copy` signals. Every whole-file answer that got past names hit this.
3. **Names and arities from other frameworks.** `on_click`/`on_press` for `on_tap`, `child`/`label`/`Grid::new`,
   a fifth argument to `button`. The guidance listed the real names; under `compact`, `full` and `retrieval` the
   model used more of them and still wrote the same shapes around them.

The non-build failures are of the same kind: `disc-real-names` kept `rating_stars`/`avatar`/`snackbar` as existing in
all four conditions; `test-event` answered the payload as `Text("hi")` instead of the variant name; `layout-auto-grid`
counted 2 columns on a 343 pt content width for 180 pt items in all four. These are facts the guidance states and the
model does not apply.

## 3. What was tried and did not work

- More context: `full` costs 4.4x the prompt tokens of `compact` for one more pass and the same 0/3 generation.
- Targeted context: `retrieval` matched `full` (9/24) at a fifth of the prompt and the same 0/3.
- A second turn with tool feedback (four items allow one): no generation item allows it, and the items that do
  (`sdk-secure-token`, `fix-hex-color`) show the model follows `scion api show` output when it gets it.

## 4. What removes the cause: validated operations

The three habits are properties of code the model writes, not of what it knows. `scion compose` moves the writing
to Scion: the caller gives a plan (JSON: state, derived values, children, actions; expressions inside it are Rust)
and the renderer emits the shapes of the compiled reference screens: every signal created before the tree,
`cx.vstack(move |cx| ..)`, `button(cx, label, ButtonVariant::X, theme).test_id(..).on_tap(move || ..)`,
`form_field`, `ResponsiveGrid::columns(..).mount_items(..)`. The validator refuses, before any compiler runs: `cx`
or `use_state` inside an expression, `.get()` inside an action (it must be `.get_untracked()`), a state name that
does not exist or has the wrong type for its control, duplicate test ids, unknown variants and styles.

Measured: the five tasks the model failed in every condition, written as plans
(`scion compose --example counter|signup_form|search_filter|responsive_cards|score`), pass the benchmark's four
gates on the same scaffolded app the model's answers were judged in:

| Example | Task | build | accept | `scion check --strict` | `scion verify` |
| --- | --- | --- | --- | --- | --- |
| counter | local `counter` | pass | pass | pass | pass |
| signup_form | agentic `signup-form` | pass | pass | pass | pass |
| search_filter | agentic `search-filter` | pass | pass | pass | pass |
| responsive_cards | agentic `responsive-cards` | pass | pass | pass | pass |
| score | agentic `repair` | pass | pass | pass | pass |

(`~/.scion-gate/a52-compose-verify.py`; result in `~/.scion/evidence/stability-04-2026-12/agentic-05/compose-verify.json`.)

What this does and does not show. It shows that the operations cover the five tasks and that a plan is enough to
reach an accepted application. It does not show that the model writes valid plans more often than valid Rust: that
is the benchmark condition "validated operations" of SCION-AGENTIC-05, which needs the model running and so mains
power. The plan still has free Rust in it (derived expressions, action values, conditions); habits 1 and 2 are
caught there by the validator, habit 3 cannot occur in an expression that only reads signals.

## 5. Corrections with the compiler's words

For code written by hand or by a model outside `compose`, `scion diagnose` now names the habits, each with its
correction and knowledge entry 0034: `app.signal-value-dereferenced` (probable; confirm the quoted line ends in
`.get()`), `app.cx-inside-closure` (verified, two wordings of rustc), `app.handler-name` (verified, `on_click` and
`on_press`; rustc's own suggestions, `on_link` and `on_long_press`, change the meaning). The three fixtures are the
captured compiler outputs of the model's answers.

## 6. Knowledge

Entry `0034-local-model-failure-mechanisms` records the root cause (shape, not names), the operations that remove
it, the negative results (more context, retrieval), and the limits (one model, one run, five tasks covered).
