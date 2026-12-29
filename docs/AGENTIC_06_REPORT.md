# SCION-AGENTIC-06: Semantic Compose and small models

2026-12-28. **Interim.** The 27B runs stopped when the tunnel to the inference machine went down, so parts of the
prompt benchmark and the whole unseen-task benchmark are not measured yet. The decision at the end stays open until they are. Production status is unchanged: NO-GO.

## Where it stands

| workstream | state |
|---|---|
| Corrected prompt and grammar schema (P1) | done, frozen |
| Prompt-only benchmark (P2) | 27B compact complete; 27B retrieval 6 of 11; 27B grammar not run; 7B grammar complete |
| Typed plans, `schema_version: 2` (P3 to P5) | implemented: [SEMANTIC_COMPOSE.md](SEMANTIC_COMPOSE.md) |
| Correctness of generated screens | compared with two interpreters, one of them written from the [contract](SEMANTIC_COMPOSE_CONTRACT.md) alone; 18 faults fixed |
| Storage protection | the disk filled up during verification; recovered, and the reserve is now enforced by a program |
| Grading again with the corrected generator | done for all 150 comparable answers: no verdict changes |
| Changes the comparison missed | 206 of 2,246 read; about 5 % are real gaps |
| Permanent inference endpoint | prepared; needs the owner's domain and a new credential |
| Unseen tasks (P7) | 14 tasks written, no model has seen them; run, grading and analysis are ready |
| Small models, incremental edits (P8, P9) | not started |

No result here says whether typed plans help a model. That comparison has not been run.

## Prompt only: what fixing our own guidance changed

Scion's code, the tasks and the acceptance tests are the same in every row. Each task was answered once.

| run | context | known tasks | former holdout | tokens per accepted app |
|---|---|---:|---:|---:|
| 27B, original | compact | 3 of 5 | 1 of 6 | 16,883 |
| **27B, corrected** | compact | **4 of 5** | **5 of 6** | **3,741** |
| 27B, original | retrieval | 4 of 5 | 1 of 6 | 10,115 |
| 27B, corrected | retrieval | 4 of 5 | incomplete (0 of 1) | – |
| 7B, original | compact | 1 of 5 | 0 of 6 | 87,743 |
| 7B, corrected, with grammar | compact | 2 of 5 | 1 of 6 | 16,084 |
| 7B, original | retrieval | 0 of 5 | 0 of 6 | – |
| 7B, corrected, with grammar | retrieval | 2 of 5 | 0 of 6 | 20,502 |

The 27B went from 4 to 9 of 11 with compact guidance. Its two failures are `signup-form` (does not build) and
`tip-split` (fails acceptance).

How far this can be trusted:

- **It is not evidence of generalization.** The recipes in the corrected guidance were written after reading these
  tasks and their failures. The filter recipe is close to the answer of `search-filter`.
- The header and the system guidance changed together, so their effects are not separated.
- The 7B rows change the guidance and add the grammar at once. The run with the corrected guidance alone was stopped.
- One answer per task cannot separate small differences.

## Typed plans: what testing the generator found

Reference plans for the unseen tasks exposed a generator fault: `room-lights` and `contact-finder` were accepted
and then did not compile. No custom Rust was involved, so the fault was Scion's.

A sweep then composed random combinations of the typed operations, compiled every accepted one, and tapped every
button. It found three more:

| fault | example | now |
|---|---|---|
| branches or operands that are all bare numbers have no type | `(if on { 1 } else { 0 }).saturating_add(..)` | the first is written `1_i32` |
| rounding a bare number | `2.5.round()` | `2.5_f64.round()` |
| dividing an `f32` by a state inside more arithmetic | `Option<f32>` where `Option<f64>` was assumed | done in `f64` |
| a negative literal position | `Some(-3)` for a `usize` | refused, P701 |

After the fixes, 2,177 accepted combinations from three new seeds compile, and tapping their 474 buttons in random
order does not panic. This covers values, conditions and actions. Nodes and grids are covered by unit tests and
by the five example plans, which pass every acceptance gate. Recorded as knowledge 0037.

### Compiles, does not panic, and is right

