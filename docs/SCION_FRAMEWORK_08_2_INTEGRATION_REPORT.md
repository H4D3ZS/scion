# SCION-FRAMEWORK-08.2 — Coordinated Integration Report

Lead integration coordinator's record. Three directives advanced **concurrently** under exclusive
path ownership: native platform UI, clean architecture and repository quality, and developer
convenience / performance / agentic efficiency.

Baseline accepted: the eight-part audit, consolidated in
`docs/FRAMEWORK_08_NATIVE_UI_REPORT.md` and `docs/SCION_CLEAN_ARCHITECTURE_REPORT.md`, with the
per-pass evidence under `docs/evidence/framework-08/audit/`.

Branch `feat/scion-stability-04`, starting commit **`fe66e23`**. Nothing is pushed or merged.
Production readiness remains **NO-GO** until physical-device and distribution acceptance.

---

## 1. P0 — Workstream coordination

### 1.2 Why waves rather than one burst of sixteen

Sixteen simultaneous Rust-compiling workstreams on an 8 GB machine would thrash, and the directive's own
P1 makes several items **blocking** for others. So workstreams run in dependency-ordered waves. This is
the "serialize heavyweight compilation" clause, not a reduction in concurrency: every wave runs its
members in parallel, and analysis/design/documentation workstreams run alongside implementation workstreams
throughout.

A second deliberate choice: **workstreams share one working tree with disjoint path ownership**, rather
than one worktree each. Cargo's own target lock then serializes compilation for free, and no
cross-worktree merge is needed. Worktrees are reserved for work that must not see the live tree at
all — the frozen benchmark checkout.

### 1.3 Exclusive ownership map

No two concurrent workstreams may write the same path. New files cannot collide, so workstreams are told to
prefer adding modules over editing shared ones.

| Workstream | Owns (exclusive) |
|---|---|
| **C1** persistence | `examples/{scion-finance,scion-travel}/src/store.rs`, new modules in those crates, new `tests/persistence.rs` in each |
| **B1** motion | `examples/motion-acceptance/`, `scion-core/src/{motion.rs,motion/,motion_host.rs,motion_wire.rs,motion_probe.rs,exit.rs}`, `scion-layout/src/motion.rs`, `scion-ui/src/{motion.rs,motion_compose.rs,motion_recipes.rs,physics.rs}` |
| **B4** gates | `~/.scion-gate/f7-full.sh`, `scion-cli/src/{ship.rs,store_audit.rs,ios_deploy.rs,xcode.rs}`, new `scion-cli/tests/*`, `docs/SIGNING_READINESS.md` (append-only) |
| **A3** Android | `crates/scion-android/`, `templates/android-runner/`, `scion-cli/bundled/android-runner/`, `scion.lock` |
| **A4** contracts | `docs/evidence/framework-08/contracts/*.md` only — **documentation workstream, writes no code** |
| **D3** docs | `AGENTS.md` (symlinked from `CLAUDE.md`), `docs/TESTING.md`, `docs/evidence/.../doc-claims.md` |
| **D4** benchmarks | `benchmarks/agentic/`, `docs/AGENTIC_06_REPORT.md` (append-only), `docs/evidence/.../benchmark-integrity.md` |
| **coordinator** | this report, `FRAMEWORK_08_NATIVE_UI_REPORT.md`, `SCION_CLEAN_ARCHITECTURE_REPORT.md`, and any patch a workstream requests in a file it does not own |

Standing rules issued to every workstream: never `git stash`; never revert another workstream's changes;
never `git add -A` (stage owned paths explicitly); never `cargo fmt` (documented rustfmt exception,
and it rewrites the hard-linked shared harness); report compile errors outside owned files instead
of fixing them; commit through `f7-commit.sh` preserving **H4D3ZS** authorship with **no AI
authorship trailers**; respect the 10 GiB storage reserve by scoping builds to owned crates.

### 1.4 Integration order

Taken from the directive's P1 and enforced by wave membership:

1. **Verified persistence and security fixes** — integrate immediately. (Security fix already landed
   at `1187ab3` before this wave.)
2. **Motion acceptance and release-gate defects** — must be resolved before dependent motion and
   acceptance work is accepted.
3. **Native component contracts** — before the dependent platform implementations.
4. **Native navigation and application architecture** — last, without losing existing function.

### 1.5 Wave plan

