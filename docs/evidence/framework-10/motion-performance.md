# Rows that give way, work that was done twice, and what a hand does

31 December 2026, from `bef61bf4`. Machine: MacBook Air M1, 8 GB, macOS 26.2. Tier **headless** unless a line says otherwise. No phone is here, so nothing below is a frame rate.

## 1. A row gives way by itself (`90fd04b1`)

A row stays as it was written while every word in it has room. Where one would break:

1. nothing in the row is pressed narrower than its longest word. It is still one line: the long text takes two lines and the button keeps its title;
2. only where the whole words do not fit beside each other does the row wrap, as with `.flex_wrap(true)`.

The first step is not in the brief. Wrapping at once would send a long text to a line of its own that could have stood beside its button.

| Rule | Why |
|---|---|
| The innermost row with words beside words goes first | two cards beside each other stay there, and the row in each wraps |
| A symbol is parted from its label last | the button beside them can go below instead |
| `.flex_wrap(false)`, a height on the row or on a card around it, `.max_lines(1)` on a name | left as they are. An amount with one line counts as a word: without its end it is another amount |
| A button gives up no room below 44 points | four seats beside each other were 42 wide so that two of them could say "Taken" (`seat-picker`). The row wraps before that |
| A word wider than any place it could get | breaks, and nothing makes room for it |
| What a row became never depends on what was shown before | eleven groups of 400 random trees, 12 changes each, compared with a fresh layout after every change: 0 differ (section 3) |

Said to be one line by their nature: the drawn navigation bar, the days of a week and of a month, the columns of a table.

**What it changes at the usual type size:** a row whose word was broken there. Equal columns are no longer equal then. One existing test had such a word ("extraordinarily", 144 points in a column of 138); it has a shorter one now, and its assertions are the same.

**The frozen solutions of our own benchmark.** Of the solutions that `word_broken` had refused, all pass as they are but one. `plant-shelf/good/recycled-list` has a row that says it is 104 points high, in a list that recycles such rows. At 3.1 times the type "Basil" and "Remove" need more than the line has, and two lines more than the height. A row with a height is left alone, so the word breaks there. `YOUNGER_RULES` in `bench.py` names that one solution now; it excused every app before, also one that `score` judges.

**An older fault, corrected with it:** in a row with a column that holds a wrapping row, the word kept in there pushed the outer row's button out of the window (x = 551 at 320 points). `the_words_of_a_row_that_wraps_do_not_push_out_what_stands_beside_it`.

## 2. Work that was done twice (`2de96302`)

`cargo run --release --example work` in `benchmarks/perf/app`, `bef61bf4` against the change, run in turn three times under the lock. Counts were the same in every round; the times are those of the third, which was the quietest.

| Per step, or per start of the transitions | Before | After |
|---|---|---|
| Layout transitions of 48 views, thread CPU P50 | 314 µs | 46 µs |
| of 192 views | 4,664 µs | 182 µs |
| of 768 views | 74,597 µs | 730 µs |
| Pictures from memory in recycled cells, thread CPU P95 | 2,597 µs | 128 µs |
| the same, bytes from the heap | 466 kB | 295 kB |
| A list that scrolls, texts the platform measures | 2.03 | 1.01 |
| A list with motion and state, texts the platform measures | 2.28 | 1.64 |

**What it costs:** 240 bound labels take 530 allocations a step and not 526. Whether a list that scrolls takes longer is *inconclusive*: it was slower in one round and faster in two, and the rounds differ by a third among themselves.

All three rounds as they were printed: `benchmarks/perf/results/host-m1-work-2026-12-31.txt`. The program counted the heap then; it no longer does, because `unsafe` has no place there (SCION006), and `work_budgets.rs` does it.

> **Corrected on 31 December 2026**, after an independent reading. This table quoted a round that is not in that file (60,228 to 642 µs for 768 views), and said that bound labels had 1.20 texts measured where the file has 1.10 before and after. The boxes in it are empty, too: section 4 has them with texts.

Kept by `work_budgets.rs` (a row that comes into a list is measured once; a picture that was sent is a number on the wire) and `motion_cost.rs` (sixteen times the views take less than 48 times as long, which is three times what a cost that grows with them would; they took about 230).

DevTools copies up to 400 operations a frame in builds that have it: 15 µs at worst before, left alone.

## 3. After an independent reading

A reader who did not know this text found six critical faults and four major ones at `41dab6c7`, and proved most of them by running code. All fifteen points are corrected. What each correction rests on:

| Finding | Now | Shown by |
|---|---|---|
| 1. Rows that scroll in during a drag were drawn 400 points beside their place, for good | whatever ends a transition has the engine's pose written to the view, on every host | UIKit's own views on a Mac (**catalyst**, `mac_answers/poses.rs`), and a drag over eleven rows on the iPhone (**simulator**) |
| 2, 3. What was in a growing box lost its place, or stayed distorted | how a view rests is remembered and everything is on top of it; what leaves the box is put back; what is linked is left alone | five tests in `motion/shape.rs`, and a switch and a shifted mark in a growing card (**simulator**) |
| 4. The app ended when the list got shorter during a drag | `ReorderableList` takes keys. The drag ends with its item, and `move_onto` cannot panic | five tests in `gestures.rs` |
| 5. A zoomed picture vanished when the phone was turned | a new size puts it right at once, by the edges of the picture and not of its frame | tests, and the iPhone turned (**simulator**) |
| 6. A browser reordered a list that somebody wanted to scroll | the drag is not bound there | a test; no browser was opened |
| 7. The layout hung on what was shown before | it is read off the finished layout, and rows start again whenever a width may have moved | 0 of 400 in eleven groups: heights, widths, padding, scroll views, right to left, long words, a window that turns, rows that may not wrap, and all of it together |
| 8. A long press threw a scrolled list to the top after a change to dark | the offset lives as long as the rows do | a test |
| 9. On Android a row with a button in it could not be lifted | the row listens before the button does | **emulator** (API 36): held by its button the row was lifted and put down four rows further, the button was not pressed, and a tap pressed it |
| 10. A tap on a picture that zooms came twice on iOS and never on Android | once, when no second one follows | **simulator** for iOS; **emulator** (API 36) for Android: one tap is told once, a double tap and a pinch are none. A drag was one: see 17 |
| 11. The fifth quarter turn sprang back | a turn is counted within one round | a test |
| 12. Zoom had no way in for a screen reader | two actions, "Zoom in" and "Zoom out", in the words of the app | read back from UIKit (**catalyst**); *compiled* for Android; nobody listened to VoiceOver |
| 13, 14, 15 | this text says what the file says, the test is named after its limit, the lock file is up to date | |

**What the iPhone showed that no test had** (iPhone 17 Pro Simulator, iOS 26.3):

- the swipe back from the edge did nothing in any Scion app when a tool made it. UIKit's screen edge recognizer had been used; it is an ordinary pan now that takes only a finger at the edge. Whether the old one heard a real finger is *inconclusive*;
- a picture that was turned and made small again stood 25 points beside the middle;
- in a card that changes its proportions the picture was drawn over the title. It is cropped to its place now.

All four were looked at again after the correction, and are right.

Seen twice and not again in eight tries: the very first tap after an app was installed did nothing. *Inconclusive*.

## 4. What it costs

`cargo run --release --example work` before (`8b5bb5d7`) and after, in turn, twice; the second round. CPU time of the thread, P50.

| | Before | After |
|---|---|---|
| 768 boxes with two texts each start to grow | 1,277 µs | 1,125 µs |
| a frame of that | 608 µs | 575 µs |
| all of them go away on their way | 1,161 µs | 589 µs |
| 100 rows in rows in rows whose words do not fit, laid out first | 11.1 ms, 19,306 texts measured | 8.8 ms, 2,001 |
| the keyboard comes over them | 11.7 ms, 19,104 texts | 0.62 ms, none |
| a label above them changes | 0.59 ms | 0.65 ms |
| the same rows where none may give way, laid out first | 1.64 ms, 3,003 texts | 1.65 ms, 901 |

Rows that give way still cost about five times what rows cost that may not, the first time they are laid out: 8.8 ms and 1.65 ms. *Measured, and not worth changing*: that is a case made to be the worst, three rows deep, a hundred times, with no room in any of them, and it is paid once. The keyboard or a label above them costs less than a millisecond.

A step of a list that is recycled allocates less than half as often as before: 201 times, of which 111 were copies of lists of children, and fewer than 110 now (`work_budgets.rs`).

## 5. Start, size and memory

`cargo run --release --example start`: nine processes for each start, thread CPU, median. "Again" is somebody who is past the introduction.

| To the first frame that Rust hands over | Before | After |
|---|---|---|
| hello-lippie | 0.2 ms | 0.2 ms |
| Finance, again | 5.7 ms | 4.8 ms |
| Travel, again | 4.2 ms | 3.8 ms |

Both labs read and parsed the whole saved file twice, the first time only to learn whether the owner had picked light or dark. `Opened` reads it once.

Machine code of a release for iOS:

| | Before | Without the parts of `taffy` nobody uses | With `lto = "fat"` besides |
|---|---|---|---|
| hello-lippie | 1,159,720 B | 1,140,256 B | 967,120 B |
| Finance | 1,820,752 B | 1,803,448 B | 1,517,052 B |

