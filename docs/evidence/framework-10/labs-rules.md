# Finance and Travel: the rules, and what the phone knows

1 January 2027, on `c4238268`. A reader went through both apps with the mistrust of an accountant and said: neither is ready for the
front page. 1,089 pictures had found none of it, because every picture was right and the figures in it were not. So the rules were written
down first and tried on data that is made up, and the faults were corrected until the rules held.

Tiers: **unit** (the domain on its own), **headless** (the screens in a tree without a phone), **catalyst** (UIKit in a window of a Mac),
**emulator** (Android 16 on a Mac), **compiled**. No phone was used.

A commit that is named here and is not in the public history is a working state of these changes, before they were put in order.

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
- **At the largest type** pickers, segmented controls and the titles of bars stay small. *Open*, and it cannot be judged on a Mac. A program with
  nothing but UIKit in it shows why: in a window of a Mac, UIKit's type does not grow for anybody. Asked for the largest size, its own body font is
  17 points, as at the usual one, and so is a plain label that follows the size. So the pictures of tier catalyst at 1.75 and at the largest type show
  what Scion draws itself and say nothing about a control of the system. Whether UIKit lets these three grow on an iPhone is *not executed*: it
  needs a Simulator or a phone.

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

## What is said when something could not be kept

Where the system ended an app in the background and what was typed did not come back, the page or the sheet it was typed in says so, in one
line, until something else is typed there. Pages that lose only how far they were scrolled say nothing, and neither does the passcode, which is
never kept.

| What | Tier | State |
|---|---|---|
| A note of 210,000 characters in a form is lost, and the form says it; a normal restart says nothing | headless | **passed** in both apps, before the line learned to go away |
| The same in a sheet: it says so when it is opened again, and the page beneath does not | headless | **passed** in Finance |
| The line goes with the first thing that is typed, and is not there for the next goal | headless | **passed** in Finance |
| A payment was changed while the app did not run: its form starts afresh, whichever field was being typed in, and says it | headless | **passed** in Finance |
| No screen at all could be kept, or the app was ended twice before the form was opened | | **not shown by these tests.** They go as far as one lost form and one restart. The framework's own tests have it (`each_screen_says_it_when_no_screen_could_be_kept`, `9606d44a`) |
| Sheets that load an existing text when they are opened, such as the note of a stop | | nothing is said there |

## On the Android emulator

API 36, 1080 by 2340 pixels, the two apps as they were at `d500ff41`. **Their packages were made from the root of the repository, which takes the
name, the settings and the pictures of the root and not those of the app.** So what depends on those is *inconclusive* in this run: the photographs
of Travel, the id, Face ID and sharing. Packed from their own folders both were refused, because their ids had a hyphen; they have none now.

| What | State |
|---|---|
| Finance, light and dark: the lock, the five tabs, the line one can touch | seen, in order |
| Finance, in one of the two: alerts, accounts, one account and its form, calendar, bills, goals, a payment and its form, filters, a budget and its form, cash flow, one category | seen, in order but for what follows |
| A sheet that is opened | **failed** in both. "New goal" of Finance ends behind the bar of tabs, so "Start saving" cannot be reached. "Filters" of Travel lies behind it whole |
| A short flick on the open sheet: 412 pixels, which is 150 points, in 80 ms | **failed** in Finance. It slides out of sight and is still open. What is left is a grey box that no tap removes, and "+" does nothing. In Travel there was nothing to flick. These packages have the runner from before `e69ae721`, which told a fast finger as a slow one, so this says nothing about a flick with that correction |
| The back button of the system with a sheet open | **failed** in Finance: it leaves the page and does not close the sheet |
| The same with a keyboard on the screen | *inconclusive*: the tool that drives the emulator brings an invisible one |
| The fields for the passcode and for search | **failed**: the system's own line under a field runs through them |
| Every other page of Travel, the region, midnight | in the second run |

A slow drag by the same 150 points, and a flick whose speed is told correctly, are in the second run.

Where a sheet is called from decides what it can cover:

| Sheet | Called | On the emulator |
|---|---|---|
| Finance, "New goal" | in its screen | its end is behind the bar of tabs |
| Travel, "Filters" | in its screen | the whole of it is behind the bar |
| Travel, "Add to a list" | in the root, after the tabs | it covers the window (second run) |

