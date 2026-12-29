# SCION-AGENTIC-05.3: validated composition and local model acceptance

Started 2026-12-26 on `feat/scion-stability-04`, candidate `e8b3cfc` preserved (this work is on top of it:
`004ba7a`, and the commit that adds this file). Nothing pushed, nothing installed, no model downloaded.
Every number says whether it was measured; where a section says "not run", it was not.

## P0. Readiness

Inference waits for mains power: the host was on battery at every check (70 % and discharging when this
brief began). `~/.scion-gate/a53-run-bench.sh` refuses to start unless `pmset` reports AC power and no
emulator or simulator runs; it copies the binary under test, then writes `readiness-<time>.json` with
free and wired memory, swap, free storage, load, the heavy processes, the model path, size, quantization
(Q3_K_M), context (17,408), sampling (temperature 0, seed 7), the framework commit and dirty flag, the
binary's SHA-256 and the items file's SHA-256. A dry run on battery recorded 0.6 GiB free memory, 1.2 GB of
2 GB swap used, 42 GiB free storage and load 1.8 with Roblox idle. The 10 GiB reserve was never approached.

## P1 and P2. The benchmark: prepared, not run

Items (41 in `items.json`, frozen with the holdout): the five known tasks as whole-file (`gen-*`,
`layout-responsive-cards`, `debug-repair`) and as plan (`plan-*`) items; six holdout tasks as whole-file
(`hold-gen-*`) and plan (`hold-plan-*`) items. Conditions: A whole-file + `compact`, B whole-file +
`retrieval`, C plan + `compact`, D plan + `retrieval`. Plan items allow one validator-feedback turn; the
grader records first-attempt and final acceptance (`passed_first_turn` against `passed`) and the tokens of
both turns. Retrieval packs were regenerated with the current binary, so condition B's packs now carry the
four-line Shape block that did not exist in the AGENTIC-05.2 run; this is a new experiment, not a
continuation. The efficiency table of P2 (valid response, valid plan, buildable, functional, first-attempt,
after correction, tokens in and out, tokens per accepted application including failures, failed builds,
validation failures, repair turns, wall-clock, peak memory, swap, human intervention) will be filled from
`grades.jsonl`, `summary.json` and the hold samples when the run has happened. Human intervention is zero
by construction: the runner takes no input.

## P3. Structured-generation failures: classification prepared

