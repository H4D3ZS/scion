# A journal that saves itself

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with one journal entry in a text field `entry` (`test_id`), empty at first.

- The entry is saved on the device by itself, 0.8 seconds after the last keystroke. Continued typing puts
  the save off. The saved entry is there again when the app is restarted.
- A label `status` (`test_id`) reads `All changes saved` while the field holds exactly the saved text, and
  `Unsaved changes` otherwise.
- A label `saves` (`test_id`) reads `Saves: <n>`, the number of saves since the app was started. If the
  field holds the saved text again when the time is up, nothing is saved.
- A label `words` (`test_id`) reads `Words: <n>` for the text in the field, updated with every keystroke.
  Words are separated by spaces or line breaks, any number of them.
- The button `discard` (`test_id`) puts the saved text back into the field.

Time must follow the framework's own clock, not the wall clock: the check moves that clock forward.
