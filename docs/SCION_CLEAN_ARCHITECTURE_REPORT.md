# SCION-FRAMEWORK-08.1 — Clean Architecture, Repository Quality & Developer Experience

Objective: clean architecture **without unnecessary complexity** — beautiful native applications,
maintainable repositories, independent business logic, replaceable infrastructure, efficient
AI-assisted development.

Status: **IN PROGRESS**. Audit first; corrections follow and are recorded as they land. Every
claim cites the source it was read from. Findings are classified **COMPLIANT /
PARTIALLY-IMPLEMENTED / DEFECTIVE / UNVERIFIED**, and nothing is called compliant because files sit
in tidy folders.

Runs in parallel with `docs/FRAMEWORK_08_NATIVE_UI_REPORT.md` (native platform UI integration).
Production readiness remains **NO-GO** until physical-device and distribution acceptance.

---

## 1. P0/P2/P6 — Templates, CLI and enforcement, as they exist today

Source: `docs/evidence/framework-08/audit/templates-and-enforcement.md`, read at `6bed49e`.

### 1.1 The premise to correct first

The directive proposes a feature-first multi-crate structure as something Scion should gain.
**It already has one.** `scion new` emits a **multi-crate workspace by default** — 16 files across a
root package plus `app-shell`, `design-tokens` and `features/home` — and `scion new feature` /
`scion new screen` already grow that shape. The `commerce`, `social` and `dashboard` templates each
emit a single crate of 8 files instead.

So the gap is not "generate a layered workspace". It is narrower and more specific:

| Proposed in the brief | Actual state | Classification |
|---|---|---|
| Feature-first workspace generation | exists as the default `scion new` output | COMPLIANT |
| `--architecture starter/standard/enterprise/fullstack` | **no architecture profile of any kind**; `--template` picks content and the shape follows from it | ABSENT |
| Unknown-flag safety | `--architecture x` is **silently ignored** today | DEFECTIVE |
| `scion.toml` as the place to declare a profile | **no central schema**; only `[app]` rejects unknown keys. Any new key also changes the native-shell cache key unless excluded in `fingerprint.rs:47` | PARTIALLY-IMPLEMENTED |
| Domain/application/infrastructure layer separation in templates | not expressed as crates today | ABSENT |

### 1.2 `scion check` — the existing rule catalogue

25 rules, **SCION001–SCION025**; next free id is **SCION026**. Critically: **warnings never fail the
gate, even under `--strict`.**

Layering enforcement today is a single rule:

- **SCION012** is the only layering rule. It greps the **source text** of domain crates for eight
  framework names and **never reads a crate's `Cargo.toml`**. So it cannot see a real dependency
  edge — only a mention of one. Its own documentation claims it also blocks IO and DTO crates; the
  code does not.

Absent entirely: general layer rules, a first-party circular-dependency check, source secret
scanning, and unused-dependency checks.

Two existing pieces to extend rather than duplicate:
- the private crate-graph code in `project_docs.rs:106` — the basis for real Cargo-edge rules;
- the credential detector in `incidents.rs:152` — the basis for secret scanning.

The closest model for a new crate-edge rule is `check_sdk_consistency` (`check.rs:553`), called from
`check_project`. The audit file lists 18 named extension points.

### 1.3 `scion verify` and the MCP surface

- `scion verify` has **no `--strict` flag** and **no architecture checks**. The `scion ship`
  preflight runs it against the bundled `hello-lippie`, **not the app being shipped** — DEFECTIVE.
- The MCP server exposes **29 tools**, but for finding project files it offers only substring
  search. Nothing reports crates, layers or features, which is the capability P8 needs.

### 1.4 Which gate is the real gate

This matters for every acceptance claim made under this milestone, so it is recorded explicitly.

- **`~/.scion-gate/f7-full.sh` is a quick round, not a gate.** It runs clippy, library tests, the
  CLI suite and the `scion-framework` doctests. Each step prints its own `exit <n>` through
  `f7-t.sh`, so a failure is visible to a reader, but the script itself **does not aggregate exit
  codes and always exits 0**. It runs neither `scion check` nor `scion verify`.
- **`~/.scion-gate/full-gate.sh` is the gate.** It keeps every step's exit code in `rc`, and runs:
  workspace clippy with `-D warnings`; `scion-ios` clippy across both iOS targets and four feature
  combinations; `scion-android` clippy for `aarch64-linux-android`; wasm clippy for five crates; the
  full workspace test run with a minimum-count floor; the ignored slow tests; an upstream-Cargo
  cross-check of `scion-core`/`scion-layout`/`scion-cli`; the agentic, devenv, motion and
  native-input benchmark self-tests; advisory and codesign checks; `cargo audit`; `cargo deny
  check`; release iOS builds of two apps; then `scion check --strict --require-tools`, `scion verify
  --summary`, `scion sdk verify`, `scion knowledge validate`, `scion docs --write`, and finally
  `test -z "$(git status --porcelain)"` so generated docs must already be committed.
