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

A card that *closes* to other proportions showed a closer part of its picture at first, because the small view was enlarged until both its sides were covered. The view goes with its place now, and the host shows the part of the picture that has the proportions of the place in that moment. Asked of UIKit's own view while a card closed, all the width of a square photograph was seen each time (**catalyst**, `mac_answers/poses.rs`). On Android the recording of a card that closes shows the right edge of the photograph in every frame, and the closed card is the same to the pixel as before it was opened (**emulator**, API 36). A picture that is shown whole stays whole and in the middle on the way, and one that fills its place is stretched with it: a test in `motion/shape.rs`. Whether the new checks fail on the code before is *not executed*.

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

`cargo run --example rows`, all rounds in `benchmarks/perf/results/host-m1-rows-63af52ea.txt`. Milliseconds of thread CPU on an Apple M1, median of three rounds. **headless**: no native view, so a phone pays more.

| Release | Build | First frame | Leave the app | Go dark | Its frame |
|---|---|---|---|---|---|
| 2,000 rows, `cx.keyed` | 4.2 | 12.8 | 6.6 | 8.4 | 0.6 |
| 8,000 rows, `cx.keyed` | 53.9 | 110.4 | 8.7 | 119.3 | 5.2 |
| 2,000 rows, a plain loop | 5.0 | 13.6 | 0.2 | 6.2 | 0.6 |
| 8,000 rows, a plain loop | 72.4 | 111.9 | 0.4 | 91.8 | 5.1 |
| any number, `VirtualList` | 0.04 | 0.18 | 0.01 | 0.04 | 0.01 |

| Debug | Build | First frame | Leave the app | Go dark | Its frame |
|---|---|---|---|---|---|
| 2,000 rows, `cx.keyed` | 32.0 | 76.5 | 12.9 | 50.9 | 2.6 |
| 8,000 rows, `cx.keyed` | 395.6 | 651.1 | 18.8 | 687.1 | 14.4 |
| 2,000 rows, a plain loop | 57.1 | 73.9 | 11.1 | 57.9 | 2.5 |
| 8,000 rows, a plain loop | 845.4 | 637.3 | 11.9 | 840.6 | 14.4 |
| any number, `VirtualList` | 0.17 | 0.84 | 0.34 | 0.17 | 0.06 |

**Twice the rows cost four times as much, to build and to go dark, in both.** `cx.keyed` does not help against it. In a debug build a plain loop says that none of its values come back and to use `cx.keyed`: following that gives a developer their values back, not a cheaper list. What is cheap is a `VirtualList`, at any length.

By reading, the two have different causes: `scope/hooks.rs:96` and `runtime/keyed.rs` for `cx.keyed`, `signal.rs:389` for a plain loop. `63af52ea` is a fair "before" for a change of these: the walk over all children and the comparison of every key with every other are both the old code there, and in the files of the scope, the signals, the stores and the restoring it differs from `c4238268` by 17 lines in `runtime.rs`. The "after" is *not executed*.

## 9. Open

- no frame rate was measured: no phone is here;
- while a finger takes a page back in Travel on iOS 26, a veil comes over the top of the screen beneath, title and filters alike, and goes when the status bar is dark again (**simulator**, one recording). By reading it is UIKit's own effect at the edge of a scroller under a bar, which `mounter/chrome.rs` asks for. Not corrected: no Simulator is here to see a correction on;
- in a browser a picture in a growing card is not cropped, and a page does not come out of its card;
- how smoothly a thrown list of photographs scrolls: no phone is here. A row is built and its picture asked for five rows before it is seen, and not three, because the spare rows are on the side the list moves to; and a picture that nobody waits for any more is not decoded;
- on the largest screen the memory is what it was.
