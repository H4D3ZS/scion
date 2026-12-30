# Does the candidate C4 pass the gate, from nothing and every time? (FRAMEWORK-09, C4-rounds)

Three rounds of `scripts/gate/full-gate.sh` on C4 = `2cdbf8f`, on 30 December 2026, by a verifier who built none of it.
The method is that of [c3-gate-rounds.md](c3-gate-rounds.md), with the scripts that C4 itself carries.

**C4 passes the gate.** All three rounds count, and each ended with exit 0 and `full-gate: passed`, 69 of 69 steps.

**It passes from nothing.** Round 1 was built with the workspace's build root, the shared store and the `scion verify`
harnesses deleted. Its log has 1142 `Compiling` lines (a crate has one for each target and feature set), and both iOS
release binaries were compiled.

**It repeated.** The rounds agree on every step and on the outcome of all 3313 test results (3297 passed, 16 ignored), and so
does the assembler's own run. Three passes do not exclude a rare race: a fault that fails up to 63% of rounds can still
pass three (95% limit). Compiling from nothing was done **once**.

These rounds certify `2cdbf8f` on this machine and no later commit. Nothing here ran on a phone, a simulator or an emulator.

## The rounds

HEAD was `2cdbf8f` itself in every round, in the new worktree `~/.scion-gate/wt/c4-rounds`.

| | round 1 | round 2 | round 3 |
|---|---|---|---|
| name | `c4-r1-cold` | `c4-r2-warm` | `c4-r3-restore` |
| state | from nothing: no `target/`, no store | warm: `target/` and store of round 1 | restore: `target/` deleted, store kept |
| `Compiling` lines | **1142** | 92 | 92 |
| of these, upstream Cargo (steps 44, 45) | 92 | 92 | 92 |
| `Checking` lines | 336 | 233 | 233 |
| iOS release builds (steps 57, 58) | **45 and 8 crates**, 51.1 and 16.6 s | 0 compiled, 0.15 and 0.10 s | 0 compiled, 0.15 and 0.10 s |
| exit | 0 | 0 | 0 |
| last line | `full-gate: passed` | `full-gate: passed` | `full-gate: passed` |
| failed steps | none | none | none |
| failed tests | none | none | none |
| wall clock under the lock | 2299 s | 784 s | 782 s |
| wait for the lock before it | 1 s | 1 s | 1 s |
| free space at the lock, after (lowest), GiB | 80.2, 59.4 (59.4) | 59.5, 59.2 (58.2) | 59.2, 58.9 (57.9) |
| standing | clean | clean | clean |

No round was void and none was repeated. There was no fourth round, because no two rounds disagreed about any test. No
reclaim was needed. `docs --write` said `up to date`, and the tree was clean after every round.

### What was deleted before round 1

Once, at 11:48 to 11:49, with the build lock held and no compiler running (sizes by `du`):

| under `~/.cargo/targets/` | GiB |
|---|---|
| `scion-9a7cab63`, the workspace's build root | 21.0 |
| `shared-deps` | 15.9 |
| `scion-verify-harness-ca6a8354` | 9.4 |
| `scion-verify-harness-c81cce67` | 0.8 |

Free space went from 33.5 to 80.2 GiB. The round took the lock eight seconds later, and no build was seen in between.

**What "from nothing" leaves out.** Kept were: the downloaded sources of the dependencies, 1.4 GiB of build roots of
projects that earlier test runs had made, and the 187 MiB of `~/.scion/cache`. The toolchains are the installed ones. It is a build from
nothing on a prepared machine, not a new machine.

The cold work by step, in `Compiling` lines: 316 in the workspace lint, 300 in the release build of the CLI (step 42), 92 with upstream
Cargo, 53 for the two iOS binaries, and the rest in the lints and tests of the other targets. `cargo run -q` prints no
`Compiling` line, so 1142 is a lower limit.

### How a round was judged

- `watch.py` of the candidate decided, from outside. The standing of each round was read first, and that it counts was written
  down with the time before `result.txt` and `gate.log` were opened.
- The watcher took 2184, 748 and 746 samples; the longest gap was 1.3 s.
- It saw no foreign build process and no guarded build by anybody else in any round, and none while a round waited.
- The branch moved a minute before round 1 (`a852266`, documents only). That is not a build, and the worktree stayed at C4.

## Finding 1: the iOS release binaries are the same bytes from nothing

SCION016 read the same two files in all three rounds and in the assembler's run, which was built in another checkout:
`17181a4a…` (gallery) and `d82c57c1…` (remote). The cold build made them again bit for bit. That holds for this machine, this toolchain
and these two binaries; nothing else was compared.

## Finding 2: rounds 2 and 3 compiled nothing of C4 but what upstream Cargo needs

As with C3, a round that is not cold repeats the *running* of the tests, not the compiling. Deleting `target/` changes
nothing: the store fills it again, and round 3 was as fast as round 2. **A second build from nothing is *not executed*.**

## Finding 3: one check does not run inside step 46, and the step passes

Step 46, `bench.py selftest`, gives correct and faulty small apps to the gates of the benchmark. In all 7 cases that have to fail at
`scion check --strict`, in every round and in the assembler's run, the first message of the output is:

    NOT RUN: which sdk features `app` compiles is not known: cargo tree: error: failed to download `jni v0.22.5` (SCION021)

- The self-test compares only *which gate* failed, and prints the first line with the word `error`. So its log does not
  show that the planted fault was the reason, for any of the 7.
