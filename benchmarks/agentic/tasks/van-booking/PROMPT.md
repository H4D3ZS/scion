# Book a van in three steps

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a booking form in three steps. Only the current step is visible, and a label
`step` (`test_id`) reads `Step <n> of 3`.

- Step 1 has the inputs `name` and `age`, step 2 the inputs `pickup` and `return` (days of the month) and
  a switch `insurance`, off at first (all `test_id`s; tapping the switch turns it on or off).
- The button `next` (`test_id`) goes from step 1 to 2 and from 2 to 3. If an input is wrong, the step
  stays and its error is visible: `Enter the driver's name` for a blank name,
  `Drivers must be 21 to 80 years old` for the age, `Pick-up must be a day from 1 to 30`, and
  `Return must be a later day, up to 31` if the return day is not after the pick-up day. Numbers are
  whole. No error is visible before `next` is tapped, or for an input that was right when it was tapped.
- The button `back` (`test_id`) returns from step 2 or 3 to the step before. Everything entered is kept,
  and step 3 always shows what was entered last.
- Step 3 has the labels `summary-driver` reading `<name>, <age> years old` (the name without surrounding
  spaces), `summary-days` reading `Day <pick-up> to <return>, <n> days` (`1 day` for one) and `cost`
  reading `Cost $<amount>` (`test_id`s). The number of days is the return day minus the pick-up day. A
  day costs $45, but every seventh day is free. Insurance adds $8 for each day, free ones too.
- The button `confirm` (`test_id`) on step 3 replaces the steps with `Booked for <name>` and a button
  `new-booking` (`test_id`), which goes back to step 1 with everything empty and the insurance off.
