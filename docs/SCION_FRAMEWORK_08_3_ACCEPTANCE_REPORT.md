# SCION-FRAMEWORK-08.3 — Native Experience, Performance and Developer Convenience Acceptance Report

Lead integration coordinator's record. **In progress.** Nothing in this document may be read as
acceptance of a workstream that has not produced the evidence named beside it.

## 1. Candidate commits

| | |
|---|---|
| Accepted baseline | **`228e86d`** — the commit the owner accepted as the integrated engineering baseline |
| Commit the green gate actually ran on | **`f1a9256`** — `228e86d` plus one documentation commit. The gate receipt records `tree f1a9256e3923`. The 08.2 report and the commit message of `3e44e0f` both first said `228e86d`; corrected there. |
| Working baseline | **`3e44e0f`** — `228e86d` plus three documentation-only commits that record the 08.2 gate result |
| Branch | `feat/scion-stability-04`, **unpushed**, no merge to `main` |
| Gate at baseline | `full-gate.sh` green: **46 steps, 0 non-zero**, 2,104 tests passed, `scion check --strict --require-tools` PASS, `scion verify` passed, `cargo audit` and `cargo deny` clean, tree clean |

FRAMEWORK-08.2 is **not** closed by this document. Its report,
`docs/SCION_FRAMEWORK_08_2_INTEGRATION_REPORT.md`, stands as written, including its open items.

### What is preserved from the baseline, and verified as preserved

The owner requires these be kept intact. Each is a gate step, so the final P9 round re-proves them
rather than trusting this table:

2,104 passing tests · the 46-step comprehensive gate · corrected persistence behaviour · motion
acceptance (`cargo test -p motion-acceptance --features acceptance`, 17 tests) · native integrations
· architecture improvements (SCION026/SCION027 layer enforcement over 32 crates) · the frozen agentic
benchmark worktree at `b051007`.

---

## 2. The device-evidence boundary — read this before any native claim

This is the single most important limitation in this milestone, it was established before any
workstream was launched, and it is not a matter of effort.

**This machine cannot produce iOS simulator or iOS physical-device evidence.**

- `device_list` reports **zero iOS devices** on the only host. None exists to boot.
- The owner's own standing machine constraint forbids creating one: *"8 GB RAM, small disk: never
  create or boot iOS Simulator devices."* Creating one to satisfy P1 would violate a constraint that
  outranks it.
- There is no physical iPhone attached, and no iOS 26 device of any kind.

P1 asks for Liquid Glass, native tab navigation, navigation bars, toolbars, sheets, interactive back
gestures, menus and pickers, scroll-edge behaviour, appearance changes, reduced transparency, reduced
motion and accessibility to be **verified on iOS 26 or newer with captured screenshots and
recordings**. On this machine that is **not obtainable**. What is obtainable, and what P1 will
therefore deliver, is the first of the brief's own three tiers:

| Tier (the brief's own distinction) | iOS status here |
|---|---|
| **Compilation acceptance** | Obtainable — including verification that each call is gated against the real SDK and that the runtime gating (`AnyClass::get(c"UIGlassEffect")`, `respondsToSelector`) is correct |
| **Simulator acceptance** | **Not obtainable** — no simulator exists and creating one is forbidden |
| **Physical-device acceptance** | **Not obtainable** — no device |

**Android is different and better.** One AVD of this project exists on host `local`, `scion_accept_api36`,
API 36 `arm64-v8a`, not booted. P2 can therefore produce **real
emulator evidence**, which will be labelled as emulator evidence and never as device evidence.

Two traps in reading that, both hit while establishing it:

- The device host reports `Failed to run avdmanager list avd`, which looks like "no AVDs exist". It
  is a **JDK fault**: `avdmanager` SIGBUSes under the default JVM (Zulu 26 `aarch64`) and works under
  **Temurin 21.0.13 x64**, which is what `~/.scion-gate/aenv.sh` sets. With the right `JAVA_HOME`
  the AVD lists normally. Anyone who trusts the host status will wrongly conclude Android cannot
  be verified either.
- That crash writes an `hs_err_pid*.log` **into the current working directory**. Run from the repo
  root it dirties the tree and fails the gate's own final clean-tree assertion. It is not in
  `.gitignore`, and adding it there would only hide a crash that should be fixed by setting
  `JAVA_HOME`.

The Device panel also listed an open `emulator-5554`; `adb devices` reports nothing attached, so that
entry is stale panel state and not a running emulator.

Consequences recorded here so no later section can blur them:

- No FPS, frame-duration, input-latency or thermal figure in this report is physical-device evidence.
  P7 of the previous milestone required physical-device evidence before claiming sustained 60, 90 or
  120 FPS; that requirement is **still unmet and cannot be met here**.
- **Production readiness remains NO-GO**, for the same two reasons as 08.2 and independently of
  anything in this milestone: no physical-device acceptance, and no distribution acceptance.

---

## 3. Workstreams — ownership and launch order

Twelve workstreams. Launched in **waves, not at once**: on 8 GB of RAM with a build guard that
refuses below 15 GiB free and then SIGTERMs the build, four concurrent builders is the ceiling.
The previous milestone lost multiple full-suite runs to exactly this, surfacing as `exit 143` and
reading as test failures. Serializing is an owner instruction, not caution.

Each workstream has exclusive file ownership and sends patches rather
than editing another owner's files.

### Wave 1 — launched

| Id | Workstream | Owns |
|---|---|---|
| **P0-GATE** | P0: content-based artifact provenance replacing SCION016's mtime check; exit-code masking across all gate scripts; storage exhaustion as a distinct actionable result | `check.rs` (SCION016 path), `release_audit.rs`, `~/.scion-gate/*.sh` |
| **P0-FLAKE** | P0: the two unexplained load-dependent test failures; the prune-lock hypothesis | `cache.rs`, `build_lock.rs`, `scripts/run-tests.py` |
| **B3** | P3: performance — the workstream 08.2 specified and never launched | `benchmarks/motion/`, `benchmarks/compare/`, DevTools bench surface |
| **D1** | P4: typed component contract — the workstream 08.2 specified and never launched | new contract module, `mutation.rs`, `WidgetKind` |

### Wave 2 — launched as wave-1 workstreams finished

| Id | Workstream | Owns | State |
|---|---|---|---|
| **P5** | P5: clean-architecture closure; planted prohibited dependencies; generated-app duplication | `check/layers.rs` rules, generated app templates, both labs' crate split | finished — §4.8 |
| **P6** | P6: agentic efficiency and RSI — the documented surface that is inert, and a check that fails when a new one appears | `docs/evidence/framework-08/`, the dead-API detector | running |

### Wave 3 — still queued, and why

| Workstream | Blocked on |
|---|---|
| P1 iOS native verification | §2. No simulator may be created on this machine and no device is attached, so this cannot start — not a scheduling choice. |
| P2 Android runtime verification | The emulator. B3 is timing on it; running a mounter acceptance pass against a device under measurement would corrupt both results. Launches when B3 releases it. |
| P7 Finance and Travel visual acceptance | Partly §2 for the phone screenshots; the web-host portion can start once a build slot is free. |
| P8 complex-application development acceptance | Wants a settled API surface — it is the consumer of P5's and P6's output. |
| P9 repeated cold and warm gate rounds | A frozen candidate. Cannot begin while P0-GATE still holds uncommitted gate code. |

Four workstreams is the concurrency ceiling here, not twelve: ~21 GiB free against an enforced 10 GiB
reserve, 8 GB of RAM, and every workstream's work is a Rust build. The directive's "approximately 12
specialized workstreams" is satisfied over the milestone, in waves, not simultaneously.

---

## 4. Results

*In progress. Each workstream's entry records what was measured, what was skipped, and what could
not be verified — not what compiled.*

### 4.1 P0 — the gate's frame-budget check measures the wrong clock

Found by **P0-FLAKE** while investigating the first of the two unexplained load-dependent failures,
and it is a larger finding than the failure it came from.

`run_frame_budget` (`crates/scion-cli/src/verify.rs:757`) wraps `Instant::now()` around a loop that
does `set_transform` over every node, `flush_mutations`, and a layout compute every tenth frame,
against a `MockTextMeasurer`. There is no I/O, no sleep and no display in it. So the wall clock there
measures Scion's compute **plus whatever the scheduler did to the thread**. Measured over 100 runs at
each load level:

| Busy processes added | `Instant` fails | Same loop on thread CPU time |
|---|---|---|
| 0 | 0 | 0 |
| 8 | 3 | 0 |
| 16 | 13 | 0 |
| 32 | 18 | 0 |

Worst CPU-time P99: **0.225 ms against a 2 ms budget** — nearly an order of magnitude of headroom,
failing purely on contention.

**This is a false positive in the gate**, and it reaches further than one test: the same check runs
inside `scion verify`, so the gate's verify step carries it. The green 46-step round recorded at
`f1a9256` in §1 **could have failed on a busier machine for reasons unrelated to the code**. The
round is still valid — it passed, and a false positive cannot manufacture a pass — but its *repeatability*
was never as solid as a single green round suggests.

**A related doubt, raised and then disproved.** P5 found that `check_layers` returns `Skipped` when it
cannot read the workspace while `check_project` does not treat that skip as degrading, so
`scion check --strict` **can** report `PASS` with SCION026/027 never having run (§4.5). That put the
baseline receipt itself in question. It is not affected: the green round's receipt reads
`layers pass — the dependencies of 32 crates with a layer (SCION026, SCION027)`, with a crate count,
and every other sub-check reads `pass` rather than `skipped`. The layer rules did run on that tree.
Recorded because the doubt was reasonable and the answer should be on the record either way. This is the strongest evidence so far for the
owner's instruction that intermittent success is not verification.

**Ruling: there are two legitimate metrics and they belong to different jobs.** Recorded here because
the predictable failure is someone later noticing they disagree and reconciling them into one.

| | Metric | Why |
|---|---|---|
| `run_frame_budget`, and any **cost** check | thread CPU time | It asks what Scion's own frame work costs. Contention is not the framework's cost. |
| Any **device or emulator frame-timing** harness (B3) | wall clock | A dropped frame *is* a wall-clock event. A frame costing 3 ms of CPU but 20 ms of wall time is one the user watched drop; CPU time hides exactly what the harness exists to catch. |

Both sides must carry a comment naming the other, and each reports the other clock **without
asserting on it** — so the discarded signal stays visible. A wall-clock P99 far above the CPU-time
P99 is contention or thermal throttling rather than framework cost, which on a loaded 8 GB machine is
the difference between a defensible number and an unusable one.

Scope granted to P0-FLAKE for the fix: `run_frame_budget` and the `PerfReport` docs only, plus the
`time` feature on `rustix` — already a dependency at 1.1 with
`default-features = false, features = ["std", "process", "event"]`, so this adds **no package** to
the tree and leaves the dependency audit and `deny.toml` untouched.

### 4.2 P0 — both load-dependent failures reproduced, explained and fixed · CLOSED

**P0-FLAKE closed both.** Neither was the prune lock D2 suspected, and each fix carries a test that
fails without it. Commits `5a0fd36`, `c52cb84`, `0f807ae`; verified at `0f807ae` in a clean worktree
under 8 extra busy processes with `cargo test -p scion-cli` at **629/629** and clippy clean.

**One root cause, in two places.** A `flock` belongs to the **open file**, and both sites released it
only by *closing* the file. A child that another thread is just starting shares that open file until
its `exec`, so the lock outlived its holder by up to ~20 ms — and the next caller was told a build was
running when none was.

| Failure | What it did | Before | After |
|---|---|---|---|
| `a_dry_run_foresees_what_is_left_when_units_share_files` | second prune skipped its own just-released directory as "in use" and evicted 0 units instead of 2 | 13 of 40 loaded runs failed | 0 of 40 |
| new probe test | prunes wrongly finding the directory busy | 39–84 of 500 | 0 in 3×500 |
| `scion_verify_screen_flag_boots_into_deep_linked_route` | frame budget judged on wall clock (§4.1) | 87 of 600 loaded runs | 0 of 600 |

`an_edit_leaves_only_the_newest_version_and_what_was_built_on_it`, D2's other sighting, has the same
cause and is fixed with it. The pruning error was always **on the safe side**: a prune could skip what
it was allowed to delete, never delete what it should have kept.

**Two corrections P0-FLAKE made to my brief, both accepted.** I had it from the 08.2 summary that each
failure was seen *once*; transcripts show the verify test failing on 9, 10, 23, 24 and 28 December,
and at least one of those (28 December 01:25) was a genuinely different defect — an OTA fuel budget
overrun — wearing the same uninformative message. And D2 saw both under a plain `cargo test`, not
under the gate's invocation as I had assumed. Both corrections matter: the first means the old
assertion message was hiding *distinct* causes behind one string, which is why both whole-report
verify tests now name the failing part.

**Honest limits, stated by the workstream:** D2's original sighting named no cause, so it cannot be proved
to have been the frame budget — only that it fits. And Windows has no thread-CPU clock in `std`, so
the budget there still uses the wall clock and keeps the false-positive behaviour.

**Diagnosis for a recurrence is now kept, not lost.** `run-tests.py` appends every failed test to
`target/test-failures.jsonl` with its message, commit, machine load and free space, and later passing
runs do not erase it — so the next intermittent failure arrives with its conditions attached instead
of vanishing on re-run.

### 4.3 The same lock trap, in the two remaining places · CLOSED

P0-FLAKE routed two more sites that released a lock by closing its file. Both now hold
`build_lock::FileLock`, which unlocks *before* closing and so releases the open file the child shares
(`d9418ed`). They differed in cost:

- `HarnessSlot` (`verify.rs`) only wasted a directory — a stale lock sent the next run to a fresh
  slot, which is the thing slots exist to avoid but harms nothing.
- **`proposal::claim` refused to run.** It reports `another evaluation is running` when the lock is
  held, so a stale copy of the previous evaluation's own lock made it say exactly that when nothing
  was running.

**The `HarnessSlot` test was masking it.** It asserted the slot came free by retrying for up to five
seconds, with a comment naming the race it was working around — so it passed whether or not the lock
was released properly. That is §4.5 of the 08.2 report in miniature: a test that appears to verify.
It now holds a copy of the open file *as a starting child does* and asserts the slot is free the
moment its holder is dropped. Confirmed by reverting to close-based unlocking: it fails, taking slot
`2` where `0` had just been freed. Runs in 0.02 s instead of up to five seconds.

### 4.5 P0 — a check that reports `PASS` without running · CLOSED at `400517d`

Found by **P5** from the source while scoping its own work, and it is the most serious finding of the
wave.

`check_layers` returns **`Skipped`** when `crate_graph` cannot read the workspace — one confirmed
trigger is a `members` glob other than `dir/*` — and **`check_project` does not count that skip as
degraded**. So `scion check --strict` can report `PASS` while **SCION026 and SCION027 never ran**.

Those are the newest rules, added by the previous milestone specifically to enforce architecture
layering across 32 crates. A layering gate that silently does not run is worse than having none,
because the receipt asserts that it passed. It is the same shape as the three already on record —
Android JVM tests reporting `ok` without running, `scion verify --root` auditing the wrong app,
SCION011 passing the one thing that made an empty list look intentional — and this time it is in the
enforcement machinery itself.

**The reproduction uses a workspace Cargo accepts** — this is not a contrived manifest:

1. `scion new demo --architecture fullstack`
2. `members = ["crates/[a-c]*", "crates/d*", "crates/infra-*", "crates/features/*"]`
3. `reqwest = "0.12"` under `[dependencies]` in `crates/domain/Cargo.toml`; `cargo metadata` shows the
   edge — a domain crate depending directly on an HTTP client, which is the first thing the layer
   rules exist to forbid
4. `scion check demo --static-only --strict --require-tools` → **`PASS`, exit 0**, with
   `layers skipped — the crates could not be read`

Root cause: **`expand_member` in `project_docs.rs` only understands `dir/*`.**

**Five sub-checks swallowed a skip, and three were worse than `layers`** — they recorded `Pass`, not
even `Skipped` (read from `check.rs` at `d9418ed`):

| Check | What it did |
|---|---|
| `layers` | unreadable workspace → `Skipped`, not degraded |
| `sdk_consistency` | a `scion.toml` that fails to load → returned early, recorded **`Pass`**; same with no `[sdk]` modules |
| `docs_sync` | a project with no generated docs → recorded **`Pass`**, with the text "match the code" |
| `release_binary_audit` | no binary built, or `StrictReadOnly` → `Skipped`, not degraded; only a *stale* binary degraded |
| `static_rules` | zero Rust files scanned → **`Pass`** |

`docs_sync` is the worst: printing *"ARCHITECTURE.md and llms.txt match the code"* when no generated
docs exist is not a skip that reads as a pass — it is a receipt line asserting something false.
`static_rules` reporting `Pass` over zero files is the same.

**A sixth case, and the subtlest.** `crate_graph` **silently drops** a member whose package name it
cannot parse and a path dependency it cannot resolve. So `layers` can report `pass` having checked
**fewer crates than Cargo sees**, with nothing in the receipt to say so. A crate count in a receipt is
therefore not evidence of coverage — it is evidence of how many survived parsing.

**Why the baseline receipt is nonetheless genuine, and why that is luck.** This workspace declares
**32 explicit members with no globs**, and the green round's receipt reads `layers pass — the
dependencies of 32 crates with a layer`. The counts match exactly, nothing was dropped, and the glob
path never fired here. So §1's baseline stands — but it stands by **manifest style**, not because the
check is sound.

**The real victim is a generated user application.** `scion new --architecture fullstack` scaffolds a
workspace; the moment a user edits `members` to use a glob, their layer gate stops running and their
receipt still says `PASS`. That is worse than failing in this repo, because it is silent in *their*
project, where nobody is reading `check.rs`.

Routed to P0-GATE, which owns `check.rs` and is already drawing the `skipped` versus `degraded` line
for the release-binary audit — the same decision, in the same function family, so it is made once. P5
did not touch the file; ownership held, and `project_docs.rs` has now been granted to P0-GATE to take
P5's tested patch. Four things asked of P0-GATE beyond the fix:

1. **Land both halves together.** Turning the skip into `DEGRADED` *alone* would make that legitimate
   workspace degraded **permanently** — trading a check that silently passes for one that can never
   pass, which is the same defect wearing the opposite sign.
2. **Audit every sub-check**, and rule on each — which skips are legitimately benign (a missing
   Android SDK on a machine that never builds Android) and which must degrade or fail. The complete
   list closes the class; one instance does not.
3. **Report covered crates against the number Cargo reports**, so a shortfall is visible rather than
   inferred.
4. **Make `--require-tools` mean what a reader assumes**, and guard the receipt with a self-test, so
   an unrun check cannot read as a passed one.

The single property wanted from all of it: **the receipt must not be able to assert something that
did not happen.**

**And the first attempt at the fix reproduced the defect with its sign reversed.** P5 reports that
P0-GATE's working version fails
`c4_layer_rules::a_domain_crate_that_builds_against_the_outside_is_found_however_it_is_written`: an
unresolvable path dependency now returns `Err` for the **whole graph**, so the check reports `NOT RUN`
instead of SCION026 — and a domain crate depending on the framework through a stale path gets **no
finding at all**. Meanwhile `scion check` without `--require-tools` still exits 0 on `DEGRADED`. So
the receipt stops lying and the diagnostics stop arriving, which is a worse trade than the bug.

The endorsed approach is P5's: **record the edge** — it needs only the package name, which is
available even when the path does not resolve — **carry on with the rest of the graph, and mark the
check incomplete as well.** Those are not alternatives. A check can report every violation it did
find *and* declare its coverage partial; collapsing the two into one boolean is what produced the
original defect, and the fix must not reproduce the shape while repairing the instance.

A related one, same class, in the machinery meant to catch this class:
`intelligence_tests::every_committed_entry_is_valid` is red at HEAD because
`0011-release-evidence-names-its-binary.json` names the test
`check::tests::a_stale_release_binary_degrades_the_strict_gate`, which did not exist at HEAD **at that
moment**. Correction (A16, from the git history): the test was *not* "never written" — it existed from
23 December; `03b8c9e` removed it while rewriting SCION016, and `400517d` restored it 73 minutes later.
So the red window was a removal, not a phantom citation. It cleared with `400517d`, and the entry now
resolves against a test that ran (`1 passed`).

### 4.7 P4 — D1, the typed component contract · LANDED, patches routed and verified

**The single most direct measurement this milestone produced.** D1 added a real `Stepper` the old
way and recorded what happened:

> A stepper that was **0×0**, had **no accessibility role**, was an **empty view on every host**, and
> **could not be decoded by an over-the-air host**, passed **1,509 of 1,509 tests**, `scion check
> --strict`, and `scion sdk verify`.

That is the defect class stated as a number. Every gate this repository owns said yes to a widget that
did nothing anywhere. **The same widget now does not compile**; given an honest row, 11 tests fail and
each names the place that was forgotten.

Contract at `crates/scion-core/src/component.rs` (`b43e0f6`), with `a94240b` and `3721536`. Each kind
is one plain Rust row — views, size, role, bound value, properties, events, permitted `scion:`
requests, and which hosts honour each — with a `macro_rules!` building the exhaustive match. All 17
rows are filled, because a partial table cannot be exhaustive.

**Measured, against the brief's figures — three of which were wrong.** D1 counted rather than
trusting them, and corrected the record:

| | Brief said | Measured before | After patches |
|---|---|---|---|
| Hand-edited sources | 18 | **20** | **9** |
| Test files | 6 | 6 (1 forced, 5 by convention) | 2, one line each |
| Whole-file context | 1.25 MB | **1.34 MB** | 0.63 MB |
| Context near the edits | not measured | 74 KB | **37 KB** |
| Compile errors that guide you | 2 | 4 | 5 |
| `WidgetKind` count | 23 | **17** | 17 |

To be fair to the repository's own documentation: the wrong figures were **mine**, in the brief I
wrote. `AGENTS.md` lists exactly the right 17 kinds — eight named, then "Nine more" — and enumerating
`pub enum WidgetKind` in `crates/scion-core/src/mutation.rs` confirms 17. Nothing in the repo needs
correcting on this point, and a later reader should not go looking for a 23 to fix.

**Nine files is the floor, with a reason**: three in core (variant, row, builder) and two per host
(mount and behaviour). Lower would only merge files, not remove anything an author needs to know. The
brief's research target was 3–6; D1 reports 9 and says why, which is what was asked of it rather than
hitting the number. **No time figure is claimed** — it had already read the code and reused the host
work the second time, so it declined to report a number it could not defend.

**Thirty omissions were broken on purpose and none stayed silent.** Caught at compile time: a missing
row or field, wrong order, a one-way binding on a two-way value, an input control with no role, a host
gap with no note, a zero size, a new `MutationOp` not assigned to a component. Caught by test: wire
numbers, ABI fingerprint, layout size, role, two-way binding, Java constants and `case`s, browser
elements, per-host events and properties, the docs table.

**Still only documented** — the honest third tier, which is the one that bites:
- the phone mounters are read **as text**, so nothing proves a control *behaves* on a device;
- four per-kind host gaps are pinned to a line of host code, but other per-kind claims are only
  checked as "some kind on this host";
- the iOS list of controls that announce their own state (`control.rs:376`) is unchecked.

**Defects it found along the way:** **159** combinations of property setter and widget kind that
compile and do nothing; `.on_submit` on `RichTextInput` never fires on iOS though the guard allows it
(correctly — browsers do deliver it); iOS ignores `.placeholder_color` on a single-line field and
`.return_key_type` on a multi-line one; `cx.progress_bar` and `cx.shimmer` absent from the reference
table.

**All six patches applied and independently verified**, not taken on trust — `49e2193`, `53bea01`,
`c01b3da`, `a00bf40`, `402e2f7`, `6a3d876`:

| Verified | Result |
|---|---|
| Core crate tests | 218 + 12 + 19 + … all pass, 0 fail |
| `release_tests`, `scion-ota` | 31 / 7 / 32 / 3 / 6 pass, 0 fail — these pin the **ABI fingerprint**, the highest-risk claim, since a moved wire breaks both hosts at once |
| Cross-target compile | `aarch64-apple-ios-sim` and `wasm32-unknown-unknown`, **0 errors** |
| Authorship | all six H4D3ZS, no attribution trailers |
| P0-GATE's concurrent uncommitted work | untouched |

**Two stale documentation claims D1 flagged that no patch covered, fixed here** (`dd5a424`): both
`docs.rs:684` and the `scion-ui-craft` motion reference still said no host sends the older `.on_pan`.
It does — for the system back gesture, and for where a drag ends on a node that already has
`.on_pan_motion`. Patch 5 had already corrected `docs.rs:622`, leaving it contradicting `:684` inside
the same generated document.

**Open, carried forward:** patch 1 can panic in debug builds of apps that make these dead calls —
nothing in-tree trips it, but a user's app might, and that is the intended behaviour rather than a
defect. D1 did not measure how much the rows add to a release binary.

### 4.5a Android credential durability · CLOSED

**P5**, commit `b0bd820`. `ScionSecureStorage.set` moved from `apply()` to `commit()` and now returns
an error string when the write fails — previously `set` reported success even if the disk write failed
later, in the one place where the silent value is a credential. `delete` also commits, so a deleted
credential can no longer come back after a crash.

**Known limitation, recorded rather than fixed:** `delete` returns `void`, so a *failed* delete still
cannot be reported without widening the JNI signature, which was out of scope. The write path reports;
the delete path does not.

The rebuild is provenance-clean in a way worth copying. P5 **rebuilt from the unedited sources first
and recovered the previous dex hash `6baecf22…`**, then applied its edit and rebuilt. So the build is
reproducible and the only difference in `09d359fe…` is the one change. `scion sdk verify` passes and
`scion.lock` was committed with both binaries. No device was used; a host JVM test fails on the old
Java and passes on the new.

| Artefact | New hash |
|---|---|
| `android_dex_sha256` | `09d359fe362ce47cdc4fb81ca918799d8e570e54fdaf30b8e0338ed7177f8f6b` |
| `android_aar_sha256` | `82a5b4359c795af2c2ec5d661f1920f37a14b5cdca6029f9c4f7272d18f7446f` |
| `android_sources_sha256` | `f8bb28b64538051f21e79bb75f111d677c28cf57d730a7e12c4e79afcfe26596` |

### 4.6 Coordination incidents

- **A measurement window is contaminated.** P0-FLAKE's deliberate load runs — spawning busy processes
  to reproduce contention — ran for roughly 30 minutes, and one kept going after the workstream believed it
  had stopped. **Timings taken between about 05:25 and 06:10 are not trustworthy** and B3 has been told
  to re-take anything in that window. This is the hazard of reproducing a contention bug while a
  performance workstream measures on the same machine; serialising the two would have avoided it, and
  the wall-clock-versus-CPU-time pair B3 now records is what would have made it visible from the data.
- **B3's `9ce74c5` changed `scion-core`'s public API without regenerating the docs**, so SCION013
  (`committed_docs_match_this_repository`) was already failing on HEAD before P0-FLAKE touched
  anything. `c52cb84` regenerated them. The trap is that the check fires on a *later*, unrelated
  commit, so whoever next runs the gate inherits the failure and looks in the wrong place — the same
  shape as everything else this milestone keeps finding. All workstreams have been told to run
  `scion docs --write` in the same commit as any public-API change.
- **An emulator lock held by this thread blocked B3** for part of a wave. It was stale panel state
  from an earlier milestone with nothing running behind it. B3 correctly refused to close or work
  around another session's handle and asked instead; released with `shutdown` false so the emulator
  stayed booted.
- **The coordinator cleared the Android runner rebuild on an incomplete search.** Asked whether P5
  could rebuild `classes.dex` and the `.aar`, I searched the repo and `~/.scion/cache`, found no APK
  built that day, and said so as established fact. B3 had built **four**, to `/tmp/scion-perf.apk` —
  outside both paths, and an obvious place I did not look. The decision was still right: all four used
  the old runner (dex `6baecf22…`), B3 stopped the session, deleted the APK, and no Android figure
  reached a report or a commit. But it was right for a reason I had not established. **A negative
  result from an incomplete search is not a negative result** — which is this milestone's own finding,
  turned on its coordination rather than its code.

  B3's response closed it better than the instruction asked. Rather than take the three hashes from me
  and remember to label runs, it made the harness enforce provenance: an Android report carries the
  three `scion.lock` hashes, the dex hash is **read from the APK that actually ran**, and `perf.py`
  refuses to start when it differs from the lock. That is the same move as the two `debug_assert!`
  guards — convert a thing someone must remember into a thing that cannot be got wrong.

- **The coordinator's docs commit broke the build for two commits.** `git add <my-path>` followed by a
  bare `git commit` commits the **whole index**, not only what was just added. `7d3e075`, a
  documentation commit, therefore carried away renames P5 had staged with `git mv` — taking the
  *deletion* side of a file move without the rest. **`scion-finance` and `scion-travel` do not build
  between `7d3e075` and `a94240b`**, repaired by `5f9fbc8`. Any gate round or bisect landing in that
  window fails for that reason and no other; HEAD compiles.

  Found and reported by P5. All four workstreams have been told to commit with a pathspec —
  `git commit -- <paths>`, which ignores the index outside the named paths — and to leave nothing
  staged between commits. The hazard runs both ways on a shared checkout: a bare commit can equally
  carry away another workstream's staged work mid-edit.

- **B3 found the unrun-reads-as-passed defect inside its own harness**, after it was raised as a
  general warning. A counter missing from any single run silently dropped out of the summary, and a
  missing CPU or start-up counter **read as zero** — a missing number presenting as a good one. Both
  now report as `UNMEASURED` with the count of runs that carried them, and a requested case must end
  up either measured or explicitly refused with a reason or `verify` fails. This is the clearest
  instance yet that the class is not specific to the framework: it appears wherever absence and
  success share a representation.

---

### 4.8 P5 — clean-architecture closure · LANDED, one bypass still open

Commits `b0bd820`, `5f9fbc8`, `bc8ebf7`, `7388c96`, all ancestors of HEAD.

**The directive said "plant prohibited dependencies and confirm the architecture gate rejects them."
Doing it found that the existing plants were not the test they appeared to be.** C4's tests did plant
violations, but into *bare manifests* and for only **8 of the 18 forbidden pairs**. A bare manifest
is not what a user ships. `p5_layer_rejections.rs` now plants each forbidden edge into a generated
app, where Cargo must also resolve it, and asserts on the diagnostic text.

SCION027 now rejects all 18 forbidden layer pairs, each with a message naming both layers and listing
what the source layer may use; the 18 **allowed** pairs produce no finding — both halves matter,
since a gate that rejects everything is as useless as one that rejects nothing. SCION026 rejects
`scion`/`scion-ui`/`scion-net`/`scion-platform` in a domain crate as framework, `objc2`/`objc2-ui-kit`/
`jni`/`ndk` as platform bindings, `reqwest`/`ureq`/`hyper-util` as HTTP, and `rusqlite`/`sqlx`/`diesel`/
`redb` as databases, each with the reason.

**Four ways past the gate, found by trying:**

| Bypass | State |
|---|---|
| Unreadable workspace globs — `reqwest` in a domain crate returned `PASS` under `--strict --require-tools` | Fixed in P0-GATE's working copy; **must land with the degrade change**, not after it |
| A renamed domain crate lost its layer and could depend on anything | Fixed — generated crates now declare their layer |
| A forbidden crate reached **through an intermediate path crate** — a wrapper around `rusqlite` passes at HEAD | **Open.** Patch written (`p5-layers-lockfile.patch`), routed to P0-GATE |
| **Unlisted names** — 41 further HTTP, database and UI crates pass, including `ehttp`, `gluesql`, `egui` | **Open.** Same patch, reads `Cargo.lock` and extends the lists |

The patch carries a risk P5 names rather than hides: a crate such as `rust_decimal`, with a database
feature enabled elsewhere in the workspace, could be flagged. P0-GATE is to confirm the
whole-workspace case before committing it.

**The same defect class, twice more.** The passing gate said nothing at all about the two labs'
layers, because each lab's `domain/` was a *folder* — no crate, therefore no dependency edge,
therefore nothing to check, reported as clean. `finance-domain` and `travel-domain` are now crates
depending only on `serde`; the gate covers 34 crates and rejected all five edges planted in the labs.
And `scion new --architecture starter --architecture enterprise` built a starter app and **exited 0**:
a repeated value option silently took the first. Every command in the options table now refuses one.
Unknown, wrong-case, empty, missing, `=value`, `--arch` and extra arguments already exited 1 and left
no files behind.

**On "do not duplicate identical infrastructure across every generated application" versus "avoid
unnecessary enterprise boilerplate for small applications":** P5 resolved this by putting persistence
in `scion::storage::SaveFile` — not a new crate, not a template. An app that needs one setting calls
`kv()` and never sees the machinery. UI state moved to `state.rs` only in `enterprise` and
`fullstack`; `starter` and `standard` keep it in the screen deliberately.

Durability: the save file is flushed before the rename, order traced by hand, ~5 ms per save on the
main thread on this machine — a power cut can still lose the newest save but can no longer truncate
the file. A damaged save used to stick permanently, and "start over" claimed nothing was recoverable
while leaving `.corrupt` copies behind, possibly holding an old cleartext passcode; the copies are now
capped at three and deleted once new data is saved. The passcode itself stays in `SecureStorage`, and
Finance's screens no longer open the passcode store at all.

**Not verified, in P5's own words:** the Android storage fix is tested on a desktop JVM with a
stand-in Keystore, not a phone; both labs were compile-checked only for iOS, Android and wasm; fsync
cost on a phone is unknown; `motion-acceptance` was not run; `scion verify` was confirmed for Finance
but not checked for Travel. `scion check --strict --static-only` passed at `7388c96`.

**Carried forward:** Android `delete` still cannot report a failed write — its JNI signature returns
void. Icon names and Finance's category colours still sit in the domain crates. Each lab's UI, store
and storage remain one crate, so the gate cannot separate those three inside a lab.

---

### 4.9 P3 — the recorder was causing the jank it recorded · FIXED, withdrawals partly outstanding

Found by B3 at `c09b04b` while checking an odd result, not by looking for it.

**The mechanism.** Every time a frame was dropped, the DevTools recorder wrote up to 400 mutation ops
out as debug text **on the UI thread**, including every byte of every image in them, and kept 64 such
frames.

| Figure | Build | Basis |
|---|---|---|
| UI-thread CPU 509 → 157 ms/s (~70%), P95 165 → 25 ms, app memory 134 → 45 MB | **release** + `devtools`, emulator | `image_grid`; 5-run median before, **one** run after |
| 105 ms and 3.2 MB of text per dropped frame | debug, host | unit test, 8 images of 80 kB |

So the release cost **is** measured for the image case, if weakly on the "after" side (the session
running now supplies five). What remains unmeasured is the release cost **without** images — which is
exactly the case the withdrawn `theme_rebuild` cell needs.

**That bound was then measured** (`1c941f6`). On an M1, in release, without in-memory images, over
three rounds: `theme_rebuild` 0.15 ms P95 per dropped frame (worst 0.18), navigation 0.18 ms (worst
0.21), list/scroll under 0.01 ms (worst 0.04). A 60 Hz frame counts as late 2.5 ms past its budget, so
**one write used under a tenth of that margin**, and with the fix the worst case is 0.006 ms. The
claim this supports, in B3's own words and deliberately no wider:

> On an M1, in release and without in-memory images, recording a dropped frame cost at most 0.21 ms,
> under a tenth of the margin that makes a 60 Hz frame late.

**It says nothing measured about a phone.** There is no feedback loop without images, so the
hypothesis in the paragraph above is answered and closed for that case. The emulator A/B was
deliberately skipped and the reason is recorded in `benchmarks/perf/RESULTS.md`: a 0.2 ms difference
cannot be seen on an emulator whose runs of the same workload differ by tens of milliseconds. **With**
in-memory images the effect stays a real finding at 509 → 131 ms/s of UI-thread CPU, five runs each
side.

**Why this one is structurally interesting, and not just an expensive bug.** The cost fires *only on
the frames that were already late*. An instrument whose overhead is conditioned on the thing it
measures does not add noise — it inflates precisely the tail that every reader of a performance
report looks at, and it is invisible in the median. It is the milestone's defect class in a third
costume: not absence reading as success, but the observer and the observed sharing a thread. B3 had
already found the plain form of the class inside its own harness (a missing counter reading as zero,
a dropped counter vanishing from the summary). Three unrelated subsystems carrying the same shape is
the strongest argument so far that this is structural rather than a run of unlucky bugs.

**It was compiled into every run that reads telemetry, by construction.** `benchmarks/perf/app/Cargo.toml:16`
states it outright — "`devtools` is the frame telemetry every number here is read from, so it is not
optional" — and all three cross-framework scripts build **release + `devtools`**
(`run_simulator.sh:28`, `run_device.sh:99`, `run_android_device.sh:97`). So the recorder was present in
every comparison run, in a build where Flutter and React Native carry no equivalent. You cannot read
the telemetry without enabling the thing that distorts it.

**Scope — and the two-part criterion, because the one-part version is wrong.** A figure is affected
only if **the recorder was compiled into that binary AND the run dropped frames**. Dropped frames
alone are not enough. `crates/scion-core/src/devtools/mod.rs:21` gates the recorder on
`any(debug_assertions, feature = "devtools")`, and `crates/scion-core/Cargo.toml:17,20` keeps
`devtools` and `motion-acceptance` as separate empty features with no link between them.

- **Affected:** `benchmarks/compare/README.md`'s Simulator `theme_rebuild`, which dropped 4 frames in
  a release + `devtools` build. B3 withdrew it and has since **reinstated it with the measured bound
  beside it**. Rows in that table recording **0 dropped frames never executed the code and stand**,
  which saves the whole device table instead of voiding it. **This is the only published figure that
  was ever withdrawn** — in particular the iPhone XR `16/32/23` was not. It appears in no table; its
  single mention is prose at `benchmarks/compare/README.md:132`, already discounted because until
  2026-12-11 the Flutter and React Native twins only swapped three colours, so those runs compared
  unequal work — a reason that holds whatever the recorder cost. The published XR result is the later
  0/0/0, which dropped nothing and so never ran the recorder at all. I had described that cell as
  withdrawn in my own notes; B3 corrected it.
- **Not affected:** `docs/MOTION_PARITY.md:146` (388 dropped), `docs/STABILITY_03_REPORT.md:111,119`
  (373 of 559; 333 of 416) and `docs/STABILITY_03_1_REPORT.md:180` (397; 410). **I listed these as
  outstanding withdrawals and was wrong.** All four are scenario 18 of the `motion-acceptance` app,
  built `--release --features acceptance`; that feature enables `scion-core/motion-acceptance` and
  **not** `devtools`, so in a release build (`debug_assertions` off) the recorder module was not in the
  binary at all. The app samples frames with its own probe in `examples/motion-acceptance/src/run.rs`,
  and the drops come from the emulator's software renderer, which those reports already say. B3
  checked the manifests at `0f87e72`, `3b1a56b`, `e8eafc7` and `109da4b` plus today's resolved Android
  feature graph for `scion-core` (`default`, `motion-acceptance`, `serde`); the stated limit of that
  check is that it covers manifests, recorded build commands and the `build: release` field, **not the
  original binaries**. Independently confirmed here against
  `examples/motion-acceptance/Cargo.toml:20` and the two cfg sites above.

A 150-run session that completed and verified cleanly at 07:39 on the new runner was discarded rather
than published with a caveat.

---

### 4.10 P0 — artifact provenance, exit codes and the receipt · CLOSED

`03b8c9e` (provenance), `400517d` (receipt honesty, glob reading and evidence entry 0011, landed
together), `cfd7e45` (SCION026 behind outside packages). 669 of 669 CLI tests pass on the final code.
**No complete `full-gate.sh` round was run** — that is P9's, and it is the reason P9 exists.

**Content-based provenance replaces the mtime test.** A binary counts as evidence only if *both* hold:
its bytes are a build unit Cargo keeps and that file is untouched since Cargo recorded it; **and**
Cargo, invoked with a compiler that refuses to work, needs to compile nothing and names the same
bytes. The rejected alternatives are recorded because each is the obvious one: Cargo's fingerprint
files carry no readable content digest; a stamp or git-HEAD record needs a hook plain `cargo build`
does not have, and docs-only commits would invalidate it; and asking Cargo alone is insufficient
because `cp` over the binary writes *through the hard link into the cache*, after which Cargo calls
the wrong bytes fresh.

| Acceptance case | Result |
|---|---|
| Cold build | `PASS`, exit 0 |
| Warm: faults applied and reverted, binaries deleted, same SHA, old mtime | `PASS`, exit 0 |
| Source changed, nothing built | refused, exit 1 — "Cargo would compile `scion_ui` first" |
| Another binary swapped in as a new file | `DEGRADED`, exit 1 — "the current source builds another binary" |
| Another binary copied in place | `DEGRADED`, exit 1 — "Cargo's own copy was written to" |
| After following the printed remedy | `PASS`, exit 0 |

All 8 mutants of the check were caught and its tests pass on upstream Cargo as well as the fork. A
release with the DevTools server in it still fails outright, so the release-binary security check
survived the rewrite. Note the honest caveat: the stale case *also* failed on out-of-date generated
docs, so its exit 1 is not attributable to SCION016 alone.

**Exit-code masking was an order of magnitude worse than the brief said: about 27 scripts, not three.**
They ended on an `echo`, a `| tail`, or a loop that kept only the last status. `~/.scion-gate/selftest.sh`
now fails each command of each script in turn and requires a non-zero exit; it passes on the current
scripts and fails against the originals, and a script that is neither tested nor exempted fails the
guard.

**The guard's scope is narrower than that sentence implies, and B3 corrected it:** `selftest.sh`
covers `~/.scion-gate/*.sh` only, so **scripts inside the repository are neither tested nor exempt —
they are simply outside it**. B3 found and fixed the same masking defect in its own newer scripts
(`run_ios.sh` and `perf.py android` also exited 0 when a case produced no result) and gave `run_ios.sh`
an equivalent test in `benchmarks/perf/test_perf.py` using stand-in tools with planted failures. But
`build_android.sh` and the four `benchmarks/compare` scripts have had **only a syntax check**: they run
under `set -euo pipefail`, and nobody has planted a failure in them. They must not be counted as
covered. Closing that is the natural successor to this workstream, and nothing in the milestone has
done it.

Storage exhaustion is now **exit 75** with the
free space, the floors and what to reclaim cheapest-first, where C4 saw a bare `143` that read as a
test failure.

**Three corrections to my brief, all of which changed a conclusion:**

- **The baseline was earned, not assumed.** P0-GATE ran `228e86d` itself: the layer rules covered 32 of
  32 crates and one planted forbidden edge turned the line to `fail`. The owner's instruction to accept
  that commit as the engineering baseline now rests on a measurement rather than on deference.
- **"Delete the binary and build again" could never have worked** as a verification step on this Cargo
  — deleting it just restores the same cached file. Several of my earlier instructions assumed otherwise.
- **P5's lockfile patch failed a correct project.** `Cargo.lock` lists database types for `rust_decimal`
  whenever any crate in the workspace turns them on — the exact risk P5 flagged. The lockfile now only
  raises a suspicion and `cargo tree` for that one crate decides. Landed as `cfd7e45`.
- **Evidence entry 0011's reproduction had become false** — a `touch` no longer makes a correct binary
  stale, which is the whole point of the rewrite. The entry was corrected and the test it names ran.

**The receipt now distinguishes four kinds of not-running**, which is the general form of the defect:
unreadable crates, sources or `scion.toml` and a tree with no Rust files are an **error** (new code
SCION028) in every mode that runs the check; a missing iOS binary, a read-only workspace or an absent
SDK are **`DEGRADED`**; absent generated docs, `[sdk]` or layers are "nothing to check"; and what the
caller's flags excluded is "not asked for". Violations are still reported alongside whatever could not
be read, and a new `crates_read` line confirms the rules saw every crate Cargo lists.

**`DEGRADED` still exits 0 without `--require-tools`, deliberately** — its meaning is now narrowed to
"something is unavailable on this machine or in this mode", with anything wrong in the project itself
exiting 1. I accept that reading. It does, however, leave the consumer side exposed, which is §4.11.

**Still open from this workstream:** the main checkout's iOS binaries are stale because the source
moved on (the gate will rebuild them); one early cold run was refused because another process rebuilt
shared units mid-run and the culprit could not be identified, so `full-gate.sh` now builds both
binaries twice to cover it; a binary built with custom `RUSTFLAGS` or profile overrides is not
recognised as evidence at all; the device scripts were tested only against stand-ins; and some CLI
tests leave `hello-lippie-*` and `no-scion-*` unit directories behind.

---

### 4.11 `scion ship` treated two unrun gates as passes · CLOSED at `16cb7bc`

Reported by P0-GATE as having no patch. Taken directly, because it is the owner's own ruling applied
to the two checks either side of the one it was made about.

`run_preflight` read `scion check`'s `passed` flag and **ignored its `DEGRADED` status**, and computed
`verified = verify["passed"] == true || verify["not_run"].is_string()` — so **a `scion verify` that
never ran counted as verified**, on the store path, in the command that uploads to App Store Connect.
P0-GATE had just finished teaching the receipt to distinguish "could not run" from "passed"; the
consumer of that receipt then discarded the distinction.

Both now take `AuditPolicy::for_ship`, unchanged from the dependency-audit ruling: `--stage production`
and `--upload` fail, a dry run of a store stage previews the block, and dev and `--stage post-dev` warn
and keep building. The reason a verify did not run now travels with the failure instead of being
replaced by a generic "failed". Proven by removing the fix and watching
`a_check_or_a_verify_that_never_ran_is_not_a_pass_for_a_store_build` fail; 25 of 25 pass with it.

### 4.12 P6 — the inert documented surface · LANDED

`9799995`, `488335d`. Census at `docs/evidence/framework-08/audit/agentic-surface.md`.

**Four of my seed items were already fixed, and P6 checked rather than assuming:** `scion run --ios
--release` no longer drops the flag, it refuses it by name (verified by execution); `.shared_element`
and `.keyboard_docked` are `#[deprecated]` and on B2's `DEAD` list with the working call named; the web
host does represent what it cannot play, as `HostAction::Unplayed { kind: "RollText" }` surfaced in
`warned`; and deliverable 2 for *builders* already existed as B2's
`crates/scion-web/tests/b2_every_builder_does_something.rs`, which differentially tests all 167
`NodeBuilder`/`NodePatch`/`ResponsiveStyle` methods and reads the list from source. P6 did not redo it
and moved to what that test excludes by its own statement — which is the right response to finding your
brief is stale.

**What it found that nobody had:**

- **Android `sdk::*` calls that fail silently.** Every backend reaches the Java runner by name and
  the call sites write `let _ = with_host(..)`, so a missing method raises `NoSuchMethodError` and the
  error is discarded — `sdk::video::play()` returns as though it played. Two numbers were conflated
  in the first draft of this entry and A1 separated them: the discard pattern appears **29** times,
  and **37** runner methods were named by no test at all (`runner_contract_tests.rs` checked four by
  hand); audio, camera, video, location, system UI, notifications, clipboard, photos, files, network
  monitor and vibrator were among the unnamed.
  The invariant currently holds — all 80 call sites match a Java declaration — but **nothing was
  keeping it**, which is the finding.
- **Five of `scion verify`'s eleven detectors had never been shown to fire**: `zero_area`,
  `sibling_overlap`, `interactive_overlap`, `placeholder_copy`, `release_links_interpreter`. An
  untested detector and a broken predicate are indistinguishable; both report nothing and the audit
  passes.
- **`scion ai test --model <file.gguf>` was inert behind a green test.** `ai_tests.rs:86` passed only
  because the *value* ends in `.gguf`, which `requests_local_ai` matched on any argument; `--model`
  itself was read nowhere, and `--model qwen.bin` did nothing. Deleted — there is no receiver to wire
  it to.

New guards: `crates/scion-android/tests/p6_runner_calls.rs` (the JNI contract derived from source, both
directions), `crates/scion-cli/tests/p6_every_verify_check_fires.rs` (four new scenes plus near misses,
and a coverage check over kinds parsed from `verify.rs`), and
`crates/scion-cli/tests/p6_declared_options_are_read.rs` (all 139 options, exhaustive both ways).

**Compile-time exhaustiveness was impossible here, and the reason is worth keeping.** All three
surfaces are keyed by strings — `flag_value(args, "--dir")`, `AuditViolation::new(.., "zero_area", ..)`,
`jni_str!("scionVibrate")` — so there is no type the compiler can be asked to handle exhaustively. The
directive's preference for compile-time over lint over grep is satisfied where a type exists (D1's
widget rows) and cannot be satisfied where the key is a string. The one tractable upgrade is making
`AuditViolation::kind` an enum, which would delete the last hand-written list; P6 left it because it
ripples through `verify.rs`, `diagnose.rs` and string comparisons in tests. **I agree with leaving it**
and record it as the named successor rather than pretending it was done.

**Verified by execution:** all four new verify scenes fire and all four near misses do not; three
injected failures (a bogus JNI name, a wrong signature, a dead Java method) each failed by name and
were removed with the tree verified clean; an injected `p6_pretend_defect` kind and an injected unread
option each failed by name and were reverted; the full `scion-cli` and `scion-android` suites at HEAD —
50 test binaries, exit 0; clippy `--tests --all-features` clean. **By reading only:** the iOS announce
list at `mounter/control.rs:376`, `scion-remote` exporting `build_scion_remote` and not `build_app`,
the absence of default bodies in the `sdk::*` traits and of stub bodies in the host backends, and
`scion mcp`'s dispatch table. **Not verified:** anything needing a device, whether a Java runner method
does what its name says, `scion-ui`'s builders, `UiContext`'s ~60 non-constructor methods, and
`scion_layer`'s behaviour (dispatched, but named by no test).

**Environment, not a defect:** `p5_secure_storage_jvm_tests` fails on this machine because the default
JDK is Zulu 26, where `java -version` itself SIGBUSes; it passes under JDK 21. This matches the known
`avdmanager` fault and means **P9 must run its gate rounds under Temurin 21**, not the default JDK.

---

### 4.13 `scion verify` audits one screen, and said it audited another · the instrument itself

Found by **P7** while establishing what P5's "`scion verify` was confirmed for Finance" actually
covered. It is the most serious finding of the milestone, because it is in the instrument every other
workstream's evidence was measured with.

**`scion verify` audits the screen the app boots on. One of 26 in each lab.** Both labs pass all 22
scenarios — **22 hand-picked combinations** drawn from nine viewports, two appearances and three font
scales, not the full 54; dark mode at the default text size is never audited at all (A1) — and every
scenario reports an identical
`node_count` (Finance 77, Travel 81), which is the Welcome screen each time. The other 25 screens were
never laid out, so no detector saw them, proven-firing or not.

**And `--screen <route>`, the flag that exists to fix exactly this, was inert end to end.** The value
resolved through `resolve_initial_screen`, forwarded into `SCION_INITIAL_SCREEN`, reached the harness
process (`verify.rs:2044-2046`) — and **nothing consumed it anywhere in the framework or in any app**.
At `431a793` the repository contained three mentions of that variable and no reader. Meanwhile
`booted_screen` was written into the report from the request, so the report asserted a deep launch
into a screen that was never built. `cli_tests.rs` had a passing test named
`scion_verify_screen_flag_boots_into_deep_linked_route` pinning it. **The flag, the field, the doc
comment and the test all agreed on something that never happened** — the completest instance of the
milestone's defect class found anywhere in it.

**The fix deletes the field rather than conditioning it**, on P7's reasoning: the only channel is an
environment variable the app may ignore, and both readers it wrote are necessarily
`#[cfg(debug_assertions)]` — a shipped ledger must not unlock past its passcode on an env var — so
per-screen coverage and release coverage are **mutually exclusive on this mechanism, permanently**. A
field confirmable only in a debug build, over a channel with no obligation attached, cannot be made
truthful by setting it more carefully. `requested_screen` replaces it, documented as the request and
explicitly not the outcome; the test is renamed to `..._records_the_request_and_never_claims_the_boot`
and asserts the string `booted_screen` is absent from the serialized report, so the claim cannot come
back quietly.

**What every other "`scion verify` passed" statement in this report means, therefore:** one screen per
app passed 22 selected viewport/appearance/font-scale scenarios. Not "the app passed". P9 has adopted
that wording for the gate's verify step in every round and classified it as an **unverified capability
of the gate** rather than a defect — the right bucket.

**Designed, not built — the named successor.** P7's recommendation, which I accept and am not
implementing inside this milestone: `scion verify` should enumerate the app's own route set itself, via
a `RouteTrait::every_route()` seam, and the default `--dir` run should cover every route so the honest
number is the one you get without asking. Its three reasons, in its own weighting: (1) the opt-in is
invisible when absent — an app with no reader does not fail, it reports `passed: true` over one screen,
and *both reference applications lacked the reader*, so a stranger's app certainly will; (2) the
responsibility is misplaced — the app already declares `tab_roots()` and `from_route_id`/`route_id`
with round-trip tests, and the router holds the gate predicate, so the env var asks it to restate what
it has already said in types the framework defined; (3) the env-var path cannot audit a release build
at all, while in-process iteration through the builder needs no privilege the app would not otherwise
grant. **Not taken because** it is an API addition to a surface frozen in an earlier milestone,
touching `scion-router`, `verify.rs` and both labs, while P9 is mid-series on repeated rounds against a
pinned candidate — landing a router change underneath that discards the series. Recorded with the cost
visible so the owner can overrule it knowingly.

**P7 added the lab-side readers itself** (28 lines per lab, debug-only) as a prerequisite for its own
per-screen matrix, and flags them in its report as a change made to make the instrument work rather
than to flatter a result. Every per-screen number it produces is therefore **debug-build evidence** and
cannot be read as release evidence.

---

## 5. Remaining limitations

The directive asks for *every* skipped, unsupported or unverified capability. This section is written
as the waves close and is complete for the workstreams marked CLOSED or LANDED above; P1, P2, P7, P8
and P9 will add to it. Nothing here is a prediction — each line is something a workstream stated it did
not do.

### 5.1 Cannot be retired on this hardware at all

These are not scheduling failures and no amount of further work in this milestone removes them. §2 is
the full statement; in short: **no iOS simulator exists on this machine and creating one is
forbidden**, and **no physical device of either platform is attached**. Every iOS claim in this report
is therefore compilation or code reading, never simulator acceptance and never device acceptance, and
the three are kept distinct wherever they appear. Android has an emulator, so Android claims reach
one tier higher — and an emulator renders in software, which is why its dropped-frame counts say
something about the emulator and nothing about a phone.

### 5.2 Verified by reading code, not by running it

- The phone mounters are read **as text** by D1's contract, so nothing proves a control *behaves* on a
  device. Four per-kind host gaps are pinned to a line of host code; other per-kind claims are only
  checked as "some kind on this host".
- The iOS list of controls that announce their own state (`mounter/control.rs:376`) is unchecked.
- `scion-remote` exports `build_scion_remote`, not `build_app`.
- The absence of default bodies in the `sdk::*` traits and of stub bodies in the host backends.
- `scion mcp`'s dispatch table.
- P5's Android storage fix is tested on a desktop JVM with a stand-in Keystore, not a phone. Its fsync
  cost (~5 ms per save on the main thread) was measured on this Mac and is unknown on a phone.
- Both labs were compile-checked for iOS, Android and wasm only.
- P0-GATE's device scripts were tested against stand-ins.
- Whether a Java runner method does what its *name* says. P6's contract proves the name and signature
  exist on both sides; it cannot prove the Java body is correct.

### 5.3 Tested, but by something narrower than the claim

- **`selftest.sh` covers `~/.scion-gate/*.sh` only.** `build_android.sh` and the four
  `benchmarks/compare` scripts have had a syntax check and no planted failure. `set -euo pipefail` is
  not coverage.
- **A binary built with custom `RUSTFLAGS` or profile overrides is not recognised as evidence** by the
  new provenance check at all — it is refused rather than mis-accepted, which is the safe direction,
  but it means the check has a configuration it cannot speak about.
- **The stale-source acceptance case also failed on out-of-date generated docs**, so its exit 1 is not
  attributable to SCION016 alone.
- **P5's layer plants cover generated apps**, where Cargo must resolve the edge; the labs' UI, store and
  storage remain one crate each, so the gate cannot separate those three inside a lab.
- **`scion verify`'s release cost model is a thread-CPU measurement**, and the wall-clock device
  harness is a different instrument (§4.1). Neither asserts on the other.
- **Every `scion verify` pass in this report covers one screen per app** — the screen it boots on, 1 of
  26 in each lab — across 22 selected scenarios, never dark mode at the default text size. It is not a statement
  about an app (§4.13). This applies to the gate's verify step and to `scion ship`'s preflight equally.
  P7's per-screen matrix is the only per-route evidence in the milestone, and it is debug-build only.

### 5.4 Known-wrong or unavailable, carried forward deliberately

- **Android `delete` cannot report a failed write** — its JNI signature returns void.
- ~~Android never calls the `.with_native_view` hooks~~ — **withdrawn.** A1 found it wired since
  `f2fc48e` (`crates/scion-android/src/jni_bridge.rs:911`) with host tests covering it; the claim
  here was copied from `AGENTS.md`'s `fe66e23` audit without re-checking. `cx.platform_view` remains
  the documented cross-platform route, but the hook is not iOS-only.
- **`cx.lazy_list` mounts no rows** — only `Runtime::build_lazy_item` runs the stored builder and no
  host calls it. `virtual_list` is the working path.
- **The pre-built engine SDK cache (`~/.scion/sdk/<version>/`) does not exist.** Apps compile the
  framework from a checkout.
- **`scion mcp`'s UI tools drive a headless copy of the reference app, not the user's app.**
- **DevTools compiles under `any(debug_assertions, feature = "devtools")`**, which is wider than the
  guardrail requires, so a shipping build must not enable `devtools`. §4.9 is what that width cost.
- **Icon names and Finance's category colours still sit in the domain crates.**
- **Unerased `.corrupt` copies can hold an old passcode** until the user starts over.
- **`AuditViolation::kind` is still a string**, so `scion verify`'s detector list is the last
  hand-written one. The upgrade is identified and deliberately not taken in this milestone (§4.12).
- **Some CLI tests leave `hello-lippie-*` and `no-scion-*` unit directories behind.**

### 5.5 Environment faults that are not framework defects

- **The default JDK is Zulu 26, where `java -version` itself SIGBUSes.** `p5_secure_storage_jvm_tests`
  fails under it and passes under JDK 21; `avdmanager` has the same fault and works under Temurin 21.
  **Any gate round must run under Temurin 21.**
- **One early cold provenance run was refused because another process rebuilt shared units mid-run**
  and the culprit could not be identified. `full-gate.sh` now builds both binaries twice to cover it;
  the underlying shared-cache race is not fixed, only tolerated.

### 5.6 The verdict this section supports

**Production readiness remains NO-GO.** Not because of any single item above, but because §5.1 is
structural on this hardware: the required native-device and distribution acceptance has not been
satisfied and cannot be satisfied here. Everything in §5.2 would move up a tier the moment a phone is
attached, and nothing in §5.3 or §5.4 is unknown — each has a named owner or a named successor. That
is the honest position: the engineering is further along than the evidence, and the gap is evidence,
not implementation.
