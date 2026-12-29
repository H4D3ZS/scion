# To-do list that survives a restart

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a to-do list:

- A text input (`test_id` `new-item`) and a button (`test_id` `add`). Adding appends the trimmed
  text as a row and empties the input. Blank text is ignored.
- A label (`test_id` `count`) reading `<n> items` (also for 1: `1 items`).
- A button (`test_id` `clear`) that removes every row.
- The list is saved with the framework's key-value storage, so it is still there after the app
  restarts, and so is having cleared it.
