# Extend the counter without breaking the app

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

The shell with the three tabs is `crates/app-shell/src/lib.rs`. Extend the app and keep everything it shows
and does now, on all three tabs:

- Above the counter's buttons on the Home tab, the user chooses a step out of `+1`, `+5` and `+10` (visible
  texts to tap; `+1` at first). The increment button reads `Increment (+<step>)` and adds that step. Choosing
  a step does not change the counter.
- Below, a label `history` (`test_id`) reads the last five values the counter changed to, oldest first,
  e.g. `History: 1, 6, 16`, or `No history yet` before the first. A reset is a change to 0, unless the counter
  is 0 already.
- On the Profile tab, a label `lifetime` (`test_id`) reads `Lifetime taps: <n>`: how often the increment
  button was tapped, whatever the step. `Reset` does not change it.
