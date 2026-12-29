# Benchmark integrity

Workstream D4, 2026-12-28, baseline `fe66e23`. No model was run, no token was measured, and **nothing was compiled**: every result
below comes from hashing, Git, `scion new`, `cargo metadata` and a `scion verify` that was stopped before its build.

Labels: **verified** (observed here, or recorded with evidence that was opened) and **inferred** (an explanation that fits
but was not observed).

## Result

- The past grades stand. No committed framework source changed between the first grade and the freeze (verified, below).
- The 14-task unseen benchmark, started with the existing scripts, would have been graded against the live checkout.
- **The remedy the first audit proposed does not work.** With the worktree and a redirected framework path, the frozen
  `scion verify` still pulls in the live checkout. Cargo then refuses to resolve, the `verify` gate fails for *every* answer,
  and the grader books it as the answer's failure.
- `benchmarks/agentic/freeze.py` now refuses such runs and sets up the one that works. It passes from the frozen worktree
  and refuses the working tree.
- **Not proven:** that the grader's self-test passes in the frozen setup. That needs a build, which this task was not to start.

## What a run depends on

| Input | State | How, or why not |
| --- | --- | --- |
| Framework source the app compiles | **pinned** | worktree at `b051007`; commit and cleanliness checked at every path Cargo resolves |
| `scion-cli` that the `verify` gate compiles | **pinned**, by redirection | the frozen binary asks for the live checkout; a `cargo` wrapper corrects the harness |
| `benchmarks/agentic/` (16 tasks, `bench.py`, `support.rs`) | **pinned** | `freeze/MANIFEST.sha256`: 167 files, hashed from the Git objects of `b051007` |
| Unseen tasks, prompts, packs, `grade.py`, `run.py` | **pinned** | `FROZEN-07.json` (136 files), whose own hash is now recorded |
| `scion` binary | **pinned** | SHA-256 of `scion-v2` (bench-07) and `scion` (bench-06) |
| Registry dependencies of app and harness | **pinned** | two `Cargo.lock` files, the ones all recorded grades used; Cargo runs `--locked` in the check |
| rustc | **pinned** by identity | `rustc -vV` must match 1.98.1 (`48a229cea`); the toolchain is not copied |
| Cargo fork, `~/.cargo/config.toml` | **pinned** by identity | SHA-256 of 0.103.0-6; self-update must be off. No copy is kept |
| Compiler flags from the environment | **pinned** | `RUSTFLAGS`, wrappers, profile and target overrides are refused |
| Cargo features | **pinned** | default features of the frozen manifests; nothing else sets them |
| 7B weights | **pinned** | the local file's SHA-256 (`ff5c6461…`) equals the publisher's, at a fixed revision |
| Build store `~/.cargo/targets` | **not pinned** | shared with every project. Units are named after their content, so a wrong hit is unlikely (inferred), not excluded |
| Xcode, SDK, linker, macOS | **not pinned** | today SDK 26.2, Apple clang 17.0.0; an update changes them silently |
| Source commit of the frozen binaries | **not pinned** | both say only `scion 0.1.0`. `scion` is recorded as `6ce44e2`. `scion-v2` is close to `cf3848d` by its time (inferred) |
| 27B weights, template and server build | **cannot be pinned from here** | the manifest has only name, size, context and quantisation; template and build are `null` |
| Sampling on the remote server | **cannot be pinned** | temperature 0 and a seed do not guarantee the same answer from another build or GPU |
| Compiler evidence on Apple hardware other than this Mac | **not covered** | one host |

`b051007` is where the *framework* is frozen. The benchmark binaries are older on purpose (`FREEZE.md`).

## Who produced which answers

All verified from `manifest.json`, the time stamp in each answer and file times. Seed 7, temperature 0. Times are of this host.

