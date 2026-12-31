# Finance and Travel: the rules, and what the phone knows

1 January 2027, on `c4238268`. A reader went through both apps with the mistrust of an accountant and said: neither is ready for the
front page. 1,089 pictures had found none of it, because every picture was right and the figures in it were not. So the rules were written
down first and tried on data that is made up, and the faults were corrected until the rules held.

Tiers: **unit** (the domain on its own), **headless** (the screens in a tree without a phone), **catalyst** (UIKit in a window of a Mac),
**compiled**. No phone and no emulator was used.

## What is always true

| Of a ledger (`examples/scion-finance/domain/tests/rules.rs`) | Of a journey (`examples/scion-travel/domain/tests/rules.rs`) |
|---|---|
| The worth changes by what came in less what went out. The one exception is an adjustment, which is a line that says so | Day *n* is *n* days after the first, and a journey has at least one |
| A transfer changes no total | The stops of a day are in the order of their times, and a time that was picked is kept |
| A refund lowers what was spent on its category, and is not earned | What is in the way is so from both sides, and midnight makes no difference |
| What is shown in two places is one number | A time that is offered is free, and the place is open, wherever the day has such a time |
| What is dated tomorrow changes nothing today, and does on its day | The money adds up, by category and altogether |
| What is deleted is gone, and what is put back is as it was | What is taken out is gone, and what is put back is as it was |
| A correction does not change what was held yesterday | |
| It does not matter on how many days the ledger was looked at | |

Sixty ledgers with forty things done to each, and a hundred and fifty journeys with forty. A failure names the number that makes the same one
again. That closing and opening changes nothing is tried in the app, with a disk (`tests/rules.rs`), and so is that the screens show the
figures of the rules.

The rules found one fault that no reader had: a deletion that was taken back after something new had got its number was dropped without a
word.

## Faults of the reading

| Fault | State |
|---|---|
| Finance, critical: refunds as income; carry-over never read; a transfer that loses money; the Income chip; a decimal comma refused; the 31st becoming the 28th | *closed*, each with the reader's own test |
| Finance, major: tomorrow in today's balance; a deleted bill that comes back; alerts written once; the day in UTC; rent multiplied; figures that disagree; the cash account; a correction that rewrites the past; labels without amounts | *closed*, each with a test |
| Travel, critical: every journey in Lisbon; a budget without an entry | *closed*, with tests |
| Travel, major: a trip that runs; a day that cannot go, and no last day; opening hours and midnight; "1.800" as 2 | *closed*, with tests |
| Collections, seasons, what can be changed later, an empty start, export, deletion of an account, a due bill that becomes a payment | *open* here, and next |
| What the eye sees, and the words | *open* here, and next |

Two points of what the eye sees that are not in the apps' own code:

- **Right to left**, an amount or an English name begins at the left while its card is mirrored. *Open*, and a fault of the framework and not of
  the pictures: iOS was asked to align text "naturally", which goes by its letters and not by the direction of the app. The correction, with a
  test on UIKit (`check_sides` in `crates/scion-ios/tests/mac_answers/lines.rs`), is in the work on native iOS and not in this tree. Pictures of
  both apps with the direction forced: *not executed* yet.
- **At the largest type** pickers, segmented controls and the titles of bars stay small. *Open*. They are UIKit's own, and UIKit may not let them
  grow, but that is a guess until a program with nothing but UIKit in it stands beside them.

Two of the reader's tests were taken out because the whole app passes them where one screen alone did not. The one about a goal's percentage
looked at the old figure as well, which rolls out and is hidden from a reader; it looks at the one that is shown now.

## What the phone knows

`scion_core::region`: the decimal sign and the one between thousands, the first day of the week, 12 or 24 hours, the order of a date, the offset
from UTC, and today. It writes and reads amounts, dates and times by one value. Both hosts fill it from a file of their own, a test sets it.

| What | Tier | State |
|---|---|---|
| Five regions: every amount, date and minute that is written is read again as the same | unit | **passed** |
| What means nothing here, or two things, is refused and not guessed at | unit | **passed** |
| A tree that read it is built again at midnight and for another region, and keeps what is half typed; one that did not is left alone | unit | **passed** |
| Both apps go over midnight at the end of the year | headless | **passed** |
| iOS tells it: on a Mac that is set to the United States both apps begin the week on Sunday, say 9:00 AM and January 24, and have the local day | catalyst | **passed**, by eye |
| iOS tells it again when the settings, the zone or the day change | compiled | *not executed* |
| Android tells it, and again | compiled | *not executed* |
| A browser | | *unsupported*: it has the neutral region |
| Names of months in other languages, the place of a currency's sign | | *unsupported* |

A fault found by reading and by no test: on Android a flush did not ask whether it is another day, so nothing would have been built again at
midnight. It asks now. No test here shows it.

## The audits

| What | Tier | State |
|---|---|---|
| `scion verify --all-screens`, Finance and Travel | headless | **passed** |
| `scion verify --native`: 495 pictures of Finance, 594 of Travel, in eleven looks | catalyst | **passed**, no violation |

They ran before the last seven changes of style and before the move to `c4238268`, which touches no crate. Pictures did not find the faults
above, and they do not prove that there are no others.