The sweep shows the first two. For the third, a second interpreter of the operations was written from the
documentation. It works out every text the screen should show, at the start and after each of 120 taps and entries,
and compares it with the built app. It covers all state types, boundary values, empty lists, awkward text, nested
values and conditions, reserved-looking names, grid items, and plans damaged at random.

It found five more generator faults, now fixed with a regression test each (knowledge 0038):

| fault | what happened | now |
|---|---|---|
| a derived that is a bare number | no type, E0689 where it is used | `2.5_f64` |
| an empty list with no target | no type, E0282 | `Vec::<String>::new()` |
| a fractional literal first, then an `f32` and another type | mixed types; the order decided | the order does not matter |
| a literal too large for `f32` | does not compile | refused, P701 |
| `$item` as a value outside a grid | the screen showed the word `$item` | refused, P305 |

| level | result over 60 fresh seeds after the fixes |
|---|---|
| accepted plans that compile | all |
| interaction without a panic | all |
| shown text equals the expected text | 1,307,042 of 1,307,042 |
| refused plans that carry a problem code | all |
| same plan, or its keys reordered, gives the same source | all |

To see what the comparison can notice, the generated code was damaged in 14 ways. It noticed 13. The one it missed
is the saturating conversion of a very large number to `i64`. The interpreter has the same author as the generator,
so a shared misunderstanding would pass. It does not cover rows, form fields, steppers, toggles and marked Rust. The
next section does.

The frozen benchmark candidate still has these five faults, and those of the next section. A failure they cause there is the generator's, not the
model's, and will be counted separately.

## An independent check against a written contract

The interpreter above has the generator's author. So the behaviour of every typed operation was written down as a
[contract](SEMANTIC_COMPOSE_CONTRACT.md), and a verifier who saw only that page, not the generator, wrote a second
interpreter and its own suites. It reported 16 differences. Each was repeated with a minimal plan and judged against the
contract. All 16 now give what the contract says.

| # | difference | class | now |
|---:|---|---|---|
| 1 | custom Rust with a wrong declared type compiled in 26 of 65 cases and showed wrong values | generator defect | a compile error; all 65 |
| 2 | a handler could read a derived after its input changed, when custom Rust was involved | validator defect | refused, P708 |
| 3 | custom Rust ending in a comment did not compile | generator defect | compiles |
| 4 | a comparison in custom Rust as `when` of `message_if` did not compile | generator defect | compiles |
| 5 | custom Rust without a clear number type inside `add` did not compile | generator defect | compiles |
| 6 | `haptic` needs a module that the contract did not mention | contract ambiguity | the contract names it; the warning stays |
| 7 | `form_field` accepted a button or column as its control | validator defect | refused, P709 |
| 8 | the contract both allowed and refused a stepper that starts outside its limits | contract ambiguity | refused, P312 |
| 9 | whole numbers beyond `i32` were refused next to wider types | generator defect | accepted |
| 10 | the same for an `if` of whole numbers next to a `u8` | generator defect | accepted |
| 11 | `is_empty` of a constant list was refused | generator defect | accepted |
| 12 | `equals` of two `Option<String>` was refused | generator defect | accepted |
| 13 | `select` refused `u8`, `u32` and `u64` positions | generator defect | accepted |
| 14 | some operations are refused inside a grid item, which the contract did not say | contract ambiguity | written down, and refused only where the value depends on the item |
| 15 | two statements on one line of a Rust action were refused | validator defect | accepted |
| 16 | `$item` outside a grid gave another code than documented | validator defect | P305 |

None was a wrong expectation of the verifier, and none stayed unconfirmed. Two other rows of its report were: it said the
guards of `div` and `insert_unique` match no code, but its search patterns were wrong. Both guards exist and are now tested.
No rule of the contract was loosened to make a wrong result right.

Custom Rust remains an escape hatch. Scion checks where it stands, its declared type and the order of its reads and
writes. It does not check what it does.

### Results with the corrected generator