| Run | Model | Asked | Answers | Graded | Accepted |
| --- | --- | --- | ---: | --- | ---: |
| `bench/qwen7b-q3-17k` | 7B | 12-25 19:10–19:58 | 96 | 12-25 20:06 | 32 (6, 8, 9, 9 by guidance) |
| `bench/qwen7b-q3-17k-again` | 7B | 12-25 19:59–20:04 | 12 | 12-25 20:30 | 5 |
| `bench/qwen7b-a53` | 7B | 12-26 08:23–09:50 | 44 | 12-26 09:59 | 1 |
| `bench/qwen27b-remote` | 27B | 12-26 09:22–09:34 | 44 | 12-26 09:59 | 10 |
| `bench/qwen27b-remote-grammar` | 27B, JSON schema | 12-26 09:35–09:41 | 22 | 12-26 09:59 | 4 |
| `bench-06/qwen7b-grammar` | 7B, JSON schema | 12-27 17:04–17:57 | 22 | 12-27 18:25 | 5 |
| `bench-06/qwen7b-text` | 7B | 12-27 17:58–18:15 | 6, stopped | never | – |
| `bench-06/qwen27b-text` | 27B | 12-27 18:18–18:23 | 17 and 1 failed request | 12-27 18:25 | 13 |
| `bench-07` | none | – | **0** | – | – |

7B: Qwen2.5-Coder-7B-Instruct Q3_K_M, context 17,408, `llama-server` b12977. 27B: `huihui-qwen3.8-27b-abliterated` Q4_K_M,
context 32,768, thinking off, behind a tunnel. The `*-corrected` directories and `regraded/` hold the same answers graded with
another binary, not new answers. `tool-proof` is made up and no model's work.

Gaps: no grade names the framework or toolchain it used. The first two runs were graded with a binary that no longer
exists: the file at that path is from 12-26 02:30.

## Were past grades contaminated?

- **Verified:** between the first question (12-25 19:10) and `b051007`, one commit touched the crates an app compiles:
  `9238127`, a test file of `scion-android`. `verify.rs` did not change either.
- **Verified:** the last recorded grade is from 12-28 07:32. The first framework change after the freeze is `cc4227b`, at 08:21.
- **Verified:** both `Cargo.lock` files have been untouched since 12-25 20:04.
- **Inferred:** the working tree had no uncommitted framework edits while grading. Nothing recorded that.

At `fe66e23`, 113 files of those crates differ from the freeze, so the next run would have been the first contaminated one.

## Confirmed defects

Receipts named `test_…` are in `benchmarks/agentic/freeze_test.py`: 14 tests, all pass, about 35 s, no compilation.

**1. The app compiles the live framework.**
Cause: `scion new` writes the checkout the binary was built in (`scaffold.rs:45`), and `scion-v2` was built in the working tree.
`SCION_REPO` moves only the grading code. Correction: `freeze.py` sets `SCION_SRC` and checks where Cargo takes every local package from.
Receipt: `test_this_checkout_is_refused`, `test_the_worktree_without_a_framework_path_is_refused`.

**2. `scion verify` ignores `SCION_SRC`.**
Cause: its harness always names the checkout of the binary (`verify.rs:1826`, `:1800` at `b051007`), although its own comment says the one the
project builds against. With the app redirected, Cargo reports: `package collision in the lockfile: packages scion-android v0.1.0
(…/agentic-freeze/…) and scion-android v0.1.0 (…/Desktop/scion/…)`. `grade.py` calls only a *build*-gate failure an error of the
machine, so this one counts against the answer (read in the code, not run).
Correction: a `cargo` wrapper for the frozen binary. **The defect in `scion-cli` is open**; it also affects a developer who uses
`--scion-path`. Receipt: `test_the_worktree_with_a_framework_path_still_leaves_verify`.

**3. A cached app overrides everything.**
Cause: `grade.py` reuses `$TMPDIR/scion-local-bench-work` and then never calls `scion new`. The existing one names the live checkout.
Correction: a work directory of its own, and a check of the cached app. The old one is left as it was. Receipt: the first check under Task 2.

**4. Dependency versions were not pinned.**
Cause: `scion new` writes no `Cargo.lock`, so a new work directory takes whatever the registry offers. The framework's lock does not
apply: 8 of 60 and 44 of 382 registry packages differ from it. A new offline resolution already gave other versions.
Correction: both files are in `freeze/` and are compared before and after. Receipt: `test_a_run_that_changes_the_app_is_refused_afterwards`.

