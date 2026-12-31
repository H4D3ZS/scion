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
| What a row became never depends on what was shown before | 400 random trees, 12 changes each, compared with a fresh layout after every change |

Said to be one line by their nature: the drawn navigation bar, the days of a week and of a month, the columns of a table.

**What it changes at the usual type size:** a row whose word was broken there. Equal columns are no longer equal then. One existing test had such a word ("extraordinarily", 144 points in a column of 138); it has a shorter one now, and its assertions are the same.

**The frozen solutions of our own benchmark.** Of the solutions that `word_broken` had refused, all pass as they are but one. `plant-shelf/good/recycled-list` has a row that says it is 104 points high, in a list that recycles such rows. At 3.1 times the type "Basil" and "Remove" need more than the line has, and two lines more than the height. A row with a height is left alone, so the word breaks there. `YOUNGER_RULES` in `bench.py` names that one solution now; it excused every app before, also one that `score` judges.

**An older fault, corrected with it:** in a row with a column that holds a wrapping row, the word kept in there pushed the outer row's button out of the window (x = 551 at 320 points). `the_words_of_a_row_that_wraps_do_not_push_out_what_stands_beside_it`.

## 2. Work that was done twice (`2de96302`)

`cargo run --release --example work` in `benchmarks/perf/app`, `bef61bf4` against the change, run in turn three times under the lock. Counts were the same in every run; times are the first run of the quietest round.

| Per step, or per start of the transitions | Before | After |
|---|---|---|
| Layout transitions of 48 views, thread CPU P50 | 259 µs | 40 µs |
| of 192 views | 3,837 µs | 160 µs |
| of 768 views | 60,228 µs | 642 µs |
| Pictures from memory in recycled cells, thread CPU P95 | 2,093 µs | 118 µs |
| the same, bytes from the heap | 466 kB | 295 kB |
| A list that scrolls, texts the platform measures | 2.03 | 1.01 |
| A list with motion and state, texts the platform measures | 2.28 | 1.64 |

**What it costs:** 240 bound labels take 530 allocations a step and not 526, and the platform measures 1.20 texts and not 1.10. In the quietest round the CPU time of that workload was 7 per cent higher, and that of a list with motion and state 6. One cause was removed after it; whether the rest is gone is *inconclusive*, because the runs since differ among themselves by 40 per cent.

All rounds as they were printed: `benchmarks/perf/results/host-m1-work-2026-12-31.txt`. The program counted the heap then; it no longer does, because `unsafe` has no place there (SCION006), and `work_budgets.rs` does it.

Kept by `work_budgets.rs` (a row that comes into a list is measured once; a picture that was sent is a number on the wire) and `motion_cost.rs` (sixteen times the views take less than 48 times as long; they took about 230).

DevTools copies up to 400 operations a frame in builds that have it: 15 µs at worst before, left alone.
