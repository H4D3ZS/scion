# Semantic Compose: operation contract

What each typed operation of a version 2 plan accepts, does and refuses. The generator, its tests and any second
interpreter are judged against this page. Where the generator and this page differ, one of them has a defect.

[Semantic Compose](SEMANTIC_COMPOSE.md) explains how plans are written. This page only fixes the behaviour.

A plan that compiles is not thereby correct. Each operation has two separate coverage columns in
[Coverage](#coverage): whether its Rust is compiled, and whether its behaviour is compared with an expected result.

## 1. Values

### 1.1 Types

| type | state | derived | shown by `{ }` or `value` |
|---|---|---|---|
| `i32` `i64` `u8` `u16` `u32` `u64` `usize` | yes | yes | decimal digits |
| `f32` `f64` | yes | yes | shortest digits that give the number back; no `.0` for a whole number; `NaN`, `inf`, `-inf` |
| `bool` | yes | yes | `true` or `false`, in a template only; as the `value` of a `reactive_text` it is P701 |
| `String` | yes | yes | itself |
| `Option<String>` | yes | yes | no: P701, use `or` |
| `Option<usize>` | yes | yes | no: P701, use `lookup` or `or` |
| `Option<f64>` | no (P204) | yes | no: P701, use `or` |
| `Vec<String>` | yes | yes | no: P701, use `len`, `lookup` or `rows` |
| constant list of texts | no | becomes `Vec<String>` | no |

`usize` is 64 bits on every supported device. `-0` and `0` are the same number: which of the two is shown is not
specified.

### 1.2 Names and literals

- **Operand position** (`of`, `query`, `at`, `in`, `when`, `by`, `max`, `min`, `index`, the elements of `add`, `sub`,
  `mul`, `div`, the first element of `or`, the values in `with`): a JSON text is a **name**, of a state, an earlier
  derived or a constant list. An unknown name is P702. A derived declared later is P708.
- **Value position** (`value` of an action or of a comparison, `then`, `else`, `text` of `message_if`, `or` of `lookup`,
  the second element of `or`, `initial`): a JSON text is a **literal** where a `String` or `Option<String>` is expected. A
  literal equal to a declared name is P705. `{ "state": "x" }` reads a name, `{ "text": "x" }` is the literal.
  Where another type is expected, a JSON text is a name.
- The `value` of a `reactive_text` is an operand. The `value` of a derived is a value of any type. Where no type is asked for (that `value`, and `then` or `else` of an `if` in operand position), a
  JSON text is a literal, under the same rule.
- Custom Rust without `type` takes the type asked for: in `initial`, `set`, `by`, `max`, `min`, `keep_max.of`, `else`, conditions, and
  wherever a `String` or `Option` value is expected in value position. In any other operand position, and in `index`, it is P704.
- A JSON number takes the type of the place it is given to. In that type it must be exact in range: a fraction or a value
  out of range for an integer is P701, and so is a value that is not finite as `f32`. With no type asked for, a number with
  a fraction is `f64` and one without is `i32`, so one beyond `i32` is P701 there. An operand of an operation or a
  comparison is not such a place: it follows 2.1. `2.0` is accepted where an integer is expected, but among operands it is a literal with a fraction.
- `null` is only for `Option` types; elsewhere P701.
- `$item` as a whole operand or value is the current element inside a grid `item`; outside a grid it is P305.

### 1.3 Conversion

Where a value of one type is put where another is expected:

| from | to | result |
|---|---|---|
| any integer | `f64`, `f32` | nearest representable number |
| `f32` | `f64` | exact |
| `f64` | `f32` | nearest `f32`; may become infinite |
| integer | integer type that holds every value of it | exact |
| `u8` `u16` `u32` `u64` `usize` | any other integer type | exact when it fits, else the **largest value of the target** |
| signed integer | narrower or unsigned integer | P701 |
| float from `round`, or from whole operands | integer | exact when it fits, else the nearest limit of the target; `NaN` gives 0 |
| other float | integer | P701, `round` is needed |
| `T`, or what converts to `T` by a row above | `Option<T>` | present |
| `Option<T>` | `T` | P701, `or` is needed |
| number, `bool` | `String` | P701, a `template` or `decimals` is needed |

"Whole operands" means: `add`, `sub`, `mul` of operands that are each an integer, a whole literal, or whole themselves;
an `or` or `if` whose two sides are whole.

## 2. Operations that give a value

An operation is an object with exactly one key. Two keys, or an unknown key, is P700. A missing or unknown field is P703.
An operation whose only required field is `of` may be given the operand directly, so `{ "len": "items" }` is
`{ "len": { "of": "items" } }`.

| operation | input | gives | behaviour | refused |
|---|---|---|---|---|
| `state` | a name | its type | the current value | P702 unknown |
| `text` | a text | `String` | that text, unchanged | P706 when it holds `{name}` of a declared name |
| `len` | list | `usize` | number of elements | `String` P701 (use `chars`) |
| `chars` | `String` | `usize` | number of Unicode scalar values | others P701 |
| `trimmed` | `String` | `String` | without leading and trailing Unicode white space | others P701 |
| `decimals` `{of, places}` | number | `String` | exactly `places` digits after the point, rounded to nearest from the exact binary value, ties to even; integers are converted to `f64` first | `places` not 0 to 9 P703; `Option<f64>` P701 |
| `filter_contains` `{of, query}` | list, `String` | `Vec<String>` | elements that contain the query, both lower-cased, the query also trimmed; order kept; an empty query keeps all | P701; inside an action or grid P709 unless it is the whole value of a derived |
| `lookup` `{in, at, or?}` | list; whole number or `Option<usize>`; `String` | `String` | the element at `at` from 0; `or` (default `""`) when `at` is missing, negative or past the end; never panics | `at` a negative literal, a float or a text P701 |
| `message_if` `{when, text}` | condition, `String` | `Option<String>` | the text while the condition holds, else missing | P701 |
| `parse_number` `{of, positive?}` | `String` | `Option<f64>` | the text, trimmed, as a decimal number with optional sign, fraction and exponent (`5.` and `.5` are numbers); missing when it is none or not finite; with `positive: true` also missing at zero and below | P701; `positive` not a bool P703 |
| `round` | number or `Option<f64>` | the same type | nearest whole number, half away from zero; missing stays missing; an integer is unchanged | P701 |
| `or` `[a, b]` | `Option<T>`, `T` | `T` | `a` when present, else `b`; when `a` can never be missing: `a`, with a warning | not exactly two operands P703; `b` of another type P701 |
| `add` `sub` `mul` `[a, b, ..]` | two or more numbers or `Option<f64>` | see 2.1 | from left to right | fewer than two P703; other types P701 |
| `div` `[a, b, ..]` | the same | see 2.1 | from left to right | a literal divisor of zero P701 |
| `template` `{template, with?}` | text with holes | `String` | see 2.2 | see 2.2 |
| `if` / `then` / `else` | condition, two values | the type asked for, else the type of `then` | only the chosen branch is used | without `else`, or with another key, P703; branches of different types P701 |
| any condition | see 3 | `bool` | | |
| `rust` `{rust, type?}` | Rust source | `type`, or the type expected there | see 6 | P704 when the type is not known |

### 2.1 Arithmetic

The type of `add`, `sub` and `mul`, and of a comparison, does not depend on the order of the operands. A literal has no
type of its own here, but one with a fraction counts.

| operands | computed in |
|---|---|
| all of one integer type, whole literals | that type, **saturating** at its limits after each step |
| different integer types | `i64`, saturating; an operand above `i64::MAX` counts as `i64::MAX` |
| integers and a literal with a fraction | `f64` |
| all `f32`, any literals | `f32` |
| only literals, any `Option<f64>`, `f64`, or an integer with a float | `f64` |

- With an `Option<f64>` among the operands the result is `Option<f64>`, missing when any of them is missing.
- `div` is never integer division: integers are divided as `f64`. `f32` by `f32` literals stays `f32`.
- A divisor that is not a literal makes the result `Option<f64>`, computed in `f64`, missing when any such divisor is 0.
- Float results follow IEEE 754 and may be infinite or `NaN`. Only division by zero and `parse_number` are guarded.

### 2.2 Templates

- `{name}` shows the entry of `with`, or else the state or derived of that name. `{name:.2}` shows 0 to 9 digits as
  `decimals` does. `{{` and `}}` are braces.
- Inside a grid `item`, `$item` is the element and `$n` its position from 1. A `$` before anything else is itself.
- A hole takes a number, a `String` or a `bool`; with digits only a number. Else P701.
- Refused with P706: a hole with neither a `with` entry nor a declared name, a `with` entry without a hole, an unclosed
  `{`, digits outside 0 to 9. `$item` or `$n` outside a grid is P305.

## 3. Conditions

A condition is `true`, `false`, the name of a `bool`, or one of these. Anything else is P701. Conditions are also values
of type `bool`.

| condition | input | holds when |
|---|---|---|
| `is_blank` | `String` | it is empty or only white space |
| `is_empty` | `String` or list | it has no characters or elements |
| `is_some` | any `Option` | a value is present |
| `equals` `{of, value}` | two of one type, or two numbers | they are equal; `null` with an `Option` holds when it is missing; a present value equals an equal plain value; lists P701 |
| `less` `{of, value}` | numbers; `of` may be `Option<f64>` | `of` < `value` |
| `at_least` `{of, value}` | the same | `of` >= `value` |
| `contains` `{of, value}` | `String` or list; `String` | the text contains it, with case; or an element is equal to it |
| `all` `[..]` / `any` `[..]` | conditions, at least one (else P703) | every one / at least one holds |
| `not` | a condition | it does not hold |
| `passes` | `form`, on a screen with `field` nodes | every field has checked its rules and none failed; see 5.4 |

`max`, `min` and `keep_max` with a `NaN` on one side give the other side.

Numbers are compared in the type of 2.1, so an integer above `i64::MAX` counts as `i64::MAX` against another integer type.
A comparison with a missing number does not hold, and neither does one with `NaN`; `not` of it therefore does.
`value` of a number comparison may not be an `Option` (P701).

## 4. Actions

Actions stand in `on_tap` and run in order; each sees the changes of those before it. A derived is only recomputed after the
handler, so reading one after its input was changed is P708. An input changed in either branch of an earlier `if` counts as
changed, whichever branch ran. `state` must name a state (else P702). Input conversion
follows 1.3.

| action | state | other input | effect | refused |
|---|---|---|---|---|
| `set` `{state, value}` | any | value of its type | the state becomes the value | P701 |
| `increment` `{state, by?, max?}` | number | numbers; `by` is 1 when left out | adds, saturating for integers, then lowers the result to `max` | P701 |
| `decrement` `{state, by?, min?}` | number | numbers | subtracts, saturating, then raises the result to `min` | P701 |
| `toggle` | `bool` | | the opposite | P701 |
| `clear` | `String`, `Vec<String>`, any `Option` | | `""`, no elements, missing | numbers and `bool` P701 |
| `keep_max` `{state, of}` | number | number | the larger of the two | P701 |
| `push` `{state, value}` | `Vec<String>` | `String` | appends | P701 |
| `insert_unique` `{state, value}` | `Vec<String>` | `String` | appends unless an equal element is there | P701 |
| `select` `{state, index?}` | `Option<usize>` | whole number, converted to `usize` by 1.3 | present with `index`, or with the position of the grid item from 0 | no `index` outside a grid P703; P701 |
| `haptic` `{style}` | | `Light` `Medium` `Heavy` `Rigid` `Soft` | no effect on state; the application must hold the haptics module (`scion add haptics`), and a warning says so | P402 |
| `if` / `then` / `else?` | | condition, actions | the actions of one branch | empty `then` P401; another key P703 |
| `rust` | | Rust source | see 6 | |

`increment` with `max` also lowers a state that was above `max` before, and `decrement` with `min` raises one that was below.

## 5. Nodes

A missing or unknown field, or an unknown kind, is P709. `text`, `label`, `placeholder` and `test_id` are fixed texts: a
`{name}` of a declared name in them is P706, `$item` and `$n` outside a grid are P305. A `test_id` is used once in a plan
(P303), is not blank (P302), and inside a grid carries `$n` or `$item` (P322). A `style` is `title`, `headline`,
`body` or `caption` (P304), a `gap` is `s`, `m` or `l` (P103).

| node | input and state | behaviour | refused |
|---|---|---|---|
| `text` | `text` | shows it | |
| `reactive_text` | `template` with `with`, or `value`: a number or `String` operand | always shows the current value | both or neither P709; P701 |
| `button` | `label`, `on_tap` | a tap runs the actions | blank label P309; variant P310 |
| `text_input` | a `String` state | shows the state; typing sets the state to the exact text; a change by an action is shown | other state P301, unknown P300 |
| `toggle` | `label`, a `bool` state | a tap on the row gives the opposite | blank label P309; other state P301, unknown P300 |
| `stepper` | a `u8` state, `min`, `max` whole numbers 0 to 255 | see 5.1 | `min` not below `max` P312; other state P301, unknown P300; limits out of 0 to 255 P709 |
| `form_field` | `label`, `control`, `error?` | see 5.2 | blank label P309; P701 |
| `field` | `name`, `label`, `rules` of at least one, `placeholder?`, `password?` | see 5.4 | name not an identifier P312, already a state or derived P313; blank label P309; no rules P314; a rule whose message is blank P315; `same_as` of something that is not a field P316; an unknown rule or one without its `message` P709 |
| `card` `column` `row` | `children`, at least one | in order | none P313 |
| `spacer` | | takes free space | |
| `grid` | `items`: a constant list; `item`: a node; `columns` or `min_item_width` | the node once per element, in order | not a constant list P317; both or neither of the widths P316; a column count of 0 P314; a width not above 0 P315 |
| `show_when` | `when`: condition; `child` | the child is visible exactly while the condition holds; state inside is kept while hidden | |
| `rows` | `of`: list; `max?` 1 to 200; `style?` | see 5.3 | P701; `max` 0 or above 200 P319, not a whole number from 0 P703 |

`columns` is three numbers, for compact, medium and expanded width. A filter inside a grid `item`, and any other operation there
that needs a derived of its own (`rows` of a constant list, `error` with `message_if`) and uses `$item`, `$n` or Rust that names
`item` or `i`, is P709: only a value that is the same for every element can be computed outside the grid.

### 5.1 Stepper

- Three parts: a control labelled `Decrease`, the state as decimal digits, a control labelled `Increase`.
- `Decrease` sets the state to the larger of `min` and the state less 1; `Increase` to the smaller of `max` and the state
  plus 1. Neither passes 0 or 255.
- An `initial` number outside the limits is refused with P312. One written in Rust is not checked against them.
- After that the limits bind taps only. An action can put the state outside them, and it is shown as it is; the next tap
  brings it back to a limit or closer.

### 5.2 Form field

- `control` is a `text_input`, a `toggle` or a `stepper`; another kind is P709.
- `error` is an `Option<String>` operand: `message_if` or a name; `null` is P701. A `String` counts as always present.
- The label is always visible. The message is visible while the error is present and not `""`, and shows its current text.
- The error changes nothing else: input stays possible.

### 5.3 Rows

- One text per element, in order, each visible while the list has that element.
- The limit is `max`; without it, the number of elements when it is known (a constant, or a filter of one), else 50 with a
  warning. Elements past the limit are not shown. With a known list longer than the limit there is a warning.
- Inside `show_when` the rows follow both the condition and the list.
- Elements that are the same are shown each time. An element that is `""` is an empty, visible row.

### 5.4 Checked field

- A `field` is a labelled input that holds its own text and its own message. Its `name` is the name the text is read by
  anywhere in the plan, as a `String`: in a handler untracked, elsewhere reactively.
- `rules` run in the order they stand, over the trimmed text, and the first that fails is the message shown. A value that
  is empty breaks no rule but `required`, so an optional field with a format rule stays optional. `min_len` and `max_len`
  count characters; `email` asks for one `@`, something before it, a dotted host and no spaces; `number` parses as a
  decimal; `same_as` compares with another field's trimmed text.
- A field shows no message until it is checked. `{ "passes": "form" }` checks every field of the screen, shows the message
  of each that failed, and holds when none did. It is an action's condition only: in a value or a `show_when` it is P709,
  because it changes what is on the screen.
- There is one form per screen, made of every `field` in it, in the order they stand. `passes` without a field is P702,
  and a screen with fields that no handler asks is accepted with a warning: its rules would never show a message.

## 6. Custom Rust

`{ "rust": "..", "type": ".." }` as a value, `{ "rust": ".." }` as an action. This is the boundary of the guarantee:

- Scion keeps the source as it is written and lists its path under `custom`. Three things change where it stands, never what it
  does: a `;` at the end of an action is dropped, a comment after the last line moves above the source, and the source is indented.
- It is refused when it holds no code (P500), when it names `cx` (P501), creates state (P502), reads with `.get()` in an action
  (P503) or untracked outside one (P505), or when a value ends in `;` or is a `let` alone (P504).
- It is refused with P506 when it cannot stand inside generated code: a bracket, text or comment that is not closed, a text over
  several lines, or `return` in anything but the last action of a handler.
- A value may not change a state: `.set(`, `.set_if_changed(` or `.update(` on a name of the plan outside an action is P507. In an
  action, a derived cannot be written at all (P507).
- `type`, or the type the place asks for, is written into the generated code as `let value: T = ..`. A value of another type is a
  compile error of the application, never a silent conversion. Scion itself does not find it.
- A name of the plan in it counts as used. P708 holds inside the source too, in the order of the text: a derived may be read before
  its state is changed, and not after. The check reads the source without compiling it, so where it cannot tell it assumes the
  worst: in a loop, `fn` or stored closure the order does not count, and a state given to a function or to another
  name counts as changed. A change made by a function that is not given the state is not seen.
- In `initial` it may not name another state or a derived (P702).
- What it does is not verified by Scion. A plan with entries in `custom` is verified by its build and its tests only.

## 7. The whole plan

- A state or derived that nothing reads is P707. A name used twice is P202, a reserved one P201, one of the Scion prelude P206.
- Reading `initial` from another state is P702.
- The same plan gives the same source, byte for byte, whatever the order of keys in its objects.
- A refused plan writes no file and exits with 1; every problem carries a code.

### Generated source

Every accepted plan without custom Rust, in an application that holds the modules named in its warnings, gives Rust that
compiles without errors, is safe, uses only the public Scion API, holds no macro
beyond `format!` and `vec!`, never panics on any input, uses tracked reads in what is shown and untracked reads in
handlers, and never reads a signal inside its own update.

## 8. Not supported

Refused rather than approximated: structs, enums and lists of numbers as state (P204); removing, sorting or joining
list elements, replacing or splitting text, remainder, floor and ceiling (P700); a control per list element, reactive button
labels, columns that span, motion, routes, storage and other SDK modules, native views (P709). What custom Rust can say is
section 6.

## Coverage

Measured on 2026-12-27 by a second interpreter written from this page only, without reading the generator. It composes a
plan, builds it, works out every text the screen should show, and compares after the start and after each tap or entry.
81 plans were driven this way: 41 written per operation, 40 made at random. The totals are in
[the report](AGENTIC_06_REPORT.md).

- **Generated source must**: what the Rust of the operation has to satisfy, whatever its exact form.
- **Compiled**: places in those plans / number of plans. All of them compile.
- **Behaviour**: whether the shown result was compared. *Compared* means no difference was found.
- **Damage noticed**: one place of the generated Rust was changed at a time, and the comparison ran again; noticed / tried. What
  was not noticed is often a change that makes no difference for that input, but it was not checked one by one. A low share is
  weak evidence, and `-` means that no change was made for this operation alone.

### Values

| operation | generated source must | compiled | behaviour | damage noticed |
|---|---|---|---|---|
| `state` | read tracked in what is shown, untracked in a handler | 971 / 61 | compared | tracked to untracked 22 of 184; **untracked to tracked 0 of 68: no visible effect** |
| `text` | be a literal with every special character escaped | 268 / 50 | compared | 55 of 101 |
| `len` | count without copying the list | 279 / 58 | compared | 23 of 30 |
| `chars` | count characters, not bytes | 50 / 27 | compared | 9 of 9; bytes 7 of 29 |
| `trimmed` | trim Unicode white space | 56 / 30 | compared | 7 of 55, with the other places that trim |
| `decimals` | fix the number of digits | 143 / 28 | compared | one more 46 of 52, one less 45 of 52 |
| `filter_contains` | lower-case both sides, keep the order | 69 / 37 | compared | other case on one side 10 of 20 |
| `lookup` | never index directly | 357 / 52 | compared | another position 15 of 30; default lost 14 of 30, with `or` |
| `message_if` | evaluate the text only while the condition holds | 77 / 35 | compared | 2 of 4 |
| `parse_number` | refuse what is not finite | 500 / 50 | compared | finite check left out **5 of 40**; `positive` with zero **2 of 40** |
| `round` | round half away from zero | 329 / 54 | compared | left out 15 of 43; half to even 12 of 43 |
| `or` | always give a default, never unwrap | 1054 / 64 | compared | default changed 22 of 40 |
| `add` | saturate in the type of 2.1 | 349 / 55 | compared | subtracts 68 of 89; wraps **91 of 317** |
| `sub` | the same | 558 / 58 | compared | adds 49 of 53; wraps **65 of 220** |
| `mul` | the same | 516 / 55 | compared | adds 38 of 54; wraps **27 of 105** |
| `div` | check every divisor that is not a literal | 151 / 40 | compared | check reversed 48 of 60; always true 21 of 60 |
| mixed whole numbers | convert to `i64` with a limit, never with `as` | with the above | compared | limit to 0 175 of 321; every operator and side noticed at least once |
| `template` | be one `format!` | 813 / 59 | compared | with `text` and `decimals` |
| `if` | evaluate one branch | 329 / 48 | compared | swapped 74 of 92 |
| `rust` | keep the source, give it its declared type | 1362 / 35 | compared for the sources in the suite | 793 of 1,384; it says nothing about other sources |

### Conditions

| operation | generated source must | compiled | behaviour | damage noticed |
|---|---|---|---|---|
| `is_blank` | trim first | 46 / 30 | compared | 6 of 10 |
| `is_empty` | not trim | 52 / 35 | compared | 18 of 18, with `is_blank` |
| `is_some` | test presence, not content | 165 / 26 | compared | 57 of 57; `is_none` 10 of 10 |
| `equals` | compare in the type of 2.1 | 407 / 48 | compared | 76 of 108 |
| `less` | be false for a missing number or `NaN` | 291 / 34 | compared | also when equal **11 of 117**; reversed 64 of 78 |
| `at_least` | the same | 169 / 25 | compared | not when equal 41 of 77 |
| `contains` | keep the case | 65 / 30 | compared | opposite 11 of 11; start only 4 of 11 |
| `all` / `any` | stop at the first that decides | 190 / 21, 148 / 16 | compared | swapped 34 of 96 / 42 of 83 |
| `not` | wrap the whole condition | 222 / 33 | compared | left out 108 of 113 |

### Actions

Every action must read untracked, and must not read a signal inside its own update.

| operation | generated source must | compiled | behaviour | damage noticed |
|---|---|---|---|---|
| `set` | work out the value before writing | 693 / 62 | compared | left out 26 of 30 |
| `increment` `decrement` | saturate, then apply the limit | 285 / 46, 193 / 44 | compared | with `add` and `sub`; limit left out 28 of 52 |
| `toggle` | invert the stored value | 57 / 31 | compared | left out 16 of 17 |
| `clear` | write the empty value of the type | 44 / 27 | compared | left out 11 of 11 |
| `keep_max` | compare with the stored value, in its type | 130 / 32 | compared | limit left out, as above |
| `push` | append | 66 / 27 | compared | left out 27 of 28; at the front 23 of 28 |
| `insert_unique` | look before appending | 46 / 28 | compared | left out 36 of 44; reversed 38 of 44 |
| `select` | convert without failing | 28 / 22 | compared | 1 of 1 |
| `haptic` | call the haptics module, and nothing else | **0** | **not compared** | - |
| `if` | run one branch | 87 / 41 | compared | reversed 28 of 29 |
| `rust` | stand alone as one step | 82 / 34 | compared for the sources in the suite | in the row above |

`haptic` stands in 6 driven plans, but the call was replaced by nothing there: the test application has no haptics module. Unit
tests check its text and its warning only.

### Nodes

| node | generated source must | compiled | behaviour | damage noticed |
|---|---|---|---|---|
| `text` `reactive_text` | read inside the closure, so that it updates | 342 / 81, 4864 / 77 | compared | with the values |
| `button` | bind its own handler | 1102 / 65 | compared | label 65 of 65 |
| `text_input` | bind the state both ways | 121 / 42 | compared | another state 14 of 14 |
| `toggle` | bind the state both ways | 121 / 43 | compared | another state 22 of 24; label 22 of 24 |
| `stepper` | keep both limits | 110 / 40 | compared | limits swapped 49 of 51; one off 108 of 169; another state 49 of 50 |
| `form_field` | show the current error | 85 / 37 | compared | no error 15 of 21; another 18 of 22; label 22 of 22 |
| `card` `column` `row` `spacer` | keep the order | 21 / 19, 26 / 18, 23 / 19, 3 / 3 | order compared; **position and size not** | - |
| `grid` | build the node once per element | 71 / 35 | texts compared; **columns not** | - |
| `show_when` | hide, not remove | 343 / 51 | compared | never hides 29 of 30; reversed 89 of 90 |
| `rows` | not index past the end | 209 / 47 | compared | shifted 38 of 42; one fewer 29 of 44; one more **17 of 42** |

### What this does not show

- `field` and `passes` (5.4). They were added on 2026-12-28, after this measurement, because the Finance Lab needed a
  checked form on five of its screens and a plan could only describe one field at a time. Neither was driven by the second
  interpreter; both are covered by the unit tests of the generator and by the generated screen that
  `examples/scion-finance/tests/composed_form.rs` compiles and mounts. The 81 driven plans and the totals in
  [the report](AGENTIC_06_REPORT.md) are the frozen earlier vocabulary and were not re-run.

- That a plan does what a person asked for. That is the acceptance test of the task.
- Layout, colour, size, `style`, `variant` and native controls: the screens were driven in the headless test host, not on a device.
- Whether a handler reads tracked. The rule holds in the generated source, but breaking it changes no text.
- Behaviour of custom Rust that is not in the suite.
- A misreading of this page that both sides share.