The release package of hello-lippie for Android is 1.0 MB, and exports every entry point its runner calls that belongs to a feature it has. About 75 kB of the iOS program are the standard library's own backtraces, which a stable toolchain cannot leave out.

**Memory.** Four tours through every screen and back leave the same number of views and signals. The heap went from 1.8 to 8.3 MB in Finance and from 1.9 to 5.9 MB in Travel, most of it in the first tour. It was no leak: most of it were three tables with a record of every view, the views themselves, what was last sent of them, and the layout library's. A table grows to the largest screen there ever was, 2,048 places here, and stays so. The first two hold each record in a block of its own now, which goes with its view. The third stays while the app is on the screen, and that is a decision: without it the whole screen would have to be laid out again. It is given back when memory is short and in the background, where the system ends the largest app first.

| Heap, both built with `lto = "fat"`: `53cbad56` and `0f7e39ec` | At the start | After four tours | In the background |
|---|---|---|---|
| Finance | 1.80 → 1.59 MB | 8.35 → 4.97 MB | 8.35 → 1.92 MB |
| Travel | 1.86 → 1.69 MB | 5.93 → 3.60 MB | 5.93 → 1.84 MB |

The limits of the test that holds this (`a_large_screen_that_was_left_is_given_back`) were set from measured numbers, and it has passed since. The 14.9 MB of photographs in Travel are read when a view asks for one; decoded pictures are kept up to 48 MB and given back when the system asks for memory and in the background.

## 6. A picture that grows, and a page that comes out of its card

The first time a picture grew from a card into its page, the page was brown for about a second, until the large picture was decoded. Now the one that is there is shown until the sharp one has come, which is decoded when the card is touched. In Travel no frame of the recording is without the photograph (**simulator**).

A card that *closes* to other proportions showed a closer part of its picture at first, because the small view was enlarged until both its sides were covered. The view goes with its place now, and the host shows the part of the picture that has the proportions of the place in that moment. Asked of UIKit's own view while a card closed, all the width of a square photograph was seen each time (**catalyst**, `mac_answers/poses.rs`). On Android the recording of a card that closes shows the right edge of the photograph in every frame, and the closed card is the same to the pixel as before it was opened (**emulator**, API 36). A picture that is shown whole stays whole and in the middle on the way, and one that fills its place is stretched with it: a test in `motion/shape.rs`. Without the correction the test in the engine fails: the picture sets out 20 points high where it was 40. Whether UIKit's fails too was not tried.

`hero::push(router, card, route)` has the page grow out of the card. A finger from the edge takes it back as a card: what was under the finger stays under it, the screen beneath is seen, and letting go lays it on the card at the speed it had. Seen in Travel and in the gestures app: opening, closing with the button, closing with the finger. A finger that gives up showed two faults, a page that vanished for a frame and a screen beneath that went at once. Both are corrected, and it was seen again: the page is whole all the way back, and the screen beneath stays until it is there. On Android its arithmetic is held against Rust's in a JVM test, and the system's back gesture now also shows the screen beneath, which was invisible for every page. Section 7 has what an emulator showed.

## 7. On an Android emulator

The gestures app, debug build, on the AOSP image of API 36, driven by hand and recorded, 1 January 2027. Tier **emulator**: no phone. `scripts/android-gestures.sh` itself is *not executed*. What is listed here was done by hand and does not count as the script's.

Right at the first look: a pinch enlarges around the fingers; a turn comes to rest at the nearest quarter; two taps enlarge and two bring it back; the picture fills its place after the phone was turned; a row is lifted by its text and by its button, a finger that does not wait scrolls, and a list that is held at its edge scrolls on with every row in its place; a card grows with its picture cropped and not squeezed; the figure rolls; no word is cut in rows that give way; a page goes back into its card. The app did not crash.

Two faults that no test had found, because both need Android's own layout and touch:

| Finding | What was seen | What the correction does | Now |
|---|---|---|---|
| 16. A page opened from a card was not seen until its flight was over | the cards stood still, then an empty window for about a tenth of a second, then the whole page. Android lays a view out some time after it is mounted, and the flight set out before: from a page of no size, which is cut to nothing | the page waits for its size and sets out right before it is drawn for the first time. After the phone was turned it is cut by its new size | right (**emulator**): it is seen growing out of its card with the others behind it, twice, and no frame is empty. On the turned phone a finger takes it back at its new size and into its card |
| 17. A quick drag of an enlarged picture was told as a tap | "Taps: 1" after a drag of 200 ms. The picture goes with the finger, so in its own space, where Android looked for taps, the finger had not moved | taps are looked for in the space of what is around the picture | right (**emulator**): "Taps: 1" from one tap, and still after drags of 100, 200, 300 and 600 ms; 2 after a tap on the enlarged picture, and still after a double tap |

