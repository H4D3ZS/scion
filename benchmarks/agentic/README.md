# Agentic benchmark

Sixteen small apps for an AI agent to build with Scion, each with an automated acceptance check. This
is the harness. A comparison on the first six was run on 2026-12-23; its results and their limits are in
[docs/STABILITY_03_1_REPORT.md](../../docs/STABILITY_03_1_REPORT.md).

| Task | What it exercises |
| --- | --- |
| `signup-form` | inputs, validation, derived state |
| `todo-persist` | key-value storage across a restart, a dynamic list |
| `tabs-detail` | tabs, list to detail and back, state shared between crates |
| `responsive-cards` | reflow between 375 pt and 834 pt |
| `search-filter` | live filtering, empty state |
| `repair` | fixing names that do not exist, a type error and a logic error |
| `cafe-basket` | menu and basket views, derived totals, rounding |
| `seat-picker` | undo and redo, a selection limit |
| `song-votes` | optimistic update, rollback, delayed answers |
| `van-booking` | three-step form, validation, going back |
| `interval-timer` | phases driven by the clock, pause and resume |
| `field-journal` | debounced saving, persistence, discarding |
| `plant-shelf` | confirmation dialog, undo for a few seconds |
| `quiz-repair` | finishing broken code in two modules |
| `counter-extend` | adding to the template without breaking it |
| `league-table` | two screens on one state, sorting with ties |

The last ten were written without reading the guides, so that they can compare guides.

## Run

```sh
cargo build -p scion-cli                                   # or set SCION_BIN
python3 benchmarks/agentic/bench.py prepare signup-form /tmp/run1
# give the agent /tmp/run1/PROMPT.md, working in /tmp/run1/app, with the PATH that `prepare` prints
python3 benchmarks/agentic/bench.py score signup-form /tmp/run1 --out results.jsonl
```

`prepare` scaffolds with `scion new --with-skills`. Do not show the agent this directory: the
acceptance tests and reference solutions are in it.

## A pass

All four, in order; `failed_at` names the first that failed and `gates` keeps the end of its output.

1. `build`: the app and `accept.rs` compile together.
2. `accept`: the task's tests drive the headless runtime, and every one of them ran.
3. `check`: `scion check --strict`.
4. `verify`: `scion verify`.

These are headless checks. A pass says nothing about how the app looks or behaves on a device.

## What is recorded

One JSON line per run. The scorer fills in `passed`, `failed_at`, seconds per gate, the commit of the
framework the app compiled (`-dirty` if that checkout had uncommitted changes), and `wall_secs_until_scored` (from `prepare`, so score as soon as the agent stops).

`session` comes from a `cargo` wrapper that `prepare` puts in `<run>/bin`; it logs each call to
`cargo.jsonl`: calls, failed builds, compile errors, and unknown-API errors (rustc codes such as
E0599 and E0432; the list is `UNKNOWN_API` in `bench.py`, and it also counts misspelt local names).
If the agent does not run with that PATH, these read 0: check that `cargo_calls` is not 0.

The agent's host has to fill in `host`, which the scorer leaves `null`: `agent`, `model`, `tokens_in`,
`tokens_out`, `human_interventions`.

## Checking the checkers

```sh
python3 benchmarks/agentic/bench.py selftest [task...] [--work <dir>]
```

Each `reference/` and each solution under `good/` has to pass every gate, and each solution under `bad/` has to fail at the gate
`task.json` names for it, so a bad solution that merely fails to compile does not count. The line under each
failure is its first error: check that it is the one the case is about. `repair`'s
starting point has to fail `build`. Run it after changing a task or the framework API.

The tasks and their solutions are frozen. Where one of them breaks a rule of `scion verify` that is younger than it is, `YOUNGER_RULES` in
`bench.py` names the solution and the rule: `selftest` does not count that, and the line of the case says so. `score` counts everything.

## Frozen runs

The recorded model benchmarks are graded against the framework at `b051007`, not against this checkout. This
directory is not frozen, so the frozen graders refuse to import `bench.py` from it. Grade with:

```sh
python3 benchmarks/agentic/freeze.py grade -- <options of grade.py> # sets the environment up, checks, grades, checks again
python3 benchmarks/agentic/freeze.py check --framework <checkout> # only the check; compiles nothing, asks no model
python3 benchmarks/agentic/freeze_test.py                         # the check refuses what it should
```

A worktree and `SCION_REPO` are not enough: the frozen `scion` writes its own checkout into every app and into the
harness of `scion verify`. The check follows both with the real binary and Cargo. `freeze/` holds what is pinned: the
hashes of this directory at that commit, the toolchain, the binaries and two `Cargo.lock` files. Why, and what cannot be
pinned: [benchmark-integrity.md](../../docs/evidence/framework-08/audit/benchmark-integrity.md).
