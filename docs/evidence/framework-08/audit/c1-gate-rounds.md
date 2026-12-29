# Does the integrated candidate C1 pass the gate, and repeatably? (FRAMEWORK-08.4, C1-rounds)

Three rounds of `~/.scion-gate/full-gate.sh` on C1 = `d2c3133`, then four experiments. The method is that of
[gate-repeatability.md](gate-repeatability.md) (P9).

**C1 does not pass the gate.** All three rounds stand, and all three exited 1 with steps 14, 42 and 48 failed.

**C1 is not repeatable.** The failed steps agree, the failed tests do not. One test failed in rounds 1 and 2 and
passed in round 3 on the same code. It is a new test race, and it fails 65% of runs.

There are two causes, and neither is one of P9's:

1. `ARCHITECTURE.md` and `llms.txt` are out of date (deterministic).
2. `route_ops_reach_the_frame` shares a process-global flag with its sibling tests (a race).

These rounds certify nothing about a commit after `d2c3133`. A candidate with the two fixes needs rounds of its own.

## The rounds

Worktree commit in every round: `e0a07c4`. It is code-identical to C1 `d2c3133`: `git diff d2c3133 --stat` lists two
files, both under `docs/`.

| | round 1 | round 2 | round 3 |
|---|---|---|---|
| log | `c1-r1-cold.log` | `c1-r2-warm.log` | `c1-r3-cold.log` |
| state | cold: a new worktree with no `target/` | warm: straight after round 1 | cold: `target/` deleted |
| crates compiled | 172 | 92 | 92 |
| iOS release builds | **compiled** (1m 22s, 55 s), then 0.36 s, 0.23 s | nothing to do, 4 times | **restored** from the shared cache, 4 builds of 0.22 to 0.52 s |
| exit | 1 | 1 | 1 |
| last line | `FAILED, 3 step(s)` | `FAILED, 3 step(s)` | `FAILED, 3 step(s)` |
| failed steps | 14, 42, 48 | 14, 42, 48 | 14, 42, 48 |
| failed tests in step 14 | the docs test and the route test | the docs test and the route test | the docs test only |
| wall clock | 3333 s | 2018 s | 1507 s |
| free space before, after (lowest) | 47.1, 39.0 (38.5) GiB | 39.0, 38.9 (30.8) GiB | 38.9, 38.7 (37.8) GiB |
| standing | clean | clean | clean |

- The docs test is `committed_docs_match_this_repository`. The route test is `route_ops_reach_the_frame`.
- Rounds 1 and 2 gave the same outcome for every test. Rounds 2 and 3 differ in one, the route test.
- **"Cold" meant two different things.** Round 1 had no units for this code and compiled 172 crates, including both iOS
  release binaries. Round 3 also began without `target/`, but compiled as many crates as the warm round: the Cargo fork
  restored the rest from `~/.cargo/targets`. Round 3 is a restore round, not a second cold build.
- The gate's own `docs --write` step rewrites the two stale files. They were saved as a patch (identical in all three
  rounds) and put back with `git checkout` before the next round, so each round began on a clean tree.

### How a round was judged

The conditions that void a round were written into a watcher before round 1. It sampled the machine about every 1.5 s and
never read the round's exit status. Its verdict was read before the result, in every round. A round is void if:

- a build process, or a guarded build in `guard.jsonl`, was not the round's own;
- the worktree's HEAD, the Cargo binary or `full-gate.sh` changed during it;
- the tree was dirty at the start, or not code-identical to C1.

None of these happened in rounds 1 to 3. The main checkout's HEAD moved during rounds 1 and 2, which is not a build.

The watcher flagged the experiments as void for "1 guarded build by someone else". That was a false alarm: the build was
the experiment script itself, and the watcher excuses only `full-gate.sh`. There was no other entry and no foreign process.

## Finding 1: the generated docs are out of date (deterministic)

`f2affbc` added `examples/android-contract-probe` to the workspace, and the public API of `scion-cli` changed. Nobody ran
`scion docs --write` afterwards. One cause fails three steps:

- **step 14**: `committed_docs_match_this_repository` (`crates/scion-cli/tests/project_docs_tests.rs:60`);
- **step 42**: `scion check --strict --require-tools`, with SCION013 for both files;
- **step 48**: the clean-tree check, because `docs --write` (step 46) has by then rewritten them.

The failure also hid a check: step 42 reported `NOT RUN: cargo_check`. With the docs regenerated in the worktree,
`scion check --strict --require-tools` passes with 0 diagnostics and `cargo_check` passes too, so nothing else was behind
it. The docs were then put back. Fix: run `scion docs --write` last, after every other edit to a public API, and commit.

## Finding 2: a new test race in the contract probe (65%)

`examples/android-contract-probe/src/lib.rs:661`: `the rebuild queued no PushRoute`.

`WANT_PUSH` is a process-global `AtomicBool` (:33). The test sets it (:657) and calls `build_probe`, which takes it with
`swap(false)` (:508). Two sibling tests, `expected_android_tree` and `probe_mounts_every_widget_kind`, also call
`build_probe`. When one of them gets there first, it takes the flag and the test finds no route op.

The binary that step 14 builds, run again without recompiling:

| how it was run | failed |
|---|---|
| all three tests, default threads, as in the gate | **130 of 200** |
| all three tests, `--test-threads=1` | 0 of 200 |
| the route test alone | 0 of 200 |