Each has a test that runs the runner's own Java and says what was seen (`runner_jvm_tests.rs`): a page opened from a card is on its card at first and seen half way, not only when its flight is over; a quick drag of an enlarged picture is not a tap. On the code before, the first stops at "at first it is on its card" and the second at "a drag was told as a tap".

Not done: a finger that takes a page back, returns to the edge and gives up. The tool only drags one way. A drag of 60 pixels left the page where it was.

## 8. Many rows

`cargo run --example rows`, in `benchmarks/perf/results/host-m1-rows-*.txt` as it was printed. Milliseconds of thread CPU on an Apple M1, median of three rounds, the trees of each pair in turns, no device running. **headless**: no native view, so a phone pays more. Three states of the same code: `63af52ea` before the repair of restoration, `f611ce2c` with it, `46fed30a` with three searches less. `3aadaa7a`, on which the repair sits, differs from `63af52ea` only by generated documents, and nothing the measurement compiles reads them.

8,000 rows, **release**:

| | Build | First frame | Leave the app | Go dark |
|---|---|---|---|---|
| `cx.keyed` | 49.7 → 32.7 → 32.7 | 104 → 104 → 64 | 8.4 → 13.1 → 13.4 | 113 → 134 → 134 |
| a plain loop | 64.8 → 156 → **27.8** | 105 → 104 → 63 | 0.4 → 1.3 → 1.3 | 85 → 160 → **30.9** |
| a plain loop, one signal for all | 4.0 → 4.4 → 4.5 | 103 → 104 → 65 | 0.05 → 0.05 → 0.05 | 4.5 → 4.9 → 5.0 |
| a plain loop, only text | – → 0.8 → 0.8 | – → 89 → 79 | – → 0.01 → 0.01 | – → 1.1 → 1.2 |
| `VirtualList` | 0.04 → 0.04 → 0.04 | 0.16 → 0.16 → 0.18 | 0.01 → 0.01 → 0.01 | 0.04 → 0.06 → 0.06 |

8,000 rows, **debug**:

| | Build | First frame | Leave the app | Go dark |
|---|---|---|---|---|
| `cx.keyed` | 376 → 207 → 206 | 627 → 653 → 355 | 19 → 39 → 41 | 666 → 505 → 534 |
| a plain loop | 793 → 1,307 → 184 | 625 → 654 → 351 | 12 → 11 → 11 | 813 → 1,323 → 201 |

- **A list built the plain way costs less than half what it did before this work**, to build and to go dark. In the same breath: **`cx.keyed` still goes dark slower than before the repair, 134 ms against 113, and leaves slower, 13 against 8.** The third state changed nothing there. What it buys is that no value turns up in the field of another.
- One of the three rounds of the plain loop was 41.2 and 44.4 ms, with something else on the machine.
- **Debug gives the opposite answer** for `cx.keyed` going dark: faster there, slower in release. Measure both.
- It is still worse than linear. From 4,000 to 8,000 rows, `cx.keyed` takes 3.1 times as long to build and 3.6 to go dark, a plain loop 3.2 and 3.0.
- All typed values that were looked at were there again after going dark, in every state.
- The tests of `f611ce2c` had passed when it was measured; of the two apps only those of restoration had run. `46fed30a` was not green: five tests of the two apps failed (`a_write_that_fails_half_way_leaves_the_last_good_save` in both, `a_change_the_disk_refused_is_not_called_saved`, `no_screen_claims_a_save_the_disk_refused`, `what_the_app_holds_survives_a_restart`), and two lint remarks were open. None is in code that is measured.
- `hot/mod.rs:213` looks through everything as well, in a debug build only, and is in all three.

**What somebody who writes an app does with it:** use a `VirtualList`. It costs 0.2 ms at any length. A plain loop says in a debug build that none of its values come back, and to use `cx.keyed`: following that gives back the values, not a cheaper list.

How the shapes tell the causes apart:

| A plain loop | One signal for all | The square comes from |
|---|---|---|
| square | straight | the signals, one for each row |
| square | square | the rows |
| square | square, much weaker | both |

| Place | Runs in | Touches |
|---|---|---|
| `signal.rs:389` | building, and building again when it goes dark | a line that makes several signals |
| `runtime.rs:2033` | the first frame | every view |
| `focus.rs:46` | the first frame | fields |

So the square of building and going dark was in the signals: with one signal it is straight. The first frame bends in every shape. What `46fed30a` took off it is 10 ms where there is only text and 40 where there are fields, so most of that was the order of the fields.

