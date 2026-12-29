# Finish and repair a quiz

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

The Home tab is a quiz somebody left half done: it does not compile, some functions of
`crates/features/home/src/quiz.rs` are missing, and there are logic errors the compiler does not report.
Repair it, keeping its three questions, their options and their right answers, so that:

- A label `progress` (`test_id`) reads `Question <n> of 3`. The question and its options are visible below;
  the options are the buttons `option-1` to `option-3` (`test_id`s), from top to bottom.
- Tapping an option answers the question and shows the next one.
- After the third answer the progress, the question and the options are no longer visible. A label `result`
  (`test_id`) reads `You got <right> of 3 right (<percent>%)`, the percentage rounded down.
- A label `best` (`test_id`) always reads `Best: <percent>%`, the highest percentage of the finished rounds,
  `0%` before the first.
- The button `restart` (`test_id`) is visible with the result and starts a new round at question 1. It keeps
  the best result.