Every rejected plan returns coded problems (P5 below), so the failure classes the brief lists map to codes:
JSON structure → `shape` errors (serde's message); invalid operation names → `shape` with the list of kinds;
invalid properties and missing parameters → `shape` (unknown or missing field); wrong relationships →
P3xx (a control's state type, a grid's items, a field's error); state and event binding → P300/P301/P400;
expressions → P5xx; unsupported behaviour → a plan that validates and compiles but fails acceptance, or a
task the operations cannot express at all. Model errors and framework errors are told apart by the
negative controls: every holdout reference passes and every planted bad solution fails at the expected
gate (`holdout/selftest.json`), so a failed plan is the model's unless the same plan fails on the reference
path too. Classification happens after the run.

## P4. Holdout: six tasks, frozen

Written after the five known tasks, from the brief's list, without reusing their wording:
`tip-split` (reactive state, derived values, validation), `city-guide` (list to detail and back,
conditional rendering, a distinct-count), `feedback-form` (two inputs with accessibility labels, a switch,
validation; a `verify`-gate negative control without labels), `pantry-list` (a list the user grows and
clears), `team-grid` (responsive auto-fit grid, 180 pt minimum), `unit-converter` (parsing, presets,
conditional text). Each has a prompt in the benchmark's form, an acceptance suite, a hidden reference (a
compose plan, so the task is known to be expressible) and one or two planted bad solutions.
`holdout/FROZEN.json` holds the SHA-256 of all 37 files, the items file and the framework commit, written
before any model saw them. Self-test (measured): 6 of 6 references pass build, acceptance, `scion check
--strict` and `scion verify`; 7 of 7 bad solutions fail at the gate they were planted for. One correction
before freezing: `team-grid` first asked for 150 pt cards, which fit two columns on a 375 pt phone; the
requirement was changed to 180 pt. Not covered, by design: motion (the operations have none), native SDK
calls beyond a haptic (the scaffolded app has no SDK modules), navigation across app-shell tabs (a plan
renders one screen). Those gaps are in the capability matrix, not hidden in the tasks.

## P5. Compose integrity audit

| Property | State | Evidence |
| --- | --- | --- |
| Deterministic generation | yes: pure function of the plan, no clock, no randomness | `compose::tests`, same plan twice in `compose-verify.json` |
| Schema validation | serde for shape (unknown kind lists the kinds), 30 coded checks for meaning | `validate`, codes P100–P600 |
| Readability | the compiled reference shapes, 4-space indent, one chain per node | the five examples |
| Identifier safety | snake/SCREAMING case, Rust keywords and generator names (P201), prelude items (P206) | tests |
| Imports | `use scion::prelude::*;` only; a haptic is fully qualified with a warning naming `scion add haptics` | render |
| Component compatibility | input needs `String`, toggle `bool`, stepper `u8`, grid a constant array, field error a derived; derived types are not checked (the compiler does) | P301, P311, P317 |
| State ownership | every signal created before the tree; closures capture signals only; `cx` in an expression refused | P501, P502 |
| Event semantics | `on_tap(move || ..)` only; `.get()` in an action refused | P503 |
| Platform capability | not enforced: a plan cannot name a platform; the haptic warning is the only capability note | limitation |
| Unsupported operations | never ignored: unknown kinds, fields and actions are shape errors | probe |
| Reproducible output | yes | as above |
| Source preservation | marker line with body hash; unowned or edited files kept (P600) unless `--force`; temp file + rename; `--diff` | tests |

## P6. Incremental development

Assessment: compose owns whole screen files and knows it by the marker. The safe incremental path is the
plan: edit it, run compose, read the diff; adding a component, a state, an event binding, a validation rule
or a responsive change is an edit to one JSON file, and the generated Rust changes only where the plan did.
Developer code is protected by ownership, not by merging: a file compose did not write, or that was edited
after it wrote it, is not touched (P600), and nothing outside the written file is ever read or changed.
Reverting is `git checkout` or the previous plan, since every write is one file and atomic. Not
implemented, deliberately: structural edits of hand-written Rust (inserting a component into an existing
`vstack`, renaming a signal), because no benchmark failure asked for them and a transformation of developer
code is where silent damage happens. If the run shows plans fail on "an existing screen needs one more
thing", that is the operation to add next, behind the same ownership check.

## P7. Validation feedback

Each problem: stable code, place, operation, field, expected, alternatives where finite, minimal fix. No
documentation is returned. Whether a 7B model corrects a plan from these messages is the second turn of
the plan items (not run yet). Measured now: the validator catches the three habits of entry 0034 and the
mistakes a plan author made writing the holdout (`item` as a state name, P201) before any compile.

## P8. Controlled RSI

Unchanged mechanism; what this brief adds to it is the data the loop needs: original answers are kept in
`results.jsonl`, rejected plans carry their problems in `grades.jsonl`, and the holdout gives the unseen
re-evaluation the loop requires. New knowledge is recorded only from the run's reproduced failures.

## P9. Regression

`cargo test -p scion-cli`: 478 passed, 0 failed. `cargo clippy -p scion-cli --all-targets -- -D warnings`:
clean. `scion knowledge validate`: 34 entries valid. Benchmark self-tests: 17 pass, 1 skipped (needs the
model). Docs regenerated. Compose, intelligence and RSI live in `scion-cli`; no runtime crate changed.
Storage: 44 → 42 GiB free during this work.

## P10. Decision

Deferred to the run. Without it the measured facts are: a plan is enough to reach an accepted application
for 11 of 11 tasks tried (5 known, 6 holdout), the renderer cannot produce the model's three habits, and
the validator refuses the two an expression can still carry. The targets (80 % buildable, 50 % fewer
tokens per accepted application, fewer failed builds, less intervention, 8 GB operation) remain targets.

---

# SCION-AGENTIC-05.4 addendum: execution, workstreams and evidence-driven changes

2026-12-26, on top of `6ce44e2`; this addendum's commits: `a1c0f73` (fixes) and the one that adds this text.
The frozen candidate for the benchmark is the `6ce44e2` build, copied before any change to
`~/.scion-gate/scratch/model/bin/scion` (SHA-256 `0b212c33…`, `agentic-05/candidate.json`); the runner no
longer copies `target/debug/scion`, so the work below cannot touch the run. The frozen items, tasks and
references re-hash to `holdout/FROZEN.json`.

## P0. Resume

The waiter had not survived the previous session's end and the host was on battery at every check (62 %
→ 55 %, discharging; `pmset` and `system_profiler` both report no charger). It was restarted (pid
97316, log `~/.scion-gate/logs/a53-when-powered.log`); it starts the run the moment macOS reports AC
power and then grades. No inference was run. Readiness is written by the runner at that moment.

## P1 and P2. Benchmark

Not run (power). Nothing in the items, prompts, grading or acceptance criteria changed; the six holdout
reference plans and the five examples still validate under the new validator (`a1c0f73`), so the run can
also be graded with a later binary if ever wanted, but the frozen one is what the runner uses.

## P2. Workstreams: six read-only lanes, reports under `agentic-05/lanes/`