An overlay is as large, and as far in front, as the place it is called from. `mount_native` tells people to call it in the screen, which is the
place where it does not work.

**The ids have changed**, from `com.scion.scion-finance` and `dev.scion.scion-travel` to `dev.scion.finance` and `dev.scion.travel`. On an iPhone
each is a new app: a ledger or a journey in a development build that is installed stays with the old one.

Both can be packed for Android since (`916e1c39`, packed as `dbfedc95` on `ff3cee08`): each from its own folder, Finance as `dev.scion.finance` and
Travel as `dev.scion.travel` with its 96 pictures. Without the commit both are refused by name. These are development packages; installing and
starting them, and a phone, are *not executed*.

**Packing also removes.** `scion dev` took 25 old build units, 1,001 MiB, out of the shared build folder while it packed Finance, and left 14.5 GiB
there. This is the cleanup that every `scion` command that builds does, at most once an hour (`docs/BUILD_TOOLCHAIN.md`). Below 20 GiB it takes
only units that a newer build of the same checkout replaced and that nothing has used for an hour; above 20 GiB it also takes those used longest
ago, whoever built them. So a folder that shrinks during a packing is not by itself a fault, and whoever measures the disk has to count it. Which
25 units they were was not recorded.

The sheet and the line under a field are the framework's. No application of this repository but these two opens a `BottomSheet` with `mount_native`, so
no other would have shown it.

### The second run, with packages that are the apps' own

Packages of `cd5f14e9`, made from the folder of each app, with its own id, settings and pictures, and with the runner that tells the speed of a
finger as it is (`9e5a211e`). 412 pixels are 150 points.

| | Travel, "Filters", called in its screen | Finance, "New goal", called in its screen | Travel, "Add to a list", called after the tabs |
|---|---|---|---|
| At rest | wholly behind the tabs | its end behind them | covers the window and darkens all of it; its last row is partly under the buttons of the system |
| Flick, 150 points in 80 ms | nothing to take hold of | closes | closes |
| Slow, 150 points in 2.5 s | nothing to take hold of | out of sight and still open | springs back |
| Slow, 200 points in 2.8 s | | | out of sight and still open |

- **A sheet that a flick has closed does not come back** ("New goal", twice): it is opened out of sight, and its page is dead until the app is started
  again. "Add to a list" does come back. Why the two differ is not known.
  **Repaired in `84196f1f` and seen on the emulator:** flick, then "+", three times in a row, and each time the sheet is back where it was first, the
  lower part of the screen the same to the pixel. The package was `e75e6823`, which is the public head `75051481` with the changes of this record; the
  code of the sheet in it is the public one.
- Where a sheet lay before it went out of sight, a tap does nothing. Elsewhere on the darkened page it closes the sheet.
- The system's back button with "Add to a list" open leaves the app.

| What | State |
|---|---|
| Travel, light: first page, a city, a journey, budget, packing, a day and its map, saved, lists and one list, gallery, alerts, you, settings, search, the form for a journey | seen, in order but for the map, whose words lay over its lowest place. They are under it now |
| Travel, dark: first page, a city, saved, a journey, budget, a day, you, search | seen, in order |
| Words on photographs | seen on some twenty of them, legible |
| Export of the ledger | the system's sheet opens with the file. This system has no app that would take it |
| German numbers and dates, a clock of 24 hours | seen in both |
| Midnight with Finance left open | the new day is there at 00:00. The page jumped nearly to its top: open |
| A real finger, a phone, a screen reader, Face ID, the sheet with a keyboard | *not executed* |

### When the phone goes dark

Packages of `e75e6823`, Android 16 on an emulator. Each screen was measured once; a phone is *not executed*.

**A correction of the sheet was to be seen here, and the row is *inconclusive* about it.** "Add to a list" was dragged to its lower stop, the phone went
dark, and the sheet was closed and opened again. The package *without* the correction was tried first, and it did not show the fault: after the change
to dark the sheet was back in its first place by itself. Tried alone, the corrected package would have given the same pictures and passed. The
correction was withdrawn by its author. It had been green in its own tests, and by reading it would have made this sheet worse.

