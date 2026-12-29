# Does the integrated candidate C3 pass the gate, and repeatably? (FRAMEWORK-09, C3-rounds)

Three rounds of `~/.scion-gate/full-gate.sh` that count, and one that is void, on C3 = `c0be972`. The method is that of
[gate-repeatability.md](../framework-08/audit/gate-repeatability.md) (P9) and
[c1-gate-rounds.md](../framework-08/audit/c1-gate-rounds.md).

**C3 passes the gate.** All three rounds stand, and each ended with exit 0 and `full-gate: passed`, 56 of 56 steps.

**It repeated.** The three rounds agree on every step and on the outcome of all 3243 test results (3227 passed, 16
ignored). Three passes do not exclude a rare race: a fault that fails up to 63% of rounds can still pass three (95% limit).

**None of the three was a cold build.** Every round took almost all of C3's units from the shared store (finding 1).

These rounds certify `c0be972` on this machine and no later commit. The gate does not test the defects that the review by
reading found (`c3-acceptance.md`, on the branch).

## The rounds

HEAD was `c0be972` itself in every round, in the worktree `~/.scion-gate/wt/c3-rounds`.

| | round 0 | round 1 | round 2 | round 3 |
|---|---|---|---|---|
| log | `c3-r1-cold.log` | `c3-r1b-cold.log` | `c3-r2-warm.log` | `c3-r3-restore.log` |
| state | no `target/` | restore: `target/` deleted | warm: `target/` of round 1 | restore: `target/` deleted |
| `Compiling` lines | 57, until it was stopped | 103 | 101 | 101 |
| of these, upstream Cargo (steps 33, 34) | not reached | 92 | 92 | 92 |
| iOS release builds (steps 46 to 49) | not reached | 0 compiled, 0.09 to 0.17 s | 0 compiled, 0.09 to 0.19 s | 0 compiled, 0.10 to 0.23 s |
| exit | none, stopped by hand | 0 | 0 | 0 |
| last line | none, stopped in step 25 | `full-gate: passed` | `full-gate: passed` | `full-gate: passed` |
| failed steps | 18 | none | none | none |
| failed tests | 2 (below) | none | none | none |
| wall clock under the lock | about 9 min | 899 s | 783 s | 838 s |
| wait for the lock before it | 0 s | 1 s | 299 s | 505 s |
| free space at the lock, after (lowest), GiB | 34.2, not recorded (28.1) | 31.1, 28.5 (28.1) | 26.2, 25.9 (24.9) | 22.6, 22.4 (21.4) |
| standing | **void** | clean | clean | clean |

- **Round 0 is void.** The main checkout's folder was renamed at 04:08:51, 94 s after the start, and every linked
  worktree lost its git link. Two tests in step 18 then failed with `fatal: not a git repository`:
  `the_record_of_this_repository_is_small_and_names_its_commit` and `every_benchmark_file_is_a_judge`. Both passed in
  rounds 1 to 3. The failures belong to the rename, not to C3.
- The existing worktree was used, and its `target/` was deleted before rounds 1 and 3. No new worktree was made.
- No reclaim was needed. No fourth round was run, because no two rounds disagreed about any test.
- `docs --write` (step 54) said `up to date`, and the tree was clean after every round.

### How a round was judged

The conditions were written down before round 1 (`c3b-VOID-CONDITIONS.txt`). They are the earlier session's seven. The
watcher sampled the machine about every 1.1 s (longest gap 1.9 s) and never read an exit status. The rounds were chained
by a script that read only the standing, the tree and the free space. The standings were read before the results.

The watcher is a changed copy of the earlier session's `c3-watch.py`:

- It checks the git link, HEAD, the Cargo binary, both gate scripts and the build roots at every sample. The original
  checked them about every 20 samples, and would have missed a rename that was undone within seconds.
- It does not hold a build against the round if that build ended before the round had the lock.

`c3b-selftest.sh` proves it on a scratch repository, through the real lock: a clean run stands, and a foreign `rustc`, a
rename undone after 2 s, a stray build root and a changed gate script each void the round. The first version missed the
changed gate script; it was corrected before round 1.

No foreign build process and no foreign guarded build ran during rounds 1 to 3. While rounds 2 and 3 waited for the lock,
the watcher saw 153 and 353 build processes of other workstreams (`fix-ship`, `fix-mcp`, `fix-android`). The last was seen one
second before each round took the lock. The branch moved during round 1 (`22290fb` to `6c1d334`), which is not a build.

## Finding 1: no round compiled C3 from nothing

State of a real cold build of C3: **not executed**.

- Of the 101 to 103 `Compiling` lines in a round, 92 are upstream Cargo's in a fresh directory: `scion-core`,
  `scion-layout`, `scion-cli` and their dependencies. The other 9 to 11 are one crate each time, `scion-cli` or
  `scion-android`. (`Compiling` is not printed for the lints, which show 233, 266 and 236 `Checking` lines.)
