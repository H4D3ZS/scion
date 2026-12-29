# Is the acceptance gate repeatable? (FRAMEWORK-08.3, P9)

Three rounds of `~/.scion-gate/full-gate.sh` on the frozen candidate `431a793`, plus five
isolating experiments. The candidate did not move during any of it: this worktree is pinned at
`431a793`, the same tree the main checkout held when the series began, and the siblings' commits to
the branch did not reach it.

**The answer is no.** Rounds on a byte-identical tree failed different sets of steps. The cause is
named below, measured at 10%, and is not environmental. Separately, the candidate was never
gate-green at all, for a reason unrelated to repeatability — so no round of this series could have
come back green, and any earlier "clean round" treated as evidence for this candidate must predate
`16cb7bc` (08:21:53) and was therefore a round on a different tree.

Raw logs for every round and experiment are preserved under `~/.scion-gate/logs/p9-evidence/`,
including the void round and the operator-induced artefact.

## What these rounds certify

They certify `431a793` and nothing after it. A green step in a round here is a statement about one
commit on one machine, not a verdict on the project and not evidence for any later commit. The
corrections that landed on the branch during this series (`fae28ec`, `e1535b5`, `d45e43c`,
`79be3d6`, and the rest) are **not** covered: an integrated candidate containing them needs its own
rounds, and none of the results below transfer to it.

## The rounds

| | round 1 | round 2 | round 3 | round 4 |
|---|---|---|---|---|
| log | `p9-r1-cold.log` | `p9-r2-warm.log` | `p9-r3-warm.log` | `p9-r4-cold.log` |
| state | cold by absence (no local `target/`) | warm | warm | **cold by deletion** (`target/` removed) |
| exit | 1 | 1 | 1 | 1 |
| last line | `FAILED, 2 step(s)` | `FAILED, 2 step(s)` | `FAILED, 1 step(s)` | `FAILED, 1 step(s)` |
| wall clock | 1617 s | 585 s | 1382 s | 1170 s |
| steps failed | {14} + one operator artefact | **{14, 25}** | {14} | {14} |
| `Compiling` lines | 161 | 94 | 92 | 93 |
| iOS release builds | **compiled** (34.5 s, 30.1 s) then 0.72 s, 1.51 s | 4 no-ops | 4 no-ops | **4 no-ops** (0.33/0.22/0.25/0.23 s) |
| free space | 29.5 → 21 GiB | 53.9 → 51 GiB | 50 → 50 GiB | 51 → 51 GiB |
| load at step 14 | 4.9 → 7.1 | 6.9 → 8.0 | 8.6 → 9.3 | 8.3 → … |
| standing | **void**, kept | clean | clean | clean |

