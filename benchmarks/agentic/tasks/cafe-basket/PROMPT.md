# Order at a cafe

Work in this directory: a fresh app made by `scion new`. Its Home tab is
`crates/features/home/src/screens/home.rs`. The build, `scion check` and `scion verify` must pass.
Text must match exactly; `test_id`s are set with `.test_id("...")`.

Replace the Home tab with a cafe menu and a basket. Only one of the two is visible at a time.

- The menu sells `Flat white` at $3.20, `Cinnamon bun` at $2.80 and `Toastie` at $6.55. Buttons
  `add-flat-white`, `add-cinnamon-bun` and `add-toastie` (`test_id`s) put one in the basket.
- The button `open-basket` (`test_id`) reads `Basket (<number of items>)` and opens the basket. The
  button `back` (`test_id`) in the basket returns to the menu.
- For each product in it, the basket has a label `line-<product>` reading `<number> x <name>` and a
  button `remove-<product>` that takes one away (`test_id`s, with the same endings as above). A
  product that is not in the basket has no visible line. Without any, the basket shows
  `Your basket is empty`.
- Labels `subtotal` and `total` (`test_id`s) read `Subtotal $<amount>` and `Total $<amount>`, with two
  decimals. From a subtotal of $20.00, ten percent is taken off, rounded down to a whole cent, and a
  label `discount` reads `Discount -$<amount>`. Without a discount that label is not visible.
- The button `place-order` (`test_id`) in the basket empties it, and the basket then shows
  `Thank you! You paid $<total>` until something is added again. It does nothing if the basket is empty.
