# Failures caused by raw Rust inside Compose plans

SCION-AGENTIC-05.6, 2026-12-27. Source: the final answer of all 52 failed plans in the three benchmark
runs (7B local, 27B remote, 27B remote with a grammar), read one by one. Original answers and gradings are
unchanged. Evidence: `~/.scion/evidence/stability-04-2026-12/agentic-05/attribution/`.

## Result

| | 27B | 27B grammar | 7B | all |
|---|---:|---:|---:|---:|
| failed plans | 13 | 18 | 21 | 52 |
| **stopped by a raw Rust expression** | **10** | **5** | **7** | **22** |
| stopped by a related gap: `count` wanted a literal, or `format` got Rust syntax | 3 | 0 | 3 | 6 |
| stopped by something else | 0 | 13 | 11 | 24 |

- For the unconstrained 27B, every build failure (10 of 10) is in a raw expression. None is in Rust that Scion
  rendered from a typed field.
- A typed operation can replace the failing expression in 21 of the 22. The other one (an undeclared constant)
  would become a coded refusal instead of a compiler error.
- Replacing an expression does not mean the plan is then accepted. That was measured separately, below.

A plan stops at its first error, so these are counts of what stopped each plan, not of every mistake in it. The
three `count` plans also contain raw-expression errors that would have stopped them next.

## What removing the errors would have been worth

Copies of the failed plans were changed and judged with the frozen binary and grader v2. **These are
counterfactuals, not model results.** Benchmark scores stay as measured.

| 27B plans accepted, of 22 | total | known (10) | unseen (12) |
|---|---:|---:|---:|
| measured | 9 | 7 | 2 |
| string literals typed by the renderer (automatic) | 10 | 8 | 2 |
| plus the `update` closure binding fixed (automatic) | 11 | 8 | 3 |
| plus each failing expression replaced by hand with what a typed operation would render | 17 | 10 | 7 |

- **Fixing literals alone is worth little**: one plan. Most plans have a second error behind the first.
- 17 is an upper bound. The edits were made by someone who knew the acceptance tests, and they assume the
  model would always choose the right operation. One sample per task.
- One more plan (`pantry-list`, retrieval) passes only if a state is also renamed: the validator reserves `item`
  (P201), the name the task itself uses for that input.
- The same treatment takes the grammar run from 4 to 6 (`signup-form` compact, `tip-split` retrieval).
- Four 27B plans fail even so: `feedback-form` twice and `tip-split` retrieval show a changing value as fixed text,
  and `pantry-list` compact guards blank input with an empty `if`.

Scripts and verdicts: `attribution/counterfactual/run.py`, `results.jsonl`, `upper_bound.py`, `upper_bound.jsonl`.

## Every failure stopped by a raw expression

"Typed operation" names refer to [SEMANTIC_COMPOSE_PROPOSAL.md](SEMANTIC_COMPOSE_PROPOSAL.md).
"After" is the counterfactual verdict.

| # | run, context | task | what the model wrote | typed operation | after |
|---:|---|---|---|---|---|
| 1 | 27B compact | signup-form | `""` for a `String` | text literal | **passes** |
| 2 | 27B compact | search-filter | `""`; `collect::<Vec<&str>>()` over `&&str` | literal, `filter_contains` | **passes** |
| 3 | 27B compact | tip-split | `""`; `pad_start`, which Rust does not have | literal, `decimals: 2` | **passes** |
| 4 | 27B compact | unit-converter | `""`; `unwrap_or_else` with a zero-argument closure on a `Result` | literal, `parse_number` with a fallback | **passes** |
| 5 | 27B compact | city-guide | `v.push(..)`, but the closure binds `n` | `insert_unique` | **passes** |
| 6 | 27B compact | feedback-form | `""`; `set("Please complete the form")` | literals | fails: `status` is fixed text |
| 7 | 27B retrieval | city-guide | `v.push(..)`; then `DETAILS[selected.get().unwrap()]` panics | `insert_unique`, `lookup` | **passes** |
| 8 | 27B retrieval | unit-converter | `""`; then parses without trimming | literal, `parse_number` | **passes** |
| 9 | 27B retrieval | tip-split | `""` | literal | fails: `Tip: 15%` is fixed text |
| 10 | 27B retrieval | feedback-form | `""`; `set("Please complete the form")` | literals | fails: `status` is fixed text |
| 11 | grammar compact | signup-form | `""`; a `String` set into an `Option<String>`; `let ..; ..` on one line | literal, `template`, `message_if` | **passes** |
| 12 | grammar compact | feedback-form | `""` | literal | fails: `status` is fixed text |
| 13 | grammar retrieval | feedback-form | `""` | literal | fails: `status` is fixed text, no message when incomplete |
| 14 | grammar retrieval | tip-split | `""`; then parses without trimming | literal, `parse_number` | **passes** |
| 15 | grammar retrieval | search-filter | `""`; `FRUITS` never declared | none; a typed reference becomes a named refusal | not tested |
| 16 | 7B compact | repair | unescaped quotes in `format!` broke the JSON | `template` | not tested |
| 17 | 7B compact | unit-converter | the same | `template`, `parse_number` | not tested |
| 18 | 7B retrieval | tip-split | the same | `template`, `decimals: 2` | not tested |
| 19 | 7B retrieval | feedback-form | a bare `format!(..)` as a JSON value | `template` | not tested |
| 20 | 7B retrieval | counter | `*n += 1` as the value of `set` | `increment` | not tested |
| 21 | 7B compact | pantry-list | two statements in one `update` (P504); also an empty `then` (P401) | `push`, `clear` | not tested |
| 22 | 7B retrieval | pantry-list | the same | `push`, `clear` | not tested |