Every round shares one tree: `431a793`, clean before and after (bar round 1's operator artefact).
Step 14's counts are byte-identical in all four: `2188 / 2176 / 2175 / 1 / 12 / 0 / 200 / 0`.

### "Cold" and "warm" are barely different experiments on this machine

The brief treats them as two experiments, and they should be. They are not, here. Round 4 deleted
the worktree's `target/` outright and still compiled **93** crates against round 3's 92 — because
the Cargo fork keeps units in the shared, content-addressed `~/.cargo/targets` (41 GiB) and hard-links
them in. A cold worktree is a warm machine. The only genuinely cold experiment available would purge
`~/.cargo/targets`, which every checkout on this machine shares, and which no round may do.

So: three valid rounds (2, 3, 4), one of which is as cold as this tree can be made, and they failed
{14, 25}, {14}, {14}. Two agree exactly; the third carries the extra 10% race. Round 1 is void.

Round 1 is void and was declared so **before its result was known**, which is the method and not a
disposition about the outcome. Two independent reasons: it started 08:42:50, inside P7's 08:41–09:02
build window; and P7's 8.1 GiB reclaim of `*/debug/incremental` at 08:40 landed between it and its
own baseline, so its cold/warm state is not the state rounds 2 and 3 test. A round whose
preconditions differ from the series cannot join the series even if it passes. It is preserved
because failed and void runs are evidence.

Rounds 2 and 3 are directly comparable: identical state, and **step-for-step identical test counts**
across all ten `run-tests.py` invocations (`2188/2176`, `5/4`, `17/17`, `20/20`, `334/31`, `44/44`,
`28/1`, `1/1`, `5/1`, `5/5`). They did the same work and failed different steps.

### The gate is 48 stepped commands, not 46

Once the loops expand: 13 clippy (workspace, both iOS targets × 5 feature sets, Android, wasm),
10 test and script steps, 3 upstream-Cargo, 11 Python and audit, 4 iOS release builds, 5 `scion`
subcommands, 2 git. `cargo fmt --all --check` is a 49th command that is recorded and not stepped;
it reported **7524** differences in every round, which is the documented exception in
`docs/TESTING.md` and not a gate result.

## Finding 1 — the candidate was never gate-green (deterministic)

Step 14, `run-tests.py --min 1000 -- --workspace --no-fail-fast`, exit 101 in all four rounds with
identical counts: **discovered 2188, executed 2176, passed 2175, failed 1, ignored 12, filtered_out
0, binaries 200, unfinished_binaries 0**.

One test: `cli::a_miss_builds_in_the_cache_and_the_next_ship_is_a_hit`, panicking at
`crates/scion-cli/tests/release_tests.rs:743`.

```
["ship","--stage","production","--platform","ios","--package","demo","--static-only",...]
[scion ship] not verified: `demo` does not depend on `scion`, and --static-only compiles nothing
[scion ship] scion verify did not run — blocking this store build
```

The test (`release_tests.rs:862`) hard-codes `--static-only` and asserts success. `16cb7bc`, *"a
gate that could not run is not a pass for a store build"*, committed **08:21:53 on 2026-12-29, seven
commits before the freeze**, made `ship` refuse exactly that case. `git log 16cb7bc..431a793 --
crates/scion-cli/tests/release_tests.rs` is empty: the guard landed and the test contradicting it
was never updated.

**Determinism — five observations, then three more in isolation.** Three isolated runs of the target
alone (`p9-det-1/2/3.log`, 18 s / 14 s / 16 s) all gave exit 101, `31 discovered, 30 passed, 1
failed`, same panic site, under load before→after of [4.5]→[5.1], [4.7]→[7.9] and [7.6]→[10.3] — a
**2.3× spread in load with no change in outcome** — and 53.9 GiB free throughout, so the storage
guard was nowhere near its floor. Load-independent, cache-independent, storage-independent.

**A second cause the gate hides.** The isolated runs print a line the gate's rounds do not:

```
[scion ship] scion check could not run every guardrail — blocking this store build
```

The pre-flight blocks for **two** reasons, and which fire depends on the environment.
`full-gate.sh:25` exports `ANDROID_HOME` and `JAVA_HOME`, so inside the gate the sandbox's
`scion check` finds its tools and only the verify cause fires; under bare `~/.scion-gate/gate`,
which exports neither, `scion check` reports DEGRADED inside the sandbox and that cause fires too.
A fix addressing only the verify cause would still fail for anyone running the suite from a plain
shell. (Resolved on the branch at `fae28ec` by making `post-dev` advisory, which removes the
condition both causes depend on — not covered by this series.)

## Finding 2 — the gate is not idempotent: a 10% test-isolation race

Step 25, the upstream-Cargo run `cargo test -p scion-core -p scion-layout` under stable in a fresh
temp `CARGO_TARGET_DIR`, failed in **round 2 only**:

```
devtools::frame::tests::a_dropped_frame_keeps_its_cause
crates/scion-core/src/devtools/frame.rs:474
  left: ""   right: "checkout"       (218 passed; 1 failed, in 0.08 s)
```

The same test passes in step 14 in all four rounds and passed step 25 in rounds 1, 3 and 4.

**Mechanism.** Line 474 is `assert_eq!(detail.route, "checkout")`, where `detail` comes from
`jank_detail(late.frame)`. Three facts collide:

1. `ROUTE` is a **thread-local** (`frame.rs:73`), so `set_route("checkout")` marks only the caller.
2. The jank ring and frame ids are **process-global**, and `jank_detail(id)` looks an entry up by
   frame id alone (`frame.rs:399`).
3. The sibling test `a_dropped_frame_costs_little_to_record` runs `commit_vsync(i + 1, …)` for
   `i in 0..20` — ids **1 through 20** — and never calls `set_route`, so its entries carry route
   index 0, which `route_name` renders as `""`.

`a_dropped_frame_keeps_its_cause` commits id **2**, inside that range. When the two interleave,
`jank_detail(2)` can return the sibling's entry. The sibling's own source says so at `frame.rs:441`:
*"Other tests share the ring"*. The sharing was known; the id collision was not guarded.

**Rate — 20 of 200 (10%)**, `p9-race-power.log`. Built with upstream stable into a fresh temp target
dir, the exact configuration of step 25, then the one compiled binary re-run 200 times, because the
race is a runtime interleaving and recompiling is not part of it. Failures at runs 14, 15, 19, 30,
64, 66, 79, 88, 92, 94, 98, 105, 137, 141, 160, 166, 169, 178, 179, 199 — **11 in the first hundred,
9 in the second**, so a flat ~10% per run with no warm-up or thermal trend.

**A false negative worth recording.** The first attempt, 25 runs built with the Cargo fork's dev
profile (`p9-flake.log`), reproduced it **0 times**. Had the measurement stopped there the honest
report would have been "mechanism consistent, unproven", and the defect would have looked like a
one-off with a story attached. The profile, not the count, was wrong. Anyone who only ever runs the
fork build may never see this test fail.

A 10% per-round chance at step 25 is consistent with what the rounds did: failed 1 of 4.

**This is what "not idempotent" means here.** The cold/warm axis the brief described is incidental.
The variable is thread interleaving inside one test binary, which any round can lose regardless of
cache state, load, storage or toolchain — it failed under upstream stable in a fresh target dir, and
passes under the fork.

(Fixed on the branch at `e1535b5` with a test-scoped mutex; not covered by this series. Still live
at the pin, deliberately.)

## Finding 3 — one failure was mine, and the clean-tree check caught it

Round 1 also failed step 48, `test -z "$(git status --porcelain)"`, on an untracked
`hs_err_pid3478.log`. **I wrote that file.** At 08:48:02 I ran, in the worktree root,
`JAVA_HOME=…; $JAVA_HOME/bin/java -version; java -version` — the first form sets a shell variable
rather than exporting it, so the second, bare `java` ran with no `JAVA_HOME`, resolved through
`/usr/bin/java` → `/usr/libexec/java_home` → Zulu 26, and SIGBUSed at startup, writing its crash
report into the CWD at 08:48:03. The crash log's environment block — login `PATH`, no `JAVA_HOME`,
no `ANDROID_HOME`, no sandbox `bin` — is my shell's, and could not belong to a child of the gate,
which exports all three.

It was initially read as a gate defect on timestamp grounds, because 08:48:03 falls inside step 14.
Reasoning from the environment beat reasoning from the timestamp. Preserved at
`p9-evidence/hs_err_pid3478.operator-induced.log`, removed from the worktree, no `.gitignore`
change. Round 1's real tally is **one** failure.

The assertion did exactly its job: it caught a stray file an operator dropped mid-round, which is
what it is for. This is the third time this milestone it has fired on operator error rather than on
the code, and the first time the operator was the verifier.

## The questions the brief asked

**Artefact provenance under repetition — SCION016 in a worktree, including the case nobody had run.**
`release_binary_audit` passed in all four rounds, naming both SHA-256s
(`6e9504c9…` gallery, `ce40b910…` remote). Round 1 did **not** exercise the case the `03b8c9e`
rewrite exists for: it *compiled* the binaries (7 crates in 34.52 s, 6 in 30.13 s), so their mtimes
fell inside the fingerprint window naturally. Rounds 2 and 3 rebuilt nothing (0.30 / 0.21 / 0.20 /
0.20 s), auditing bytes carried over, which is repetition but still not a restore.

So it was run directly (`p9-exp-restore.log`): delete
`target/aarch64-apple-ios/release/scion-gallery`, rebuild, and ask again.

```
before:  mtime=09:05:11  sha=6e9504c9676135ec
Finished `release` profile [optimized] target(s) in 0.52s      <- restored, not compiled
after:   mtime=09:05:11  sha=6e9504c9676135ec                  <- ORIGINAL mtime preserved
release_binary_audit   pass     2 binaries scanned ... (SCION016)
```

The restore carried the unit's original timestamp — precisely the false negative the rewrite had to
eliminate — and SCION016 accepted the bytes. **The content test holds across a cache restore in a
worktree.** This case had not been run anywhere before.

**Was the rebuild real, or a silent reuse of the main checkout's stale binaries?** In round 1, real:
the first pass compiled 7 crates (34.52 s) and 6 crates (30.13 s) from this worktree's own sources,
and the doubled build worked as designed — the second pass of each finished in **0.72 s** and
**1.51 s** with nothing to do, so no unit was replaced between the pair.

But the premise behind the question does not survive round 4, and this is the series' most
load-bearing observation. **A cold round does not rebuild them.** Round 4 began with no `target/` at
all, and all four iOS release builds finished in **0.33 / 0.22 / 0.25 / 0.23 s** having compiled
nothing: the fork restored the binaries from `~/.cargo/targets` by hard link. SCION016 passed anyway,
because restored bytes genuinely *are* a unit Cargo keeps — which is the whole point of the `03b8c9e`
content test, and the reason the old mtime-freshness test would have called them stale.

So round 4 is the first *round* in which SCION016's green is load-bearing in the restore
configuration, and it agrees with the isolated experiment above. Taken together: on this machine the
gate cannot be relied on to rebuild an iOS release binary even from cold, and it does not need to —
but anyone reading "the gate will rebuild them" as a guarantee that fresh compilation occurred is
wrong, in every round except round 1.

**Does a degradation actually fail the gate?** Yes — verified end to end on the real project rather
than inferred (`p9-exp-tools.log`, and `/tmp/p9-rt.sh` three passes). With `ANDROID_HOME` and
`ANDROID_SDK_ROOT` unset and `HOME` redirected so no SDK is found, `scion check --strict
--static-only` reports `DEGRADED (NOT RUN: release_binary_audit, android_sdk)` and exits **0**;
the same command with `--require-tools` reports the same DEGRADED and exits **1**. Three passes,
identical. The gate passes `--require-tools`, so a degradation fails it. The code path is
`main.rs:604-608` (`Pass → SUCCESS`, `Degraded + --require-tools → FAILURE`, `Degraded → SUCCESS`,
`Fail → FAILURE`) and the regression test is
`p0_receipt::require_tools_refuses_what_did_not_run`. Independently, the deterministic step-14
failure shows the same thing on the store path: `scion ship`'s pre-flight blocks on
`scion check reported DEGRADED: a guardrail this store build needs could not run`.

**Did anything silently skip?** No evidence of it. `unfinished_binaries: 0` in every
`run-tests.py` invocation of every round — no test binary printed a `running N tests` header without
also printing a result. `binaries: 200` against the **163** test-harness targets `cargo metadata`
reports for the 34-member workspace, the remainder being doc-test binaries. `crates_read` says
*"`layers` saw all 34 crates Cargo has here"*, matching an independent `cargo metadata --no-deps`
count of 34 exactly. (`AGENTS.md`/`CLAUDE.md` said 32 — stale by two; corrected on the branch at
`4c84e0f`.)

**Would a failing repository script actually fail its step?** Yes, for the gate script, established
rather than argued. `selftest.sh full-gate.sh` passes: *"45 commands, each failure reaches the exit
status"* and *"full-gate.sh into a pipe: warns, and its last line says FAILED"*. Because
`full-gate.sh` lives in `~/.scion-gate/`, it **is** inside `selftest.sh`'s coverage, listed in
`CASES` with `^cargo fmt` as its one permitted-to-fail command. The brief's concern was aimed at
`build_android.sh` and the four `benchmarks/compare` scripts; the gate calls **none** of them
(`grep -cE 'build_android|benchmarks/compare'` on it returns 0). The repository scripts it does call
are all Python, and all ten propagate: `run-tests.py` ends `return code or int(bool(failures))`;
`check-advisories.py` and `check-codesign-upstream.py` end `sys.exit(main())` over `return 1 if
found else 0`; `bench.py` ends `sys.exit(0 if main(...) else 1)`; the five `test_*.py` end
`unittest.main()`.

## Everything skipped, unsupported or unverified

Capabilities of the gate, not defects found in it, unless marked.

1. **`scion verify` audits one screen per app.** It reports `app: hello-lippie`, 22 views, 12
   parity frames. The true statement is *one screen passed nine viewports × two appearances × three
   font scales*; "the app passed" is not. (P7 established the 1-of-26-screens figure for the labs.)
2. **`--screen` is inert end to end at this pin.** Verified at HEAD, not the working tree:
   `SCION_INITIAL_SCREEN` is only ever written (`verify.rs:2045`, `dev.rs:189`) and read back at
   `verify.rs:2019` solely to stamp the report. No app, lab or example reads it. Worse,
   `run_verify_hello_lippie_on_screen` calls the plain audit and then stamps
   `report.booted_screen = resolved`, so the report records a deep launch that did not change what
   was audited — its own doc comment says *"The audit itself is unchanged"*. (Addressed on the
   branch at `79be3d6`.)
3. **SCION021 opts out in the configuration that fails.** Round 1's own receipt reads
   `sdk_consistency skipped — nothing to check: scion.toml enables no [sdk] module`. An Android
   `sdk::*` call needs two switches — the Cargo feature compiles the backend, `[sdk] enabled`
   declares the permission — and `check_sdk_consistency` never compares the lists. A build with the
   feature and no `[sdk]` entry passes `scion check --strict --require-tools` and fails silently on
   hardware. The step is green, and that green is true of what the rule checks and false of what a
   reader assumes it checks. (P2 observed both failures on the emulator.)
4. **`scion check --strict --require-tools` passes on a dirty tree.** Round 1's receipt printed
   `tree 431a7937570a (dirty)` and the check passed. The receipt is honest; the verdict does not
   depend on it. Only the gate's own step 48 guards the tree.
5. **`run-tests.py` records no per-binary timing, pid or timestamp** — counts, ignored names, and
   load and free space once before and once after the whole invocation. The gate log carries no
   timestamps at all. A child process that crashes silently is **not attributable** from the
   instrument. This mattered: a JVM crashed inside step 14's window and left no trace in the log
   beyond the file it wrote. Unsupported by the instrument, not an omission by the operator.
6. **`cargo fmt --all --check` is recorded, never gated** — 7524 differences, unchanged across all
   four rounds.
7. **Twelve tests are ignored by default and stay ignored in the gate's workspace step**, named in
   each round's JSON: `frame_cost_by_node_count`, `print_the_calls`,
   `every_profile_builds_and_passes_its_own_tests`,
   `scaffold_passes_scion_check_strict_and_scion_verify`,
   `release_app_binaries_carry_no_hot_reload_code`, `ingress::cost::what_a_with_and_a_delivery_cost`,
   `launch`, and five doc-tests. Three are separately un-ignored by later steps; the rest are not.
8. **Device, simulator and browser behaviour is wholly outside the gate.** Every step is a host
   test. No round booted a simulator or an emulator, and none may: zero simulator devices exist and
   are forbidden on 8 GiB, and P2 holds the only emulator.
9. **Durations are not comparable between rounds.** Rounds 2, 3 and 4 did step-for-step identical
   work and took 585 s, 1382 s and 1170 s. Load average at step 14 was 4.9, 6.9, 8.6 and 8.3 on 8
   cores, and an Android emulator stayed booted with swap in use throughout, including during the
   window nominally cleared for round 3. Correlated, **not isolated**: I did not establish that load
   caused it. Only outcomes should be compared between rounds, never timings. Parking other workstreams'
   builds is not the same as a quiet machine on 8 GiB; timing work here would need the emulator down.
10. **A correction to an assumption this series began with.** The storage guard's mid-round unit
    evictions were treated as a concurrency perturbation source. They are not: the sequence is
    **byte-identical in all four rounds** — 24, 23, 42, 42, 28, 33, 24, 19, 14, 14, 37, 32, 24, 14,
    14, 28 — driven by `bench.py selftest` building and tearing down its 16 scratch apps. Deterministic
    and reproducible, not interference.
11. **Not established: that the other 46 steps are repeatable.** Rounds agreeing proves the
    repeatability of the steps that failed. A step green in every round on an unchanged tree is
    weaker evidence than it looks for any step whose inputs the fork's shared cache can move
    underneath it, and step 42 is the one to generalise from least: rounds 2, 3 and 4 rebuilt
    nothing, so three of its four greens are close to one observation repeated. The direct restore
    experiment and round 4's restore-configuration green are what carry that conclusion, not the
    repetition. A blanket "46 green four times" would not be true.
12. **`exit 75` never occurred.** The storage path is therefore unexercised by this series: no round
    hit the guard's floor, so I have no evidence about its behaviour mid-round beyond the two
    deliberate reclaims the siblings performed outside my rounds.

## Method notes

- Every round was run as `~/.scion-gate/gate <name> bash ~/.scion-gate/full-gate.sh`, never piped.
  Each one's exit was captured with a trailing `echo "GATE_EXIT=$?"`.
- That trailing `echo` is itself the `tee` trap in a new costume: the task runner reported the
  *shell's* status, **exit code 0**, for round 1 — a round whose gate exited 1 with two failed steps.
  Only the gate's own last line (`full-gate: FAILED, N step(s)`) and the `gate:` summary line are
  trustworthy.
- The brief located the gate at `scripts/full-gate.sh`. No such file exists.
- `java -version` and anything JVM-side must be run from outside the worktree, for the reason in
  Finding 3.