**Why, seen in the views.** When the look changes, the app is built again, and Android keeps its views only if the new tree is the old one. Each view
has an identity number in what `dumpsys activity` prints. Two printouts of a screen on which nothing changes had all numbers in common each time.

| Screen | Views before and after | In both | |
|---|---|---|---|
| Travel, Discover, nothing open | 377, 377 | 377 | kept |
| Travel, Discover, "Add to a list" open, at the top or at its lower stop | 390, 390 | 0 | new |
| Finance, Overview, nothing open | 364, 363 | 0 | new |
| Finance, Goals, "New goal" open at its lower stop | 586, 326 | 0 | new |

The activity was the same each time. **It is not the app that decides, it is what was done and what is open.** A test of a change of the look has to play both cases.

Discover again, with nothing open, after one action each from a fresh start:

| Action | Views that are others after it | Of 377 left after the change to dark |
|---|---|---|
| A menu opened and closed (twice) | none | 377 |
| A place saved (twice) | 1, inside the closed sheet | 0 |
| The sheet opened and closed | 1, inside the closed sheet | 0 |
| Another tab, and back | none; 163 came, those of the tab | 0 |

So one view of 377 that is another one is enough for all of them to be built anew. On this page the views are kept only as long as nobody has done anything
that changes the tree. What was predicted for the first three rows was written down before the run, and it held. Why one is enough is not shown by this.

**The dead box, seen once more, with its control:** with the sheet out of sight, a tap on "Saved" does nothing, and the picture before and after it is
the same to the pixel. Without a sheet the same point opens "Saved".

### What the next run is to show, written before it

*Not executed.* The change that lays a drawn sheet over everything is not public yet, and the runner has to be built anew with it. This says what
each row asks, what a reader should be able to see in it, and what it leaves open. The places in points are not here: they come with the change.

It runs on Android on an emulator, with "Add to a list" of Travel except where another sheet is named. The package of `e75e6823`, from before the change,
comes first wherever a row can have a control. What is marked "seen" in rows 1 and 4 was seen in that package, and in rows 3 and 5 in the earlier ones of
`d500ff41` and `cd5f14e9`; those two rows are played once more in it. Rows 4 and 5 rest on the new runner as much as on the sheet.

| Row | What is done | What a reader should see, if the change is right | In packages from before |
|---|---|---|---|
| 1. The stop outlasts the dark | the sheet is dragged slowly to its lower stop, then the phone goes dark | the same sheet, low and in sight, on a dark page | it is back at the top (seen) |
| 2. The stop is the one the finger counts from | from there, slowly further down | the sheet closes: the page is bright again, and the next tap opens a tab | it is at the top after the dark, so the same drag asks something else |
| 3. Over the tabs | "Filters" of Travel and "New goal" of Finance are opened, each called in its screen | the whole sheet lies in front of the tabs, and its last button does what it says | "Filters" wholly behind them, "New goal" with its end (seen) |
| 4. No dead box | with the sheet out of sight or closed, one tap on "Saved", where the sheet was laid out | the tap is answered: the tab opens, or a sheet that is still open closes | nothing at all happens (seen) |
| 5. Back | the system's button with a sheet open | the sheet closes and the page stays | the page or the app is left (seen) |

How each is read, so that two people come to the same answer:

- **Where a sheet is** comes from the system's accessibility tree, the place of "Close sheet", and not from a look at the picture. Equal is within one pixel.
- **"Closed" and "open but out of reach" look alike in that tree**: both have no "Close sheet". Two more things tell them apart. The picture is laid
  beside one of the same page, as dark, that never had a sheet. Then comes one tap on a tab, last, because it changes what is measured.
  Only the first tap counts.
- **A control that passes ends its row** as *inconclusive*. That has happened here once, above.
- A tap without an answer in the new package is a finding of its own, also if every other row passes.
- Each package is named with its checksum, its commit and the digest of its runner. Without the runner, row 4 cannot be read.

What the rows do not prove, also if all are as they should be:

