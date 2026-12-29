# Choose cinema seats, with undo

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a seat plan of three rows with four seats each: `A1` to `A4`, `B1` to `B4` and
`C1` to `C4`.

- Each seat has the `test_id` `seat-<name>`, e.g. `seat-A1`. Tapping a free seat chooses it, tapping a
  chosen one releases it. `B2` and `B3` are taken: tapping them does nothing.
- A label `chosen` (`test_id`) reads the chosen seats joined by `, `, sorted by row and number, or
  `No seats chosen`.
- A label `total` (`test_id`) reads `Total $<sum>`. Seats in rows A and B cost $12, seats in row C $15.
- At most four seats can be chosen. Tapping a fifth changes nothing except that
  `You can choose up to 4 seats` appears. It disappears with the next change to the chosen seats.
- Buttons `undo` and `redo` (`test_id`s) take back the last change and repeat a change taken back, for as
  many changes as were made. A change by tapping a seat after an undo leaves nothing to redo. With
  nothing to undo or redo they do nothing.