- Everything else came from `~/.cargo/targets`. The `scion-core` and `android-contract-probe` test binaries that step 18
  ran are dated 03:18 and 03:20, before any of these rounds.
- **No round compiled an iOS release binary**, not even the first. In C1's first round both were compiled. SCION016 read
  the same bytes three times: `823e33ed…` (gallery) and `464a1e13…` (remote).

So the rounds repeat the *running* of C3's tests three times. They do not repeat its compilation. Only a purge of the
shared store would, and every checkout on this machine shares it.

## Finding 2: round 2 did not follow round 1 directly

Other workstreams' builds took the lock first and held it for 299 s. Their builds use the same store, so round 2 is warm in its
own `target/`, but the store had changed in between. The same happened before round 3 (505 s). No outcome changed.

## Finding 3: free space falls with every round

It was 31.1 GiB before round 1 and 22.4 GiB after round 3, partly from other workstreams' builds between the rounds. The
lowest value was 21.4 GiB. **A fourth round could have started with 2.4 GiB to spare above the 20 GiB floor**, so rounds on
the next candidate will probably need a reclaim first.

## The two races of the earlier candidates

Both test binaries that step 18 ran were run again, 200 times each, without compiling:

| binary | tests | failed | what it shows |
|---|---|---|---|
| `android-contract-probe` | 4 | **0 of 200** | C1's race is gone: the same measurement failed 130 of 200 on C1. All four tests now hold one lock |
| `scion-core`, Cargo fork | 243 | 0 of 200 | little: P9 could not reproduce its race with this build either |

P9's race showed only in upstream Cargo's build. Step 33 passed in all three rounds, but that binary was not run 200 times
on C3: **not executed**. 0 of 200 leaves a rate of up to 1.5% possible (95% limit).

## What ran

- **Steps:** 56, plus `cargo fmt --all --check`, which is recorded and not gated: 8997 differences in every round.
- **Step 18, the workspace:** 2584 discovered, 2570 passed, 14 ignored, 237 binaries, in every round.
- **`unfinished_binaries`:** 0 in all 14 `run-tests.py` steps of every round.
- **`scion check --strict --require-tools`:** PASS on tree `c0be972131db`, not dirty, 0 diagnostics in 798 files, 37
  crates read. `cargo_check` and `sdk_consistency` ran. `limits` was skipped.
- **`scion verify`:** 24 scenarios of `hello-lippie`, 0 violations.

The longest steps, in seconds. The load average was between 1.6 and 8.8, and about 1.5 GiB of swap was in use.

| step | round 1 | round 2 | round 3 |
|---|---|---|---|
| 18, workspace tests | 241 | 259 | 281 |
| 35, `bench.py selftest` | 152 | 157 | 161 |
| 33, upstream tests | 20 | 20 | 23 |
| 34, upstream check | 72 | 80 | 86 |
| 25, ignored `cli_tests` | 91 | 15 | 15 |

## Unsupported, skipped or not executed

1. **Eight ignored tests are in no step of the gate**, so nothing here says that they work: `launch` (travel's
   `cold_launch.rs`), `print_the_calls`, `what_a_with_and_a_delivery_cost`, and the doc examples of `AiSkill`,
   `DeepLinkTable`, `hero`, `rich` and `shader`. *Not executed.*
2. **Routes in `scion verify`: *unsupported*.** It says so itself: `hello-lippie` creates no `Router`, so only its launch
   screen was verified. The labs and every other app were not verified.
3. **`limits` (SCION029, SCION030): skipped.** `Cargo.toml` sets no limits.
4. **`knowledge validate` passes with notes.** Entries 0041 to 0050 are not in `index.json`, and evidence outside the
   repository was not checked.
5. **Devices, simulators, emulators and browsers: *not executed*.** Every step runs on the host.
6. **The storage path (exit 75) was not exercised.**
7. **The watcher can miss an unguarded process** that lives for less than about 1.1 s.

## Corrections to the brief

- The "cold" first round was already a restore round. The brief expected this only of round 3.
- "Warm, straight after round 1" could not be had while other workstreams were waiting for the lock (finding 2).
- The seventh condition of the watcher worked as written, but checked too seldom (above).

## Evidence

Everything is in `~/.scion-gate/logs/c3-evidence/`: for each round the log, the exit status, the standing, the watcher's
samples and the tree afterwards; `c3b-read.out` (the comparison), `c3b-stress-*.txt`, the conditions, and the scripts
`c3b-round.sh`, `c3b-watch.py`, `c3b-chain.sh`, `c3b-selftest.sh` and `c3-read.py`. The void round's files are kept there.