The first measurement, with the same program less two shapes, is in `host-m1-rows-63af52ea.txt`. An earlier attempt at the second one stood still for ten minutes: it called `reclaim.sh`, which waits for the lock that the job itself held. The guard ended it and named the cause: "ENDED: it did nothing for 600 s and held the build lock. Waiting: /usr/bin/lockf".

**Counted again, in processor instructions.** `benchmarks/perf/count_rows.py` holds two commits to each other in a build as an app ships it. The first version of it raised an alarm about a commit held to itself: one process was taken for each, and two processes of one program are up to 2.8 % apart. Now eight are, and the lowest counts. Held to itself `ccb67b6f` is at most 0.7 % apart, and the walks that `c510c19b` takes out are found when the two are turned round. Headless, 2 January 2027, all figures in `benchmarks/perf/results/host-m1-count-ccb67b6f.txt`.

| From → to | Building | First frame | Going dark | Leaving |
|---|---|---|---|---|
| `ccb67b6f` → `c510c19b`, 1,000 rows | −15 and −23 % | −6 % | −10 and −16 % | no change |
| the same, 8,000 rows | −63 and −73 % | −34 % | −54 and −68 % | no change |
| `ccb67b6f` → this branch without the layering, 1,000 rows | +0.6 and +1.1 % | +0.8 and +0.7 % | +0.5 and +0.7 % | +0.4 and +3 % |
| the layering `7b4c0be3`, 1,000 rows | no change | +0.7 % | no change | no change |

The first figure is for `cx.keyed`, the second for plain rows. The 3 % are 0.08 million instructions. So this branch takes some more work at 1,000 rows, half of it in the first frame from the layering and half from what was there before. What in the earlier commits it comes from is not known. At 8,000 rows it is less than before in building and in the first frame.

## 9. A second independent reading

It was done at `f84b2016` and said *not ready*: one critical fault, seven major and four minor. All twelve are corrected. The reader's two programs are tests now, `hands_syncs_and_rebuilds.rs` and `layout_follows_from_the_tree.rs`, with the same sequences and the same random numbers; where they printed, they assert. "Before" is what the reader measured, "after" the same program at `a6ea55d5`.

| Finding | Before | After |
|---|---|---|
| 1. Critical: rows fly when a list is flung within 0.7 s of a drop | up to 466 points from their place | at most one row, of those that still make room |
| 2. The layout depended on what was shown before | 2 of 12,000 trees | 0 of 12,002, among them those two |
| 3. Android: a flick had no speed | 1,500 px/s told as 14, calculated; −39 in the runner's own Java | 1,500, within 60 (JVM). Four flicks of a card were told to the point (**emulator**): 1,500 px/s as 545 points, 3,000 as 1,091, 500 as 182 |
| 4. Android: the drag jumps to the other finger | read; seen in the runner's own Java | the drag ends with the finger that began it (JVM) |
| 5. A row is missing after a sync during a drag | 180 of 400 lists | 0 of 400 |
| 6. The phone goes dark with a row in the hand | it stays at 1.03 times its size; rows fly up to 800 points later | the finger keeps the row, and nothing flies. Seen: dark in the middle of a drag, the row went on with the finger and lay down, and the list was even after it was thrown (**emulator**) |
| 7. A tree is replaced under a finger | the card hangs 30 points from its place | it goes home |
| 8. A card grows through `request_rebuild()` | the title at 30 % of its height | at its height, all the way |
| 9. A picture leaves its card on the way | it stays cropped | the host hears that it is whole |
| 10. Android keeps the first settings of a zoom | read | new ones are sent. Seen with a picture that has no double tap in the dark: two quick taps zoom in the light, are "Taps: 2" in the dark, and zoom again after it (**emulator**) |
| 11. Zoom becomes no number | 1 of 4,000 sequences of fingers, 39 of 4,000 with absurd factors | 0 of 4,000 each. A place that is none is refused; where it came from was not found |
| 12. An exit under Reduce Motion ends at once | read | it fades in its place, as it did in a rebuild. Seen over three to four frames of a recording at 30 a second, and gone after that; with the usual setting it also moves (**emulator**) |

Six corrections were taken out again, one at a time, and the test of each noticed (at `a6ea55d5`):