- **Row 1** says that the stop is kept, and not how: the views may be the old ones or new ones. It is one sheet on one page, and the table above shows that what was done before decides which.
- **Row 2** has no control of its own. The old package never begins low, so what it does with this drag says nothing about how the new one counts.
  The mistake this row guards against was in a correction that was withdrawn, and no package with it was made.
- **Row 3** is two sheets on one size of window, at the ordinary size of type and written from the left. A keyboard over the sheet, the largest type, a
  tablet and a window that is turned are not in it.
- **Row 4** tests one point. It says nothing about the rest of the place where the sheet was.
- **Row 5** is the button. The gesture from the edge of the screen is another way back, and it is not tried.
- None says anything about an iPhone, where the system gives the sheet, about a screen reader, or about how smooth it is. An injected finger has an
  even speed and a real one has not. A phone is *not executed*.

## A test that agrees with the fault

Two tests of the contrast check were green while the check looked in the wrong place. Frames count from the window. The check added them up as if each
counted from its parent, and both tests wrote their frames by hand with the same mistake. **A test that builds its case with the same wrong picture
of the world as the code cannot find that the picture is wrong.** The tests let the layout engine place things now, as a host does.

How far the fault reaches, by reading:

- **Headless audits:** only words whose nearest background is a gradient. They were judged by another part of it. A plain background needs no
  position, and its results stand.
- **Native audits:** not at all, because they do not judge contrast. So they say nothing about it either: "0 blocking findings" over a set of native
  pictures was never evidence that the words in them can be read.

Whether words that passed before fail now was measured over all 16 examples and both apps, with the corrected check, at `cd5f14e9`:

| | |
|---|---|
| Words that passed before and fail now | **none** |
| Passed with no finding about contrast | Finance, Travel, `store-paywall`, `notifications`, `plugin-probe`, `plugin-tour`, `scion-gallery`, and the reference app |
| Travel | 1,768 findings with the old check, 1,737 with the first correction, **0** with both |
| The same by wording | 1,638 failed before and pass now. The audit counts each text that is drawn, and this comparison counts a wording once for each screen and look. The other 130 are second and third captions with the same words on one screen: "5 places" three times on Discover, and eight wordings that stand there or on the traveller's page twice, each in 13 looks |
| No result | 11 of the 18: see below |
| Not judged at all, and the report says so | the contrast of 216 texts of Travel and 168 of Finance, over all looks: nothing opaque is behind them |

So "none" is said of 7 out of 18, and only 4 of those declare routes: Finance, Travel, `store-paywall` and `notifications`. Of `plugin-probe`,
`plugin-tour` and `scion-gallery` only the first screen is looked at.

## What the audit does not open, and whether it says so

| | |
|---|---|
| **An app the audit cannot reach** | `scion-go`, `scion-remote`, `scion-commerce-wasm`. Each builds itself with a function of another name, and the audit asks for `build_app` |
| The same app under another name is audited | `hello-lippie`, which is the reference app; `hello-lippie-wasm` and `scion-gallery-wasm`, which are the way into a browser for two that are |
| Not an app, nothing to audit | `android-contract-probe`, `motion-acceptance`, `motion-lab-wasm`, `native-input`, `hot-fixture`: programs that other checks drive |

**The three in the first row are open.** Two of them are the applications of this repository in `apps/`, and no gate has audited their screens.

What is said about it:

- **Asked for one of them,** `scion verify` is not silent: it fails with exit status 1. But for a missing `build_app` it shows the compiler's error, which
  looks like an app that does not build. It says in plain words only that a package does not depend on `scion`.
- **Nothing says it of the whole repository.** The command looks at one project, and the gate names its apps by hand. What is not on that list is not
  mentioned anywhere, so a clean gate reads as if all of them had passed.
- An app without routes passes, and the report says that only the launch screen was verified.

### The first audit of `scion-go` and `scion-remote`

Both have a `build_app` now, through which the phone starts them too. They declare no routes, so this is **their first screen only**, in 24 looks, at
`e75e6823`. Both **failed**.

| | `scion-go` | `scion-remote` |
|---|---|---|
| Words too pale, 2.15:1 | 52: "SCION GO · LIVE PREVIEW", "Load", "Reload" | 143: "Open Thread →", "2 new", "Running", "2h ago", the two lines about a branch |
| Smaller than 44 points for a finger | 114: 71 of them by 2 points, and the lowest is 22 high | 243: between 30 and 40 high |
| One control over another | 26 | none |