- `cargo fmt --all --check` is recorded as a **documented exception** (`docs/TESTING.md`) and counted,
  not gated — the repo's style is `max_width=110, use_small_heuristics=Max`, and running `cargo fmt`
  would rewrite the hard-linked shared test harness.

**Acceptance for FRAMEWORK-08 and 08.1 therefore runs `full-gate.sh`, not `f7-full.sh`.**

The most recent f7 logs predate `6bed49e` and show one failure — `ARCHITECTURE.md` and `llms.txt`
out of date. Whether that is still true at the current commit is **UNVERIFIED** and will be settled
by the acceptance run.

---

## 2. P0 — Reference application architecture

Source: `docs/evidence/framework-08/audit/app-architecture.md`, read at `6bed49e`.

**4 COMPLIANT · 5 PARTIALLY-IMPLEMENTED · 22 DEFECTIVE · 2 UNVERIFIED.**

Neither reference application follows the target layering. Each has exactly **one** clean layer —
the entities in `data.rs`. Everything above it is screens that calculate, validate, persist and
navigate through a single global `Store`.

| Layer | Finance Lab | Travel Lab |
|---|---|---|
| Domain entities | `data.rs` — COMPLIANT | `data.rs` — COMPLIANT |
| Repository interfaces | none | none |
| Use cases / commands | none | none |
| View models / state controllers | none | none |
| Typed errors | none | none |
| Business queries | in `store.rs`, which imports the UI prelude and also saves | same |

`store.rs` is the crux: it holds most business queries, imports `scion::prelude::*`, and performs
persistence. Its queries therefore **cannot be tested without a UI runtime** — which is precisely
the dependency direction the standard forbids.

Notably, the two *smaller* demos (`hello-lippie`, `scion-commerce-wasm`) separate logic **better**
than the flagship labs, using the framework's own `Bloc` type. The framework already offers the
seam; the reference apps do not use it.

### 2.1 Bugs this layering has already caused

Found by reading source, reproduced only where stated. These matter more than any styling work.

| # | Defect | Status |
|---|---|---|
| 1 | **Finance: the lock could be turned off without the passcode protecting it** (`docs/FINANCE_LAB_SPEC.md:46` requires the current PIN) | **REPRODUCED and FIXED** — `1187ab3` |
| 2 | Finance: a non-monthly budget can show "fine" and "over" on the same card; any overspend displays as `$0.00` | source-only |
| 3 | Finance: saving an edit to a recurring transaction makes it non-recurring | source-only |
| 4 | Finance: the Insights month switcher, Calendar agenda and filtered ledger appear not to refresh when their controls change | source-only |
| 5 | Travel: "Show places" stores the filter, but no screen reads it — and an existing test *appears* to cover this and does not | source-only |
| 6 | Travel: changing a journey's start date leaves its days on the old dates | source-only |
| 7 | **Both: a save that cannot be decoded is replaced with generated data and overwritten; failed writes are ignored** | source-only |
| 8 | Travel: adding a required field to `Atlas` would silently erase saved data | source-only |

Finding 1 is the standard's own worked example, found in the wild: the whole security decision sat
inline in a button's tap handler with no use case and no domain rule, and the field needed to prove
the passcode was hidden together with the section the toggle controlled — so the check was not
merely forgotten, it was *unreachable*. Fixed with a failing test first; all 40 Finance tests pass.

Findings 2, 5 and 7 get a failing test before any fix, on the audit's own recommendation.

### 2.2 An untested seam

Neither application makes a network call. They are therefore **no evidence** that Scion supports a
networked application — P5's data/backend patterns have no reference implementation to audit, and
the measured "change an API endpoint" task below had to be measured against the T3 client adapter
instead.

---

## 3. P1 — Framework architecture integrity

Source: `docs/evidence/framework-08/audit/framework-boundaries.md`, read at `6bed49e`.

**The layering holds.** 90 workspace dependency edges, **no cycle** in the normal graph (the only
cycle is a test-only dependency of `scion-android` on `scion-ui`). Of 673 domain-vocabulary matches
classified by file and line, **no finance, travel or healthcare logic was found in framework
crates**. Compose, Scion Intelligence and RSI live only in `scion-cli`, so they respect the
boundaries.

So 08.1's defects are in the **applications**, not the framework. Recorded findings:

