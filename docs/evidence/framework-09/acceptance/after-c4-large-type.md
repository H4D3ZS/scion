# Both reference apps at large type, on Android 16

30 December 2026, after candidate C4 and not part of it. One virtual device (Android 16, arm64, 1080 by 2340 at 440 dpi, 393 points wide),
optimized packages signed with a debug key, driven by hand. Text size 1.0 and 1.75, which Android offers in its settings, and three more
in between. **No phone, no iOS, no screen reader.**

## The text size changes while a screen is open

| What | Result |
|---|---|
| Finance Lab, the recycled list open, 1.0 to 1.75 | *passed*: the rows go from a pitch of 68 points to that of a fresh start at 1.75, pixel for pixel. Before, they kept their height |
| A half-filled form: a name, an amount, a category | *passed*: all three are there after five changes (2.0, 1.0, 0.82, 1.0, 1.75), on the same screen. The field that was being typed in is not focused any more |
| Process and crashes | the same process throughout, no crash |

## What the pictures showed and no check had

| Found on the device | Why nothing had said so | State |
|---|---|---|
| Every icon in a circle stood at the left edge of it, at every text size, in both apps | `justify_content` moves the columns of a grid, and the one column of a stack fills it. Nothing compares what a layout asks for with what it gets | *closed* in the framework, with a test in both reading directions |
| "Back" in two lines, "Bac" and "k", beside a title that also broke. On a phone of 320 points at the usual size, too | a broken word is inside its frame | *closed* in the framework: the title goes below the button |
| "$2.…" and "$4.…" for what was spent and earned, "5…" for 51%, balances and budgets without their end | a text of one line never counted as cut | *closed*: 217 findings in both apps, none is left, and `scion verify` fails on one now (`value_cut`) |
| "Entertai" and "nment"; "Countrie" and "s" at the usual size | a broken word is inside its frame | the places seen are *closed*. `scion verify` reports the others (`word_broken`) and does not fail on them yet: 490 in Finance Lab and 257 in Travel Lab, 33 of them at the usual size. ***Open*** |
| "See all" stands higher than the heading it belongs to | the text is at the top of the 44 points one can tap | ***open***, six places, with the work on the apps' native chrome |

The mock text measurer of `scion verify` takes letters for wider than Android draws them, by about a fifth for the one word that was measured in a
picture. So some of the broken words are whole on a device. The two at the usual size that were looked at were broken.
