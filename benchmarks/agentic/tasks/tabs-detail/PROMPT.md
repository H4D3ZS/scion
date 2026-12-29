# Tabs with a list and a detail view

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the app's three tabs (`crates/app-shell/src/lib.rs`) with two, `Cities` and `Favourites`.

- `Cities` lists `Manila`, `Oslo` and `Lima`. Tapping one replaces the list with its detail:
  `Capital of the Philippines`, `Capital of Norway` or `Capital of Peru`.
- The detail has a button `back` (`test_id`) that returns to the list and a button `favourite`
  (`test_id`) that saves the city.
- `Favourites` shows `Nothing saved`, or the saved names in one text joined by `, ` in the order
  they were saved, each once.
- Only the current tab and view are visible.
