# Remove plants, with a question and an undo

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a list of house plants: `Fern`, `Basil`, `Aloe`, in this order from top to bottom.

- Each plant's name is visible as a text of its own. Next to it is a button for removing the plant, with
  the accessibility label `Remove <name>`.
- The remove button first asks `Remove <name>?` in a dialog with the buttons `keep` and `confirm-remove`
  (`test_id`s). Both close the dialog; only `confirm-remove` removes the plant. The question and its
  buttons are not visible otherwise.
- After a removal, `<name> removed` and a button `undo` (`test_id`) are visible for five seconds. `undo`
  puts the plant back between the same neighbours as before, and hides both. Another removal within the
  five seconds replaces the message, starts a new five seconds, and `undo` then brings back only the plant
  removed last.
- When no plant is left, `No plants left` is visible.

Time must follow the framework's own clock, not the wall clock: the check moves that clock forward.