It is the same kind of defect as the one fixed at `e1535b5`: global state shared by concurrent tests. A lock must be held
by all three tests. A lock in the route test alone would change nothing.

This is a fault in the tests. These runs say nothing about route ops in a running app.

## P9's race: `e1535b5` holds

Step 25 passed in all three rounds, with 219 `scion-core` unit tests passed each time. That alone proves little: at P9's
10%, three passes happen 73% of the time without any fix. So the two versions were built with upstream stable (Cargo
1.98.1) into fresh target directories and run in alternating blocks of 50:

| | block 1 | block 2 | block 3 | block 4 | total |
|---|---|---|---|---|---|
| `431a793`, not fixed | 6 | 2 | 4 | 1 | **13 of 200** |
| C1 | 0 | 0 | 0 | 0 | **0 of 200** |

Every failure was `a_dropped_frame_keeps_its_cause`. The chance of a split this uneven if the two had the same rate is
about 1 in 10,000 (Fisher's exact test, one-sided). 0 of 200 does not prove a rate of zero: the 95% upper limit is 1.5%.

## SCION016 on a restored binary

It still passes on C1. `target/aarch64-apple-ios/release/scion-gallery` was deleted and built again:

```
before mtime=2026-12-29T16:26:21 inode=93821627 sha=6e9504c9676135ec
rebuild began 2026-12-29T17:28:55
    Finished `release` profile [optimized] target(s) in 0.88s
after  mtime=2026-12-29T16:26:21 inode=93821627 sha=6e9504c9676135ec
release_binary_audit   pass     2 binaries scanned (SCION016)
```

The file came back as a hard link to the same unit, with its original time, and was accepted. Round 3 shows the same inside
a whole round, for both binaries. Round 1 is the case where they were really compiled.

The SHA-256s (`6e9504c9…` gallery, `ce40b910…` remote) are also the ones P9 recorded for `431a793`. SCION016 therefore
audited the same bytes as P9 did. What is new here is the changed `scion-cli` that audits them.

## What ran

- **Steps:** 48, plus `cargo fmt --all --check`, which is recorded and not gated: 7547 differences in every round.
- **Step 14:** 2193 discovered, 2181 executed, 12 ignored, 202 binaries, in every round. That is 5 tests more than P9: three
  in the probe, `a_guest_asks_for_a_plate_by_a_name_a_page_can_resolve` and
  `relro_must_end_on_a_16kb_boundary_or_fill_its_load_segment`.
- **`unfinished_binaries`:** 0 in all ten `run-tests.py` steps of every round.
- **`crates_read`:** 35, not the 34 in the brief. C1 adds a crate, and `cargo metadata` also reports 35.
- **`scion verify`** (step 43): green in every round. It means one screen of one app, `hello-lippie`, over 22 selected
  scenarios. It does not mean "the app passed", and says nothing about the labs or any other screen.
- **`exit 75`:** never.

## Durations

Not comparable between rounds. The machine was not quiet: an Android emulator stayed booted (265% CPU when sampled before
round 1), about 2 GiB of swap was in use, and the load average ran from 5.9 to 27.4. Seconds, from the watcher:

| step | round 1 | round 2 | round 3 |
|---|---|---|---|
| 14, workspace tests | 1164 | 613 | 483 |
| `bench.py selftest` | 551 | 433 | 412 |
| ignored `cli_tests` | 343 | 37 | 28 |
| 25, upstream tests | 286 | 448 | 210 |

Step 25 builds into a fresh directory every time, so its spread (210 to 448 s) shows how much is noise. The "cold" round 3
was faster than the warm round 2.

## Unverified, unsupported or skipped

1. **C1 has no green round, so nothing shows that it could have one.** Each failing step was explained by one of the two
   causes, but the gate has not been run with both fixed.
2. **The other 45 steps are green three times, not proven repeatable.** P9's caution applies: a rare race can pass three
   rounds. Two such races have now been found in two series. I did not search the other test binaries for the same pattern.
3. **Step 42 did not run `cargo_check` in any round.** It ran once, in the experiment.
4. **The watcher can miss a process** that lives for less than about 1.5 s. A guarded build of any length is in
   `guard.jsonl`; an unguarded one that short would not be seen.
5. **`sdk_consistency` (SCION021) was skipped** in every round: `scion.toml` enables no `[sdk]` module.
6. **Twelve tests stay ignored in step 14.** Later steps run some of them by name; the rest never ran.
7. **No device, simulator, emulator or browser behaviour.** Every step is a host test. The emulator was left alone.
8. **The storage path (`exit 75`) was not exercised.** The lowest free space was 30.8 GiB.
9. **Power.** The Mac ran on a 15 W adapter with the battery at 2 to 7% and not charging. No round was affected, but a
   shutdown would have lost one.

## Corrections to the brief

- `crates_read` is 35, not 34.
- `~/.scion-gate/aenv.sh` begins with `cd ~/Desktop/scion`. Sourcing it from a worktree moves the shell into the main
  checkout. It was not sourced here: `full-gate.sh` exports Temurin 21 itself.

## Evidence

Everything is in `~/.scion-gate/logs/c1-evidence/`: for each round the log, the exit status, the standing, the watcher's
samples, the recorded test failures and the `docs --write` patch; the experiments in `c1-exp.log`; and the scripts
`c1-round.sh`, `c1-watch.py`, `c1-read.py` and `c1-exp.sh`.
