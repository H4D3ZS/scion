# Every word whole, on every screen, at every type size

30 December 2026. Finance Lab (33 screens and states), Travel Lab (40) and the gallery. Tiers: **headless** (`scion verify`, 24 scenarios a screen, text
measured by a mock) and **catalyst** (`scion verify --native`, eleven looks a screen, UIKit and Apple's text in a window of a Mac). A window of a Mac is not an iPhone.

## What it was and what it is

| | Finance | Travel | Gallery |
|---|---|---|---|
| `word_broken`, headless, before | 490 | 257 | 143 |
| `word_broken` and `value_cut`, headless, after | 0 | 0 | 0 |
| `word_broken`, catalyst, before | 220 | 188 | *not executed* |
| `word_broken`, catalyst, after | 0 | 0 | *not executed* |

The demo (`hello-lippie`) had 12 and the starters of `scion new` 47, which nobody had counted. A new app would have failed its own audit. They have none, and the test of the starters looks at large type now. `scion verify --dir` cannot open
`scion-remote` and `scion-go` (no `build_app`): *unsupported*.

`word_broken` is a finding of the tier "reflex" now: it blocks, unless the text carries a `justify:` tag.

## How

- **The layout decides, by measuring.** In a row with `flex_wrap`, nothing is pressed narrower than its longest word, and what does not fit goes to the next line. The platform's own text engine measures the word. Nothing changes in a row that does not wrap.
- **`Fit` decides what has two forms** while the tree is built: a segmented control in one line with its thumb or in several without, swipe actions with their words or with larger symbols, buttons beside or below each other, the height of a recycled row. It
  knows the room of a page, a card, a column or a pane. The constants of the two apps (`name_width`, `tile_width`, `room`, `tile`, `headline_room`, `line_room`) are gone.
- **Type stops growing only where the place cannot grow:** a day of a month, a figure in a ring, a label under its bar, initials in a circle, the names in a rail, and a title when its longest word fills the page. Each stops where it fills its place and
  not at a number. No body text, label or button has a limit.
- **Wide windows:** `two_columns` where both columns hold 28 letters in a line, so an unfolded phone has two and a tablet at twice the type size has one. Finance shows the transaction that is chosen beside the ledger. Lists and forms keep the width of a page.

## What the pictures showed and no check had

| Found | State |
|---|---|
| At the largest type the name of the place was cut off at the top of its picture, on the first screen of Travel | *closed*, with a test |
| Titles in two pieces ("Budget" and "s") at the largest type | *closed*, with a test |
| "Harbou…" beside its amount, and the next row with its amount below | *closed*: all rows of a list take the same form |
| "See all" stood higher than its heading, six places | *closed*, with a test (`link_button`) |
| Strips that scroll sideways, and shadows, ended at the margin of the page | *closed* for shadows and plain strips; a carousel now ends at the edge of the window |
| On a tablet the ledger ran on under the tabs | *closed* |
| The chosen segment was darker than its track in dark | *closed* |
| Empty states had their second line on the left | *closed* |
| "Hello, " and an empty profile without a name; "next In 4 days"; a chip "All" that did nothing | *closed* |
| A form opened on "Monthly" and the pill was on "Weekly" until it was touched | *closed*, with a test that failed before |
| From right to left the chevrons pointed as before, and the pins of the map stood at one edge | *closed*, with a test for the map |
| "100%" cut in its ring from 1.75 times on: Apple's bold digits are 0.70 of the font size wide, and 0.63 was reckoned | repaired after the last tour, with a test on the ring; the picture of it is *not executed* |

## Not mine to repair, seen in the same pictures

- A text field without a background paints its own over the boxes of a passcode and in a search field, and a progress bar is 4 points high where 8 were asked for (iOS host, both in the
  record of the Mac host).
- A picture that should run under the status bar begins below it (iOS host).
- A button's title is one line on iOS: "Income against expense" is cut in its middle at the largest type (iOS host). The headless audit expects two. Those are 8 findings, four titles. The only other cut text of the last tour was "100%" in a ring, 5 findings.
- A carousel turns by the width of the window and not of its card (iOS host).

## What it cost in truth

- One city was renamed ("Chefchaouen" to "Chaouen"): at the largest type its name in a list needs 346 points by the mock and a row has 337. By Apple's measure it fits.
- The headless mock is wider than Apple's type (0.91 in the middle), so some rows go to two lines a little before they would have to.

## What did not run

- Android emulator: *not executed*, it was removed for the time being.
- iOS Simulator: *blocked*. The standing rule of this machine does not allow one to be booted, and the exception had not reached this package from the owner.
- A phone, a screen reader, a person: *not executed*.

The pictures are in `~/.scion/evidence/framework-10/adaptive/`, with `index.html` for each app and contact sheets in `sheets/`.