| Lane | Report | Measured outcome |
| --- | --- | --- |
| A compose correctness | `laneA-compose-correctness.md` | 45 probe plans; 20 confirmed defects (plans that validated and rendered uncompilable Rust, or dropped intent); every emitted call matches its real signature |
| B agentic efficiency | `laneB-agentic-efficiency.md` | 1,758 B of byte-identical text in every `docs --task` pack; `tools/list` 12,315 B incl. 2,077 B of tools a read-only server refuses; `--have` halves a follow-up pack but nothing advertises it; 13 ranked reductions |
| C+F incremental development, convenience | `laneCF-incremental-and-convenience.md` | compose owns whole files; the repository's one "extend an app" task needs four things a plan cannot express (a `Vec<i32>` state, a screen parameter, a shell-owned signal, a reactive button label); 18 situations where a developer must know an internal, 5 of 7 SKILL error rows have no diagnose signature |
| D RSI retrieval | `laneD-rsi-retrieval.md` | only three call sites diagnose; `dev`, `check`, `verify`, `compose`, `evaluate` surface failures without consulting knowledge; 0003/0032/0034 did not declare their diagnostics; a knowledge "card" of 1.3–2.4 KB vs 4.4–11 KB for `knowledge show` |
| E build integrity | this addendum, §E | the doctest failure was not a deletion and is not reproduced; see below |
| G competitive research | `laneG-competitive-research.md` | matrix over RN/Expo, Flutter, KMP/CMP, Dioxus, Tauri, Slint; ten adoptable ideas, nine rejected, provenance per claim |
| H local model strategy | `laneH-local-model-strategy.md` | Qwen3.5-4B (Apache-2.0, 2.74 GB Q4_K_M, ≈3.1 GB resident at 16k) and Qwen3-4B-Instruct-2507 as the next candidates; llama-server `response_format: json_schema` works only in one form; grammar guarantees shape, not references or Rust |

## P4. Implemented from the evidence (`a1c0f73`), with regression coverage

- Compose validator: unknown fields and kinds refused (serde `deny_unknown_fields`; a misspelled `on_tap`
  used to produce a button that did nothing), format strings parsed (P320), displayable reads (P321), typed
  deriveds checked where read (P311, P318), blocks on every expression path and a value on the last line
  (P504), untracked reads in tracked contexts (P505), grid ids must vary (P322), `show_when` over rows
  refused (P323), doc newline (P105), constant injection (P207), row cap (P319), edition-2024 keywords,
  one `$` rule with brace escaping. Test `compose::tests::audited_gaps_are_coded_problems_now` reproduces
  each finding. Lane A's priorities 1–3 are all covered; A21 (`.with(` in actions) is documented as stylistic
  and not refused.
- `scion check` appends the diagnosis (id, status, fix, knowledge ids) to the SCION014 message; MCP
  `scion_check` carries it. Entries 0003, 0032, 0034 declare `diagnostics`; their signatures name a
  regression test. (Lane D points 3 and 4 of 7; points 1, 2, 6, 7 — `scion dev`, `verify`, `evaluate` —
  are not done.)
- Diagnose: `app.cx-borrowed-twice` (E0499 on `cx`, the first SKILL error row, from the captured fixture)
  and `build.out-dir-missing` (§E). Fixture manifest updated.
- MCP read-only servers omit `patch_apply`, `scion_verify`, `scion_ios_deploy` from `tools/list`
  (−2,077 B per session, measured by Lane B). `docs --task` leaves the identical 907-byte test-helper
  block to budgets above the default (−835 B per call), named in "Left out".
- Not implemented, deliberately: Lane C's recommendations (persist the plan, `screen.params`, owned
  regions in `app_shell.rs`, wider state types) wait for the benchmark's failure classes; Lane B's
  `have_next` protocol and per-word ranking changes alter `docs --task` ranking and belong after the run;
  Lane G's ideas 1–4 (live-app MCP tools, `doctor --fix`, machine-applicable `check --fix`, a JSON Schema
  for plans) are the recommended next milestone; Lane H's model change waits for the 7B run (brief rule).

## E. The transient doctest failure (Lane E)

