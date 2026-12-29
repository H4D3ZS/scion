# Proposal: Semantic Compose

SCION-AGENTIC-05.6, 2026-12-27. **A proposal. Nothing here is implemented.** The evidence is in
[RAW_EXPRESSION_FAILURE_ANALYSIS.md](RAW_EXPRESSION_FAILURE_ANALYSIS.md).

## The idea

Today a plan has typed nodes, but its values, conditions and updates are strings of Rust. That is where the 27B's
plans fail to build. Semantic Compose replaces those strings with typed operations that Scion turns into Rust.

It stays inside `scion compose`: same command, same MCP tool, same output of plain Rust that the project
owns. No runtime, interpreter, service or new dependency.

## Format: `schema_version: 2`

**A JSON value is a literal. Rust must be marked.** Version 1 plans keep working unchanged.

```json
{
  "schema_version": 2,
  "screen": { "title": "Pantry" },
  "state": [
    { "name": "draft", "type": "String", "initial": "" },
    { "name": "items", "type": "Vec<String>", "initial": [] }
  ],
  "children": [
    { "kind": "text_input", "state": "draft", "label": "Item", "test_id": "item" },
    { "kind": "button", "label": "Add", "test_id": "add", "on_tap": [
      { "if": { "not": { "is_blank": "draft" } },
        "then": [ { "push": { "state": "items", "value": { "trimmed": "draft" } } }, { "clear": "draft" } ] } ] },
    { "kind": "button", "label": "Clear", "test_id": "clear", "on_tap": [ { "clear": "items" } ] },
    { "kind": "reactive_text", "template": "{count} items", "with": { "count": { "len": "items" } }, "test_id": "count" },
    { "kind": "show_when", "when": { "is_empty": "items" }, "child": { "kind": "text", "text": "Nothing yet" } },
    { "kind": "rows", "of": "items", "max": 12 }
  ]
}
```

### Operations

| group | form | renders to |
|---|---|---|
| literal | `""`, `15`, `true`, `null`, `[]` | a value of the declared type: `String::new()`, `15.0`, `None`, `Vec::new()` |
| state | `set`, `increment {by, max}`, `decrement {by, min}`, `toggle`, `clear`, `keep_max {state, of}` | `.set(..)` or `.update(\|n\| ..)` |
| collections | `push`, `insert_unique`, `len`, `is_empty`, `filter_contains {of, query}` | `Vec` calls with the right ownership; the filter trims and ignores case |
| text | `template` + `with`, `trimmed`, `chars`, `decimals` | `format!`, with quotes and braces escaped |
| conditions | `is_blank`, `is_empty`, `is_some`, `equals`, `less`, `at_least`, `contains`, `all`, `any`, `not` | a `bool` expression |
| branches | `if`, `then`, `else` | `if .. { .. } else { .. }` |
| navigation | `select {state, index}`, `clear`, `lookup {in, at, or}` | `Some(i)`, `None`, a checked `.get(i)` that cannot panic |
| forms | `message_if {when, text}` | `Option<String>` for `form_field.error` |
| numbers | `parse_number {of, positive}`, `add`, `sub`, `mul`, `div`, `round`, `or` | trimmed parse to `Option<f64>`, arithmetic carried through it |
| escape | `{ "rust": ".." }` | the Rust as written, checked as in version 1 |

Scion picks `.get()` or `.get_untracked()` from where the operation sits. The author never chooses.

### Checks

Each operation has input and output types, so these become coded problems with a field path instead of
compiler errors: a value of the wrong type, an unknown name, an operation on the wrong kind of state. Two
checks target failures that typed operations do not fix:

- **A state is written but nothing shows or reads it.** This would catch the four `feedback-form` plans that show
  `status` as fixed text.
- **A required choice is missing**, such as either grid width.

`item` should also stop being a reserved state name, by renaming the generated variable.

### Schema for constrained generation

Make `state`, `constants` and `derived` required (they may be empty) and list them before `children`. Express the grid
as exactly one of its two widths. This is a change to a file and can be tested before anything else.

## Coverage

Compared on paper with every expression in the six holdout reference plans and with those the 27B wrote for all 11
tasks: each has a matching operation. No version 2 plan has been written or rendered. This is also a biased sample,
because the operations were chosen after reading those tasks.

## Cost and risks

- **It may fail as a language.** An operation tree is longer than Rust, and a model knows Rust better than it knows
  our names. If tokens per accepted application rise, the design has failed.
- **Scope creep.** The operation list must stay closed. A new one needs a failure from a benchmark or a real
  project, and cannot introduce loops, functions or user-defined operations. Past that point the right answer
  is Rust.
- **Conflict with the project rules.** The guardrails forbid a custom UI language. A plan is a one-time input to a
  code generator, not the application's source, and this must not change.

## Order of work, each step gated by a measurement

| step | change | continue if |
|---|---|---|
| 0 | Reorder the grammar schema, state `n`, owned text and three columns in the prompt. No Scion code. | always; it sets the fair baseline |
| 1 | Typed literals, `else`, rows without a count, the two checks | builds rise over step 0 |
| 2 | Conditions, text, collections, `lookup` | acceptance on **new** unseen tasks rises over step 1 |
| 3 | Numbers and forms | the same |

Rules for the measurement:

- Write new unseen tasks before step 1. The current six informed this design and no longer count as unseen.
- Run each step on whole files, version 1 and version 2, with the same number of turns for each.
- Use several seeds per task. One sample at temperature 0 cannot separate small differences.
- Stop if step 2 does not beat step 0 on unseen tasks, or if it costs more tokens per accepted application.

Step 0 comes first because the prompt and schema caused part of what Semantic Compose is meant to solve.
