# Semantic Compose

A plan for `scion compose` with `"schema_version": 2` describes values, conditions and updates as typed operations.
Scion checks the types and writes the Rust. Version 1 plans, which hold Rust in strings, work as before.

```sh
scion compose --schema --v2            # the format
scion compose --example counter --v2 --json
scion compose --json-schema            # for tools that constrain generation
scion compose --plan plan.json --out crates/features/home/src/screens/home.rs
```

A plan is input to a code generator. The Rust it writes is the application's source; there is no runtime,
interpreter or new dependency, and nothing of this is in an app binary.

What each operation accepts, does and refuses is fixed in [the operation contract](SEMANTIC_COMPOSE_CONTRACT.md).

## How it is built

| part | file | job |
|---|---|---|
| tables | `crates/scion-cli/src/semantic/types.rs` | types, and the name and fields of every node, action and operation |
| values | `semantic/values.rs` | types and renders values and conditions |
| custom Rust | `semantic/source.rs` | finds reads and changes of state in Rust source, and whether it can be placed |
| plan | `semantic.rs` | checks nodes and actions, lowers the plan to version 1, finds state that is never used |
| format | `semantic/schema.rs` | the guide and the JSON Schema, both written from the tables |
| rendering | `compose.rs` | the version 1 renderer, file ownership, atomic writes, diffs |

Validation, the guide and the JSON Schema read the same tables, so they cannot disagree about a name or field.

## Rules

- A JSON value is a literal and takes the type it is given to: `""` becomes `String::new()`, `15` in an `f64` becomes
  `15.0`, `null` becomes `None`.
- In `of`, `query`, `at`, `when` and operand lists, a text is a name. In `value`, `then`, `else` and `or`, a text is a
  literal, and `{ "state": "x" }` reads a state. A literal that equals a declared name is refused (P705), because it is
  nearly always a mistake.
- Scion chooses `.get()` or `.get_untracked()`, and borrows where it can.
- A derived value is not current in a handler after its input was changed there, so reading it is refused (P708).
- A state the screen never shows or reads is refused (P707).
- `rows` needs no count.

## Capability matrix

| area | operations | not supported |
|---|---|---|
| state | typed literals, `set`, `increment`, `decrement`, `toggle`, `clear`, `keep_max` | structs, enums, numeric lists |
| lists of text | `push`, `insert_unique`, `clear`, `len`, `is_empty`, `contains`, `filter_contains`, `rows` | removing one element, sorting, a control per row, joining |
| text | `template`, `trimmed`, `chars`, `decimals` | patterns, replacing, splitting |
| conditions | `is_blank`, `is_empty`, `is_some`, `equals`, `less`, `at_least`, `contains`, `all`, `any`, `not`, `if`/`then`/`else`, `passes` | |
| numbers | `parse_number`, `add`, `sub`, `mul`, `div`, `round`, `or` | rounding down or up, remainder |
| forms | `field` with `required`, `min_len`, `max_len`, `email`, `number`, `same_as`, submitted by `passes`; `form_field` with `message_if` for an error worked out by hand | a rule of its own, a field that is not text |
| navigation | `select`, `lookup`, `clear` with `show_when` | routes, tabs, passing a value to another screen |
| nodes | the 15 of version 1, `derived_rows` now `rows` | reactive button labels, motion, columns that span |
| platform | `haptic` | storage and other SDK modules, native views |

For the rest there is `{ "rust": "..", "type": ".." }` as a value or `{ "rust": ".." }` as an action. This is an
escape hatch, not a typed operation. Scion checks that the source can be placed, that it reads and changes state where
that is allowed, and that it does not read a derived that is no longer current. It writes the type into the code, so the compiler
refuses a value of another type. It does not know what the source does, and lists each place under `custom` in the result.
Such a screen is verified by the build and its tests, not by the plan.

The operation list was fixed in [the proposal](SEMANTIC_COMPOSE_PROPOSAL.md) before the unseen tasks were
written. A new operation needs a failure from a benchmark or a real project. `field` and `passes` are the two added
since: the Finance Lab writes a checked form on five screens, and a plan could describe one field's message at a time but
not a form that submits. They came after the benchmark was measured, so they are not in its totals; see
[the contract](SEMANTIC_COMPOSE_CONTRACT.md#what-this-does-not-show).

## Problems

Each problem has `code`, `at`, `field`, `expected`, `alternatives` and `fix`. Version 2 adds:

| code | meaning |
|---|---|
| P506 | custom Rust that cannot stand in generated code: something not closed, a text over several lines, a `return` |
| P507 | custom Rust that changes state outside an action, or changes a derived |
| P700 | unknown operation |
| P701 | wrong type |
| P702 | unknown name |
| P703 | an operation has a missing or unknown field |
| P704 | custom Rust whose type is not known |
| P705 | a literal text that equals a declared name |
| P706 | a template hole without a value, or a value without a hole |
| P707 | state or a derived value that nothing uses |
| P708 | a derived value read before it is declared, or after its input changed, in custom Rust too |
| P709 | an unknown node kind or field, or a missing one; an operation that a grid item cannot hold |