| Taken out | What the test said |
|---|---|
| letting go of a row whose item is gone | "row 3 hangs on the finger, at 300" |
| calling the glide off for a recycled row (1) | "flung 17 ms after the drop, a row is drawn 382.29 points from its place", the reader's own number |
| filling the place of a row that was put down (5) | "row 4 (row 3, scrolled to 0) is shown 0 times"; the random lists fail as well |
| asking the app and not the style whether a row wraps (2) | trees 747 and 888 differ, the two that the reader had found. And by name, `a_row_that_gave_way_and_that_a_rule_then_has_wrap`: "the row in it reaches out of its box", to 188 points of 140 |
| a picture that goes with its place (section 6) | "no closer than it was": 20 points high instead of 40 |
| catching up after a rest (section 10), in the real UIKit host | "the app was told of 1100 ms, and 3035 passed" |

The test by name was written four times. The first three passed without the correction too, each for a reason of its own: a word broke, and the row gave way for that; no width had changed, and the rows stayed as they were; and in a row that has not given way a word may be pressed to nothing, so it broke after all. The fourth has a row that gave way, a phone that is turned, a rule that has this row wrap then, and in it a row whose children have a least width of their own. That is enough for the fault, and not the only way to it: by reading, a window that only gets lower is enough as well where the outer row had taken the first step and not the second, because the rule then changes its style, and every row starts again. That was not run, and the two random trees were not taken apart.

Findings 6, 7, 8, 9 and 11 were not taken out one by one: the same programs showed them before they were corrected.

Tiers: **headless**, and **JVM** or **emulator** where it says so (Android 16, API 36). Not looked at on a device: 1, because the tool that moves the finger needs 0.73 s from one gesture to the next; 4, because it has one finger; 5, 7, 8, 9 and 11. No phone was there.

**Finding 12 took three corrections.** The first had no effect that anybody could see: a view that leaves without a rebuild was detached before its exit began. The second kept it in its place, and with the usual setting it left as it should, but under Reduce Motion it was still gone in one frame: both hosts started the exit by themselves and not through the engine, which knows the 150 ms. Only the emulator showed either. How long the fade takes was not measured, the recording is too coarse for it.

**How wide finding 3 was.** Every view with `.on_pan_motion(..)` on Android, and so every `BottomSheet` that the framework draws there. A row that is swiped aside (`SwipeTracker`) was not among them, and was rightly left alone: the finger is on the row, and only what is in it moves.

The finger's part of `a6ea55d5` was published alone, as `e69ae721`. Checked on that commit: the runner was built again; the JVM tests passed (4, 68 and 5; 1 is ignored because it only prints); clippy for the Android target passed; `scion sdk verify` passed for the 4 pinned files.

**A sheet at its lower height** was found beside it, and is no part of the twelve. The distance that closes a sheet was counted from its upper height, also when it lay at the lower one.

**What the reader said of this record's honesty:**

- `a_drag_ends_when_its_item_goes_away` passed without the correction it was written for. It looks now at what a person sees: the finger is still down, and every row is at home.
- These tests of Android's pictures and gestures only look for text in the Java source: `the_android_pan_recognizer_only_reports_samples`, `a_draggable_view_still_gets_its_taps`, `a_cropping_image_is_clipped_to_its_own_frame`, `a_picture_that_grows_is_never_away_in_between`, `no_picture_is_decoded_on_the_main_thread`, `pictures_are_given_back_when_memory_is_short`, and half of `java_velocity_and_pacing_match_rust`. The finger, the taps on a zoomed picture and the page out of its card run the runner's own Java since (`runner_jvm_tests.rs`). For the pictures the loader would have to become a class of its own, as the finger's is, or the tests would have to run on a device.
- Neither Finance nor Travel uses `ReorderableList` or `zoomable_image`. Only the gestures app does. By reading, one screen has an honest place for the first: a saved list in Travel, whose order the traveller chooses with two buttons per row today. What it needs there is in section 12. On a page where a copy of the list is put in order, which is how Travel is to get it, nothing leaves the list and comes back under the finger. So the faults 1, 5 and 6 are still guarded by the tests and the gestures app alone. Travel's gallery is no place for the second yet: its pictures are 1,080 pixels wide, a phone shows them on about as many, and a zoomed picture inside a `Carousel` has not been tried.

**What follows from the tree, exactly:** the place and the size of everything follow from the tree, its texts and the window, also in rows that give way. A layout engine that had been through up to 14 changes gave the same as a new one in 12,002 random trees. An independent reading had found two in 12,000 where it did not: a rule for another window had a row wrap that had given way before. Not covered: a patch like `set_width_pct(None)` leaves `Auto`, and not the width that the builder wrote.

More that the reader measured: the first start ever, 7.0 ms for Finance and 5.7 ms for Travel of Rust; and a release after an edit takes 15 s instead of 9 with `lto = "fat"` for hello-lippie, 41 instead of 28 for Finance.

### The sheet that Scion draws itself

