# A timer for interval training

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a timer for three rounds of 20 seconds of work, with 10 seconds of rest after
the first and after the second round.

- A label `phase` (`test_id`) reads `Ready` before the start, then `Work` or `Rest`, and `Done` after the
  third round.
- A label `remaining` (`test_id`) counts down the seconds left in the current phase, rounded up, as
  `<minutes>:<two-digit seconds>`: `0:20` when ready, `0:00` when done.
- A label `round` (`test_id`) reads `Round <n> of 3`. A rest belongs to the round before it.
- The button `start` (`test_id`) starts the timer, and continues it after a pause. While the timer runs, or
  when it is done, it does nothing.
- The button `pause` (`test_id`) stops the countdown where it is. Paused time does not count, and the timer
  keeps its speed however often it is paused and continued. `pause` does nothing if the timer is not
  running.
- The button `reset` (`test_id`) stops the timer and returns everything to how it was before the start.

Time must follow the framework's own clock, not the wall clock: the check moves that clock forward.