| Finding | Class |
|---|---|
| `.with_native_view` is documented in core (`crates/scion-core/src/runtime.rs:4133`) but only the iOS mounter runs the hooks (`crates/scion-ios/src/mounter.rs:1458`); the skipped Android call is **silent** | DEFECTIVE |
| The dependency map in `ARCHITECTURE.md` is wrong: its generator misses renamed dependencies, so `scion-finance`, `scion-travel` and `scion-ios-deploy` appear to depend on nothing (`crates/scion-cli/src/project_docs.rs:197`) | DEFECTIVE |
| `scion-ui` calls the iOS and Android adapters **directly** for deep links and embedded-screen registration instead of going through `scion-platform` | PARTIALLY-IMPLEMENTED |
| The `unsafe` isolation rule is stale: `scion-ai` contains `unsafe` the rule does not list; `scion-cli` is listed but has none. On iOS, 292 of 295 blocks carry a `SAFETY` comment | PARTIALLY-IMPLEMENTED |
| The prelude always exports the booking, checkout and ledger kits; mostly presentation, but one helper computes a discount **and misreads decimal commas** | PARTIALLY-IMPLEMENTED |
| The prelude leaks no raw `objc2`/`jni` types, but does export engine internals and eight capability traits with no device implementation | PARTIALLY-IMPLEMENTED |
| The `devtools` feature can compile the debug socket into a release build. The release audit is written to reject such a binary, but a plain `cargo build` skips that audit | DEFECTIVE |
| Whether real release binaries are free of debug code | UNVERIFIED — `crates/scion-cli/tests/hot_release_audit.rs` is `#[ignore]` by default and needs full release builds |

---

## 4. P8 — Agentic context: the measured baseline

Source: `docs/evidence/framework-08/audit/agentic-context.md`, read at `6bed49e`. **No inference was
run**, so this reports bytes, lines and file counts only. **No token saving is claimed.**

### 4.1 Action taken first: the frozen benchmarks were not isolated

The graded benchmark application depends on the framework **by path**: `scion new` emits
`scion = { package = "scion-framework", path = "<checkout>/crates/scion" }`, resolved from the
checkout the `scion` binary was built from (`crates/scion-cli/src/scaffold.rs:72-78`). A benchmark
run in the working tree therefore grades against the **live** framework, not the frozen one, and
**228 files have changed** under `crates/`, `examples/` and `templates/` since the freeze commit
`b051007`. The 14-task unseen benchmark has not been run yet, so the baseline is still salvageable.

**Mitigation applied:** a detached worktree is now pinned at the freeze commit —
`~/.scion-gate/wt/agentic-freeze` at `b051007`, verified to carry all 16 benchmark tasks. Future
benchmark runs execute there, not in the working tree.

The frozen files themselves are intact: the existing hash check covered 2,380 files and only the
guard log differs, which is expected. `benchmarks/agentic/` is part of the baseline and is
unchanged, but **no manifest covers it** — a gap worth closing.

### 4.2 What an agent must read today

Whole-file context required per task, measured with `wc`:

| Task | Files | Lines | Bytes |
|---|---:|---:|---:|
| (a) change a button's styling | 5 | 5,284 | 192,677 |
| (b) change a transition's timing | 2 | 2,398 | 94,520 |
| (c) add a business rule to the Travel Lab | 5 | 3,457 | 131,663 |
| (d) change an API call | 3 | 2,158 | 79,826 |
| (e) change a persistence query | 4 | 2,838 | 100,850 |
| (f) add a new Travel Lab screen | 8 | 3,901 | 143,745 |
| (g) **add a new widget kind, with tests** | **24** | **29,487** | **1,255,899** |
| (h) change the theme's colours | 2 | 1,296 | 48,939 |

Whole files run **2.6× to 13.9×** larger than the parts that actually matter; the audit records the
relevant line ranges, chosen by judgement.

Task (g) is the structural outlier: **29 files change in total** — 18 sources, 6 tests, 5
regenerated. On a host build only **two** of those sources fail to compile if forgotten; most of the
rest go wrong **silently**. That is the single strongest argument in this audit for enforceable
boundaries, and it is a framework problem, not an application one.

### 4.3 Agentic tooling: present and absent

| Capability | State |
|---|---|
| `scion docs --task` | EXISTS — but **never returns a file path** |
| Generated crate dependency graph | EXISTS (see the §3 defect) |
| API index | PARTIALLY-EXISTS — names only |
| MCP tools | 29 exposed; file discovery is substring search only |
| Feature-ownership map | ABSENT |
| Task-to-file retrieval | ABSENT |
| Impact analysis | ABSENT |
| Per-task modification scope | ABSENT |
| RSI | The repo never expands the acronym. In the reports it names a **human-gated learning loop**, not a component. |

### 4.4 A second latent defect

The screen transition's spring and its unmount delay are **separate constants**, so slowing only the
spring would cut the animation off. Source-only, not reproduced.