| suite | compared | wrong |
|---|---:|---:|
| random plans, seeds 1 to 40, 4,000 steps | 312,131 texts | 0 |
| values, 796 cases | 1,592 texts | 0 |
| actions, 692 cases | 837 taps | 0 |
| nodes; limits; filters | 5,371; 46,901; 373 texts | 0 |
| comparisons above `i64::MAX`, 174 cases | 175 texts | 0 |
| custom Rust | 28,165 texts | 0 |

The three levels, kept apart:

- **Compiles**: every accepted plan of these suites, except the 65 with a wrong type, which must not.
- **Interaction**: no tap or entry panics.
- **Right**: the table above. The first run, before the fixes, compared 311,519 texts of the same seeds and found none wrong
  either. The difference is plans that were refused then.

Of 364 plans that must be refused, 362 give the expected code. The other two are a rule the verifier read differently
(`rows` with `max: -1` is P703) and a test name it chose badly. All 230 correct neighbours are accepted.

### What the comparison can notice

One place of the generated Rust was changed at a time, and the comparison ran again.

| | noticed | not noticed | does not compile |
|---|---:|---:|---:|
| suites per operation | 1,535 | 1,200 | 28 |
| custom Rust | 793 | 591 | 39 |
| random plans | 484 | 455 | 14 |
| **5,139 places** | **2,812** | **2,246** | **81** |

- The boundary missing in 06.1 is closed: replacing the saturating limit of `i64` is noticed for every operator, on either
  side, at least once (175 of 321 places).