**5. The self-test receipt does not name the framework.**
Cause: `cargo_key` in `grade.py` holds the items and the binary, so the receipt of 12-28 07:58 would do for any framework.
Correction: `freeze.py grade` wants a self-test of its own first. Receipt: `test_grading_needs_a_self_test_against_the_frozen_framework`.

**6. `bench.py score` recorded the wrong commit.**
Cause: it wrote the commit of its own checkout, not of the one the app compiles, and did not say when files were modified.
Correction: it reads the app's manifest and adds `-dirty`. Receipt: `test_score_records_the_framework_the_app_compiles`.
Earlier `framework` values are therefore only as good as the assumption that the two were the same.

**7. No manifest covered `benchmarks/agentic/`.**
All 167 files were still identical to `b051007` (verified). Correction: the manifest. Receipt: `test_an_edited_task_is_refused`.

**8. The old command would have been silent.**
Cause: the frozen graders default to the live checkout and import `bench.py` from it. Correction: this copy of `bench.py` refuses to be imported;
`SCION_BENCH_UNFROZEN=1` is the way around for work that is not recorded. Receipt: `test_the_frozen_grader_cannot_import_the_live_bench`.

**9. The Cargo fork changed under us.**
Verified: this repository records 0.103.0-3, then -5 (12-24), then -6, which is installed now, with a file time of 12-25 10:57. That it
updated *itself* is inferred. `BUILD_TOOLCHAIN.md` still gives the hash of -3. If the file time is right, every model grade used -6.
Correction: the hash is checked and self-update must be off. Receipt: `test_a_compiler_flag_is_refused` covers the same check, not a replaced Cargo.

### Earlier grading defects, carried forward

From the reports and the knowledge base; their self-tests need builds and were **not** run again.

| Defect | Effect | Receipt |
| --- | --- | --- |
| Grader v1 judged plans as test files | 34 answers misjudged; accepted 0, 1, 0 became 1, 10, 4 | `grades.grader-v1.jsonl` is kept; knowledge 0036 |
| `signup-form` counted hidden text | 1 of 72 sessions wrongly failed | `good/hidden-welcome`; knowledge 0012 |
| `cafe-basket` asked for more than its prompt | refused correct apps in all five arms | `good/one-label`; knowledge 0025 |
| A full disk made a mutation look "noticed" | 3 false results, left out of the counts | storage guard; knowledge 0039 |
| `tip-split` expects a tie to round up, unsaid in the task | no verdict depends on it | **open**, recorded in the AGENTIC-06 report |

## Task 2: the check, in both directions

```text
$ cd ~/Desktop/scion && python3 benchmarks/agentic/freeze.py check --framework .                          # exit 1
FAIL checkout the grader uses                     at the current commit, not b051007e3b4a; uncommitted changes
FAIL tasks and grading code
ok   scion binary
ok   prompts, packs and unseen tasks
ok   toolchain
FAIL framework the app compiles
FAIL framework `scion verify` compiles            the harness names /Users/dev/Desktop/scion
FAIL cached app and dependency versions
REFUSED: this would not be graded against b051007e3b4a

$ cd ~/.scion-gate/wt/agentic-freeze && python3 ~/Desktop/scion/benchmarks/agentic/freeze.py check --framework .   # exit 0
ok   (all eight)
PASS: every path ends in b051007e3b4a
```

(The first block is shortened.) The same check on other environments:

| Environment | Result |
| --- | --- |
| as the existing scripts set it | refused: both framework paths, the cached app, the checkout and the task files |
| `SCION_REPO` at the worktree | refused: both framework paths are live |
| `SCION_REPO` and `SCION_SRC` at the worktree | refused: `verify` is live, package collision |
| a clone of the freeze with one edited source file | refused |
| the storage guard's `cargo` in front of ours | refused: the harness is not corrected |

What it does not do: it does not prove that the apps build, does not hash the build store, and does not stop someone who
starts `grade.py` by hand with `SCION_REPO` at the worktree, because the frozen `bench.py` there has no guard.