| Wave | Workstreams | Rationale |
|---|---|---|
| **1 — running** | C1, B1, B4, A3, A4, D3, D4 | The three blocking fixes (persistence, motion, gates) plus the contract that gates wave 2, plus three workstreams that touch no shared code. A3 is included because its paths are disjoint from every wave-1 writer and its tag fix is the highest-leverage Android work. |
| **2 — queued** | A1 iOS glass, C2 Finance, C3 Travel, C4 architecture profiles, D2 context retrieval | Each needs a wave-1 result: A1 needs B4's unified iOS floor and A4's tag contract; C2/C3 need C1's persistence layer beneath them; C4 extends CLI files B4 is touching. |
| **3 — queued** | A2 iOS navigation, B2 runtime checks, B3 performance, D1 widget contract | A2 is the largest and riskiest item in the milestone and needs the contract plus a green motion gate. B3 cannot measure a tree that is still changing. D1 prototypes across layers and must not race the hosts. |

---

## 2. Work completed before the workstreams (carried into this milestone)

| Commit | Change | Evidence |
|---|---|---|
| `1187ab3` | **Finance: the lock could be turned off without the passcode protecting it.** Violated `docs/FINANCE_LAB_SPEC.md:46` ("requires the current PIN"). Failing test written first; the current-passcode card now stands on its own so the check is reachable, and Save proves the passcode before writing either way. | 40/40 Finance tests pass |
| `9f55f7d` | The eight audits and the two baseline reports. | `docs/evidence/framework-08/audit/` |
| `fe66e23` | **`.interactive_press()` was a no-op at 47 call sites.** It wrote `UiNode::spring`, which nothing reads anywhere in the tree, while the generated docs and agent skills recommended it. Press feedback now travels the motion channel. The doc comment's claim that press animators honour the node's spring was also false on every path (iOS hard-codes `Spring::snappy()`) and was corrected rather than left standing. | `a_pressed_node_asks_a_host_for_press_feedback`; 94 `scion-ui` lib tests pass |

Both fixes were found by auditing, not by looking for them, and each had a failing test before a fix.

---

## 3. Known-failing at baseline

Recorded here so no later "green" claim can quietly absorb it.