- Nothing suggests that it was not. The correct apps pass the same gate, and by the code (`check.rs`) a check that did not run gives
  *degraded*, which fails only with `--require-tools`. This was read, not tried.
- The likely cause: a new app gets the newest `jni`, which is 0.22.5 now, while C4's lockfile has 0.22.4. Only an Android build
  downloads it, and the check asks Cargo offline. If so, **a new app is not checked for SCION021 until something has fetched its
  Android dependencies**, and what a scaffolded app compiles in the gate depends on what crates.io has that day.
- C3's rounds do not have this line.

It is not a failure of the gate. SCION021 did run on the framework itself (step 61: 21 modules, 13 apps, *passed*).

## Finding 4: the exit status in `<name>-run.done` is not the gate's

`round.sh` ends by printing the standing, so `detached.sh` writes `exit=0` into `<name>-run.done` whatever the gate did. By the
code, a failed round leaves `exit=0` there too. The gate's own status is in `result.txt`, which is what this report uses. The
script says so, but the name of the other file invites the mistake.

## Finding 5: each round leaves build roots that nothing uses again

After the deletion `~/.cargo/targets` had 85 directories, and 107 after round 3. Three of the 22 are the workspace's root, the
store and the harness. The other 19 belong to projects that tests made under a new name. The cost is small, 0.3 GiB of free
space for a warm round.

## The races of the earlier candidates

The binaries are those that step 29 of round 3 ran: their paths are in the `Running …` lines of its log. They were built in
round 1 (11:58 and 11:59) and not again. Each was run from its crate's directory, nothing was compiled, and every run's result was kept.

| binary | tests | failed, quiet | failed, under load |
|---|---|---|---|
| `android-contract-probe` | 4 | **0 of 200** | 0 of 200 |
| `scion-core`, unit tests | 248 and 1 ignored | **0 of 200** | 0 of 200 |
| `scion-core`, its 21 integration test binaries | 170 | 0 of 200 each | *not executed* |

*Under load* means both binaries at once beside eight busy processes. The integration binaries ran one after another; the load
average was between 3.7 and 7.9 then. 0 of 200 leaves a rate of up to 1.5% possible (95% limit).

One of the earlier races showed only in upstream Cargo's build of `scion-core`. Step 44 passed in all three rounds, but the gate deletes that
binary, so it was not run 200 times: *not executed*.

## What ran

- **Steps:** 69, plus `cargo fmt --all --check`, which is recorded and not gated: 9285 differences in every round.
- **Step 29, the workspace:** 2648 discovered, 2634 passed, 14 ignored, 239 binaries, none unfinished, in every round.
- **`scion check --strict --require-tools`:** PASS on tree `2cdbf8fc74b1`, 0 diagnostics in 804 files, 37 crates read.
- **`scion verify`:** *passed* with 0 violations in every round: `hello-lippie` in 24 scenarios, Finance with 33 of 33 routes in 792,
  Travel with 40 of 40 in 960. Touch targets that are too small and declared as justified: 126 in Finance, 252 in Travel.
- **`cargo audit` and `cargo deny`:** *passed*, 436 dependencies.

The longest steps, in seconds, to about a second. The load average was between 1.8 and 10.0.

| step | round 1 | round 2 | round 3 |
|---|---|---|---|
| 29, workspace tests | 646 | 276 | 267 |
| 36, ignored `cli_tests` | 221 | 12 | 8 |
| 46, `bench.py selftest` | 189 | 170 | 169 |
| 42, cost of motion, release build | 160 | 1 | 1 |
| 6, workspace lint | 158 | 1 | 2 |
| 45, upstream check | 91 | 94 | 96 |
| 38, every scaffolded profile | 86 | 71 | 70 |

## Unsupported, skipped or not executed

1. **Devices, simulators, emulators and browsers:** *not executed*. Every step runs on the host.
2. **Eight ignored tests are in no step by themselves.** `launch` is run by the other tests of its file. *Not executed* are `print_the_calls`,
   `what_a_with_and_a_delivery_cost` and the doc examples of `AiSkill`, `DeepLinkTable`, `hero`, `rich` and `shader`.
3. **Routes of `hello-lippie`:** *unsupported*. It has no `Router`, so only its launch screen was verified.
4. **What `scion verify` says it did not judge:** no route is declared in an empty or a loading state; widths inside sideways
   scrollers (1344 nodes in Finance, 4752 in Travel); the contrast of 72 and 96 texts without an opaque background.
5. **`limits` (SCION029, SCION030):** skipped. `Cargo.toml` sets none.
6. **`knowledge validate`:** *passed* with notes. Entries 0041 to 0050 are not in `index.json`, and evidence outside the
   repository was not checked.
7. **The storage path (exit 75)** was not reached by a real full disk.
8. **The watcher can miss a process** that lives for less than about 1.1 s.

## Corrections to the brief

- A cold round was expected to take an hour or more. It took 38 minutes.
- The watcher counts 71 steps, not 69: it also counts the two lines about `cargo fmt`.

## Evidence

Kept outside the repository, in `~/.scion-gate/`: `rounds/c4-r1-cold`, `rounds/c4-r2-warm` and `rounds/c4-r3-restore` (standing, samples,
log, result, tree afterwards), `logs/c4-r1-purge.log` (what was deleted), `logs/c4-stress-*.txt` (every repeated run) and
`logs/c4-evidence/` (the notes on which rounds count, the comparison and the scripts that made it).
