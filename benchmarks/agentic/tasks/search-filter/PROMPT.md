# Live search

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a fruit search over `Mango`, `Banana`, `Calamansi`, `Durian`, `Guava`,
`Papaya`, `Pomelo` and `Rambutan`:

- A text input (`test_id` `query`). As it changes, only the names containing it stay visible,
  ignoring case and spaces around the query. An empty query shows all of them.
- A label (`test_id` `count`) reading `<n> results`.
- `No matches` is visible only when there are none.