Android and a browser have no sheet of the system here, so `BottomSheet` is drawn by Scion, also through `mount_native`. On iOS that is so for `BottomSheet::mount` alone. The two labs were tried with it on an emulator (by the workstream of the labs, with a runner from before `e69ae721`, and again with a newer one). What they found, and what became of it:

| What a person sees | Why | State |
|---|---|---|
| The sheet lies under the tabs, and nothing above it goes dark | `cx.overlay` is laid out and mounted in the place it is called from, on every host. Called over the tabs it covers the window, called in a screen it does not | corrected. Its view is in the root and has the room of the root, and in the tree of the app it stays its caller's child. Hung at the root of that tree, what is typed in a private box would be written to the disk, which a test shows. Headless for a sheet, a dialog, a photo, a `Modal` and a menu, each called as `docs/MIGRATION.md` shows it, and each failing on the code before. In UIKit's own window on a Mac (**catalyst**) for two of them: before, the sheet had 673 to 852 of 852 points and the menu 96 points in the middle of the page; now both cover the window, and a touch reaches what is in them and nothing on the page. On a device *not executed* |
| A slow drag leaves it out of sight and open | its heights are measured by the window, and it is only as high as what is in it | corrected with the first: a sheet is as high as its highest height now, so at a lower one the rest of it is below. Headless |
| A box is left that takes every tap | Android asked where the sheet had been laid out, and not where it is drawn | seen by the workstream of the labs on a package from before the correction (**emulator**, API 36): one tap on a tab where the sheet had been laid out did nothing, and the same point without a sheet opens the tab. corrected. The decision runs on the JVM, and without the correction the test says "the sheet was dragged down, and a tap where it was is still taken for one on it". On a device *not executed* |
| Back leaves the page, and the sheet stays | nobody told Back of the sheet | corrected: it closes the foremost one that a tap beside it closes. On the JVM; on a device *not executed* |
| Closed by a flick, it opens out of sight, until the app is started again | a finger that lets go closes the sheet, and the engine still brings it to the nearest height, where it was when it was opened again | corrected. Without the correction: "after 150 points at 1875 it is open, 272 points below its place". Headless, and seen by the workstream of the labs (**emulator**, API 36): Finance's "New goal" flicked away and opened again three times, each time the same picture of its lower part as at first, to the pixel. Their package had the code of this sheet as it is at `75051481`. Not seen: a drag that begins at the lower height, which is out of sight there, and a phone |
| Its last row is under the buttons of the system | it has no room for them at its foot, as the one for UIKit has. Called over the tabs it ends at 834 points, where the bar of the system begins at 802 (headless, by the test of the labs) | corrected in the same change, and not cured by the first alone: there is room at its foot. Headless, and in UIKit's window on a Mac its button ends above the bar |

The fifth came to one sheet and not to another for no other reason than their heights. In a window of 850 points the halfway mark of one is at 136 points and that of the other at 170, and the flick was 150 long. It is older than `e69ae721`: a slow drag of more than 382 points led there too. With that correction a flick does. What becomes of a sheet that lies low when the phone goes dark hangs on whether the host can keep its views; see below.

**When the phone goes dark**, the app is built again. A host keeps its views only where the new tree is the old one, node for node, and otherwise makes all of them anew. Then the motion engine knows nothing of the page any more. Which it is was looked at by the workstream of the labs, in the system's own printout of the views (**emulator**, API 36, each screen once; two printouts without a change had every number in common):

| Screen | Views before and after | Kept |
|---|---|---|
| Travel, Discover, nothing open | 377 and 377 | all |
| Travel, Discover, a sheet open, low or in its place | 390 and 390 | none |
| Finance, Overview, nothing open | 364 and 363 | none |
| Finance, Goals, a sheet open and low | 586 and 326 | none |

By reading, the reason in Travel is the name of a node and not its shape: what `cx.dynamic` or `cx.keyed` has built again since the start has new names, and a tree that is built from nothing has the first ones. How little it takes was looked at by the same workstream, on Travel's page Discover with nothing open, each run from a fresh start and after one action (package of `e75e6823`, **emulator**, API 36; the first two runs twice, the others once). What was expected had been written down before:

| Action | New views after it | Left of 377 in the dark |
|---|---|---|
| a menu opened and closed, nothing chosen | none | 377 |
| the same menu, and a place saved | one, in the closed sheet "Add to a list" | 0 |
| that sheet opened and closed | one, at the same place | 0 |
| another tab opened, and back | 163, all of the tab that was opened | 0 |

So one empty view of 377 was another one, and the host made all of them anew. That fits the names of the nodes, which the views do not show. A test over the same page asked the nodes (**headless**): after a place is saved, and after a sheet, the tree has as many nodes as at the start and the same shape, and one of them has a name that was not there. After another tab it has 166 more. It is one page of one app. What it costs was not measured here. The figures for going dark in section 8 are for a tree that is kept.