- Every operation with a rule of its own was noticed at least once. The contract lists them [one by one](SEMANTIC_COMPOSE_CONTRACT.md#coverage).
- Never noticed: a tracked read in a handler, which changes no text, and the text of a row that does not exist, which is hidden.
- Weak: `<` for `<=` (11 of 117), no finite check in `parse_number` (5 of 40), wrapping for saturating arithmetic (183 of 642).
- The 14 results of 06.1 are kept.

**What was missed, by reading a sample.** 206 of the 2,246 unnoticed changes were drawn from 79 strata (suite and kind of
change) and read. Nothing was compiled. The shares are weighted back to all 2,246.

| | in the sample | share of all | 95 % interval |
|---|---:|---:|---:|
| same result for every value it can have | 36 | 20 % | 14–28 % |
| this screen cannot show it, another plan could | 151 | 75 % | 67–81 % |
| **someone using this screen could see it, and the suite did not** | **19** | **5 %** | **2–10 %, 54 to 224 changes** |

- The 19: a stepper limit that was never reached (9), text that has to be typed exactly (4), a row or number limit that
  needs dozens of taps (3), a control that was visible but not tapped then (2), and one hidden `Spacer`.
- The last is a limit of the method: it compares text and labels, not positions.
- Thinly checked: `<` for `<=` and `>` for `>=` at the exact boundary, a missing `trim`, a missing finite check, and an untracked
  read where a tracked one is needed.
- The middle group is not proof of correctness. It says that these plans could not have told.
- One reader judged the sample, and 2,040 changes remain unread. The gaps are in the test plans. None is a known fault.

## The disk filled up during verification

| | free |
|---|---:|
| before the run | 38 GiB |
| when the verifier stopped | 0.13 GiB |
| after recovery | 50.3 GiB |
| at the end of this work | 49 GiB |

**Cause, measured before anything was removed.** 49.65 GiB lay in 49,525 output directories of one scratch application. This
machine's Cargo names them after the source, so each of 3,959 changed builds left about 12.8 MiB behind. Shared
dependencies were not duplicated. The harness called `cargo` directly, so Scion's own cleanup and check did not run.

**Why the safeguard failed.** It was a sentence in the task: stay above 10 GiB. The verifier looked once, saw 34 GiB, and
started about 3,500 builds. No program looked again.

**Recovery.** Only that directory was removed. Evidence, frozen binaries, models and other projects were not touched.

**Now enforced.** `scion storage guard -- <command>` uses the existing budget, lock and cleanup. It refuses to start what would
break the reserve, watches while the command runs, and ends it below the limit with exit code 75. The levels are 30, 20, 15
and 10 GiB. The scripts of the harness go through it, and so does any plain `cargo` they start. With a simulated 10.24 GiB nothing
starts; with a simulated fall from 40 to 12 GiB, a running session is ended.

**Less to write.** Changed screens are built in bounded batches on top of unchanged parts: 384 in 118 s, against an estimated 2.3 s each
before. The scratch directory was 686 MiB after 14 batches instead of growing by 12.8 MiB per build. Finished results are kept.
Of 173 repeated results 171 agree. The other two, and a third one found the same way, said "noticed" on a full disk and are
false; the counts above leave them out and the original file is unchanged.

**Record of the guard.** 2,504 commands ran under it up to this commit; 2 were refused, both in tests with a simulated full disk. The lowest
free space was 44.8 GiB, and one command took at most 0.74 GiB. The guard itself had nothing to clean (0 bytes). Scion's hourly cleanup, which
is separate, freed about 1.1 GB once.
An audit script now lists every harness script that can start a build and does not go through the guard. It found 35 of 47, although the earlier
text here said there were none: that check had accepted scripts which merely loaded the environment. All 47 go through it now.

Not covered: calling Cargo directly ([BUILD_TOOLCHAIN.md](BUILD_TOOLCHAIN.md) says what that means), and `scion dev`, `deploy` and `ship`,
which have their own check. The owner can lower the reserve. Recorded as knowledge 0039.

## Grading again with the corrected generator

A tool grades the same answers with another generator in copies, compares both verdicts and names the owner of each
difference. It checks that the frozen benchmark did not change, before and after.

| answers | graded | accepted, frozen | accepted, `9d46c8e` |
|---|---:|---:|---:|
| 27B, original guidance | 44 | 10 | 10 |
| 27B, original guidance with grammar | 22 | 4 | 4 |
| 7B, original guidance | 44 | 1 | 1 |
| 27B, corrected guidance | 18 | 13 | 13, and 1 undecided with both (the server failed) |
| 7B, corrected guidance with grammar | 22 | 5 | 5 |

**No verdict changed**, so no gain in the tables above comes from a better generator. That is expected: the answers are version 1
plans and whole files, and the faults fixed since are mostly in version 2. Two failed answers now stop earlier, at P505: the frozen
validator let an untracked read through.

What stopped the 116 failed answers, one reason each:

| reason | answers |
|---|---:|
| the model | 89 |
| the model, where our guidance was silent or misleading (`""` for a `String`, the name bound by `update`) | 15 |
| the model, where our grammar schema put children before declarations or asked for no grid width | 9 |
| an operation was missing (rows without a fixed count) | 3 |
| validator, generator, runtime or grader | 0 |

- The last three kinds were found with the original guidance only. All 21 failures with the corrected guidance are the model's.
- 43 of the 89 are whole files. Nobody checked whether their guidance has gaps of its own.
- A test for `tip-split` expects a tie to round up, which the task does not say. The one answer it caught fails for another reason too.

With four made-up answers for the unseen benchmark, the tool names the one that only the frozen generator refuses. They are no
model's work and count nowhere. A frozen and a corrected verdict will be reported side by side there as well.

## Running against the inference machine

The temporary tunnel failed twice, so remote runs wait for a permanent one. What is ready:

| part | state |
|---|---|
| Setup kit for the Windows machine: named tunnel, authenticated gateway, services that restart, health checks, logs | written; the gateway rules were tested on a Mac, **nothing was tested on Windows or with Cloudflare** |
| Benchmark client: one job at a time, resumes without asking again, stops when the server is unavailable or is another model | tested against a fake server |
| Rotation of the exposed credential | **not done**; the client refuses to run with the old one |

The kit and the owner's steps are in the evidence tree under `agentic-06/ai-pc/`.

## The unseen benchmark, before it runs

- The operation list was fixed before the tasks were written. The guidance for version 2 and the reference
  solutions were written after. The generator fixes above were also made after, and before any model answer.
- Typed operations alone fit 4 of the 14 tasks. Two more need marked Rust. Eight are outside what a plan can
  describe, such as several screens or changing an existing app, and are only asked as whole files.
- Plans get one correction turn from Scion's messages. Whole files get none.
- `trip-details` cannot tell an animated solution from a plain one.
- One command asks for everything that is missing and can be resumed; a second grades and prints the figures. The analysis was written
  before any answer exists and applies the rule of the protocol: typed plans are better only if they are at least two of six tasks
  ahead at temperature 0 and also ahead over three seeds. Otherwise the result is "not shown". It was tried on made-up data.

## Tests

| | tests |
|---|---:|
| `scion-cli` at `cdd7fde` | 507 |
| storage guard | +7 |
| typed plans | +9 |
| reading custom Rust | +8 |
| at `9d46c8e` | 531 |
| cleanup under a running `cargo test` | +1 |
| **now** | **532** |

All pass, with the storage guard active; two more are ignored, as before. Clippy is clean with warnings denied. No test was removed
or weakened. Generated screens can draw style warnings from Clippy where custom Rust stands in an `if`; no Scion gate denies them.

**An old incident, explained.** Once on 26 December and again in this round, all tests passed and then the doctests failed because
the output of a build script was missing. The earlier record suspected Cargo. The defect found is Scion's: a unit test builds this workspace
through Scion, which then ran its hourly cleanup and deleted files that the surrounding `cargo test` still needed. It is reproduced on demand,
fixed and covered by a test. That both failures had this cause is inferred: the times and the freed space of the second fit closely, and the first left little evidence. No graded result shows this failure, and the graders
run no doctests. Recorded in knowledge 0035.

## The decision, still open

| question | answer today |
|---|---|
| acceptance on unseen tasks, buildable rate, first attempt, tokens, failed builds, repairs | **not measured** for typed plans |
| human intervention | none in any run so far, by construction |
| total development time | not measured; the benchmark records the time of the model and of grading, not a developer's |

What would decide the next priority:

| if the unseen benchmark shows | next |
|---|---|
| typed plans ahead, and the failures left are tasks a plan cannot describe | more operations, or safe incremental edits: 8 of the 14 tasks are outside what a plan can describe, 2 of them because they change an existing app |
| typed plans level or behind, and the failures are wrong use of the format | prompt and schema |
| the constrained run ahead of the plain one | small models, which gain most from a constraint |
| failures owned by the generator or validator | correctness first |

Evidence so far, from tasks that have been examined and therefore no proof: correcting the prompt alone took the 27B from 4 to 9 of 11,
and with it the 7B still fails 17 of 22. No generator fault has decided a model's result.

## What remains

- **No claim about models.** Typed plans, version 1 plans and whole files have not been compared.
- Waiting for the owner: a permanent address, the setup on the Windows machine, the old gateway switched off, a new credential.
  Until then the rest of the prompt benchmark, the unseen benchmark and the decision cannot be done.
- `haptic` was not driven. Layout and native controls were not checked on a device.
- A mistaken reading of the contract that both the generator and the verifier share would pass.
- Production status: **NO-GO**.

## Addendum, 2026-12-28: what the unseen benchmark would have been graded against

Nothing above is changed. No model was run and nothing was compiled for this. Details, evidence and the full list of what
is pinned: [benchmark-integrity.md](evidence/framework-08/audit/benchmark-integrity.md).

- **"One command asks, a second grades" no longer holds for grading.** `a63-grade7.sh` would have compiled the apps against the working
  tree, where 113 files of the framework crates differ from `b051007`. It now stops with a message. Use `benchmarks/agentic/freeze.py grade`.
- **A worktree is not enough.** The frozen `scion` writes its own checkout into every app and into the harness of `scion verify`, and
  the second ignores `SCION_SRC`. Mixed, Cargo refuses to resolve, and each answer would have failed at `verify` as if it were the model's fault.
- **The grades above stand.** Between the first question and the freeze, no committed change touched the framework source an app compiles,
  and the last grade precedes the first change after it. That the working tree was clean at those times is inferred.
- Dependency versions, the toolchain and `benchmarks/agentic/` were not pinned and now are. The 27B's weights, chat template and
  server build are not recorded and cannot be from here.
- **Still to do before any unseen answer is graded:** the graders' self-test in the frozen setup. It needs a build and has not been run.