- `cargo test -p motion-acceptance --features acceptance` → **14 passed, 3 failed** at `fe66e23`.
  Verified pre-existing (identical with and without `fe66e23`'s change). Workstream **B1** owns the fix.
  Because `full-gate.sh` runs this crate and propagates exit codes, **the comprehensive gate does not
  currently pass**, independently of this milestone.
  **CLEARED at `336d1b8`** — now 17 passed, 0 failed, re-verified by the coordinator. The cause was
  not the engine: **the assertion was wrong**. It allowed up to 1 pt of further movement in the old
  direction, while `SpringSpec` documents velocity as preserved through a reversal "instead of
  snapping to zero". B1 proved it by simulating a stop-dead platform that the **old** check passed at
  all six frame rates while failing the correct engine. The check is now independent of the engine,
  ±0.5 pt, with that stop-dead platform kept as a permanent negative control. This is the clearest
  case this milestone of an audit finding that was real in its symptom and wrong in its diagnosis.
- `f7-full.sh` always exited 0 regardless of failures. Workstream **B4** owns the correction.

  **This entry was overstated and B4 corrected it with evidence.** I wrote that every historical
  "gates green" claim relying on it was unfounded. It is not: STABILITY-03 and STABILITY-04 used
  `full-gate.sh`, which was always honest, and for FRAMEWORK-07 B4 re-read each step's own exit
  status — `f7-full.sh` printed them even though it swallowed them — and every published test count
  matches a run whose steps all exited 0. The script hid failures it never had to hide.

  What was genuinely wrong is narrower and now stated precisely: one claim, "clippy workspace clean"
  at `ed70ff2`, actually covered **8 packages**, not the workspace; and **`motion-acceptance` was run
  by nobody after `8795ed2`**, which is how three failing tests survived to be found by this
  milestone. The per-step table is at the end of `docs/SIGNING_READINESS.md`.

  `f7-full.sh` now exits 1 and names the failing step, with a self-test
  (`~/.scion-gate/f7-full-selftest.sh`) that fails each of its seven steps in turn and confirms all
  seven reach the exit status. `motion-acceptance`, `scion check --strict` and `scion verify` were
  added to it. A gate that cannot fail is worse than no gate, and a gate whose failure modes are
  untested is the same thing again, so the self-test matters more than the fix.

---

## 4. Results

Nothing is recorded here that has not been verified by a test or a captured artefact; compilation is
never treated as visual acceptance.

### 4.1 C1 — persistence integrity · INTEGRATED `f5c2c67`

All three audited data-loss defects reproduced in both applications with a failing test each, then
fixed. Independently re-verified by the coordinator: `cargo test -p scion-finance -p scion-travel`
→ **129 passed, 0 failed** (32 of them new, 16 per app). Host only; nothing device-verified.

| Defect | Behaviour now |
|---|---|
| Unreadable data was overwritten | the original is copied to `scion-kv.json.<ms>.corrupt` before anything is written |
| Fixtures were presented as the user's own data | the app opens empty with an alert naming the kept file (Travel still shows its built-in world) |
| Failed writes were ignored | the change stays in memory, an alert appears, and the next save retries |
| A missing required field erased the save | everything else loads |
| Data from another format version was overwritten | set aside like corrupt data (same root cause) |
| **Newly found:** dying between writing data and version counted as a first run | loads normally |

Loading now returns `Loaded::{Missing, Found, Unusable}` and a failed save returns
`StorageFault::NotSaved`, so **missing, corrupt and failed-write are distinguished in the type
system** rather than collapsed. If the existing file cannot be opened or copied, saving is disabled
until the next launch so nothing can be overwritten.

Two audit claims did **not** reproduce, and are recorded as such rather than quietly fixed:
`KvStore` already wrote to a temporary file and renamed, so an interrupted write never truncated a
good file (tests added to hold that invariant); and whole-file corruption did survive on disk — the
real defect was that the app then showed fixtures and could never save again.

Carried forward as open work:
- `persistence.rs` is **identical in both applications** and hardcodes the `scion-kv.json` filename.
  It belongs in `scion::storage`. Duplication, not a defect, but exactly the kind this milestone
  exists to remove.
- `KvStore` does **not flush to disk before renaming**, so sudden power loss is still uncovered.
- `.corrupt` files are never cleaned up, and in Finance they contain the passcode in cleartext —
  because the live ledger already does. Assigned to C2 (below).

### 4.2 Defect found while integrating C1 — cleartext passcode

`Profile.pin` is a `String` persisted in the ordinary JSON ledger
(`examples/scion-finance/src/data.rs:599`), while the framework ships `SecureStorage` with real iOS
Keychain and Android KeyStore backends plus a host mock (`crates/scion-platform/src/lib.rs:98`), and
the project's own architecture states applications should never keep secrets in plain JSON. C1's
corruption-recovery work now also copies that ledger aside, multiplying the exposure. A finance
reference application is the worst possible place for this. Assigned to **C2**.

### 4.3 Integrated so far

Every row was verified by a test or a captured artefact before it was written here. **Nothing in this
table has been run on a physical device or a simulator**, which is why production readiness stays
NO-GO.

| Commit | Workstream | What changed, from the user's side |
|---|---|---|
| `f2fc48e` | A3 | **A node's tag reaches the view it was put on.** `scion:glass` never crossed JNI. One wire defect caused four symptoms — missing glass, carousels that would not page, accordions that would not clip, and scroll resets. `classes.dex` 240,864 bytes, `OP_SET_TAG` 65, wire version 2. |
| `990f9fb` | A3 | **Android mounts the platform's own dialogs, menus and pickers** for a node that asks, against `android.jar` alone — no AndroidX, Material or Compose on the classpath. |
| `89b8f49` | A0 | **A host says which native components it mounts, and what it refuses.** `NativeModel`, `NativeItem`, `read()`, `declare`, `supports`, `refuse`, `refused`. `read()` resolves the whole model in Rust from the arena, because core defers ops for hidden subtrees — so a host cannot assume a part node is current. `refuse()` stores the tag **base**, so one menu on many anchors is one record. |
| `5deb05a` | A0 | **A screen can run behind a bar and still leave room for it** (`scion:under-bar`). Glass had nothing to show through: the stage previously ended where the dock began. |
| `b31c0e8` | A0 | **One call builds the platform's component, or the drawn one where there is none.** |
| `34cdfb6` | A1 | **An app that asks whether glass is there is told yes.** iOS acted on `scion:glass` without ever declaring it, so `supports()` answered false on the one host where the material is real. Declared at boot on every version, since the sub-iOS-26 `UIBlurEffect` fallback is a system material too. |
| `be1b30b` | B1 | **Three builders that wrote a field nothing reads now refuse to compile.** See §4.5. |
| `336d1b8` and three more | B1 | **The motion gate is honest and green**, 17/17. See §3. |
| `f97f23a` | B4 | **`scion ship` verifies the app being shipped**, not the bundled reference app, and **every iOS build is held to one oldest version** — the floor was three different numbers (15.0, 13.0, 16.0). Unified on 15.0. Consequences in §4.4. |
| `f5c2c67` | C1 | **A save that cannot be read is kept, and a write that fails is told.** 129 tests, independently re-verified. Detail in §4.1. |
| `b199fce`, `56a19f8` | C2 | **Finance: one rule for a budget, the passcode out of the ledger, and figures that follow their controls.** 56 → 120 tests. The passcode moved from cleartext JSON (§4.2) into `SecureStorage`, migrating on first launch and clearing the file only once stored safely. A real domain layer at `examples/scion-finance/src/domain/` — plain functions, no new traits or containers, **with a test that fails if any of them imports Scion, the UI or storage**. That test is the first honest proof of layer separation in this repository and is the shape C4 is generalising into a `scion check` rule. |
| `9d1515e`, `811fa6f` | D4 | **A frozen benchmark is graded against the frozen framework, or not at all.** D4's key negative result: the audit's proposed isolation fix **does not work** — the frozen binary has the live checkout's path built in, and `scion verify` still pulls the live `scion-cli`, so Cargo refuses the mix. `freeze.py` now refuses the working tree outright. |
| `e37dd3d` | D3 | **The agent instructions say what the code does, claim by claim.** |
| `3015788`, `ed697bc` | A4, coordinator | The contracts a native component must meet, and the tags that ask for one — with A4's Android half corrected against the implementation. |

### 4.4 What the honest gate found the moment it could fail

`f7-full.sh`'s first truthful round went red, which is the point of fixing it. Recorded before any
green claim can absorb it:

- **`scion ship` now refuses `scion-gallery` (220 findings) and `scion-travel` (378).** This is a
  consequence of `f97f23a` making ship verify *the app being shipped* instead of the bundled reference
  app — the refusals were always earned, and were previously invisible because the wrong app was
  audited. All 220 gallery findings are `horizontal_overflow`, and B4's reading is that `verify.rs`
  wrongly counts content **inside** horizontal scrollers, which would make most of them false. Under
  investigation; not yet a verdict.
- **`scion-remote`, `native-input` and `motion-acceptance` are refused for exporting no `build_app`.**
  Correct behaviour against targets that are not applications.
- A transient `cargo test -p scion-ui --doc` failure at `native.rs:480` (`NativeAppBar` not found) was
  a half-finished edit mid-flight; re-run by the coordinator after `b31c0e8` → **12 passed, 0 failed**.
- Untracked `target/` directories under `apps/scion-remote` and five examples, left by a ship check,
  would have failed `full-gate.sh`'s clean-tree step. Being removed at the cause.

**No clean run of `full-gate.sh` exists on this tree.** "Not yet" is the honest answer and is recorded
as such.

### 4.5 The defect class this milestone exists to find

Three independent workstreams, each looking for something else, found the same shape of defect: **a public
API that compiles, is documented, is recommended to agents by the generated skills, and does
nothing.** It is invisible to the type system and invisible to any test that asserts the field was
set rather than the effect observed.

| Found | API | What it wrote | Who read it | Fixed |
|---|---|---|---|---|
| audit, then coordinator | `.interactive_press()` | `UiNode::spring` | nothing, anywhere — 47 call sites | `fe66e23` |
| B1 | `.spring()`, `.shared_element()`, `.keyboard_docked()` | three `UiNode` fields | nothing, anywhere | `be1b30b`, now deprecations naming the call that works |
| D2 | `scion-ios` never called `native::declare` | — | `supports("scion:glass")` answered **false on the one host where the material is real** | `34cdfb6` |

The third is the worst of them, because an application that does the correct thing — ask before
choosing a glass treatment — got the wrong answer, so the more carefully an app was written the worse
it behaved.

A fix does not close this class; only a test of the right shape does. A1's commit carries a test that
reads the mounter's own tag list, so a tag added later without a declaration fails the build, and on
A0's argument a second test asserts `supports(GLASS)` **after the mounter exists** — a host that never
declares is otherwise indistinguishable from one that supports nothing. Workstream **B2** is now sweeping
for the rest of the class deliberately rather than by accident, and is asked for a drift test in
preference to a list.

#### The class is wider than the UI layer

B2's sweep found roughly thirty more. Two guards now catch the arena cases at the call site rather
than in review: `NodeBuilder::tag` refuses to overwrite a `scion:` request, and `on_submit` refuses a
node that cannot raise `Submit`. Both fired on their first run and found four live defects — a native
sheet tag, two gallery `scion:live-scroll` labels, and Finance's search submit.

Then the class turned up three more times outside the UI entirely, which is the part worth carrying
forward:

| Found | What looked fine | What was actually true | Fixed |
|---|---|---|---|
| coordinator | three Android JVM test files reporting `ok` | they reported `ok` **without running**; verified by making `javac` unspawnable | `9df2be0` onward |
| C4 (A2 originally) | `scion verify --root app` printing `0 violations`, exit 0 | the flag is `--dir`; unknown options were ignored, so it audited the reference app | `f95413a` |
| coordinator | the advisory-exception mechanism: reason, expiry, owner approval, drift check, doc section | the **expiry was only ever enforced in CI**. `cargo audit` reads the bare ids in `.cargo/audit.toml` and cannot see a date, so a lapsed exception kept silencing its advisory in a real store build | `51e8ea0` |

The last one is the most instructive in the whole milestone. Every part of that mechanism existed and
was correct; the gap was that the part which *enforces* it ran somewhere the shipping build never
reached. Nothing in the repository was missing, and nothing was wrong on its face.

C4 also found `scion run --ios --release` silently discarding `--release` when no target was given —
the same shape again: a flag accepted and ignored is a list drawn with no rows.

### 4.6 Rulings the coordinator made, and the three it got wrong

Recorded because the workstreams' decisions are only reviewable if the losing side is written down too.

| Question | Ruling |
|---|---|
| Glass contract conflict: A4's spec vs A3's implementation | **For the implementer.** A3's translucent tonal surface stands; A4's §5 was wrong in three separate ways and I corrected the file at `ed697bc`. Lowered alpha applies to **chrome only**, never content cards. |
| Does `declare()` belong in each host or somewhere common? | **Each host**, on A0's reasoning: only the host can answer it, iOS resolves it at run time from class and selector lookups, and core cannot see that without inverting the dependency. |
| Finance "Start over" when the passcode is unreadable, which is not in the frozen spec | **Approved**, after reading the code: gated on `Refusal::Unreadable` so it cannot appear when the passcode is merely wrong, and it reveals nothing from the ledger it erases. The alternative is a permanently unopenable application. Spec amended at `f3c4002` rather than left to diverge. |
| `project_docs.rs` renamed-dependency fix, claimed by C4 and D2 within minutes of each other | **C4**, as its own commit before its rule, with D2 handing over its diff. Two workstreams diagnosing it independently is the evidence it is real. |
| The layer vocabulary, if C4 and D2 both need one | **One module, D2's.** A second "temporary" definition is how a repository ends up with two that disagree. |

Three coordinator errors, each corrected by the workstream that owned the ground:

- I attributed twenty-odd JVM crash logs to **A3**. A3 refused the attribution with evidence — it
  sources `aenv.sh` for every `java` call, and the crashing command line targeted the platform classes
  **A4** was checking. A3 was right.
- I told A3 that `OP_NATIVE` carries a node id. A3 corrected me: it must carry the **resolved model**,
  because core defers ops for hidden subtrees, so Java cannot rely on a part node being current.
- I gave D2 a five-term layer vocabulary from `skills/scion-rust-ddd`. The owner's brief names
  **Presentation / Application / Domain / Infrastructure / Backend**, and C4's fullstack profile emits
  a server crate that none of my five described. D2 and C4 found the gap from the artefact rather than
  from the document. The table is six.

In every case the workstream brought evidence and the evidence decided it. That is the only reason to run
parallel workstreams rather than a single one.

### 4.7 Coordination incidents

- **JVM crashes during the run.** Over twenty `hs_err_pid*.log` files appeared in the repo root.
  Their command line (`javap ... android.app.AlertDialog` under the system **Zulu 26 aarch64** JDK)
  identified the source as **A4**'s platform-class availability checking, not A3's runner build — A3
  correctly rejected my initial attribution, and the evidence supported A3. A4 was redirected to
  read `android.jar` with `unzip -l`, which cannot crash and answers availability definitively. Logs
  cleared from the tree; `full-gate.sh` asserts a clean tree, so stray logs would have failed it.
- **Ownership extended:** `scripts/build-android-runner.sh` granted to **A3**, which needed to add a
  new runner source (`ScionChrome.java`) to the javac list. No other workstream owns that script.
- **Disk exhaustion stalled every workstream.** Free space fell to 11 GiB against a build guard that
  refuses to start below 15, so nothing could compile. C4 reported it, listed what was reclaimable,
  and **deleted nothing** — correctly, since the space is shared build output other workstreams were
  mid-build against. The coordinator inspected the targets rather than trusting the listing and
  removed only `debug/incremental` from the two `scion-verify-harness-*` trees (5.3 GiB plus a stale
  one), which brought it to 18 GiB. Incremental state only speeds recompilation, so the worst case is
  one slower `scion verify`; no compiled artefact or fingerprint was touched.

  The reclaim order, for the next time: **(1)** harness incremental data — done; **(2)**
  `scion-9a7cab63/debug/incremental`, 14 GiB, correctness-safe but costs every workstream full codegen on
  each rebuilt unit; **(3)** the 60 GiB host debug build itself, which means hours of rebuilding for
  five concurrent workstreams and is a last resort. Tiers 1 and 2 cannot affect correctness, only speed,
  which is why the coordinator acted on tier 1 without polling the workstreams that own `scion verify` and
  told them afterwards instead.
- **`questionmark.folder`** was initially filed as an Android rendering gap. A3 showed it is not:
  `ScionSymbol.java` can only draw what `scion_core::SYMBOL_DRAWINGS` contains and already logs
  unknown names, so the defect is Finance naming a symbol that does not exist. Reassigned to C2 as
  an application fix.

---

## 5. Two guardrail rulings D3 asked for

D3 found two places where the code is wider than a non-negotiable guardrail in `AGENTS.md` and asked
whether each is acceptable. Both are, for reasons that are worth writing down rather than re-deriving.

### 5.1 DevTools compiles under a feature as well as `debug_assertions` — acceptable

The guardrail says the DevTools and hot-reload sockets must be gated behind `#[cfg(debug_assertions)]`
so they are stripped from release binaries. They are in fact gated on
`any(debug_assertions, feature = "devtools")` (`crates/scion-core/src/devtools/mod.rs:21-57`), which is
wider: a release build that enables the feature keeps the socket.

**Acceptable, because the guarantee is enforced where it matters — in the binary, not in the `cfg`.**
`scion check`'s **SCION016** scans every iOS release executable the project has built for the `wasmi`
interpreter, dynamic code loaders and the DevTools server, and fails on a hit whatever enabled it
(`crates/scion-cli/src/check.rs:508`). That is strictly stronger than a `cfg` gate, which only
constrains one spelling of one condition. App Store guideline 2.5.2 is the thing being protected and
SCION016 protects it directly.

Two limits on that reassurance, which belong in the same breath:

- SCION016 reports **Skipped** when the project has built no iOS release binary, so a project that
  never builds one passes by omission rather than by merit.
- A dev-host application can never pass SCION016 by construction, so a green result from one of those
  means nothing.

The remaining obligation is therefore unchanged and is a matter of discipline, not of `cfg`: **a
shipping build must not enable `devtools`**, and `AGENTS.md` already says so.

### 5.2 Plain iOS text is rasterized off the main thread — acceptable, and the rule means something narrower than it says

The guardrail says never to rasterize buttons, text, inputs or scroll containers. On iOS a plain
`Text` node is laid out by **UIKit's own text stack** on a background queue and shown as its layer's
contents (`crates/scion-ios/src/mounter/async_text.rs:1-24`).

**Acceptable.** The rule's own sentence names what it prohibits: rasterizing *"with wgpu or CPU
buffers"*, with wgpu isolated to an explicit `MetalSurface` leaf. What `ScionTextView` does is ask the
platform's text engine to draw the platform's text, with the platform's font, shaping, Dynamic Type
and line breaking — and then hold the result. No glyph rasterizer, layout engine or font stack is
reimplemented. The prohibition exists so that text is never *re-implemented*; the mechanism by which
UIKit's output reaches the screen is an implementation detail of the same native stack.

The honest caveat is that this is why plain iOS text is classified **PARTIALLY-NATIVE** rather than
native in `FRAMEWORK_08_NATIVE_UI_REPORT.md`: the view is not a `UILabel`, and anything that inspects
the view hierarchy — accessibility tooling, UI test automation, screenshot services — sees a view with
image contents where it expects a label. Rich text does keep a real `UILabel` inside. That is a real
cost and it is recorded as one; it is not a guardrail violation.

---

## 6. The one decision reserved for the owner

B4 raised a question it was explicitly unwilling to answer itself, and was right not to: *"This
changes what users can ship, so the owner should approve it. I have changed nothing."*

**Question.** When `scion ship` runs the dependency audit and either finds a known vulnerability or
cannot run at all, should a store-bound build be blocked? Until this milestone both cases passed
unless `--strict` was given.

**Ruling, 2026-12-29: block store stages only** — B4's own recommendation. Implemented in `51e8ea0`;
the behaviour table and its reasoning are in `docs/DEPENDENCY_ADVISORIES.md`.

| Invocation | Known vulnerability | Audit could not run | Unmaintained / unsound / yanked / notice |
|---|---|---|---|
| `scion ship`, `--stage dev`, `--stage post-dev` | warns | warns | warns |
| `--stage production --dry-run`, `--upload --dry-run` | reports it *would* block | reports it *would* block | warns |
| `--stage production`, `--upload` | **blocks** | **blocks** | warns |

Three points decided the shape, each of which had a wrong answer that looked reasonable:

- **An audit that did not run is not a pass.** This was the failure mode B4 cared about most, and it
  is the one that justifies the ruling on its own. A missing `cargo-audit`, an absent `Cargo.lock` or
  an unreachable advisory database were all reported as *skips* and shipped.
- **Informational findings never block, at any stage.** `cargo audit` exits non-zero for an
  unmaintained crate exactly as for a vulnerability, so `--strict` could not distinguish them. That
  is why `--strict` was unusable in practice: a release failing over an unmaintained crate trains
  people to stop passing it. `scion ship` reads `--json` and separates the two.
- **A dry run reports what the real build would refuse** rather than warning as a dev build does. A
  dry run that passes where the real build fails is the same false pass as §4.5.

Deliberately *not* changed: dev and `--stage post-dev` behaviour, and `cargo deny`, which stays in CI
unless an app ships its own `deny.toml`.

---

## 7. Gate status and production readiness

### 7.0 The gate is green

A clean `full-gate.sh` round completed on **`f1a9256`**, the first on this tree: **46 steps, 0
non-zero**, read from the script's own exit status rather than a pipeline's.

| | |
|---|---|
| Workspace tests | 2,115 discovered, 2,104 executed, **2,104 passed, 0 failed**, 11 ignored, 183 binaries |
| `scion check --strict --require-tools` | **PASS**, 708 files, 0 diagnostics; static rules, layers, docs sync, release-binary audit, `cargo check`, Android SDK and Xcode all pass |
| `scion verify --summary` | `passed: true` |
| Clippy | workspace, both iOS targets across four feature combinations, Android, and wasm — all `-D warnings` |
| Supply chain | `cargo audit`, `cargo deny check` (advisories, bans, licenses, sources), `check-advisories.py` all ok |
| Tree | clean at the end, asserted by the gate itself |

The commit is `f1a9256`, not `228e86d` as this report and the commit message of `3e44e0f` first said.
The two differ only by a documentation commit, so nothing measured changes — but an acceptance claim
has to name the commit its evidence actually came from, and the gate's own receipt records
`tree f1a9256e3923`. Corrected here rather than left to be discovered, in a milestone whose recurring
finding is evidence that appears to cover something it does not.

Two rounds failed before it, and **neither failure was a code defect** — one was a generated file I
had edited by hand instead of its source, one was a stale benchmark fixture, and two more were my own
process errors (editing the report mid-round, and the warm-cache mtime problem below). They are
recorded rather than quietly re-run.

**A green gate is not acceptance.** Everything above ran on this machine, headlessly or in a
simulator-free harness. It says the code is internally consistent; it says nothing about how the
software behaves on a phone.

### 7.1 Why readiness is still NO-GO

**Production readiness is NO-GO, and nothing in this milestone changes that.** Two reasons, both
independent of code quality:

1. **No acceptance evidence from a physical device exists.** Every FPS, latency and memory figure in
   this milestone came from a simulator, an emulator or a headless harness. P7 requires physical-device
   evidence before any claim of sustained 60, 90 or 120 FPS, and none was produced. This machine has 8
   GB of RAM and an enforced storage reserve, and was instructed never to create or boot an iOS
   Simulator device, so it could not have produced that evidence.
2. **No distribution acceptance exists.** No store submission, no signed upload, no TestFlight or Play
   track. `scion ship`'s own verify step audits the bundled reference app rather than the app being
   shipped, so even its internal gate is not evidence about a real app.

### Why a clean gate round took until the end

For most of the milestone **no clean `full-gate.sh` round existed on this tree**, and the reasons are
worth recording because none of them was a failing test:

- The gate's own harness used to exit 0 unconditionally (`f7-full.sh`); B4 fixed it and added a
  self-test. Until then a "green gate" meant nothing, which is §4.5 again, in the gate itself.
- The coordinator then walked into the same trap from the other side: piping `full-gate.sh` through
  `tee` to watch it reports **`tee`'s** exit status, not the script's, so a round with two failing
  steps was announced as exit 0. The log was correct and the summary was wrong. Read `rc` from the
  script directly, or `${PIPESTATUS[0]}`. Recorded because it is the third form of this defect found
  in the gate machinery itself, after `f7-full.sh` and `f7-targets.sh`.
- Free disk sat below the build guard's 15 GiB floor for long stretches. The workstreams's cargo wrapper
  refuses a nested build under that floor and then **SIGTERMs the whole session**, so a space failure
  arrives as exit 143 in the middle of a suite. C4 diagnosed this and separated it from genuine
  flakiness; without that the coordinator would have read it as a gate failure.
- `scion check` reclaims old build units automatically when space is low — it removed 35.5 GiB in one
  run. That is the tool working as designed, and it settled an open question: that tier is safe to
  take. Any `scion` build command can trigger it, so a slow rebuild is not evidence of a problem.
- Workstreams held uncommitted work in shared files for most of the milestone, so a pathspec commit would
  have swept up another owner's changes. The gate was only run once the last writer (C4) finished and
  the tree was quiet.

#### The gate is not idempotent, and the second round is the one that fails

Worth writing down, because it cost a round and the failure looks like a regression:

`full-gate.sh` runs the `native-input` acceptance step, which applies each fault patch and reverts
it, **before** it builds the iOS release binaries. The revert leaves those four source files with a
fresh mtime and unchanged content. On a cold tree the following build is a real build, so the binary
ends up newer than the sources and SCION016 passes. On a warm tree the content-addressed cargo fork
finds a matching unit and **hard-links the cached binary, which keeps its original mtime** — now
older than the touched sources. SCION016 compares mtimes, so it refuses the binary as evidence,
`scion check --strict --require-tools` reports `DEGRADED`, and the step exits 1.

The binary was never wrong. After forcing a genuine relink the audit passed with
**byte-identical SHA-256s** (`61a1bf0a…` for `scion-gallery`, `ca7e2430…` for `scion-remote`) to the
run that had just refused them. So this is a false negative, which is the safe direction for a
guardrail to fail in — but it means the gate cannot reach a clean round twice in a row without
intervention, and anyone who reads the first failure as a code regression will go looking in the
wrong place.

Two candidate fixes, neither applied here because they are the owner's call: build the release
binaries before any step that rewrites sources, or have SCION016 compare content rather than mtimes.
The second is the real fix — an mtime heuristic and a content-addressed build cache that hard-links
cannot both be right.

### Still open at close

Carried forward rather than silently dropped:

- **Never launched:** B3 (performance) and D1 (widget extension architecture). P7's performance work
  is therefore unowned as well as unmeasured.
- **Two unexplained test failures** seen once each under load, which C4's space diagnosis does *not*
  account for: `cache::tests::a_dry_run_foresees_what_is_left_when_units_share_files` and
  `scion_verify_screen_flag_boots_into_deep_linked_route`. D2 suspected the prune lock. Not reproduced
  since, and not closed.
- `persistence.rs` duplicated across both example apps and hardcoding `scion-kv.json`; `KvStore` does
  not fsync before rename; `.corrupt` files are never cleaned.
- Android `ScionSecureStorage.set` uses `apply()` rather than `commit()`.
- `scion-remote` exports no `build_app`.
- `~/.scion-gate/f7-targets.sh` still takes only its last command's exit status — the same defect
  B4 fixed in `f7-full.sh`, in a script nobody has fixed.
- Web still does not play `RollText`, edge back/dismiss gestures, or parallax stretch.
