# Repair a broken screen

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

The Home tab does not compile. Repair it, keeping its design, so that:

- `win` adds 10 to the score and `lose` sets it to 0 (`test_id`s; both are buttons).
- `score` reads `Score <n>`. `best` reads `Best <n>`, the highest score reached so far.

It also has a logic error the compiler does not report.
