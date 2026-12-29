# Cards that reflow

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with six cards, `test_id` `card-1` to `card-6`, titled `Free`, `Solo`,
`Team`, `Studio`, `Company` and `Campus`.

- On a phone (375 pt wide) they form one column.
- On a tablet (834 pt wide) they form two or more equal columns, filled row by row.
- No card reaches past the edge of the screen at either width.