Facts (measured from logs and directory timestamps): at 02:06 `cargo build`, `cargo clippy` and
`cargo test -p scion-cli` reported every unit fresh (0.76 s, 0.84 s, 0.25 s), 478 tests passed, then
rustdoc failed: `couldn't read …/build/scion-cli/1cfcf61b7563b570/build/script/out/api-index.txt`. That
directory did not exist; it was created at 02:08:02–03 by the rerun (`cargo test --doc`: "Compiling
scion-cli" 5 s, the build script compiled into `ad0f24017a8e974d` and run into `1cfcf61b7563b570`), which
passed. So nothing was deleted: Cargo scheduled rustdoc with the path of a build-script run unit it had
not run. `build.gc` is disabled in all three involved projects and no cleanup message appears in any log of
the night. Two deliberate reproductions failed: invalidating `build.rs` rebuilt both build-script variants
(doctests pass); deleting the doctest's variant made Cargo rebuild it (doctests pass). The Cargo fork
(huacnlee/cargo 0.103.0-6) is the environment, not a confirmed cause; upstream Cargo was not run against this
tree because it would rebuild everything into another root (the 8.4 GiB footprint is protected). Recorded:
knowledge `0035-doctest-out-dir-missing` (status open, the negative results included), incident
`14b3403e37e8284f` from the real log, signature `build.out-dir-missing` (probable, confirm by rerun) in
place of the former wrong classification "framework compile error, fix the quoted span".

## P9. Regression after `a1c0f73`

`cargo test -p scion-cli`: 401 + 48 passed in the two final runs, 0 failed; doctests pass; clippy clean;
`scion knowledge validate`: 35 entries valid; benchmark self-tests 17 pass, 1 pre-existing skip; docs
regenerated. Storage: 45 → 42 GiB free during the work (build artifacts `~/.cargo/targets` 20 GiB); the
10 GiB reserve was never approached. No runtime crate changed; compose, intelligence and knowledge stay in
`scion-cli`.

## P5 and P10. Decision

Still deferred to the run. The measured facts now add: the validator catches the twenty audited ways a
plan could reach the compiler wrong, and the cost of the agent's context around a plan is known to the byte.
Research targets remain targets.

---

# SCION-AGENTIC-05.5 addendum: closure work while the run waits

2026-12-26, 02:48–03:30, on top of `7e4e227`. Commits: `8320de7` (retrieval), then the one that adds this
text (arity diagnosis, generated-plan test, backlog, 0035 lead). The benchmark has still not run: macOS
reported battery power (53 % → 48 %, discharging, no charger connected) at every check.

## P0. Execution that survives the session

The detached waiter had died with the previous session. It now runs as a user launch agent
(`~/Library/LaunchAgents/dev.scion.a53-bench-waiter.plist`, label `dev.scion.a53-bench-waiter`, `KeepAlive`
until a clean exit, pid recorded in `~/.scion-gate/a53-when-powered.pid`); the script refuses a second
instance and exits at once when `results/qwen7b-a53/summary.json` exists. It still waits for `pmset` to
report AC power, runs the A–D holds until every item has an answer, then grades. The frozen candidate
(`6ce44e2` build, SHA-256 `0b212c33…`) is the binary the runner uses; `run-bench` no longer copies
`target/debug/scion`. Frozen items, tasks and references re-hash to `holdout/FROZEN.json`.

## P1. Regression reconciliation: 478 → "401 + 48" → 479 → 480

The inventory never changed: 21 test binaries (`unittests` lib and bin, 18 integration files, doctests).
`478` was the full count at `6ce44e2`. `383` and `401` were fail-fast truncations: `cargo test` stops
launching further binaries after one fails, so a run with a single failing binary (first `phonycode_tests`,
then `project_docs_tests` waiting for `docs --write`) never ran the ones after it; `48` was a rerun of two
binaries only. With `--no-fail-fast` and every binary counted: 479 at `a1c0f73` (+1 `audited_gaps…`),
480 at `8320de7` (+1 retrieval test), and 481 now (+1 generated-plan test). Per-binary counts are in
`~/.scion-gate/logs/a55-full.log` and `a55-b7.log`. No test was removed, renamed, filtered or excluded.

## P2. Benchmark independence

`~/.scion-gate/a55-grade-corrected.sh` grades the frozen run's *answers* a second time with the corrected
binary into `results/qwen7b-a53-corrected/` (its own self-test receipt, its own `corrected-candidate.json`
with the binary's SHA-256 and commit), leaving `results/qwen7b-a53/` untouched. It refuses to start while
`llama-server` runs. Improved validation is attributed to the corrected candidate only.

## P3. Compose correctness contract

Per operation the contract is: the serde shape (unknown fields and kinds refused), the semantic checks
(P1xx–P6xx, 40 codes), one render shape per kind copied from a compiled reference, and the gates that
decide correctness (`cargo test --test accept`, `scion check --strict`, `scion verify`): a plan that
validates is *renderable*, nothing more, and the CLI and MCP results say so (the `rust` is returned, the
gates are named in the docs). Coverage: `compose::tests::audited_gaps_are_coded_problems_now` reproduces
the 20 audit findings; `generated_plans_validate_render_deterministically_and_mutations_are_refused` builds
60 plans from a seeded generator over every node kind and action (rendered twice, byte-identical, every id
present, braces escaped) and refuses 8 mutation classes of each (unknown field, unknown kind, duplicate id,
`cx` in an expression, unknown state, bad format, reserved name, fixed grid id). Compilation of generated
plans is the benchmark's gate, not a unit test; the five examples and six holdout references are the
compiled set.

## P4. Framework complexity: the inventory

`docs/FRAMEWORK_CONVENIENCE_BACKLOG.md`: the 18 situations with evidence, correction type and status. Done
on this branch since the inventory: rows 1–3 (diagnostics for `cx` twice borrowed, the signal dereference,
handler names; and now `api.arity`, which prints the real signature from the API index for an E0061 on a
Scion function, from two fixtures: the scratch app's `app_bar` with five arguments and the model's
`Density::space`). Recommended order for the rest is in the file.

## P5. Automatic verified knowledge retrieval

One function, `diagnose::retrieve`, used by `scion diagnose`, MCP `scion_diagnose`, `docs --task --error`,
`scion check` (SCION014 message, so MCP `scion_check` too) and both `scion dev` loops (once per failure
fingerprint). It returns the compact diagnosis and *knowledge cards*: status, source, reviewed flag,
supersession (a wholly superseded entry brings its replacement), evidence against, each correction with its
verification sentence, regression tests, receipts or `none`, and the `show` command. Measured: a habit
failure with its card is 2,297 B of text (3,038 B JSON); a card is under a third of `knowledge show` (test
`a_failure_retrieves_its_verified_knowledge_as_a_card`). Latency is the diagnosis plus one pass over the
bundled entries (no I/O beyond `ai/knowledge`). Not wired: `scion verify` (geometry entries) and `scion
knowledge evaluate`; 0035 stays `open` and a card says so.

## P9. The missing `api-index.txt`, continued

Both failed reproductions are preserved in 0035. New lead, from the fork's source read through the GitHub
API (commit `50f80389`, six files kept under `agentic-05/fork-src/`): `run_or_reuse` in
`src/compiler/custom_build.rs` reuses a build-script run without running it when another Cargo holds the
unit's lock and the run's `stdout` parses (`lock_or_reuse`, `script_run_elsewhere`), trusting that the
other Cargo left the files in that unit's `OUT_DIR`. A reuse against a directory that does not hold the
files would produce exactly the observed failure. Whether a second Cargo held that lock at 02:07 is
unknown (no process list was kept); the entry now says what to capture if it recurs. Status unchanged:
open, probable diagnostic `build.out-dir-missing`, no retry added anywhere, doctests untouched.

## Regression and resources

`cargo test -p scion-cli --no-fail-fast`: 481 passed, 0 failed across 21 binaries; clippy clean;
`scion knowledge validate`: 35 entries valid; docs regenerated. Free disk 42 GiB; build artifacts 20 GiB;
no new dependency; nothing in a runtime crate changed.

---

# SCION-AGENTIC-05.6 addendum: state preserved, integration complete, run still pending

2026-12-26 08:17 (PST clock on this host), on top of `40131ec`; this addendum's commit follows the one that
completes P3.

## P0. Readiness, checked and recorded (`agentic-05/readiness-05.6.json`)

| Item | State |
| --- | --- |
| Power | `Now drawing from 'Battery Power'`, 12 %, discharging; no charger seen by macOS since the brief began |
| Waiter | exactly one: launchd `dev.scion.a53-bench-waiter`, pid 74072, pid file agrees; no `llama-server`, `run.py`, `grade.py` or `run-bench` process |
| Frozen binary | SHA-256 `0b212c33…` matches `candidate.json` |
| Frozen tasks | items, queries and all 37 holdout files re-hash to `holdout/FROZEN.json` |
| Storage, memory | 39 GiB free (reserve 10 GiB); 2.0 GiB free + inactive; swap 1.0 of 2.0 GB used |
| Resumable state | `results/qwen7b-a53/` empty; `run.py` resumes per (condition, item); the waiter exits itself when `summary.json` exists |
| Logging | `~/.scion-gate/logs/a53-when-powered.log` (three entries, all "waiting for AC power"), launchd stdout/err files beside it |

No second waiter was created and no polling was done: the launch agent is the poll.
The run (P1), the regrading (P2), the grammar condition (P4) and the decision (P6) therefore remain
pending on power; nothing about them was started, estimated or substituted.

## P3. Diagnostic integration, complete

`diagnose::retrieve` is now the single path for every command that sees a failure: `diagnose`, MCP
`scion_diagnose`, `docs --task --error`, `check` (SCION014 message, MCP `scion_check`), `dev` (both
loops), and since this addendum `verify` (cards on stderr; MCP `scion_verify` carries `diagnoses` and
`knowledge_cards`), `knowledge evaluate` (a failing run is diagnosed into the verdict's notes with each
entry's status, so a build race or a full disk is named instead of blaming the proposal) and `compose` (a
refused expression habit names entry 0034 with its status and `show` command; MCP `knowledge` field). The
status word on every card is the entry's own (`open` for 0035), supersession is followed one hop with the
old id kept, verification text is quoted and receipts are `none` when none exist. Regression:
`cargo test -p scion-cli --no-fail-fast` 482 passed, 0 failed; clippy clean; 35 entries valid.

## P5. Incident 0035

Unchanged: open, both failed reproductions and the source-derived `run_or_reuse` lead preserved, the
capture list for a recurrence in the entry, no retry anywhere.

---

# SCION-AGENTIC-05.6 results: the benchmark ran, and the decision

2026-12-26, 08:22–10:30 host time. Mains power arrived at 08:22; the launchd waiter ran the frozen A–D
comparison unattended. Raw evidence: `model/bench/results/qwen7b-a53/` (answers, both holds' memory samples,
three readiness snapshots, every grading), `qwen27b-remote/`, `qwen27b-remote-grammar/`, the three
`*-corrected/` directories, and `agentic-05/benchmark-tables.md`. Every number below is measured on these
runs; nothing is extrapolated.

**Corrected 2026-12-27.** Reading every failed answer again changed no score, but several explanations in the
first version of this section were wrong. They are fixed in place and listed under "Corrections" at the end.

## Two things to know before the numbers

**The grader had a defect, found after the run and recorded.** Plan items that validated and rendered were
sent to the *tests* judge instead of the *application* judge. This misjudged 34 answers: 4 of the 7B run, 19
of the 27B run and 11 of the grammar run. Accepted counts went from 0, 1 and 0 under v1 to 1, 10 and 4 under v2. The first grading is kept as
`grades.grader-v1.jsonl` in every run directory; grader v2 (`grade.py`, `GRADER_VERSION = 2`) routes plans
to the application judge, self-tests all 11 reference plans through `scion compose` (51 self-test checks
pass), and every run was regraded from scratch with no cached verdicts. Prompts, items, acceptance suites
and the frozen binary did not change; the model answers were not touched.

**A second model was added as a separate experiment, not a substitute.** At the owner's instruction a
remote gateway serving `huihui-qwen3.8-27b-abliterated` (llama-server b13710, Q4_K_M, 32k context,
thinking off, ~37 tokens/s) ran the same 22 frozen items under the same prompts and seeds
(`results/qwen27b-remote`). Credentials stayed in a mode-600 file outside the repository. The frozen 7B run
remains the original P1 experiment.

## P1. Frozen candidate `6ce44e2`, grader v2 (`results/qwen7b-a53`, `qwen27b-remote`)

Known = the five tasks the 7B failed in AGENTIC-05.2 (as whole-file and as plan); holdout = the six frozen
tasks the models had never seen. "First turn" = accepted without the validator-feedback turn.

| model | condition | form | tasks | passed | first turn | failed builds | invalid plans | repair turns | tokens in | tokens out | tokens / accepted |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 7B local | compact | whole-file | known 5 / holdout 6 | 0 / 0 | 0 / 0 | 5 / 6 | – | 0 | 35,551 | 3,616 | – |
| 7B local | compact | plan | known 5 / holdout 6 | **1** / 0 | 1 / 0 | 0 / 0 | 3 / 6 | 9 | 77,312 | 10,431 | 87,743 (one pass) |
| 7B local | retrieval | whole-file | 5 / 6 | 0 / 0 | 0 / 0 | 5 / 6 | – | 0 | 21,536 | 3,926 | – |
| 7B local | retrieval | plan | 5 / 6 | 0 / 0 | 0 / 0 | 1 / 0 | 3 / 6 | 9 | 54,449 | 9,682 | – |
| 27B remote | compact | whole-file | 5 / 6 | 0 / 0 | 0 / 0 | 3 / 3 | – | 0 | 37,112 | 3,815 | – |
| 27B remote | compact | plan | 5 / 6 | **3 / 1** | 2 / 1 | 2 / 4 | 0 / 1 | 4 | 58,711 | 8,819 | 16,883 |
| 27B remote | retrieval | whole-file | 5 / 6 | 0 / **1** | 0 / 1 | 4 / 5 | – | 0 | 22,474 | 4,621 | 27,095 |
| 27B remote | retrieval | plan | 5 / 6 | **4 / 1** | 4 / 1 | 0 / 4 | 1 / 1 | 4 | 41,802 | 8,775 | 10,115 |

Totals. 7B: 1 of 44 accepted (plan, compact, known `counter`); whole-file 0 of 22, plan 1 of 22;
buildable whole-file 0 of 22. 27B: 10 of 44 accepted; whole-file 1 of 22 (a holdout, `city-guide`, under
retrieval); plan 9 of 22 (known 7 of 10, holdout 2 of 12). The holdout `team-grid` plan passed under both
conditions; `counter`, `repair`, `responsive-cards` under both; `signup-form` under retrieval only.

Tokens per accepted application, failures included: 7B plan/compact 87,743 (one acceptance in eleven);
27B plan/retrieval 10,115, plan/compact 16,883, whole-file/retrieval 27,095. Wall clock on the 8 GB host:
7B compact hold 3,783 s, retrieval hold 3,952 s for 22 answers each (6–8 tokens/s), peak llama-server RSS
4.1 GB, wired memory up to 6.2 GB, swap up to 2.9 GB, free memory down to 45 MB; the machine was at its
limit during inference, as predicted, and no build ran during a hold. 27B remote: 762 s for all 44 answers.

First attempt against repaired: the 7B's one acceptance, 9 of the 27B's 10 and all 4 of the grammar run came on
the first turn. The 7B used its second turn 18 times and repeated its first answer verbatim in 14; none was
accepted. The grammar run used 17 and repeated 10; none was accepted. The 27B used 8, repeated none, and one was
accepted (`plan-responsive-cards`, compact).

The two forms did not get equal chances: plans had one feedback turn, whole files had none. On first turns alone
the 27B accepted 8 of 22 plans against 1 of 22 whole files, so the gap does not come from the extra turn.

## P2. Corrected candidate (`d274f26` build, `*-corrected/`), same answers regraded

Accepted counts are **identical** for all three runs (7B 1/44, 27B 10/44, grammar 4/22). What changed is
*where* a bad answer stops: 7 of the 7B's plans and 1 grammar answer that the frozen validator passed to
the compiler or refused with a shape message are now refused earlier with a coded problem (`P000 unknown
field`, `P505` untracked read in a derived). So: better validation, yes (earlier, named refusals);
corrected source generation, no case here where it turned a failure into a pass; improved diagnostics are
not exercised by this grader; model-generated plan quality is unchanged by definition. Regrading measures
the implementation, not the model's response to the new messages; a generation run against the corrected
binary was not done (the result would need another frozen candidate and another run).

## P4. Grammar-constrained plans (27B remote only; the 7B was not run with a grammar; `response_format: json_schema`, `tools/plan.schema.json`)

| condition | tasks | passed | first turn | failed builds | invalid plans | repair turns | tokens in | tokens out | tokens / accepted |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| compact | known 5 / holdout 6 | 1 / 0 | 1 / 0 | 1 / 1 | 3 / 5 | 10 | 82,608 | 6,421 | 89,029 |
| retrieval | known 5 / holdout 6 | 3 / 0 | 3 / 0 | 1 / 2 | 1 / 2 | 7 | 49,009 | 5,079 | 18,029 |

What the grammar guaranteed: zero JSON-shape errors (the unconstrained 27B had 3) and one unparsable
answer (a truncated `pantry-list` plan at the token limit). What it did not: 10 semantic refusals (5 plans use
states or lists they never declare, 4 grids give neither `columns` nor `min_item_width`, 1 repeats a
`test_id`), 5 rendered plans that did not compile, and 2 that failed acceptance. It passed fewer than the
unconstrained run (4 against 9 of 22) with more repair turns (17 against 8).

**This is a result about our schema, not about grammars.** `plan.schema.json` requires only `schema_version`,
`screen` and `children`. All 38 parsable grammar answers put `children` before `state` and `constants`; no
unconstrained answer did. A model that writes the children first cannot see which names it has declared. The
schema also requires neither grid width. That plausibly accounts for up to 10 of the 18 failures. A schema that
puts declarations first and requires one width is a separate experiment and has not been run.

## Failure classification (frozen candidate, grader v2, all 110 answers)

| class | 7B whole-file | 7B plan | 27B whole-file | 27B plan | 27B grammar plan | origin |
|---|---:|---:|---:|---:|---:|---|
| Rust that does not compile (file, or expressions inside a plan) | 22 | 1 | 15 | 10 | 5 | model |
| no parsable answer (not JSON, no code block, token limit) | 0 | 4 | 2 | 0 | 1 | model |
| wrong JSON shape (one-element `columns`, string for a number, action as node) | – | 6 | – | 3 | 0 | model, helped by the prompt |
| invented field / kind / action name | – | 2 | – | 0 | 0 | model |
| semantic plan error (P3xx/P4xx: unknown state, format/reads, empty `then`, no grid width) | – | 6 | – | 0 | 10 | model; up to 9 of the grammar's 10 follow from our schema |
| builds, fails acceptance or verify | 0 | 2 | 4 | 0 | 2 | model |
| accepted | 0 | 1 | 1 | 9 | 4 | |

95 of the 110 answers failed. The table names what stopped each one; this one names what contributed:

| part | decided a verdict under grader v2 | contributed |
|---|---|---|
| model | yes, all 95 answers contain the error themselves | – |
| prompt | no | never says a `String` needs an owned value or that `update` binds `n`; does not say `columns` needs three numbers or `count` a literal |
| grammar schema | no | declarations after use, and no required grid width: up to 10 grammar failures |
| validator | none found | the frozen build let an invalid one-line `let` through and read the `$` in `Total $0.00` as a placeholder; those answers had other fatal errors, and both are fixed in the corrected build |
| renderer | none found | copies `initial` and `set` values without fitting them to the declared type |
| grader | v1: 34 misjudged; v2: none found | – |

All 15 failed builds of the two 27B plan runs are in raw expressions, and 13 of them contain `""` as the value of
a `String`. Across the three runs a raw expression stopped 22 of the 52 failed plans. Each is listed in
[RAW_EXPRESSION_FAILURE_ANALYSIS.md](RAW_EXPRESSION_FAILURE_ANALYSIS.md).

## P5. RSI additions from the run

Knowledge entry `0036-benchmark-closure-two-models` records the measured results, the grader defect as an
incorrect initial assumption, and the negative results (validator feedback did not help the 7B; this grammar
schema removed shape errors and lowered acceptances). Nothing was promoted from a model's output.

## Resources

Free disk 44 → 43 GiB across the whole day (reserve untouched); build artifacts 20 GiB. Inference on the
8 GB host: see P1. Grading (cargo) ran only after inference and one job at a time through the gate.

## Gateway credential

**Not rotated as of 2026-12-27.** The exposed credential is still accepted. It can only be changed on the gateway's
own host, which this machine cannot administer. A scan by value (plain, `user:password` and Basic encodings)
finds it in no tracked file, no commit, no benchmark receipt and no benchmark log.

## P6. Decision

Measured against the research targets (80 % buildable, 50 % fewer tokens per accepted application, fewer
failed builds, less human intervention, 8 GB operation):

- The 7B on this machine reaches none of them in either form: 1 of 44, with the plan form adding tokens
  (second turns) without adding acceptances. 8 GB operation is possible but leaves 45 MB free.
- The 27B reaches, for plans, 9 of 22 accepted against 1 of 22 whole-file on the same tasks, with 10,115
  tokens per accepted application under retrieval against 27,095 for the one whole-file acceptance, and
  failed builds falling from 15 of 22 to 10 of 22. Known tasks 7 of 10; unseen 2 of 12. Human intervention
  was zero by construction in both forms. That is far from 80 % buildable, and the holdout number says the
  known-task figure overstates generalisation.
- The grammar, with the schema used, removed shape errors and lowered acceptances. A better schema is untested.

Recommendation: **a hybrid. Compose is the default for new screens, direct Rust stays for the rest, and the raw
expressions inside a plan should become typed operations.** The next step is a small measurement, not a build.

1. **Do not stop at string literals and the `n` binding**, which the first version of this section recommended.
   Applied to copies of the 27B's failed plans, those two fixes raise acceptance only from 9 to 11 of 22.
2. **Typed operations for conditions, text, collections, lookups and numbers have more room.** Replacing each
   failing expression by hand gives 17 of 22 (known 10 of 10, unseen 7 of 12). This is an upper bound from
   hand-edited answers and assumes the model always picks the right operation. It is not a model result.
3. **Fix the prompt and the grammar schema first and measure again**, because they caused part of the failures.
   This needs no Scion code. The design and its stop conditions are in
   [SEMANTIC_COMPOSE_PROPOSAL.md](SEMANTIC_COMPOSE_PROPOSAL.md). Nothing in it is implemented.
4. **Keep whole-file Rust** for behaviour the operations do not cover. Do not make compose the only interface: a
   27B gets 41 % of plan tasks accepted and a 7B gets 5 %.
5. **Do not rely on the local 7B** for application generation on this machine.

Limits: one answer per task and condition, 11 tasks, two models. The unseen tasks have now informed a design, so
the next comparison needs new ones.

Production readiness remains NO-GO. No further milestone begins until this decision is accepted.

## Corrections made 2026-12-27

| first version | corrected |
|---|---|
| the 7B repeated its answer in all 18 second turns | 14 of 18 |
| grader v1 misjudged 23 answers | 34; the grammar run's 11 were left out |
| the P316 grids gave both widths | they gave neither |
| 9 semantic refusals under the grammar | 10 |
| no plan can express `city-guide` | false: its reference plan passes |
| a grammar lowers acceptance | shown only for the schema used, which has a defect of ours |
| framework contribution: none | none decided a verdict; the prompt, schema and renderer contributed |
| next work: literals, `n`, closure arity | too narrow, see recommendation 1 |