- **The pale words had one cause, and it is corrected:** both apps took the amber `F59E0B` as their accent and wrote with it on white. In the light look
  it is `7F5205` now, the same hue and darker. By calculation:

  | | before | now |
  |---|---|---|
  | On white | 2.15:1 | 6.75:1 |
  | On its own soft tint over white, where most of these words stand | 1.85:1 | 4.97:1 |

  The audit does not count that tint (see below). A tone that just passes on white would have been green there and about 3.6:1 for a reader.
  A test counts it. The Motion tab of `scion-go`, which no audit opens, wrote white on the amber itself; that is corrected as well.
- **The small controls stay as they are.** How large a control of a tool for developers has to be is a decision, and not one for an audit. The one that a
  person would notice is 22 points high.
- **The 26 are not a fault of the app, by reading.** The buttons are scrolled out below the end of their scroller, which cuts them off above the tabs. The
  audit compares where controls were laid out and does not know that edge. That is a third gap of the audit, and this one is too strict.


## What the contrast check does not see

- Words straight on a picture, with no fill between, are compared with the page behind the picture.
- The tint of a half-transparent fill with no picture under it does not count.

Both can pass words that nobody can read, and both are open.

One more gap of the audit goes the other way. **It calls a control covered that is only scrolled out of sight:** it compares where controls were laid out
and does not know that a scroller cuts off what lies beyond its edge. A check that finds faults where there are none costs its readers' trust.

## Seen in the native pictures, and open

- The boxes of a passcode are filled from the right where the language is written from there. Numbers are written from the left in those languages
  too. The field is the framework's (`otp_pin_input`).
- At the largest type a payment in the list of Spending ends its second line with "…": the day, the category and "pending" do not fit in one line.

## Where Finance is not what its specification asks for

`docs/FINANCE_LAB_SPEC.md` asks for an "attachments placeholder" and a "split marker" on the page of a payment (screen 14). The app had both as
lines, "Receipt: None attached" and "Split: Not split", and can neither attach nor split. The lines are gone, because they promised it. Both are **open**: whoever builds one brings its line
back.

## A gesture of Travel that waits, and what its tests do not prove

It is written and is not in the app: a page "Change the order", on which the places of a list are dragged. The arrows on each row stay, for
whoever cannot drag.

**No application of this repository uses `zoomable_image`.** That is a gap and stays one: the photographs of Travel are 1,080 pixels wide, a
phone has about as many, and a closer look would show nothing more.

The tests hand the pan events to the handler themselves: began, moved 170 points, ended; then one write, and the place two rows further down.
**It is a real caller of `ReorderableList`, and it closes only part of that gap.** The page works on a copy, so no place leaves it or comes back while
a finger is down, and the faults that had to do with that still have no application that would meet them. They do not prove that a finger produces those events. `scion verify --all-screens` looks at screens as they stand; it drags nothing, and
"Change the order" is not a route, so neither audit opens it. Its layout is checked by one headless test at phone size.

It waits, and until then the lists have their arrows only. `docs/MOTION_PARITY.md` calls `ReorderableList` "for development only" until a second reading of motion says yes, and the one of 1 January said "not ready": one critical
finding and seven major ones. These were open at `184411d2` when it was decided:

| Finding | What a person sees | How it is known to be open there |
|---|---|---|
| 1, critical | A list flung within 0.7 seconds of a drop draws its rows up to 466 points from their place | the code is as the reader found it |
| 4, major | On Android a row jumps when the first of two fingers lifts | the code is as the reader found it |
| 5, major | A row is missing after a sync during a drag, in 180 of 400 random runs | the code is as the reader found it |
| 6, major | After a change to dark with a row in the hand, the row stays larger, and on Android the rows fly at every scroll | reported, not checked again here |

The gesture goes in the same batch as the corrections of these and the commit that takes the phrase away, and never before it. The other four
major findings (2, 3, 7 and 8) are about rows that wrap, flicks, what is under a finger when a page is replaced, and cards that grow. They do
not hang on this widget.