A correction for the sheet was written for views that are kept, was green, and was taken back before it was published: where the views are new, the component remembered a height that the sheet no longer had. The control on the emulator showed it, before anybody had run the corrected package.

The lightbox and the product detail of `scion-ui` close on a tap beside their content, and told the host that they do not. Back left the page beneath them, and by reading Escape did nothing in a browser. Corrected, headless. They had been taken for two that only the app can judge, because the word was read and not the line below it. Behind it is that the hosts do not agree: iOS gives VoiceOver's gesture to whatever a tap does, Android and the browser go by a flag. That is open. The rule is to be that Back, Escape and that gesture do what a tap beside the content does. It widens a hazard that is there today on one host for one gesture: an app whose tap closes nothing, and that has no button to close, holds its user there.

## 10. The clock of an app that rests

| Why there are no frames | What is right | Until now |
|---|---|---|
| the app is in the background | the clock stands still, and goes on where it was | so it was |
| the app is on the screen and nothing goes on | the time goes on, and the clock has to catch up | it was lost |

So an app that asked `now_ms()` how long ago something was heard "just now" after ten seconds of rest. No timer was late: as long as one waits, the host has frames. The clock catches up before anything looks at it, and not with the next frame, or a timer set by a touch would be due too early.

Three tests: two **headless** in `display.rs`, for what is counted and for a timer after a rest; and one in the real UIKit host (**catalyst**, `mac_answers/poses.rs`), which presses a button, lets the app rest for most of three seconds, presses it again and compares the two clocks. Only the last shows that a host does it. Android does the same by reading and is *compiled*.

The rate that is asked of the screen was not touched. That a timer holds it at its highest until it is due stays open until there is a phone, and what it costs is *not measured*.

## 11. From the launch to the first frame

`benchmarks/perf/results/start-3aadaa7a.txt`: three rounds of five starts each, nothing else on the machine. Milliseconds of the wall clock, median of the medians.

| Release | On a Mac, in the real UIKit host (**catalyst**) | On an Android emulator, API 36 (**emulator**) |
|---|---|---|
| hello-lippie | 246 | 152 |
| Finance | 295 | 159 |
| Travel | 279 | 151 |

On the Mac UIKit needs about 130 ms before it asks for the screen, building it takes 12 ms in the two apps, and 95 to 130 more pass until the first frame after that. On Android, in one start of Finance that was traced, most of it is the system and the host; the layout of the first frame takes 31 ms, and the whole app is made in there, so what the system calls "Displayed" is a frame with content.

`emulator-start-api36.json` is no "before" for this: it is another app, on a busy machine. Android's packages were compiled ahead, which one is not right after it was installed. The Mac's program was linked with `lto = "thin"`.

## 12. Open

- no frame rate was measured: no phone is here. What is asked of a screen is in [refresh-rate.md](refresh-rate.md);
- no real application on this branch uses `ReorderableList` or `zoomable_image`, so what guards them is their own tests and the gestures app. For a saved list in Travel: the list wants one height for all rows, and there a row wraps when the type is large; it scrolls by itself, and there the page does; and a tap on a row opens the place, which was not tried together with the long press that lifts it. The two buttons, or a menu that does the same, have to stay for somebody who cannot drag;
- `notifications_jvm_tests` failed once in a full run ("the system does not wait for ever: wanted given up, got message"), at a load of over 20, and passed three times out of three alone. It is a known fault of that test, and not of anything here: under load it can take the end of one push for that of the next. The repair was not in this branch;
- the first frame of many rows still grows faster than they do, without a field and without a signal as well: where, is not found;
- Finance's first screen was still drawn in every frame 0.8 s after it was shown (one trace on the emulator). Whether that ends was not looked at;
- the release link with `lto = "fat"` fails for Mac Catalyst ("failed to load bitcode"), and "thin" works. The cause was not looked for;
- while a finger takes a page back in Travel on iOS 26, a veil comes over the top of the screen beneath, title and filters alike, and goes when the status bar is dark again (**simulator**, one recording). By reading it is UIKit's own effect at the edge of a scroller under a bar, which `mounter/chrome.rs` asks for. Not corrected: no Simulator is here to see a correction on;
- in a browser a picture in a growing card is not cropped, and a page does not come out of its card;
- how smoothly a thrown list of photographs scrolls: no phone is here. A row is built and its picture asked for five rows before it is seen, and not three, because the spare rows are on the side the list moves to; and a picture that nobody waits for any more is not decoded;
- on the largest screen the memory is what it was.