## Failed experiments and negative results

**From this task.**

- A worktree alone, and a worktree with `SCION_SRC`, do not isolate a run (defects 1 to 3).
- The first version of the tool ran any command between its two checks. `a6-grade.sh` sets `TMPDIR` and `PATH` again, which would
  have brought back the live app *after* the check had passed. `grade` now starts the grader itself. The grader's own `--work` was a second
  way to the same fault and is refused. Both were found by reading, before any use.
- Rebuilding the CLI inside the worktree was considered and not done: it is another binary than the frozen one, and `scion-v2`'s
  source commit is not recorded.

**About models. All measured on tasks that have since been examined, once per task.**

- More context did not help the 7B: `full` cost 4.4 times the prompt tokens of `compact` for one more pass of 24, and no guidance built any
  whole-file app. Retrieval did no better. ([LOCAL_MODEL_FAILURE_ANALYSIS.md](../../../LOCAL_MODEL_FAILURE_ANALYSIS.md))
- A second turn did not help the 7B: 18 used, 14 repeated the first answer word for word, none accepted.
- Our JSON schema removed shape errors on the 27B (3 to 0) and lowered acceptance (9 to 4 of 22). That is a result about **that schema**: it made
  children come before state. That this caused up to 10 of the 18 failures is inferred.
- Typing string literals alone was worth one plan of 22. The 17 of 22 with hand-replaced expressions is a **counterfactual** upper bound,
  written by someone who knew the tests, and not a model result. ([RAW_EXPRESSION_FAILURE_ANALYSIS.md](../../../RAW_EXPRESSION_FAILURE_ANALYSIS.md))
- A corrected generator changed no verdict in 150 comparable answers. No model result was decided by a generator fault.
- 4 to 9 of 11 with corrected guidance is **not** evidence of generalization: the recipes were written after reading those tasks.
- No typed plan (version 2) has been written by a model. Whether they help is unknown.

**Explanations that are inferred, though the reports state some of them plainly.**

- That "shape, not names" is the root cause of the 7B's failures. The error counts are measured; the cause is a reading of them.
- That the prompt's missing sentence about `String` caused the `""` errors. 13 of 15 failed builds contain them; no run changed only that.
- That both early doctest failures came from Scion's own cleanup. The mechanism is reproduced; those two cases are matched by time.

**"RSI".** The repository never expands it. In the reports it names a human-gated learning loop (diagnose, record an incident,
prove a fix with a failing and a passing test, a person accepts it) and no component. This document defines it no further.

## Before the unseen benchmark can be run honestly

1. **Self-test the graders in the frozen setup.** Run it when no one else needs the build lock; the size and time of that build were not measured.
   ```sh
   ~/.scion-gate/gate agentic-07-selftest python3 ~/Desktop/scion/benchmarks/agentic/freeze.py grade -- --selftest-cargo
   ```
   If it fails, fix the setup and not the tasks. `freeze.py` refuses `--cargo` until this has passed.
2. **Do not grade with `a6-grade.sh` or `a63-grade7.sh`.** They now stop at the import of `bench.py`. Per run:
   `freeze.py grade -- results/<run> --cargo`, and `--bench bench-06` for what is left of that benchmark. `a63-grade7.sh` and `a63-freeze-all.py`
   are outside this task and unchanged.
3. **Owner:** the permanent address, the Windows setup, and a new credential. The exposed one is not rotated.
4. **Record the 27B's identity** at the server: SHA-256 of the weights, `llama-server` build, chat template. Without it, the unseen run and the
   earlier ones can only be called the same model by name and size.
5. Keep the tasks unseen: nothing from `bench-07/tasks` may enter guidance, examples or `ai/knowledge` before the answers exist.
6. Run `python3 ~/.scion-gate/a63-freeze-all.py` before and after. It must differ only in `guard.jsonl` and new answers (today: only `guard.jsonl`).
7. Apply `PROTOCOL-07.md` as written, including "not shown" for a lead of one task.

If rustc, Cargo or Xcode changes first, do not edit `record.json` to make the check pass. Restore the tool, or regrade an old run with
the new one and publish both.
