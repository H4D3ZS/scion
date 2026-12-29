# Football results and the table they make

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

The shell with the three tabs is `crates/app-shell/src/lib.rs`. Replace its tabs with two, `Results` (open at
first) and `Table`. Only the open tab's screen is visible.

- Results lists three matches: 1 `Harbour v Mill`, 2 `Mill v Quarry` and 3 `Quarry v Harbour`. Each has two
  inputs for the goals, `f<match>-home` and `f<match>-away` (`test_id`s, e.g. `f1-home`), empty at first.
- A match counts for the table when both of its inputs hold a whole number, 0 or more. If an input holds
  anything else, a label `error-<match>` (`test_id`) reads `Use whole numbers`; otherwise it is not visible.
  An empty input is not an error, but the match does not count yet.
- Table has the labels `row-1`, `row-2` and `row-3` (`test_id`s) for the first, second and third place, each
  reading `<place>. <team>, <points> pts, <goal difference>`, e.g. `1. Harbour, 6 pts, +3`. The goal difference
  has a `+` or `-` in front, except for `0`.
- A win gives 3 points, a draw 1. Teams are ordered by points, then goal difference, then goals scored, then
  name. The table always follows the inputs, also when a score is corrected or cleared, and the inputs keep
  their text when the tab changes.