Related gaps, same cause at one remove:

| # | run, context | task | what the model wrote | change |
|---:|---|---|---|---|
| 23–25 | 27B compact and retrieval, 27B retrieval | pantry-list (twice), search-filter | an expression where `derived_rows.count` wants a number | rows without a caller-supplied count |
| 26–28 | 7B | tip-split, unit-converter, feedback-form | `{:.2}`, `{:.1}`, `{status}` in `format` | named holes and `decimals` |

## Not caused by raw Rust (24)

| group | plans | cause |
|---|---:|---|
| grammar: state or list used but never declared | 5 | **our schema**, see below |
| grammar: grid with neither `columns` nor `min_item_width` (P316) | 4 | **our schema** |
| grammar: repeated `test_id` | 1 | model |
| grammar: cut off at the token limit while repeating one action | 1 | model |
| grammar: builds, fails acceptance | 2 | model |
| 7B: `columns: [1]` where three numbers are needed | 5 | model; the prompt shows `[1, 2, 3]` but never says three are required |
| 7B: `else` beside `if`, a node used as an action, an invented node | 3 | model; `else` is a real gap in the format |
| 7B: `${MEMBERS}` in a grid (P317) | 1 | model |
| 7B: builds, fails acceptance | 2 | model |

## What our side contributed

1. **The prompt never says a `String` needs an owned value.** Its only `initial` example is `"0"` for an `i32`.
   `""` appears in 13 of the 15 failed builds of the two 27B runs.
2. **The prompt teaches the wrong closure name.** The only closure it shows is `name.with(|v| ..)`; `update` gets
   the example `*n += 1` and no mention that the value is called `n`. The 27B wrote `v.push` in all four plans
   that push. `scion compose --schema` does document `n`.
3. **The grammar schema forced children before state.** It requires only `schema_version`, `screen` and
   `children`, and the server emits required fields first. All 38 parsable grammar answers put `children` before
   `state` and `constants`; no unconstrained answer did. All 5 undeclared-name plans and probably #15 follow
   from this. It also requires neither grid width, which fits the 4 P316 plans.
4. **The renderer copies `initial` and `set` values as written**, without fitting them to the declared type.
5. **A hidden child is still evaluated.** `show_when` hides its child and does not unmount it, so an `unwrap()`
   inside a hidden branch panics at start. The prompt does not say so.
6. **The frozen validator had two faults** that did not decide any result: it accepted `let ..; ..` on one line,
   which does not compile (now P504), and it read the `$` in `Total $0.00` as a placeholder (now fixed).

## Deterministic or custom

Scion can generate the Rust for these from typed fields. Every one was needed by at least one benchmark task.

| area | operations |
|---|---|
| state | typed literals, increment and decrement with bounds, toggle, clear, copy, keep the larger |
| collections | push trimmed text, insert if absent, clear, length, is empty, filter by text, rows for all items |
| text | template with named values, fixed decimals |
| conditions | empty, equals, compare, contains, minimum length, all / any / not, `else` |
| navigation | select an item, go back, look up the selected item with a fallback |
| events | the action list on a button; a text change needs no action |
| forms | message while a rule is broken, submit when all rules hold |
| derived values | parse a number with a fallback, + − × ÷ and rounding over numbers |

These need custom Rust: domain algorithms, unusual parsing or rounding, sorting by a computed key, async and
network work, storage, native views, and anything that shares logic with other modules. No benchmark task
needs one, so the benchmark says nothing about how often real screens do.
