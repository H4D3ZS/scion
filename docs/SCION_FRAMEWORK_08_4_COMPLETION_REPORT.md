# SCION-FRAMEWORK-08.4 — Comprehensive Application Quality and Framework Completion

**This milestone completes the framework rather than expanding it.** No broad expansion follows it. The
work is to close confirmed defects and finish accepting capabilities that already exist.

**Production readiness remains NO-GO** until native-device and distribution evidence exists. Nothing in
this report changes that, and no section should be read as doing so.

**Commit hashes** in this report are those of the development line. It was published as one commit on
30 December 2026, so most of them cannot be looked up in the public repository.

---

## 1. Candidate discipline — read before any claim in this report

Three distinct things are called "the candidate" in conversation, and conflating them is how a
verification series gets spent on the wrong commit.

| | Commit | What it is | What its evidence covers |
|---|---|---|---|
| **Frozen regression candidate** | `431a793` | Pinned in P9's own worktree (`t3/repeat-full-gate-verification`) | **That commit only** — and **it is red**, deterministically (see below). A round on it is a verdict on `431a793`, not on the project and not on anything committed after it. |
| **08.3 accepted work** | `c65eaee`…`431a793` | The closed 08.3 workstreams, accepted as engineering progress | Accepted **subject to final integrated verification** — acceptance is not verification. |
| **Integrated 08.4 candidate C1** | **`d2c3133`** — **not green** (see §1.2); C2 follows | Cut 2026-12-29 after P2-finish-2 and P7-finish-2 committed. Contains: `79be3d6` verify `requested_screen`, `fae28ec` cache test on post-dev, `d45e43c` provisioning flag + Xcode probe, `228e91a` RELRO rule, `e1535b5` recorder test mutex, `b4f3dfb` entitlements cache refusal, `4c84e0f` `AGENTS.md`, `c515edb` lab fixes + per-screen readers, `d2c3133` Android permission ladder, plus every 08.3 workstream | Gets **its own** cold and warm rounds in a fresh pinned worktree. P9's series certifies `431a793` only. Docs commits after `d2c3133` describe it and do not change its code. |

The directive is explicit: *"Do not treat the frozen candidate's gate as verification of subsequent
commits."* Every later section of this report must name which of the three it is talking about.

### 1.1 The frozen candidate was never gate-green — coordinator's defect

P9's round 1 failed gate step 14 (`run-tests.py --min 1000 -- --workspace --no-fail-fast`, exit 101)
on **one test of 2,176**: `release_tests::a_miss_builds_in_the_cache_and_the_next_ship_is_a_hit`. The
failure is deterministic — no clock, cache, shared unit or concurrency is on its path — and P9
declared it so before load or free space could be blamed.

**Cause.** `16cb7bc` (coordinator, 08:21:53, seven commits before the freeze) made `scion ship` refuse
a store-bound build whose `scion verify` could not run — the owner's audit ruling, applied to the
gate's two neighbours. The cache test ships `--stage production --static-only` on a sandbox app with
no dependency on `scion`: a store-bound build whose verify cannot run, i.e. exactly the configuration
the ruling forbids. `git log 16cb7bc..HEAD -- release_tests.rs` is empty: the guard landed and the test
contradicting it was never touched.

**How it was missed.** After `16cb7bc` the coordinator ran five test targets chosen by grepping for
`run_preflight|pre-flight release gate|NOT RUN` and reported them green — correctly. `release_tests.rs`
drives `ship` through the CLI binary and matched none of those strings, so it was never run. The
candidate was then frozen without a full-suite run. The one clean round previously treated as
evidence (`f1a9256`, 08.2) predates `16cb7bc` and was a round on a different candidate.

**Decision (the author's).** `16cb7bc` is correct and stays. The test is about the build cache — a
miss, then a hit — and nothing in it concerns the store gate, so it now ships `post-dev`, which
archives through the same `xcodebuild` path and is not store-bound; three literals follow
(`cache/ship/post-dev/ios`, `ScionOtaChannel` = `staging`, the status table). Production's channel
plumbing is covered at `release_tests.rs:1001`; the refusal itself is covered by
`store_audit_tests::a_check_or_a_verify_that_never_ran_is_not_a_pass_for_a_store_build`.
**What `fae28ec` also did, which this section omitted until A16 pointed it out:** only production
keeps `App.xcarchive` and its dSYMs (`release.rs:916`), so the test's two assertions on them — the
archive in the cache entry and `out/demo-1.xcarchive/dSYMs` — were **removed**, and no other CLI test
names the archive. **Production dSYM preservation now has no integration coverage.** The commit
message said so; the report did not. The author of the guard made that call; it is recorded here so
the owner sees it, and restoring the coverage (a production ship of an app the sandbox can verify, or
a unit test on the archive logic) is a named successor for A15/A12 — A12 separately found that the
real symbolication problem is dSYMs being overwritten later, which makes this coverage worth having.

**What P9's series now measures.** The pin does not move. Three rounds agreeing on a deterministic
failure is the honest repeatability result, and round 1 is being allowed to finish because its later
steps — four iOS release rebuilds and SCION016 provenance inside a worktree — are data nobody has.

**Counts from round 1, as P9 reported them:** discovered 2,188 · executed 2,176 · passed 2,175 ·
failed 1 · ignored 12 · test binaries 200 · **unfinished binaries 0** — no binary printed a
"running N tests" header without a result, which is the number that speaks to the silent-skip class.
The gate emits **48** stepped `=== exit` lines, not 46; `cargo fmt --all --check` is a recorded,
unstepped 49th whose 7,524 differences are the documented exception. 13 clippy steps took 3m20s; the
workspace test step ~11 minutes.

### 1.2 C1 is not green either — two causes, both new since `431a793`, both fixable without a build

C1-rounds, round 1 (worktree `e0a07c4`, code-identical to `d2c3133`; cold = no `target/`; standing
clean; no foreign builds; 3,333 s): exit 1, steps 14, 42 and 48 failed.

1. **Stale generated docs, deterministic by reading.** `ARCHITECTURE.md` and `llms.txt` lack the
   `android-contract-probe` crate and the current `scion-cli` API digest — `f2affbc` added a workspace
   member without `scion docs --write` (not `d2c3133`; corrected by C1-rounds). One cause fails three steps: `committed_docs_match_this_repository`
   (14), SCION013 (42 — **which then stopped `cargo_check` from running at all**), and the clean-tree
   step (48), because the gate's own `docs --write` rewrites both files. A stale document hid a check.
   The fix needs the CLI built from the commit being documented, so it lands with the next cut.
2. **`android-contract-probe::tests::route_ops_reach_the_frame` — a second test-isolation race**, new
   since P9's pin. `WANT_PUSH` is a process-global `AtomicBool` (`lib.rs:33`); the test sets it and
   `build_probe` takes it with `swap(false)` (`:508`); sibling tests also call `build_probe`, so one can
   consume the flag first — "the rebuild queued no PushRoute". The twin of `e1535b5`. Fixed on the
   branch the same way (every test in the module holds one mutex), unbuilt until the series ends;
   C1-rounds will measure its rate.

Step 25 passed in round 1 — one pass, which proves little about `e1535b5`; C1-rounds will run P9's
200-run test on C1's `scion-core` as well. `crates_read` is **35** (the probe joined) — `AGENTS.md`
corrected again. **C1 series final** (report `docs/evidence/framework-08/audit/c1-gate-rounds.md`, cherry-picked from
`t3/c1-gate-rounds`): three clean rounds on worktree `e0a07c4`, no foreign builds, free space never
below 30.8 GiB.

| | round 1 | round 2 | round 3 |
|---|---|---|---|
| state | cold, really compiled | warm | cold, restored from the shared cache |
| exit | 1 | 1 | 1 |
| failed steps | 14, 42, 48 | 14, 42, 48 | 14, 42, 48 |
| `route_ops_reach_the_frame` | failed | failed | **passed** |
| duration (busy machine, not comparable) | 3,333 s | 2,018 s | 1,507 s |

**Verdict: C1 does not pass the gate, and it is not repeatable.** The probe race fails **130 of 200**
runs (65%), 0 of 200 on one thread, 0 of 200 alone — a race between sibling tests, so the lock must be
held by every test that calls `build_probe` (it is: all four). **`e1535b5` is now supported by
observation, not construction:** under upstream stable, alternating in blocks of 50 on the same
machine, unfixed `431a793` failed 13 of 200 and C1 failed 0 of 200 (a 0/200 still allows a rate up to
~1.5%). With the docs regenerated, `scion check --strict --require-tools` passes including the
`cargo_check` the stale docs had hidden. SCION016 passes on a deleted-and-restored binary (same inode,
mtime and SHA-256). `unfinished_binaries` 0 throughout; `crates_read` 35. **Not proven:** no round has
run with both fixes in; the other test suites were not searched for the same race shape. **Docs
last:** `scion docs --write` after every other edit, since any public-API change makes them stale.
**C2** = C1 + the regenerated docs + the probe mutex, cut and labelled; Wave 2 lands on it; **C3** =
everything, and gets the full repeated series.

---

## 2. Evidence tiers — unchanged from 08.3 and still binding

`docs/SCION_FRAMEWORK_08_3_ACCEPTANCE_REPORT.md` §2 is the full statement. In short, on this machine:

- **No iOS simulator exists and creating one is forbidden.** No physical device of either platform is
  attached. Every iOS claim made **in this milestone** is compilation or code reading. Older iOS
  runtime evidence does exist in the repository — Simulator runs from 2026-12-25 and iPhone XR frame
  timings from 2026-12-11 — but the iOS host has had 29 commits since that Simulator build (A1), so it
  describes a previous candidate and is cited only as such.
- **Android has one emulator** (`scion_accept_api36`), so Android claims reach one tier higher. An
  emulator renders in software; its dropped-frame counts describe the emulator.
- *"Headless or web evidence must not be represented as iOS visual acceptance."* Static, headless,
  native-runtime and human visual acceptance are kept distinct and separately labelled throughout.
- *"Do not claim sustained 60 or 120 FPS without appropriate physical-device evidence."*

---

## 3. P3 — The verification contract: six states, not two

The recurring systemic defect of 08.2 and 08.3, stated once: **absence must never be represented as
success.** Every verification operation distinguishes six outcomes.

| State | Meaning | What it must never be reported as |
|---|---|---|
| **Passed** | Ran, and the property holds | — |
| **Failed** | Ran, and the property does not hold | Passed |
| **Unsupported** | Cannot exist on this platform or configuration | Passed, Failed |
| **Not executed** | Could have run, was not asked to or never reached | Passed |
| **Blocked** | Prerequisite absent — tool, device, permission, credential | Failed, Passed |
| **Inconclusive** | Ran, result not determinable | Passed, Failed |

Applies to CLI options, native SDK calls, platform capabilities, component contracts, motion APIs,
application routes, performance counters, release checks and architecture enforcement.

**Why six and not three.** Each collapsed pair has already cost this project a false green:

- `let _ = with_host(..)` at 29 Android `sdk::*` call sites collapses *failed* into *passed* — a
  `NoSuchMethodError` is discarded and `sdk::video::play()` returns as though it played; 37 runner
  methods were named by no test (counts separated by A1).
- `verified = verify["passed"] == true || verify["not_run"].is_string()` in `scion ship` collapsed *not
  executed* into *passed*, on the store path (fixed, `16cb7bc`).
- `scion check` returning `Skipped` for an unreadable workspace glob collapsed *blocked* into *passed*,
  so SCION026/027 never ran while the receipt said `PASS` (fixed, `400517d`).
- `booted_screen` written from the request collapsed *not executed* into *passed* with a green test
  pinning it (fixed — see 08.3 §4.13).
- A missing performance counter reading as zero collapsed *not executed* into a **good** value.
- A `Stepper` that was 0×0, had no role and mounted nothing passed **1,509 of 1,509 tests** — *not
  executed* as *passed*, across an entire component.

Typed representations replace string contracts where practical. Where they cannot — P6 established that
`flag_value(args, "--dir")`, `AuditViolation::new(.., "zero_area", ..)` and `jni_str!("scionVibrate")`
are keyed by strings with no type for the compiler to demand exhaustiveness over — the fallback is a
test derived from source in both directions, not a hand-maintained list. **No second verification
engine is introduced.**

---

## 4. P0 — Finishing 08.3's acceptance

*In progress. P2, P7 and P9 are running and are not to be interrupted.*

| Workstream | State |
|---|---|
| **P2** Android runtime verification | complete (`5824019`, `f3bd6e9`, `a9251fb`); ~2 min of lock work handed to a follow-up |
| **P7** Finance and Travel visual acceptance | matrix complete 53/53; verdicts in; lab fixes written, uncommitted — re-audit and commit handed to a follow-up |
| **P9** repeated comprehensive regression | **complete** — 4 rounds on `431a793`, report `docs/evidence/framework-08/audit/gate-repeatability.md` (`95c2ba3`, `371aea7`) |

**All evidence is preserved, including failed and void runs.** P9's round 1 is kept and labelled void
for two independent reasons: it began 1m50s inside P7's 08:41–09:02 build window, and an 8.1 GiB
`*/debug/incremental` reclaim at 08:40 put its cold/warm state outside the series it would have joined.
Declaring a round void *before* seeing its result is the method, so the result cannot bias the call.

**P9 round 1, final:** exit 1, 1,617 s, 48 stepped commands, one real failure (§1.1) and one
operator-induced clean-tree failure (a JDK probe run by hand in the worktree under the default Zulu 26
wrote `hs_err_pid3478.log`; the file is preserved under `~/.scion-gate/logs/p9-evidence/` and the
clean-tree check did its job). Steps 15–47 green. The four iOS release rebuilds were genuine source
rebuilds (7 and 6 crates), each followed by a 0.7–1.5 s no-op pass — the doubling working. SCION016
passed inside a worktree on 2 binaries, **without exercising the case the rewrite exists for** (P9's
caveat, kept). `layers saw all 34 crates` — `AGENTS.md` still says 32.

**P9 round 2 (warm, 585 s — 2.8× faster than cold): the gate is not idempotent, and the mechanism is
named.** Step 14 reproduced byte-identically (five identical observations now: two rounds, three
isolated runs). Then step 25 — `cargo test -p scion-core -p scion-layout` under upstream stable Cargo
in a fresh temp target — failed on `devtools::frame::tests::a_dropped_frame_keeps_its_cause`
(`frame.rs:474`, `left: "" right: "checkout"`), which was green in round 1. Not load (0.08 s of test),
not storage, not the shared unit cache (fresh target dir), not the Cargo fork (upstream stable), not
the JDK. **A test-isolation race:** `ROUTE` is thread-local (`frame.rs:73`) while the jank ring and
frame ids are process-global and `jank_detail` is keyed by frame id alone; the sibling
`a_dropped_frame_costs_little_to_record` commits frame ids 1–20 without a route, and the failing test
commits id 2 — inside that range — so under the right interleaving it reads the sibling's entry whose
route renders as `""`. The file's own comment at `:441` ("Other tests share the ring") shows the
sharing was known and the id collision unguarded. Two rounds on a byte-identical tree therefore
failed {14} and {14, 25}; the cold/warm axis the 08.3 brief described was incidental — the variable is
thread interleaving inside one test binary, which any round can lose. **Fix on the branch (not the
pin):** every test touching the ring holds a test-scoped mutex, so the interleaving cannot occur.
P9's two caveats stand: the race was not yet shown to fire at a measurable rate (25-run measurement
pending), and one new failure shows at least one other step is not repeatable, not that the rest are.

**P7 per-screen matrix — complete, 53/53 routes × 22 scenarios (headless, debug-build, lab-side
env-var readers).** Travel **25/27** pass (`journey-form`, `journey-form/1` fail); Finance **19/26**
pass (`lock`, `security-setup`, `dashboard`, `transactions`, `analytics`, `goal/1`, `calendar` fail).
Every failure is on a **non-entry screen**. The day before, both labs "passed `scion verify`" — on
Welcome. Nine screens nobody had laid out fail once the instrument looks; the labs did not get worse.
Three framework defects found from the web-host pass, none patched by P7, all routed:

| Defect | Evidence | Owner |
|---|---|---|
| web theme toggle is a no-op: `Guest::on_viewport` (`scion-wasm-abi/src/guest.rs:146-154`) sets the viewport and flushes without the `request_rebuild()` iOS (`app.rs:604-609`) and Android (`jni_bridge.rs:670-671`) issue when the app does not watch dark mode | a dark web screenshot taken via the toggle is a **light** screenshot with a dark label — only `prefers-color-scheme` + reload yields a real dark render; **evidence rule** | A6 (state) + A15 (web host) |
| `Theme::watch` / `Preset::watch` / `cx.dark_mode()` dead across all twelve examples — zero callers, one doc comment, one test | both labs' comments: "the whole tree is built for one appearance" | P6's census, A6 |
| unstyled `TextInput` paints the UA's white box on web: `otp_pin_input` (`scion-ui/src/controls.rs:289-334`) sets `color: transparent` and no background because `UITextField` is clear | Finance `lock` and `security-setup` show a white block over the slots in dark mode | A15 (web host) |

**P7's verdicts: Travel pass (two caveats, neither its fault); Finance no.** 1,751 findings in total,
and **902 of them are one `verify.rs` false positive**: `zero_area` flags any text leaf measuring zero
and does not distinguish text that is *deliberately* empty — four empty passcode slots × 22 scenarios
(88, twice) and eleven blank leading calendar cells × 22 (242, three times), exact counts, so the
arithmetic settles the classification. **Travel produced no finding in its own code on any of its 27
screens**; both its failures are the shared `calendar_picker_marked`, identical to Finance's
`calendar` down to the 242/134 split. Routed to A17 (verify): an intentionally empty leaf should be a
*distinct* kind, not exempted silently — an accidentally empty label is a real defect and must stay
visible. Further framework findings: **`SaveFile` has no wasm backend**, so Finance cannot finish its
own onboarding in a browser (A9/A15); **`TextStyle::capped` takes a Dynamic Type multiplier**, and
Finance passed point sizes at six sites (`capped(44.0)`, `capped(40.0)`…), each silently *removing*
the display role's 1.35 cap — the figures meant to hold still were the only text scaling the full 2.0×
(P7 fixed all six; Travel never calls it; an API that accepts a plausible wrong unit without
complaint is A6's to harden). **One lab finding no detector can see:** Finance's Back control on both
onboarding screens is labelled, hit-target sized, reachable — and inert. Travel's equivalent works
(444 → 307 nodes), so `pop` is fine on this host; cause uncharacterised pending a headless test. P7's
fixes (414 a11y labels, a badge, the "Accounts" target, six `capped` calls) are **written and not yet
re-audited**; the report says so rather than counting them as passing. Two near-misses P7 caught by
checking rather than reporting: a "missing" city title is a scroll-collapsing bar correctly at
opacity 0, and a tab tap that hit the label rather than the tab.

Open and deliberately uncharacterised until a build settles it: `router.pop()` does nothing on the
web host in Finance (`push` works). Verified by observation on web: Travel's parallax collapse fires
(compact title opacity 0 → 1 at scroll 420).

**P2 Android runtime verification — complete (`5824019`, `f3bd6e9`, `a9251fb`), all evidence
*emulator* tier, no frame timings reported.** Provenance first: the dex **in the installed APK** is
`09d359fe…f8f6b`, equal to `scion.lock`, so every observation is attributable to `b0bd820`; none of
the five Scion apps already on the emulator carried it, so nothing pre-installed was evidence.

Observed: **tag delivery 29/29** — every kind mounted exactly the Java class `component.rs` names, no
androidx, no `RecyclerView`. **Secure storage survives a real process restart** (pid 14569 → 16111);
`delete` returning void is confirmed, not fixed. **`.with_native_view` fires** (`hooks=1`). **`LazyList`
builds no rows** on a runtime — `works_on: Hosts::NONE` is true in fact, not only in prose. **A host
override contradicts the single-geometry-authority guardrail:** `probe.switch` asked for 143×88 px and
got **143×132 at y−22** — `ScionViewMounter.java:2944-2947`'s 48 dp touch-room arithmetic — so
`SetFrame` and the native frame disagree by 44 px and the contract records nothing about it (→ A3,
and the contract row must carry host overrides). **IME: mechanism passes, magnitude *inconclusive*** — a
non-zero inset reaches taffy on API 36 and the host padded 482 px against the system's 912 px. A7 later
showed the 482 is **not** evidence of under-padding: in P2's own view tree the probe's content was
already at its minimum height (1,722 px), and 2,340 − 136 − 1,722 = 482 — a correct 912 px inset would
produce the same frame. It stays *inconclusive* until `kb=` is read on the emulator, which the
installed probe can show without a new build (→ A7).
**Two silent `sdk::*` failures observed:** `haptics::impact` reported sent with an empty vibrator log;
`network::status` returned `is_connected: false` while the default network read `VALIDATED` (→ A3,
P4). **`sdk-browser` breaks Android packaging outright:** its `android_queries` fragment is merged
inside `<application>`, and the real `aapt2 link` fails — `unexpected element <intent> found in
<manifest><application>` — A14's inference confirmed and worse than proposed, with no test on
placement (→ A15).

**The headline is a gate defect in the six-state class.** An Android `sdk::*` call needs **two
independent switches**: the Cargo feature compiles the backend; `scion.toml`'s `[sdk] enabled`
declares the permission. Set only the feature and the call reaches Java, hits an undeclared
permission, and reports success. **SCION021 never compares the two lists, and with `[sdk]` empty it
returns `Skip::NothingToCheck`** — so that exact build passes `scion check --strict --require-tools`
and fails silently on hardware. *Not executed* reported as *nothing to check*, which reads as
*passed*. (→ A17 with A15: SCION021 must compare enabled features against `[sdk]`, and an empty
`[sdk]` with sdk features compiled is a finding, not a skip.)

**P2 corrected three of its own claims before reporting** — `scion ship` *does* merge sdk permissions
(`sdk_manifests`); the route ops never reaching a host is documented as intended (`MAX_PENDING_OPS`);
an app *can* read `keyboard_height` via `cx.viewport()` — and the last became a better finding:
reading it does not mark the node viewport-responsive (`node.rs:815-821`), so keyboard padding goes
stale, and `scion-ui`'s own composer has exactly that shape (`composer.rs:44,171`) (→ A6).

Not verified, named: exact geometry with the device's real 48 dp bottom inset (21/29 match; the
three container misses are arithmetically accounted for), bound-signal event round-trips, the
granted-permission path — all need ~2 minutes of lock after P9's window. Camera, location and
biometrics are **unsupported** on the emulator; `push::schedule_local` is **blocked** on the missing
permission. The probe's packaged manifest declares only `INTERNET`, `CAMERA`, `RECORD_AUDIO` — the
latter two from the runner template, used by nothing (A14's finding, confirmed from `aapt2`).

**P9 final — four rounds on `431a793`, the pin never moved.**

| round | state | exit | failed steps | wall clock |
|---|---|---|---|---|
| 1 | cold by absence | 1 | {14} + operator artefact | 1,617 s — **void** |
| 2 | warm | 1 | **{14, 25}** | 585 s |
| 3 | warm | 1 | {14} | 1,382 s |
| 4 | cold by deletion | 1 | {14} | 1,170 s |

Rounds 2–4 did step-for-step identical work and failed different step sets: **the gate is not
repeatable, and the candidate was never green.** Finding 1 (§1.1) is deterministic over five gate
observations and three isolated runs. Finding 2 is a **10% test-isolation race — 20 failures in 200
runs**, flat across the run; P9's first measurement read 0/25 because it was built with the wrong
profile, and it says so: "had I stopped there I'd have filed a real defect as unproven." Fixed on the
branch at `e1535b5`, not on the pin. Finding 3 was P9's own `hs_err`, preserved.

Brief items answered by experiment, not reading: **SCION016's restore case** — binary deleted, Cargo
restored it in 0.52 s *carrying its original mtime* (the exact false negative the rewrite removed),
and SCION016 accepted it ✅. **Rebuild vs reuse** — round 1 compiled (34.5 s / 30.1 s), but round 4
with `target/` deleted compiled *nothing*, restored in 0.33 s: 93 compiles cold versus 92 warm,
because the fork's shared cache makes a cold worktree a warm machine, so "the gate will rebuild them"
was true only of round 1. **`--require-tools`** demonstrated on the real project 3/3: same
`DEGRADED`, exit 0 without, exit 1 with. `unfinished_binaries: 0` everywhere; `crates_read` = 34. The
guard's mid-round evictions are **deterministic** — byte-identical across all four rounds, driven by
`bench.py` — not concurrency interference; the earlier reading (P7's, accepted by me) is withdrawn.
`selftest.sh` confirms 45 commands propagate; all ten Python scripts the gate calls propagate.

P9's twelve unverified/unsupported items are in its report; the ones that bound every later claim:
`scion verify` audits one screen; `--screen` inert end-to-end at the pin with `booted_screen`
recording it as honoured; SCION021 skips the configuration that fails on hardware; `scion check` passes
on a dirty tree; `run-tests.py` records no per-binary timing so a silently crashing child is
**unattributable**; `exit 75` never fired so the storage path is unexercised; device, simulator and
browser behaviour are wholly outside the gate; durations are not comparable between rounds. **These
rounds certify `431a793` and nothing after it.** All twelve logs are preserved under
`~/.scion-gate/logs/p9-evidence/`.

**A16 (SDLC methodology profiles, `5ab3fec`, `07f0bf1`).** Six methodologies share eight kinds of
JSON record under `docs/sdlc/`, outside every crate; a profile only decides which are mandatory and in
what order, so switching moves nothing; a `starter` app keeps one file per story; the only new surface
is `scion new --methodology`; and `approved`/`accepted` **cannot be typed into a record** — they are
computed from an SSH signature by a listed approver, so an agent cannot self-approve. Would the records
have caught this milestone's three failures? The never-green frozen candidate: **yes**, at the freeze,
by comparing two commit ids, if the freeze is recorded as a release. The inert `--screen`: **only with
a new rule** — the result must differ from a run without the flag — and A16 tried that rule on P7's
reports: it accepts all 51 non-default routes, proving "not the default screen", not "the right
screen" (the honest limit, stated). "Passed `scion verify`" meaning one screen: **yes**, if the
requirement says "every route". Two corrections accepted: the layer rules are not the only mechanism
that could carry an approval gate — test receipts, `scion knowledge evaluate` (which already refuses
edits to its own judges and existing tests) and `AuditPolicy` fit better; and 08.3's §4.5 wording that
entry 0011 named a test "never written" is wrong — the test existed from 23 December, `03b8c9e` removed
it, `400517d` restored it 73 minutes later. Defects found and routed: **`ReceiptStore::passing`
ignores failing runs on the same commit** (`receipts.rs:317`) — rerunning a flaky test until it passes
counts as proof, the six-state defect in the evidence store itself (→ A17); **`scion skills install`
overwrites a team's `AGENTS.md` without checking** (`skills.rs:405`) (→ A15). Three questions for the
owner are listed with the rulings below. Not grounded: no directive text is in the repository; what
Daedalus Studio needs is unknown (a 0.1 draft with four questions); signing was tried on macOS only and
shows tampering without stopping someone holding the owner's shell — the real boundary is where store
credentials live.

**A11 (APNs and Apple system services, `8eeea25`, `db6adb9`, all code-read at `a268201`).** Thirteen
push defects on iOS; the ones that matter: **the notification delegate is set when the first scene
connects, after launch has finished**, so the response a cold-launch tap carries is never read
(Apple: the delegate must be set before launch finishes) — *inconclusive* until run; **taps never reach
the router** although the router's own comment says notifications belong in `handle_deep_link`;
`install_remote` is ignored on iOS too (twin of A14's Android finding); `register()` returns `Ok` and
a registration failure goes to an event nobody reads; `schedule_local` returns `Ok` when permission was
refused; **the Cargo feature without `[sdk] enabled` leaves out the push entitlement silently** — the
iOS twin of P2's SCION021 two-switch gap; an embedded Scion screen replaces the host app's
notification delegate. **The push entitlement goes wrong both ways:** the SDK module says
`development` and seven catalogue plugins say `production`, and the first value read wins, so adding a
push plugin changes which APNs environment the app is signed for; and A12's "the direct path is not
affected" has an exception — re-signing a cached build fell back **silently** to the hand-written
value when `codesign -d` failed (`release.rs:904`) — **fixed at `b4f3dfb`**: a dev build now carries a report note, a store-bound build refuses to cache on the guess; four ship test targets green, 74 passed. A11's contract: **nobody writes the value**; it comes
from the provisioning profile and is read back from the finished package, which `scion deploy` already
does. Corrections to the brief: an Apple-silicon Simulator on iOS 16+ **does** receive real pushes
from Apple's development servers (three of our own docs say it cannot — doc sweep); `LifecycleEvent`
is the wrong type to extend for launch reasons because it drops repeats and carries no payload — a
separate `LaunchReason` is proposed to A7; `POST_NOTIFICATIONS` *is* declared, but only when `[sdk]`
enables `push`. Rulings: the Swift decision affects only widgets, Live Activities, Dynamic Island and
App Intents — nothing in ordinary notifications; the **extension target** is a separate gate and rich
push waits on it; A11 would settle that first. 24 planted faults are defined, 16 host-runnable, none
run — they need the implementation first. Backend contract matched to A10's `server-contract.md`
while uncommitted; the two keep **separate environment fields** because TestFlight buys in the sandbox
store but receives production push. A11's recommended start: the entitlement rules (A15 with the
coordinator) and the tap-to-router link — both host-testable.

**A10 (StoreKit and commercialisation, `f1e7df0`, all code-read).** **No purchase can be made with
Scion today, on any path.** Of 37 capabilities: 2 verified (both plumbing, tests not run), 3 partial,
7 defective, 18 missing, 5 delegated, 2 unsupported. The build order is in its `gap-matrix.md`.
**It reframes the Swift ruling:** the pending question is about Swift *in an app* (widgets); StoreKit
needs Swift in **one framework crate**, with the app staying Rust — a materially smaller question that
has not yet been put to the owner. Corrections to the brief: StoreKit's own verification always
answers verified or unverified, so it is *passed*/*failed* — only the server check can be *blocked*
offline; most purchase flows do **not** need a phone — `StoreKitTest` ships for macOS, so the adapter
could be tested on this Mac with no Simulator or account (*not executed*, not *blocked*); receipts are
the old model, the unit is a signed transaction. Corrections to A14: an unofficial RevenueCat crate
exists; the missing launch hook does not hold up a first version. Defects read in Scion's code, routed:
**`is_transient` marks an unclear purchase as retryable, risking a second charge** (`error.rs:40`; → the
StoreKit implementer, and a blocker for any real purchase path); **the plugin mock answers
`{"ok": true}` to a purchase nobody scripted** (`client.rs:120`; absence as success, → A17/A14); the
`storekit2` catalogue entry has no way to finish a transaction (`catalog.toml:88`); the `lemon-squeezy`
entry unlocks software with licence keys on iOS, which guideline 3.1.1 forbids (→ A14 catalogue); `scion
plugin new` writes Swift and Kotlin files that `scion check` appears to refuse (read, not run; → A15);
`scion docs --task` offers Stripe and IAP plugins with no word on when each is allowed (→ A18). From
Apple's documentation: a refund does not always end access — revocation reason `2`, added this month,
means an upgrade into a bundle; notifications can arrive ~157 hours late, so the backend must order by
Apple's signed date. Can start without the Swift answer: catalogue fixes, the typed contract with a
fake store, the host bridge (needs A14's design and A2), and Apple Pay.

**A13 (Android commercialisation and distribution, `339c330`, all code-read).** **No Android commerce
works today, and nothing has ever been uploaded to Play.** Three findings need no ruling, library or
account and come first: (1) **secrets are backed up without their key** — no Scion manifest sets backup
rules, so after a user moves to a new phone `SecureStorage::get` returns an error for every stored
value; read through the whole chain, no restore run (→ A3 for the runner manifest, A9 for storage —
this is user data loss by default); (2) **the `[sdk]` permission gap has a live instance:**
`scion-remote` compiles in the camera feature with no `scion.toml`, so its QR scanner has no `CAMERA`
permission; and `cargo tree` reports each app's real SDK features, so SCION021 can compare *facts*
rather than text (→ A17, the fix design); (3) **notification taps carry nothing** — even Scion's own
notifications open the app without a destination (the Android twin of A11's iOS finding; → A3/A11).
Blocking billing or push later: **Play Billing depends directly on `androidx.core` and
`androidx.activity`**, so a ruling of "no androidx in any app" removes Billing, FCM and Play Integrity
and leaves passkeys only an experimental platform route — A13's recommended wording is in the rulings
table; **Scion's own checks would refuse correct builds** — SCION016 rejects class loaders Google's
libraries use (read, no dex built), and the new 16 KB check (`228e91a`) rejects a native library FCM
brings in, which looks safe but fails Google's written formula — **raise the dependency, do not loosen
the check**; `singleTask` launch mode closes every screen above the activity, which can include the
purchase sheet (inferred). Corrections to the brief and to earlier reports: FCM registration tokens
are deprecated, the contract uses installation IDs; the command is `scion add`, not `scion sdk add`,
and it sets one switch and only *prints* the other; the manifest leak P2 saw was in a script-packaged
probe — merging the `.aar` into a real host app has never been run; the browser `<queries>` entry
should be **deleted**, not moved (Google says it is not needed); **passkeys should use Google's
library, not the platform API A14 recommended**; Play Integrity matches App Attest in purpose,
hardware key attestation in mechanism. Could not assess without a Play Console account, a Firebase
project, a phone, or a build.

**P2-finish (`d2c3133`, emulator tier) — the permission ladder, observed.**

| | undeclared | declared | granted |
|---|---|---|---|
| `haptics::impact` | **failed** — returned `()`, no vibration logged | passed | passed |
| `push::schedule_local` | **failed** — `Ok(())`, nothing posted | **failed** — `Ok(())`, nothing posted | passed — notification 4242 recorded |
| `network::status().is_connected` | **failed** — `false` with an active default network | passed | passed |

P2's finding is confirmed with one addition: **for notifications, declaring the permission is not
enough** — `schedule_local` returns `Ok(())` with nothing posted until the user *grants* it, while
`permission_status()` correctly says `Denied`. The call and the status disagree, and the call is the
one an app acts on. Bound-signal events reaching Rust (switch, slider, text input, submit, rich text):
**passed**, all five; on-screen-keyboard composition and rich-text submit: *not executed*. Geometry
with the real insets cleared all three container mismatches; **the only real host override remaining is
the Switch's 48 dp touch height**; the rest are text sized by the mock measurer and the buttons under
it. Like-for-like counts corrected: P2's "21/29" counted width and height only — sizes 21 → **24/29**,
whole frames exact 14 → **17/29**; the fixture now has 30 nodes (a readout was added). WebView: page
content visible (*passed*); the rows before it and the dark backgrounds render light grey (*failed*);
whether the WebView causes that is *inconclusive* — one image, no comparison run. Not interpretable
from the evidence: `network::status().kind` read `Cellular` then `Wifi` on the same network id; the
`SecurityException` P2 blamed for silent haptics is in no log, so that cause still rests on reading the
code; the permission-run driver script is not in the repo; `mount.log`/`events.log` record no APK
hash. P2's mid-edit files were coherent and kept.

**P7-finish (`c515edb`) — the re-audit, headless debug tier, detector unchanged.** Same 53 routes,
same 22 scenarios, evidence in `labs-verify/after/`. "Unexplained" is the raw count less the 902
empty-string `zero_area` findings, which still count and still fail their routes until A17 changes the
detector.

| Lab | pass before → after | raw before → after | unexplained before → after |
|---|---|---|---|
| Travel | 25/27 → **25/27** | 752 → 752 | 268 → 268 |
| Finance | 19/26 → **20/26** | 999 → 567 | 581 → 149 |
| Both | 44/53 → **45/53** | 1,751 → 1,319 | 849 → 417 |

Finance `transactions` 370 → **0** (pass); `dashboard` 66 → 4; `analytics` 8 → 8; `goal/1` 3 → 3;
`lock`/`security-setup` 88 → 88 (all explained); the three calendar routes 376 → 376 (242 explained,
134 real `touch_target_too_small` in `scion-ui::calendar_picker_marked` — 126 of them day cells **39 pt**
wide at 320 pt against a 44 pt minimum, 33 of those blank inert slots; the other 8 most likely the
previous/next month buttons, worked out from source and not covered by the diagnostic). Lab tests:
246 passed, 0 failed, 1 ignored across 21 targets. By kind: `missing_a11y_label` 414 → **0**, `text_truncation` 12 →
**0**, `touch_target_too_small` 405 → 402 (all `scion-ui`'s calendar), `horizontal_overflow` 6 → 4,
`zero_area` 914 → 913 — **the same 902 explained, 11 real**: words-bearing texts squeezed to zero
width at 320×568 @ 2.0× (`dashboard.rs:260` category names starved by the figure beside them,
`goals.rs:128` a row with no width bound, and the `donut_chart` legend at `scion-ui/src/charts.rs:490`
starved by the 180 pt ring Finance asks for). A person on a small phone with large type does not see
which budget a figure belongs to; those are not the false positive. No route got worse; all 432
findings that went were Finance's. **Verdicts stand: Travel pass; Finance no** — six routes still
fail, two in `scion-ui` components (calendar, donut legend), the rest in the lab. The lab-side
`SCION_INITIAL_SCREEN` readers and the Travel plate-name fix are disclosed in §6.4 of P7's document as
changes made to make the instrument work, not to flatter a result.

**W21 (PhonyCode architecture and SDK management, `0074d61`, read from code, licences and
documentation; nothing seen on Windows or a phone).** **The addendum's premise meets a licence wall
before it meets a technical one.** W21's reading — an engineer's, not legal advice — of Apple's Xcode and
SDK agreement (§2.5, §2.7) and the Developer Program agreement (§2.6, 29 Oct 2026): Apple's software
may not be installed, used or run on a non-Apple computer, *"or to enable others to do so"* — and that
last clause reaches `scion sdk import-ios` itself. **BYO-SDK does not help; WSL or a separate PhonyCode
process does not help** — the restriction is on the computer. W21's recommendation: **off a Mac, linking
answers *blocked* until Apple agrees in writing.** The same agreement bars running iOS on non-Apple
devices, which reaches W23 (Rax-vPhone) and W24. Seven questions for the owner are in the licence
matrix §6. **What a PC can still do:** `rustc` produces a static library for `aarch64-apple-ios`
without the SDK and a Mac links it — Scion's Xcode path already links such a library; one experiment
would confirm it. Framework matrix: **0 rows Windows-native, 35 need remote macOS compilation, 6
unsupported or unverified.** Technical findings: the existing Windows link should fail from source
(clang passes `ld64.lld` a version flag it does not implement; the `rust-lld` fallback refuses to run
under that name — confirmed here). **Two false-success defects that affect Macs too:** `scion phonycode
build --app X.ipa --p12 …` **exits 0 without signing anything**, and `phonycode doctor` **exits 0
whether or not the toolchain is ready** (→ A15; both host-testable; the first is a signing-path
*not executed* reported as *passed*). Corrections to the brief: `scion build --ios` already exists;
`scion ship --cloud` runs a VM on the same Mac so a PC cannot use it; xtool supports Windows only via
WSL; `xcross` claims native Windows but is AGPL-3.0 — read, copy nothing; the five capability classes
conflated where a framework is built with how it is accepted, so the matrix gives one build class per
row and acceptance its own column; A10's prebuilt Swift archive saves the Swift *compile*, not the
final link, so it does not open Windows — it still supports Swift in one framework crate.
`docs/IOS_DEPLOY.md:5` claimed iOS deployment works from Windows and Linux; no such run is on record
— corrected in this commit.

**A7 (lifecycle) and A8 (architecture) — written, not compiled; both holding for C1.** Both sessions
ended after the write phase, so each is relaunched as a build-and-commit pass once C1's series finishes.
**A7** (`4bc045d` docs; code uncommitted in the shared checkout across `scion-core`, `scion-ios`,
`scion-android`): a `LaunchReason` path — links and notification taps on both platforms take one route
into the router behind the sign-in gate, each tap counted once, with **no change to the router**; iOS
notification delegate and background-task handlers installed *before* launch finishes and a host app
keeps its own delegate; an embedded screen can open more than once; universal links handled; Android
destroys its Rust runtime with the activity, a theme switch no longer turns an embedded screen into
the main app, insets include the camera cutout and the pre-Android-11 keyboard; auto-dispose (closing
a screen cancels its timers and play-end callbacks; `cx.own(value)` ties a device subscription to a
screen); a register-once/finish-once background-task core with `BGTaskScheduler`. Not done: Android
background jobs were **blocked on a manifest entry in `ship.rs`** (coordinator; `design.md` §5 names the
line) — **unblocked, written not built:** a `background-tasks` sdk module (`sdk_modules.rs`, feature
`sdk-background-tasks`) whose declaration emits `<service android:name="dev.scion.runner.ScionJobService"
android:permission="android.permission.BIND_JOB_SERVICE" android:exported="false" />` through the
existing synthetic-manifest path, so only an app that declares the module gets the service; a new
`android_components` field carries it, with a test; compiles after C1. **While wiring it: the root
cause of the `sdk-browser` packaging failure** — `SdkModule.android_queries` fragments are merged into
`<application>` (`manifests_for` maps them to `activities`), so a `<queries>` entry can never land where
`aapt2` expects it; routing them to `<queries>`, or deleting the browser entry as A13 recommends, is
A15's; the service answers *unsupported* until built; release crash reports belong in the panic hook (`crash.rs`
untouched); audio interruptions, thermal, silent push and background transfers audited, not built.
**Two hazards A7 flagged:** its uncompiled edits sit in the checkout A17 and A6 build from, so it is
cleared first or together; and **the runner's Java is newer than the pinned `classes.dex`, so Android
packaging from this checkout refuses until the runner is rebuilt and re-pinned.** Real iOS behaviour
(cold taps, scene disconnects, background tasks) needs a phone.

**A8** (`3858d95` docs; code isolated as `~/.scion-gate/a8-architecture.patch` and in its own worktree
so a compile error of its could not hit the others' first build — the right discipline). Audit: *"ahead
on architecture rules" was true of three layers, not seven* — the domain rule says "no IO" yet
`std::fs`, `std::net` and `std::process` pass; UI state and repository interfaces have no layer; a
server can link the UI framework through an `infra` crate; P0-GATE's two closures hold by reading,
with one gap left on purpose (a platform binding behind an outside package passes). Written: three new
layers (`ports`, `state`, `contract`) — 81 layer pairs, 46 refused, **every one planted in a generated
app**; module-level layers so state and screens separate without extra crates (reads source text, so
macro-written names are not seen); **SCION029** module cycles and **SCION030** file length, checked only
where a project sets a limit; `starter`/`standard` generate exactly what they did (a test pins the
`starter` file list); both directive properties as tests — the domain's tests run with every other
crate deleted, and nothing from the UI is in what the server is built with. Corrections: layers live in
`context_layers.rs`, not `layers.rs`; new rule codes must be listed in `check.rs`; the labs cannot be
fully separated by declarations (Finance's store calls the keychain module directly, Travel's UI calls
the disk reader — A19's code); the profiles do not make A13's camera gap unlikely, A17's comparison is
the fix; a Kotlin or Swift server cannot live in this repository because SCION004/005 refuse those
files. **Approved:** A8's small edits in `check.rs` (two new rule rows, two reworded, one name list —
disjoint from A17's SCION021 rows), `context_layers.rs`, one line each in `context_scope.rs` and
`project_docs.rs`, the expected values in `p0_receipt.rs` and `d2_layer_tests.rs`, and regenerating
`ARCHITECTURE.md`/`llms.txt` in the same commit so SCION013 holds.

**A17 (comprehensive verification) — written, not compiled; stopped before clearance; backup at
`~/.scion-gate/scratch/a17/a17-uncompiled.tgz`; relaunched as A17-build after C1.** Written:
`Route::every_route()` returning fixtures for signed-out screens, modals, deep links, empty/loading/
error states and device-only screens, implemented by both labs in place of their hand-kept lists; the
code that opens a declared route or lifts the auth gate **exists only in debug builds, with a
release-only test**; `scion verify` **opens every declared route by default** and confirms each from the
visible screen container in the mounted tree — never from the request or the router's own state;
`--all-screens` fails an app that declares no routes; each screen starts from a clean data directory
(runs used to share `~/.scion/app-data`); **14 planted faults behind a clean launch screen**, with the
test expecting the full run to catch each on its own screen and the launch-only run to find none and
say it looked at one screen; receipts: a pass and a failure of the same test on the same commit are
*inconclusive*; SCION021 compares what `cargo tree` says each app compiles against `[sdk]`, and counts
as *not run* when Cargo cannot answer; **23 scenarios, adding dark mode at the default text size**.
Two deliberate departures, both accepted: **empty text is not assumed intentional** — P7's proposed
exemption would also have hidden missing names, so a blank must declare itself or it still blocks; and
`--screen` on the bundled reference app now fails as *unsupported* instead of passing by auditing the
launch screen. **Consequences to expect on first build:** `scion ship` will stop on a fault on any
declared screen with no change to `ship.rs`, so **both labs will fail preflight on the faults P7
recorded** — the honest number, and the directive's intent; **SCION021 will fail the repo-root gate**
because `scion-remote` and `android-contract-probe` compile sdk features with no `scion.toml` —
coordinator adds both declarations (A13 found the `scion-remote` camera instance); enabling `browser`
still breaks the Android build on the misplaced `<queries>` entry, so SCION021 only warns about it
(A13: delete the entry). A17 also edited `scion-ui` (two exports; hiding the passcode boxes from
screen readers), `main.rs`, `help.rs`, `mcp.rs`, `diagnose.rs`, `docs.rs`, skills docs, `Cargo.lock`.

**A6 (state management) — written, not compiled; WIP commit `864b5b0` in its own worktree
`~/.scion-gate/wt/a6-state` on `502a1a0`; shared checkout untouched; stopped; relaunched as
A6-build after A7-build commits.** Three corrections to the brief, each of which would have become a
defect if followed: (1) **fixing only the web theme toggle would have caused data loss** — all three
hosts answer a light/dark switch with an *empty runtime*, losing the route, tab, half-typed forms and
running requests; adding the missing `request_rebuild()` alone would have brought that to the web, and
on iOS it may already happen on every trip to the background because UIKit flips the appearance for
app-switcher snapshots (inference, unobserved); (2) the composer must **not** follow the keyboard — its
one caller already sits in a screen that makes room, so following would pad twice; (3) `Theme::watch`
could not become the default — components take `Theme` by value, and one call anywhere switched off
the rebuild for the whole app. Fixes written: the dead `watch`/`dark_mode` API **deleted**, with an app
rebuilt over its existing state through a new `Runtime::successor()`; the web toggle rebuilds the page
and keeps state; `patch.viewport()` is tracked and the screen alone owns the keyboard inset; `capped`
becomes **`max_scale`**, values outside 1–4 panic in debug and are ignored in release. Also found and
fixed in queries — the six-state defect in async form: an old answer could overwrite a newer one; a
cancelled load stayed "loading" forever; a failed refresh looked like success; a retry button had no
way to retry. Every request now has a number, a deadline and a typed `Failure`, `QueryState` unchanged.
**DevTools printed the text of password fields** (fixed); **`scion mcp` prints passwords** (left to its
owner, A18/A15 — a security defect). Declined, with reasons in the design note: multi-signal
transactions, a dependency container, query keys. Optimistic updates added (`Query::change`), unused
yet. **Decisions taken:** `hosts.patch` (a few lines in each phone host so iOS and Android stop losing
state on an appearance switch) is applied by A6-build after rebasing onto A7-build's commit — A7-build
is told not to touch appearance handling; `apps.patch` is **approved** for A6-build to apply to Finance,
Travel and the gallery, which force light or dark by writing into the viewport and so make the host
rebuild the app on every viewport report (on Android, every keyboard event) — recorded for P7/A19.
Left to owners: list and sheet heights after rotation; docs that teach an endless load.

**Hardware hold, 2026-12-29 17:35.** The Mac read 3% battery on a 15 W adapter, "AC attached; not
charging", and fell to 2% while nearly idle. A multi-hour build sequence would shut it down with three
workstreams' edits uncommitted. Every uncommitted edit in the checkout was written to
`~/.scion-gate/scratch/wip/main-checkout-173538.patch` and synced; the idle emulator
(`scion_accept_api36`, ~13% CPU) was stopped — the AVD and the installed probe persist on disk, and the
next Android workstream re-boots that one AVD. **All builds — the two coordinator fixes, the four
Wave-2 build-and-commit relaunches, C2 and C3 — are held until a stronger charger is attached or the
battery is seen charging.** This is a hardware blocker in the directive's sense and is escalated.

**Resumption, evening of 2026-12-29.** Battery recovered to 28% and rising on the 15 W adapter, and held
at 28% through a full `scion-core` compile, so builds are power-safe at this level and the fixed
sequence resumed. **First build: `scion-core` does not compile with A7's uncommitted code**
(`lifecycle.rs:93`, `match` arms of incompatible types) — the coordinator's two test targets stopped
there before reaching their own code, exactly as the inventory predicted. **A7-build** launched and
fixed it in one line; host `cargo check` of the three crates is green and its tests are running. A7-build
also caught two defects in the coordinator's `background-tasks` module before it was ever built:
`dev.scion.runner.ScionJobService` does not exist (the name lived only in `sdk_modules.rs` and docs,
so an app enabling the module would ship a `<service>` pointing at nothing while `background::request`
still answered *unsupported*), and the iOS feature reached an empty `scion-platform` feature instead
of A7's `background` feature. **Held back**: the module's Android half is emptied and its summary says
Android is unsupported until the runner's `JobService` and `android_entry!` launch hook exist — routed
to **A3**; the iOS feature line is corrected after A7-build commits (same file, one partial stage at a
time). Also written, unbuilt: **the owner's §6 ruling in `release.rs`** — an artifact that turns out to
be signed with a distribution certificate while the pre-flight ran with advisory checks is **refused**
(the artifact stays on disk, the build does not report success), with a pure
[30 December: the refusal is asked on the staged path only, plain `scion ship` is not covered, and the
artifact stays on disk only after a first Xcode export or the direct packager; review of C3, findings 2
and 3]
`AuditPolicy::strict_checks_owed(state)` and a unit test over all five signing states. Launched under
the rulings, write-first with builds on clearance: **A15** (phonycode false-success, `<queries>` routing,
AAR manifest, `AGENTS.md` overwrite, web UA box), **A14-bridge** (the owner's priority: the Rust↔native
plugin bridge); and research **W22, W23, W24** within the compliant scope.

**A15 (developer tooling) — written, not built; notes `9e03e51`; code uncommitted with a backup at
`~/.scion-gate/scratch/a15/a15-unbuilt.tgz`; stopped; A15-build follows A17-build (both edit
`scion-cli`).** Written: `phonycode build --app X.ipa` answers *unsupported*, exits 1 and says how; after
any build it checks the app was signed and the `.ipa` exists; `phonycode doctor` answers *blocked* and
exits 1 naming the fix; **off a Mac, `phonycode build`, `phonycode run --package` and `scion build
--ios` answer *blocked* before looking for any tool and never suggest an SDK** — including signing
without linking, pending W21's open question 4; Android `<queries>` fragments get their own field and
merge into one `<queries>` block, and the browser entry is **deleted** (Google's page confirms A13);
`skills install` leaves a team's `AGENTS.md` alone and writes `AGENTS.scion.md`, saying so; the web
`TextInput` is clear and borderless until styled, in both web mounters. **Brief correction:** the
template `AndroidManifest.xml` could not simply be fixed — three packaging scripts use it as the
reference app's manifest — so a separate **`library-manifest.xml`** now serves the `.aar`, as A13
recommended; `aapt2 link` accepts it with no permissions and no launcher activity (executed), and the
runner digest still yields the pinned value (executed). Small edits outside A15's list followed:
`build-android-runner.sh`, `android-runner-digest.sh`, `sdk.rs`. **For A7-build before the rebuild:**
the build script does not list `ScionInsets.java` or `ScionLaunch.java` (relayed). **Found for A15-build,
approved:** `scion run --ios`, `scion deploy --ios`, the MCP deploy tool and `scion build --release
--platform ios` still try to link off a Mac (one check in `prepare_phonycode_env` stops all four;
`ship_ios` needs its own); `scion deploy --ios --sign-only --app X.ipa --p12 …` still exits 0 without
signing; `sdk import-ios` still works on a PC and `sdk ios-status` always exits 0; `docs/IOS_DEPLOY.md`
and `skills/scion/references/ios-deploy.md` still tell PC users to bring an SDK.

**W23 (Rax-vPhone contract and Windows DX, `ff0d64d`, `1d9151c`; contracts only, no external code
opened; every Windows and device row *not executed* or *blocked*).** **Needs action first: Scion
already does what the ruling blocks.** `scion devices --ios`, the deploy paths and the three
`scion_ios_*` MCP tools probe `127.0.0.1:1339` for a virtual iPhone; a virtual iPhone that answers
becomes the **default target** when no USB iPhone is attached (`target.rs:351`); the docs, the shipped
skill and a page on the public website promote it. A contract does not stop this — the smallest code
fix is §6 of the contract and goes to **A15-build** as its first item: the virtual target answers
*blocked* with the reason and is never the default, in a reviewed commit. Other findings: a **Windows
checkout** has 96 symbolic links and no `.gitattributes` — with links off, `classes.dex` checks out as
48 bytes of text; with line-ending conversion on, the runner source digest no longer matches
`scion.lock`; **false passes on Windows** (read, not run) — `scion check` misses SCION009, 011, 012 and
part of 010 because it looks for `/` in paths written with `\`, and `scion doctor` treats a disk it
cannot measure as having unlimited space (*inconclusive* reported as *passed*); hot reload off a Mac
is plausible — a Mac builds and signs once, the PC sends each edit over the cable with no SDK, and
only `iproxy` is missing on Windows, replaceable by the `idevice` library Scion already links
(inferred). Corrections: `scion devices --ios` and `scion dev --device ios` already exist, so no second
spelling; "Scion needs no change if execution is authorized" holds for the interface only — the policy
row that blocks it must change in a reviewed commit. The shared target contract matches W22 (confirmed
by W22). **Owner questions:** does the block also cover a virtual iPhone *on a Mac* (W23 assumed yes)?
may a Windows CI job be added (it would exercise the CLI faults using nothing on this Mac)? **For
counsel:** may the existing virtual-iPhone client stay in a published crate if nothing can reach it —
deleting it is the cautious choice.

**W22 (physical iOS device provider, `7897a8e`, `17ec0de`; all mock rows *not executed*, all real-phone
rows *blocked*).** From Scion's code at `9e03e51`: **`scion deploy --ios --launch --logs` should fail on a
phone after launching** — the connection dies with the async runtime that opened it, so the log step
errors (`ios_deploy.rs:143,703,736`); **every phone problem becomes one untyped error string**, so the
six states cannot be reported, and `scion devices --ios --json` prints `[]` and exits 0 when the USB
service is missing; with no USB phone, a lone virtual phone or booted Simulator becomes the default
even if an iPhone is present over Wi-Fi (W23's V2, confirmed); an already-signed `.ipa` is refused
unless `--no-sign` — yet installing one is the only iOS deployment a PC may do. From the libraries: the
pinned **`idevice` 0.1.68 accepts any device TLS certificate** (fix merged 2026-12-28, unreleased), so
the contract blocks network devices and allows USB; keep `idevice` (MIT), do not link or copy
`pymobiledevice3` (GPL-3.0); Apple's documented tool is `devicectl`, Mac-only; all these libraries rest
on reverse-engineered protocols (inferred). Corrections: **Developer Mode off blocks *launching*, not
the device** — Apple says installing a development-signed app is one way to make the switch appear, so
refusing the install could lock out a PC-only developer; and **"deployment on record from macOS" was
true of `devicectl`, not of `scion-ios-deploy`** — no run of the crate itself on a phone exists, and
`IOS_DEPLOY.md:5` is corrected again in this commit. **Vocabulary conflict settled by the coordinator:**
an expired provisioning profile is ***blocked*** (a prerequisite that lapsed), as W21 had it — not
*failed* (A12, W23) — because the artifact did nothing wrong and the remedy is outside it. W22 and
W23's contracts touch one shared trait; both changes go to one owner (A15-build). First fixes, none
needing a phone: the log failure, then D3, D7, D8, D12 of the spec.

**W24 (Apple compatibility, licensing, remote macOS, `6a3de2d`; terms, documentation and code at
`dd78a10`; engineer's reading).** Clauses W21 did not report: **the remote provider must be the
developer's own Mac or one leased for their sole use** — Program agreement §2.9 bars a third party from
submitting to the App Store or using TestFlight for a member, §5.1(d) bars handing distribution
certificates to one; **written permission may not suffice for linking on a PC** — Xcode §2.7 has no
"unless permitted in writing" exception, so it may take an amendment; **the macOS licence also bars
virtual iOS on Macs**, not only PCs (answers W23's first owner question in the affirmative, pending
counsel). App Store Connect API: nothing found limiting it to a Mac, one clause (Program §2.8) for the
lawyer; **uploading does not strictly need a Mac** — Transporter runs on Windows but needs a file only
Xcode exports, which Scion does not request; Apple's two requirement pages differ today (only one lists
the April 2027 iOS 27 SDK rule), so the designed check reads both and answers *inconclusive* if either
changed; Xcode Cloud can be driven from a PC but its first workflow needs Xcode on a Mac. From the code:
**no extension target can be built on any host** (the generator writes a single app target); A12's dSYM
loss and unchecked SDK version remain; **the blocked workflow is still offered** — `IOS_DEPLOY.md:142-207`
documents SDK import and `vphone` on Windows and Linux, and `phonycode.rs:107-110` turns SDK linking on
by itself off a Mac (→ A15-build). Corrections: "credentials never on the PC" conflicts with a Windows
API client that signs with the key — resolved as the Mac minting short read-only tokens (Apple can
limit tokens to `GET`), so uploads stay on the Mac; a PC-compiled static library suits development
builds only, since SCION016 cannot prove its source, so a store build must stop; "trusted
infrastructure" is not enough — it must be the developer's own; of W21's seven questions, one is a
documentation fix, one is simply on hold, and using one's own Mac over SSH looks supportable.

**Power, corrected.** "Held at 28% through a compile" was one short compile. Across A7-build's full
compile, tests and runner rebuild the battery fell **28% → 22%** on the 15 W adapter, still flagged not
charging — builds drain it. The owner's condition is adequate power *and* reliable charging; 22% and
falling under load is neither. **After A7-build commits, the heavy sequence pauses until the battery is
above 50% or a stronger charger is attached.** Write-first workstreams (no `cargo`) continue; their cost is
network, not power. A7-build is also approved to carry a one-function fix in `task_context.rs` — A7's
new names `LaunchReason`/`on_launch` matched the phrase "still there on the next launch" and pushed
`Theme::preset` out of `recall_does_not_drop`'s answer; the patch is kept for A18, whose area it is.

**A7-build — committed `9046d75` (43 files), tested in a clean checkout without the other workstreams'
edits.** Host tests across core, android, ios, platform, router, ui and the probe: **787 passed, 0
failed**; `scion-cli` 670 passed, 1 failed — the generated docs, regenerated last by design; iOS
Simulator and Android compile with default and all sdk features; `hello-lippie` links for both with
`background` and `sdk-push` (iOS links `BackgroundTasks`; Android exports `nativeOnLaunch`/`nativeOnDestroy`);
**four deliberate breaks, all caught**; runner rebuilt under Temurin 21 and re-pinned **with A15's
library manifest** — one re-pin. Beyond the one-line compile fix: **a lost link on Android** — a new
activity can start before the old one is destroyed, so its link went to the old runtime and the new
screen opened as `User`; fixed with `Arrivals::hold` (unit-tested; the Android side compiled only), and
`design.md`'s rule for overlapping activities corrected including its outcomes table; the runner build
script omitted A7's two new Java files — a test now compares the list with the directory; the
`task_context.rs` lookup fix (approved, patch kept for A18). A7's claims that held in unit tests: a
closed screen's work ends with it; a tap counts once; a replaced tree's link handlers are dropped;
which embedded screen gets the runtime; the predicted panic when a closed screen's store is saved. Held
on the desktop JVM: how Android intents are read; keyboard height before Android 11. **Not run:** the
IME inset (*inconclusive*; battery 22–26%, emulator not booted — the new probe test shows only that the
482 px frame cannot distinguish a right inset from a wrong one); everything needing a device
(notification taps, cold links, Back-then-reopen, iOS scene disconnect, embedded screens, iOS
background tasks) — *compiled only*; Android background tasks *unsupported* until A3's `ScionJobService`
exists. **Brief correction worth keeping:** host `cargo check` **skips the iOS host and the Android JNI
bridge**, so a green host check says little about either — later build steps use the device targets.
The `sdk-background-tasks` feature now also enables `background` (uncommitted, builds with the next
`scion-cli` step).

**A14-bridge (the owner's priority) — written, not compiled; code on branch `wip/a14-bridge`
(`4549633`) in worktree `~/.scion-gate/wt/a14-bridge`, deliberately kept out of the shared checkout
because `scion-platform` and `scion-plugin` sit under every other workstream's build; docs `7427014`.** Only
syntax checks ran (`rustfmt`; `swiftc -parse` on one hand-rendered adapter). What exists: **one method
table on both sides** — the Rust client, the Swift adapter and the Kotlin adapter carry the same lines,
and on the native side the table also dispatches, so an adapter cannot promise a method it lacks; a
mismatch is *unsupported* at discovery, before any call. Every call ends once in one of the six states
with a deadline and cancellation; typed events, permissions, lifecycle and native views included. A
permission request asks, waits, then **reads the system's status**, so call and status always agree (the
disagreement P2 observed on the emulator); a permission missing from the Android manifest is *blocked*,
not "denied". End-to-end proof: `device-power`, scripted from the tables in the generated Swift and
Kotlin, with a method removed as the planted fault. **Catalogue audit of 150 entries: verified 0 ·
partial 40 · defective 27 · missing 67 · delegated 14 · unsupported 2.** Seven entries corrected
including all of A10's defects; **`secure-storage` could never work** — the catalogue names `set_item`,
the client answers `set`, no host linked it; an unscripted mock purchase now ends *not executed* instead
of passing. Routed: `host-wiring.patch` applies after A7's commit (now in; → A14-bridge-build, then a
runner re-pin); `plugin-new.patch` replaces the second generator (→ A15-build — one `scion-cli` test
expects an unscripted call to pass until then); **SCION004/005: allow `native/ios/` and
`native/android/` only in a crate with a `scion-plugin.toml` beside its `Cargo.toml`** (→ A8-build/A17-
build — the directory convention the owner's ruling asked for); `Failure` coerces any printable error
to *failed*, so an inconclusive purchase would read as failed — one explicit conversion needed (→
A6-build, sent); no Scion build compiles native plugin files yet and the manifest parser still drops
`maven` (→ A15-build). Brief corrections: "new files only" on Android still needs one `mod` line in
`lib.rs`; `haptics` has no event stream so `device-power` was the smallest real entry; three of the 111
native entries are C libraries to link from Rust, not bridge. **Coordinator rulings on its two
questions:** the default generated Android adapter is **Java** (the zero-Gradle runner has no Kotlin
compiler; A13 and A14 asked for it; the base class takes either, Kotlin stays available when a project
opts in — the directive's §10 names both); and **the four wrong tiers are fixed** — RevenueCat, Adapty,
Qonversion and OneSignal are vendor SDKs, not system frameworks, and the test that pins the current
tiers is updated with them rather than left guarding an error (→ A14-bridge-build).

**A6-build phase 1 — rebased onto `9046d75` as WIP `1075997` in its worktree; nothing compiled;
holding at 21% battery for clearance.** Executed: the rebase, conflict resolution at the three named
points (both halves of `end_scope`; `build_child` gives the kept or new scope its container through
`Scope::put_in`, replacing `Scope::within`; both `Owned` field sets; `Arrivals::hold` untouched), both
patches regenerated and applied, `rustfmt` parse of every changed file, and a trial merge against
A17's uncommitted `controls.rs` (0 conflicts). **A6's own claim did not survive the merge:**
`successor()` as written did **not** subsume `continue_lifecycle` — it carried no launch reason and
nothing on the `request_rebuild` path; it now carries both on both paths, A7's test is ported, and
`continue_lifecycle` is removed. Six further defects fixed while merging (four with tests): old-tree
`cx.own` values ended *after* the new ones were made, so a `Drop` that writes "over" wrote over the new
one; store observers were re-added at every switch; `restore_state` in the builder put the old snapshot
over live state at a switch; a waiting tab leaked its nested screens' signals and stores; **iOS reported
keyboard and text size through `runtime.viewport()`, which would have recorded a forced appearance as
the system's** — new `Runtime::host_viewport()`, both hosts compare with it; and `apps.patch` would not
have compiled because the gallery has `scion` only as a dev-dependency. From A14-bridge's request:
`Failure::inconclusive(impl Display)` with tests that a passed deadline and "returned without a result"
stay *inconclusive* while "card declined" is *failed*; and **`load_with_retry` was automatically
re-sending `Inconclusive`** — against the ruling; now only `Failed` is retried (`may_retry`). **Coordinator
rulings:** not cleared to build at 21% not charging; the wider phase-2 list is approved — both device
targets (host `cargo check` skips the iOS host and the JNI bridge), router/web/gallery added, and one
run with the container fix removed so the leak test is seen failing first; the retry change is approved
**as a policy**: an inconclusive outcome is never retried by the framework on its own, anywhere. Routed:
`restore_nav_state` in a builder has the same defect as `restore_state` and would undo the route at a
switch (→ A17-build).

**A3 (native Android UI and runner) — written, not compiled; `67c209f` on `wip/a3-android` in
`~/.scion-gate/wt/a3-android`, kept out of the shared checkout because runner Java edits there would
make `scion.lock` stale and break A15's and A17's gates; stopped; A3-build follows.** Done in
code: **`ScionJobService` exists, and the launch hook** — `android_entry!(build_app, launch = on_launch)`
— so the `background-tasks` module's `<service>` line **goes back into `sdk_modules.rs` once this
merges**; **backup rules** written into the manifests Scion generates — **not** into the library
manifest, because they are attributes of `<application>` and would override a host app's own rules or
break its build (A15's test forbids any attribute there; brief corrected); **the Switch host override is
gone** — the host no longer changes the frame, the extra finger room is a touch area, since iOS and
the web already treat 48 dp that way and one contract size serves both (brief corrected: not a layout
rule); `LazyList`'s dead row pool deleted and an empty list logs why — the contract already said
`Hosts::NONE`, so there was no claim to remove; **haptics and network status now give a real reason
when they fail; `schedule_local` returns `PermissionDenied`** when notifications are not allowed; the
§2 UI audit classified per piece. IME inset stays *inconclusive* (emulator). Defects found on the way:
**scheduling a task that is already running stopped it** (fixed — the documented "ask for the next
run first" example would have ended itself); **showing a password with the eye button turned the field
to plain text, so the keyboard could learn it** (fixed); `SecureStorage` fails on any thread Rust starts
because it cannot find the Java class there (→ A9, by reading); `verify.rs` skips the touch-size check
for switches, yet a switch in a 32 dp row has no extra room on Android or iOS (→ A17-build); **keyboard
type, autofill and capitalisation are missing on both platforms** — A2 is adding the iOS side now; it
needs one API across hosts, so A3 wrote a proposal (→ A2 + A3-build, one contract row). Merge notes:
A3's branch touches `ship.rs` (two manifest lines — coordinator's); one comment-line conflict with
`wip/a14-bridge` in `scion-android/src/lib.rs`. A3-build, when power allows: rebuild and re-pin the
runner (tests comparing it with its sources fail until then), JVM and contract tests, changed
`scion-cli` tests, then the one emulator for switch, background task, backup, permission and `kb=`, plus
app size and startup.

**A9 (networking, persistence, offline) — written, not compiled; 8 commits on `wip/a9-infrastructure` in
`~/.scion-gate/wt/a9-infra` on `544ce55`; kept out of the shared checkout because the code needs A6's
`scion_core::Failure`, not yet on the branch; stopped; A9-build after A6-build-2.** Four
corrections to the brief, each changing the design: (1) **not only a phone migration** — Android
restores a backup on *every* install, so an uninstall and reinstall on the same phone also loses the
secrets' key; (2) **on iOS it was never an error** — the value is simply absent, `get` returns `None`,
and nobody can say why; (3) **A13's proposed fix could destroy good secrets** — it deletes any value
that cannot be decrypted, and Android's `containsAlias` also answers "no" during a transient Keystore
fault; A9's design **deletes nothing**: each value declares whether it may leave the device, and after a
restore the app receives **`LeftBehind`** — "sign in again", not an error; (4) **`SaveFile` is not what
stops Finance in a browser** — both labs have kept their data in memory on wasm since `f5c2c67`; by
reading, a release browser build refuses the passcode because it has no secure store. Written: the
client with deadlines, capped retries with jitter, one socket for identical in-flight reads, A6's six
outcomes, and **cancellation that closes the socket** (on the desktop transport it only set a flag);
browser storage as a `host_storage` import backed by `localStorage` (IndexedDB answers too late for
`save` to report a failure); an offline queue saved inside the app's own document, with **no default
conflict policy** — each record type must state one; background transfers as a contract only; OpenAPI
and GraphQL left out because neither lab needs them. Older defects found and fixed: **`Request`'s
`Debug` printed the session token**; **iOS `set` could report success after dropping a value**. Executed:
`storage.js` against its 23-step contract in Node, 6 planted faults all caught; everything Rust and JVM
is parse-only, including the "fails on the old code" tests; real Keychain, Keystore, backup and restore
*blocked* (phone or emulator). **Coordinator rulings:** `NetError::Unreachable` **is approved** — it is
the six-state principle in the network error type (an offline write that was never sent is *not
executed*, and must not read as "may have gone through" = *inconclusive*); it changes the frozen API and
the ABI fingerprint, which is accepted and recorded as a deliberate frozen-API change with this reason,
and the fingerprint bump is the mechanism by which a guest built against the old ABI is refused. Landing
order accepted: `ScionSecureStorage.java`, its Rust half and the re-pinned `classes.dex` land together
or `delete` fails at run time — so A3-build's and A9-build's Java changes merge, then **one** runner
re-pin. Owners for A9's two out-of-crate commits: `496aa07` (`scion-web` loader) → A15-build, `9f4449e`
(`scion-ota`) → A9-build itself, with A17 told (it is the OTA/wasm-abi neighbour). A3's exact backup
rules are in A9's `android-backup-rules.md`; its runner and lab patches pass `git apply --check`.

**A18 (Scion Intelligence and controlled RSI) — written, not compiled; notes `d5d0cc4`; code uncommitted
in the main checkout with a backup at `~/.scion-gate/scratch/a18/`; stopped; A18-build after
A17-build (shared `scion-cli/Cargo.toml` and `Cargo.lock`).** Two paths can print a `Request`: **`scion mcp
get_stores`, when a store holds a request or response — closed in code** (header values, URL query and
body hidden; `mcp_secrets.rs` passes before and after A9); **a failure log into `scion diagnose`, a
receipt or an incident — still leaks** unfamiliar header and query names and the body as bytes until
A9's `Debug` fix lands (`request_in_a_log.rs` fails until then — held back from any build that runs
before A9-build). For A9-build: `scion_net::Response` (holds a login's body and `set-cookie`),
`bridge::Command::WsOpen`, `bridge::Delivery`, and `HttpRequest`/`HttpResponse` in
`scion_platform::http` still derive `Debug` and leak the same way. **Live leak needing an owner:
`scion-web/src/bridge.rs:326` and `scion-wasm-abi/src/guest.rs:507` print store contents unmasked,
and those show the user's own app**; A18's masking lives in `scion-cli`, which those cannot use — its
suggestion, adopted: **move the masking into `scion-core` where snapshots are made, so every outlet
gets it** (→ A6-build-2, which owns `scion-core` and `guest.rs`; the `scion-web` call site → A15-build).
On A3's password reveal: DevTools and MCP read a field's text from the Rust node, never through the
mounter, so that path does not exist — but **the eye button removes the `secure` trait, so a revealed
password shows in both**; the fix is a secrecy marker independent of visibility (→ A6-build-2, `scion-core`
node traits). No MCP tool, receipt or knowledge entry formats a `Request` itself; they print one an app
stores or panics with. Merge note: a test-only `scion-net` dependency in `scion-cli/Cargo.toml` plus one
`Cargo.lock` line, both files also carrying A17's edits.

**A2 (native Apple UI) — written, not compiled; `wip/a2-apple-ui` on `9046d75`; stopped;
A2-build late in the order because it touched files outside its ownership (`ship.rs`, `check.rs`,
`release.rs`, `runtime.rs`, three `scion-ui` files, `xcode.rs`, one web test) that A17, A6 and the
coordinator also hold — its rebase will have conflicts and gets them one owner at a time.** Executed:
the generated Swift notification service **type-checks as an app extension** (iOS 26.2 SDK, iOS 15
target). Not executed: all Rust for host and `aarch64-apple-ios-sim`; the regenerated docs;
`xcodebuild` of a project with an extension. *Blocked*: glass, keyboards, AutoFill, VoiceOver on screen.
**Every visual claim is code-read; no iOS screenshot of Finance or Travel exists; eight of the twelve new
iOS tests read source text — they show a call is made, not that UIKit obeys it.** Written: **one text-field
contract row** — `Property::Entry` on `TextInput` and `RichTextInput`, with an iOS, Android and web name
for every choice, carried on A3's text-trait channel (`kb=`, `fill=`, `caps=`, `fix=`; no new op, no wire
change), API `.keyboard(..)`, `.content_type(..)`, `.capitals(..)`, `.autocorrect(..)`; iOS filled and
read by the host, Android's `None`s are A3-build's to fill, the web column is the HTML standard's (→
A15-build); taken from A3: the channel, the Android flags and hints, and **a shown password stays a
password to the keyboard** — iOS had the same leak, fixed; changed from A3: a single `input=` became two
items because an email username needs both a keyboard and a content type; `d1_component_hosts.rs`
fails if a host's row and source disagree. Glass and appearance: **Liquid Glass to chrome only; glass that
scrolls with the page gets a standard system material**; UIKit views follow the app's own light/dark;
bars tell scroll views which edge they cover; sheets with an unpainted background keep the system
material. Extension targets: `scion open ios --new-extension <name>` creates a notification service with
its own target, entitlements and version; **the direct packager refuses such an app** because it cannot
build the extension. The embedded-screen reopen's mounter half was still broken (a second opening showed
no remote images) — fixed; the VoiceOver announce list now comes from the contract; a labelled web view
or embedded view no longer hides its contents; **`LazyList` on iOS is stated unsupported**. Corrections:
glass was already real (`UIGlassEffect`, system bars and detented sheets were mounted before); the iOS
floor is **15.0**, not 17; **neither lab uses a native bar — A19 must switch them on or iOS 26 shows
drawn bars**; **iOS mounts none of UIKit's alerts, menus, pickers or search fields** — recommended as the
next native work. For others: the web host never reads `secure`, so **a password on the web is shown in
clear** (→ A15-build, security); a dark app on a light phone gets dark status-bar text, and the largest
text sizes stop well below Apple's (→ A6-build-2 / A2-build).

**A4 (motion and gestures) — written, not compiled; five commits `ff36a2d`…`09c161e` on `wip/a4-motion`
from `9046d75`; parse and patch-apply checks only; stopped; A4-build in the integration map.**
Brief corrections: **most of deliverable 2 already existed** — keyframes, sequences, parallel groups,
stagger, layout animations, scroll-linked motion and reduced-motion fades have been on the engine since
framework-07; A4 rebuilt none of them. **`.on_pan` hears the whole drag**, not only its end — which
contradicts the correction made on D1's finding in 08.3 (`dd5a424`, `docs.rs:684`, the motion reference);
two workstreams read the same API at different commits and disagree, so **A4-build settles it with a test and
the docs follow the test**, not either reading. The Android skeleton pulses and the web does play heroes,
contrary to the docs. Defects found by reading and fixed on the branch: parts of a `sequence`,
`parallel` or `stagger` lost their repeats and completion callbacks; a repeated sequence moving one
property twice played its first step only once; a later part with its own start value ended the parts
before it; **a scroll container drove only the last target bound to it, on every host**; keyframes that
stop early shortened every repeat; under reduced motion a parallax header never showed the screen's
title. Added: `.follows(..)` (a view moves with another's motion, for gesture-driven transitions, no host
code); per-stop curves or springs and colour keyframes; `ScrollMotionBinding::decorative()` and
`reduced_motion()`; **the web now plays rolling numbers and the parallax header**, while back and
dismiss gestures stay `Unplayed` because the browser owns them; cost measurement on the thread-CPU
clock (no numbers until built). **`.shared_element` and `.keyboard_docked` are deleted** with migration
notes (P6's census precedent). Four patches for other owners: `host-steppers.patch` (A7's files/A3 —
Android never tells route changes, effects or the parallax about reduced motion; runner re-pin),
`ios-shimmer.patch` (A2 — the skeleton sweeps forever under Reduce Motion), `web-css.patch` (A15 — the
page's own CSS transitions ignore the setting), `lottie-rive-catalogue.patch` (A14-bridge — typed method
tables, stale version pins). Lottie and Rive designed as bridge plugins with licence, size and upkeep;
**Lottie first** — Rive adds ~4.6 MB to an Android download. **Coordinator ruling on A4's question:**
entrances and exits on iOS **fade under Reduce Motion**, per Apple's guidance and the directive's "respect
reduced motion"; acceptance scenario 13, which asserts the current land-at-once behaviour, is updated
with that reason in the same commit (the owner may override; recorded here so it is visible). Merge notes:
A6 also changes `runtime.rs` and `node.rs` where A4 only deletes lines; A17 changes `verify.rs` where A4
changed one word. Run order for A4-build is audit §8: tests, planted faults, then docs (`ai/SKILL.md` and
`llms.txt` still name the deleted builders).

**Directive received (integration, stabilization and comprehensive acceptance) — applied to the
plan, not re-researched.** The integration map stands as the order of execution once charging is
reliable; two of its requirements are already explicit in the map and are now restated as mandatory:
**both native device targets are verified at every step** (host `cargo check` skips the iOS host and the
Android JNI bridge — A7-build's finding), and **runners are re-pinned after every relevant change**, with
A3's and A9's Java merged first so there is one re-pin. Two additions: (1) **A19's scope** — after the
integrated runtime passes its gates, migrate Finance and Travel to **actual native navigation, native tab
bars and supported Liquid Glass chrome** (A2 found neither lab uses a native bar; iOS 26 shows drawn
bars until they do), then the remaining visual defects, motion, keyboard handling, responsive layouts,
accessibility and workflows — *framework capability is not application adoption*, and the labs are
where adoption is measured; native screenshots and recordings when a device exists. (2) **The sixteen
catalogue entries**: A14-bridge's audit classifies all 150 — 0 verified · 40 partial · 27 defective · 67
missing · **14 delegated · 2 unsupported** — and the sixteen the directive names are the last two
groups, which this report had relayed as totals; A14-bridge-build names each of the fourteen (which
`sdk::*` module or router path does the work) and each of the two (which extension type blocks it)
individually, so no entry sits in a bucket. The directive's correctness list maps onto work already
written and pending build: state preserved across theme/viewport/navigation/lifecycle (A6), stale
responses and unsafe retries (A6, A9), sensitive data out of DevTools/MCP/logs/snapshots (A18, A6, A9,
A15), secure storage through transient faults and restore (A9 — A13's deleting fix not applied),
permissions and declarations verified (A17's SCION021, A3, A15), production archive and dSYM
verification (coordinator — restoration pending a verifiable sandbox app). The Apple-SDK licence block
and unsupported Windows operations stay blocked; the Swift adapter, optional AndroidX and external
toolchain boundaries stay as ruled.

**Integration begins — 2026-12-29 19:51.** Charging became reliable (60 W adapter, 30% → 31% across two
readings 45 s apart). Under the owner's integration-and-stabilisation directive the map executes in its
established order; **step 1, A6-build-2, is launched** in `~/.scion-gate/wt/a6-state` from WIP `1075997`,
with both device targets mandatory at every step, the retry policy and `successor()` correction written
into its brief, and three `scion-core` items that accrued during the hold: masking at snapshot creation
(A18's live leak in the web bridge and the wasm guest), a secrecy marker that visibility toggling cannot
clear, and A2's appearance details. The directive's one new requirement for a later step: at
A14-bridge-build the 16 catalogue entries the owner counts as unclassified — A14-bridge's 14 *delegated*
and 2 *unsupported* — each receive an explicit disposition (which `sdk::*` module or router path each
delegates to, and why each unsupported one is).

**Step 1 done — A6-build-2 `a5f03c0`, on the branch as `5cc197c`.** Both device targets green (check and
clippy `-D warnings` on `aarch64-apple-ios-sim` and `aarch64-linux-android`); the approved test list
**883 passed, 0 failed, 6 ignored**; host tests for ios/android/layout/platform 284 passed; workspace and
wasm clippy clean; release-profile check of core, ui, web and wasm-abi clean; the one known red is the
generated docs, regenerated last by design. **The leak test was seen failing first** — `[1, 1, 1]`
against `[1, 1, 0]` without the container fix, 14 of 14 with it. Items 4–6, each seen failing first:
store snapshots and history **masked in `scion-core`** (`scion_core::secrets`, A18's rules with two
holes closed — a `'"'` field broke the scan, `TokenArrived { raw }` was unrecognised); **`UiNode::is_secret`**
set when a field first masks and never cleared by the eye button, tools print `shown_text()`; **an extra
leak fixed — DevTools' op stream and slow-frame records carried every password keystroke even while the
field showed dots**; iOS status bar follows the app's appearance (source-read test). Did not survive
compilation: a `query_tests.rs` helper against edition-2024 capture rules (9 errors), an Android contract
test still searching for the old rebuild line, and A6's typography test under clippy at the gate's level —
all fixed. **Brief correction:** the largest text sizes live in `scion-ios/src/common.rs`
`content_size_category_to_font_scale` (ending 1.5 … 2.35 against Apple's ≈1.65 … 3.12, from memory —
A2-build verifies). Routed: `Router::restore_nav_state` asks `Runtime::is_restyling()` and **`scion
verify` stops at text scale 2.0 so the largest sizes are never checked** (→ A17-build); `scion-web/src/
bridge.rs:306` still prints raw `node.text` — use `shown_text()` (→ A15-build); delete the `scion-cli`
copies of the masking rules in favour of `scion_core::secrets` (→ A18-build). Cherry-picked onto the
branch over A17's uncommitted `controls.rs` by a patch round-trip (14 lines saved, file restored,
cherry-pick, three-way re-apply, unstaged) — no stash.

**Step 2 done — A17-build `9f2d47f` (39 files), tested in a separate worktree without the other workstreams'
uncommitted work.** Tests across cli, router, ui, finance, travel: **1,067 passed, 8 ignored, 1 failed**
(the generated docs, by design); **both device targets compile with no warnings**; **the 14 planted
faults: the full run finds all 14 (13 block; the repeated hint only reports), the launch-only run finds
none**; `check --strict --require-tools` on the repository fails for SCION013 only, and with A17-build's
plants SCION004, 005 and 021 each fail while Swift inside a plugin's `native/ios/` is allowed — the
owner's ruling, working. **`scion verify` now opens every declared route by default and fails both
labs, so `scion ship` will refuse both** — Finance 33 requested · 33 observed · 25 verified · 8 failed;
Travel 40 · 40 · 37 · 3; failing at 2.0× or below: Finance `dashboard`, `analytics`, `goal/1`,
`calendar`, Travel `journey-form`, `journey-form/1`; **failing only at the new 3.1× scenario**
(53 pt over 17 — the largest iPhone text size, now the 24th scenario and blocking): Finance `accounts`,
`account/1`, `budget/1`, `recurring`, Travel `documents` — five routes nothing else catches; the lab
faults have an owner (A19) and A17-build repaired none. The five added items, each seen failing first:
`restore_nav_state` does nothing during a restyle; the touch-size check now measures the room inside a
switch's container (early on Android until A3 lands); SCION004/005 authorised directories; 3.1× in the
matrix; SCION021 as written. Corrections: **Java was never refused anywhere** — it is now, with the
Android runner exempt; not all of `skills/**` was A17's; `docs.rs` and `diagnose.rs` are shared with
A18 too, and A17's single `mcp.rs` hunk is in `compact_verify_report`; the "repaired" 60 pt button in
`ship_verifies_the_app_tests.rs` clips at 3.1× and is 80 pt now. Of A17's own work: a method private
to the wrong module, three wrong plants and a wrong "clean" size, `every_kind_has_a_test` still
searching quoted names after the enum, and **an empty text in a column is not detected, contrary to
A17's design** — now counted under `not_judged` rather than silently passed. For the coordinator: the
`background-tasks` module breaks three shared-checkout tests (fixing now); `apps/scion-remote/scion.toml`
should also declare `filesystem` (done). **Ruling asked and given:** `scion ai init` writes a
`scion-plugin.toml` into an app's root, which under the rule as worded would let that app hold native
sources — **too wide**: the authorised-directory rule applies only to a crate whose `scion-plugin.toml`
declares a plugin that ships native code (A14-bridge defines the marker in the catalogue shape;
A8-build tightens the SCION004/005 predicate to it; `scion ai init`'s manifest must not carry it).

**Coordinator: the `background-tasks` sdk module is withdrawn, not half-landed.** A17-build found it
broke three shared-checkout tests. Reading why settled it: the platform index (`api_index.rs
build_capabilities`) produces one `sdk` row per `crates/scion-platform/src/sdk/<name>.rs` file, and a
module with no backend to install is marked **wired on every host** — so adding a thin
`sdk/background_tasks.rs` would have made the index call Android *wired* for a capability whose
`JobService` has not landed, and `task_context` had started recommending the module on "background
tasks" prose while its `MISSING` table still said the capability was absent. The entry and its two
feature lines are removed; the `android_components` field stays with a plumbing test (components reach
`<application>`, queries reach `<queries>`, and no shipped module declares a component yet). **A3-build
reintroduces module, wrapper, feature and `<service>` together**, with the index row true on both
hosts. `apps/scion-remote/scion.toml` now also declares `filesystem`, which camera brings in.

**Step 3 done — `3faee54` (tooling and the iOS gating) on `3b6cae4` (a lint fix for step 2).** The build
workstream for this step stopped at about 20:57 with its edits
uncommitted; rather than wait while the charger was finally holding, the
coordinator finished the step directly. What was left was small: three compile errors in two new web
tests. **Evidence, in two tiers.** With every workstream's uncommitted work in the checkout: 790 tests passed
and 3 failed, all three red by design (the generated project docs; the generated skill guide; and
`request_in_a_log`, which A18 holds failing until the network work lands). Then **the exact tree that was
committed, in a clean worktree** (a temporary commit object built from the index, checked out, built,
tested, and compared byte-for-byte with the final commit): **768 passed over 49 targets**, clippy
`-D warnings` clean, `scion-web` green for `wasm32-unknown-unknown`, and after regenerating the skill
guide there the only red test is the generated project docs, regenerated last by design.

**What the commit does.** *Virtual iPhone:* the one policy a program can have is a constant
(`TargetPolicy::CURRENT`, private field, a test-only `PERMITTED`); the provider is never constructed;
`--target vphone|virtual` is refused before anything is built; the CLI, the doctor and the three MCP
tools report the class *blocked* (`virtual-ios-not-authorized`). The contract tests lay bait — two TCP
listeners (a named port and 1339) and three executable client scripts — run every operation with and
without every `SCION_VPHONE_*` variable, and assert that no connection arrived and no script ran:
"nothing was started" is a measured fact, not a sentence. *Off a Mac:* build, run, deploy, ship and
`sdk import-ios` answer *blocked* before looking for any tool, and Phonycode mode is never turned on by
the host. *False successes closed:* `phonycode build --app X.ipa` with signing arguments (*unsupported*),
`deploy --sign-only` on an archive, and `phonycode doctor` / `sdk ios-status`, which exited 0 whatever
they found. *Android manifest:* `<queries>` fragments have their own field and merge into `<queries>`;
the browser entry is deleted. *Web host:* a masked field is not shown to an agent through either path
(the Rust bridge or the page's own inspector), the text-entry traits map to `inputmode`/`autocomplete`,
the browser's input box is neutralised, and the page's own transitions stop under reduced motion.
*`skills install`* leaves a team's `AGENTS.md` alone. **The documentation that told people to do what
the ruling blocks is rewritten** — `docs/IOS_DEPLOY.md`, the skill reference and its generated guide,
and nine website sources including the landing page, which carried a *verified* badge reading
"macOS · Linux · Win" over a deployment path with no run on record.

**Found on the way.** (1) **Step 2's commit was never linted**: `Standing::Inconclusive` held two receipts
by value and trips `clippy::large_enum_variant` under `-D warnings`, so the regression gate's first step
would have failed on it — tests and both device-target compiles had passed. Boxed, `3b6cae4`. Every
later step now runs the gate's clippy line before its tests. (2) **Free disk had fallen to 16 GiB**, one
above the build floor, from about 50: 26 GiB of it was `*/debug/incremental` under the shared unit
directory, reclaimed while no compiler was running (free 16 → 42 GiB). (3) The coordinator's first draft
of the new documentation claimed that nothing becomes the default target without a USB iPhone; the code
still chooses a lone booted Simulator. The sentence was corrected to the code before commit.

**Not done, and open:** Windows checkout hygiene (`.gitattributes`; `scion check`'s path-separator false
passes; the doctor treating an unmeasurable disk as unlimited); the device-provider fixes from W22's
specification (the log step that dies after launch, the untyped errors, an already-signed `.ipa` refused
without `--no-sign`); and `plugin-new.patch`, which deletes the generator the bridge replaces and
therefore lands with the bridge at step 5.

**Step 4 done — `6a884d7` (clean architecture).** A8 wrote 1,812 lines over 21 files without a compiler:
three more layers (`ports`, `state`, `contract`; the table is 9 by 9 with 35 pairs allowed where it was 6
by 6), the layers held *inside* a crate by reading its modules as the compiler finds them, and two limits a
project sets for itself (circles of modules, SCION029; file length, SCION030). **It built on the first
run.** The first test run was 978 passed, 5 failed; one failure is the generated documents (regenerated
last), and the other four were tests, not the rule:

- Three new tests plant a use against the layers and expected exactly one finding. The rule gives two,
  rightly: where the app already has the use the other way, the planted line is a circle of modules as
  well. The tests now ask for exactly those two findings and no third. The rule was not changed to suit
  the tests.
- An older test of the lockfile built a crate with no source file. The new rule will not call a crate it
  cannot read *passed* (SCION028). The fixture got a root; the refusal stays.

**Evidence, on the exact tree that was committed:** 982 tests passed over 64 targets (`scion-cli`, both
labs, both domain crates), 1 failed (the generated documents), 5 ignored; the one ignored test of this
work, which builds a server with the app deleted, was run by name and passed; clippy `-D warnings` clean;
`scion check --static-only` on this repository passes with the new receipt lines — *modules of 4 crates
read*, and *limits skipped: nothing to check*, because this repository sets no limits. A skipped line is
not a passed one, and the receipt says which it is. Device targets do not apply: none of this is built
for a device.

**Open from this step:** the rule list in `docs.rs` does not name SCION029/030 yet (step 10). SCION029's
advice is wrong when the circle comes from a wrong-way use (there the use has to go, not a new module).
The tightening of SCION004/005 to plugins that declare native code moved to step 5, where the bridge
defines what declares it.

**A gap in step 4's evidence, found afterwards and closed.** The templates `scion new` writes for the
`enterprise` and `fullstack` profiles were changed by this work, and the tests above build only their
`domain`, `app-core`, `api-contract` and `backend` crates. The crates that use the framework — the screen
and its state — are built by one older test, `every_profile_builds_and_passes_its_own_tests`, which is
ignored by default as slow **and was in no step of the gate: no gate round had ever run it.** Run by name
after the commit: it scaffolds the three profiles, runs each one's own tests and lints each with
`-D warnings`, and passed (54 s). The same was true of the new slow test of a server without the app.
**Both are steps of the gate now** (`~/.scion-gate/full-gate.sh`, 50 stepped commands where it was 48;
the gate's self-test passes on the changed script). The lesson is the one this milestone keeps teaching:
an ignored test that nothing runs is *not executed*, and a list of green tests does not say so.

**Step 9, part 1, done out of turn — `59c9e3a` (Scion Intelligence and `scion-ai`).** The map has A18 last
because two of its pieces wait for others: one test for the network work (step 6), and the entries for a
human reviewer. Everything else it wrote needed only steps 1 and 2, and it sat uncommitted in the shared
checkout, where every later step that touches `docs.rs` or `mcp.rs` would have had to work around it. So
the part that was ready landed now. What A18 wrote without a compiler:

- **A request to a model always ends, and says how**: done, or one of the five other states. Silence for
  60 s, a lost connection and a stream that breaks off are *inconclusive*, and the router never asks the
  next engine after one of those, by the owner's rule that such an outcome is not retried automatically.
- **The on-device engines are deleted, not repaired**, and report themselves *unsupported*. Their bindings
  declared two llama.cpp functions with scalar arguments; the header takes a struct by value. Checked
  again here against `llama.h` of llama.cpp 1.1.1: A18 was right, and a call would have been undefined
  behaviour.
- **`scion mcp` shows an agent no password** — not a masked field, a store's state or history, a file, or
  the server's own environment. [30 December: true of what is printed and not of what can be learned.
  `search` matches the raw line before it masks, so a guess that hits tells a letter; review of C3,
  finding 11]
- **The learning loop cannot approve changes to what judges it**: the ship, release and signing code, the
  list of approvers, a test made to be ignored, a documented example.
- Ten knowledge entries for this week's incidents, `open` and deliberately **not** in the index: listing
  them there means *reviewed*, and the loop may not accept its own work. A person adds them.

**What the build found.** (1) The new failure tests did not build without the `remote-openai` feature;
the six that need the remote engine are built with it. (2) **A real leak, in the fix itself**: the MCP
server had its own copy of the rule for masked fields, which asked whether the field is masked *now*.
A password the user had asked to see was in the tree an agent reads. A new test types one, taps the eye
and reads the tree; run against A18's code it failed with `"text":"hunter2-correct-horse"` in the answer.
The server now uses the one rule in `scion-core` (A6's), where a field that was ever masked stays masked
for everybody but the screen. (3) The rules for what a credential looks like existed twice, to the
letter, and a third time in an older form; one copy remains and 384 lines are gone from `scion-cli`.
(4) `AiError` became `scion_core::Failure`, as both authors had planned for when the other landed.

**Evidence on the committed tree:** 820 tests passed over `scion-cli` and `scion-ai` (the latter in three
feature sets), 1 failed (the generated documents), 4 ignored (older slow tests); clippy `-D warnings` on
the host and, for `scion-ai`, on both iOS targets, Android and wasm; `scion check --static-only` and
`scion knowledge validate` pass.

**Open (part 2, after step 6):** the test of a request in a failure log is held back and fails as it
should until a `Request` stops printing its session. `scion ai init` still sets up engines that do not
exist and writes an entitlement for them: a success reported for something unsupported. On iOS an
`Effect::task` runs on the main thread, so an AI stream there freezes the app until it ends; the patch is
in A18's notes and goes to whoever holds the iOS host at step 7.

**A correction to this report, and two failures it had missed — `a4f022d`.** The entry for step 3 above
says that "every later step now runs the gate's clippy line before its tests". That was not kept as
written. Each step was linted and tested **for the crates it changed**; the gate's line is for the
**workspace**. The first whole-workspace run since step 1 found two failures of the gate's own first
steps, both on the branch since step 2 (`9f2d47f`) and both invisible to every per-crate run in between:

- `scion-router`: one boxed closure in `RouterProbe` written out by its full type, which
  `cargo clippy --workspace --all-targets -- -D warnings` refuses as too complex. Never linted, because no
  later step changed that crate.
- The umbrella crate compiles every recipe of the agent skill as a doc test with warnings denied. The new
  recipe for `Route::every_route` defined a route type that nothing used, so it failed from the moment the
  guide was regenerated at step 3 (`3faee54`). Never seen, because that step ran the skill's own tests and
  not the umbrella crate's.

Part 1 of step 9 had the same hole: it was tested for `scion-cli` and `scion-ai`, although the umbrella
crate is built with `scion-ai`. The workspace run shows nothing else broke. That is luck, not method.
**The method is changed, not promised:** the gate's workspace lint and its workspace test step take about
nine minutes together on this machine when warm, and from `a4f022d` on they run on the exact tree of every
landing, with the device-target lints. On `a4f022d`: lint clean; 2,375 tests executed, 2,373 passed, and
the two that failed are the generated documents and the test that is held back and not in the repository.

**Step 5a done — `70b3046` (the plugin bridge; the owner's priority).** A14-bridge wrote about 4,800
lines over 26 files without a compiler: one system extending `scion-plugin`, with the bridge itself in
`scion-platform`; a native adapter describes itself with the very table it dispatches from, so it cannot
promise a method it lacks; every call ends exactly once in one of the six states; an exception inside an
adapter is *inconclusive*, not *failed*; Rust hands the native side a number, never a pointer.
**It needed one change to build** (a `match` that did not name four new cases). Its 15 fault-planting
tests passed on their first run, the three generated tables of all 111 native entries are one table, all
150 generated crates compile, 19 representatives run their round trips (`device-power` over the bridge),
and a plugin written in Java runs on a desktop JVM.

**What integration changed.**

- **A plugin's error keeps its state through `?`.** A14-bridge had named the trap and left it open:
  `scion_core::Failure` takes anything printable and calls it *failed*, and what failed may be sent
  again. A payment over HTTP whose answer was lost (a 504) arrived as one the service refused.
  `NativeFailure` and `PluginError` now become a `Failure` **of the same state**, and neither can be
  printed any more, so the wrong conversion does not compile. Cost: two lines in tests.
- **`is_transient` is no longer public.** It said "sending again may succeed" for that same lost answer
  (A10 had flagged it as a blocker for any purchase path). It is the offline telemetry queue's rule, which
  delivers at least once; a caller asks `outcome()`.
- **`scion plugin add` no longer ends with "link a native adapter"**, as if that were all. It says that no
  Scion build compiles an adapter yet and that until one is in the app every method is *blocked*.
- Both hosts install the bridge; the Android runner has two more classes and was built and pinned again.

**Evidence on the exact tree:** the gate's workspace lint; `scion-ios` for the Simulator (with and without
DevTools) and for a phone; `scion-android` for `aarch64-linux-android`; the wasm crates — all clean under
`-D warnings`. The gate's workspace test step: 2,407 executed, **2,406 passed**, 1 failed (the generated
documents), 13 ignored.

**What step 5a is not — and this matters for every later claim about plugins.** No adapter in the
repository has a body, and **no Scion build puts an adapter into an app**. On a phone every native plugin
is still *blocked*. Of the 150 catalogue entries, none is verified against its service or SDK. Nothing of
the bridge has carried a call on a device. On the Android emulator (Android 16, arm64) the motion
acceptance app, built from this commit with the re-pinned runner, starts with the bridge installed and
passes its run (18 scenarios, 0 failed, 0 not run; nothing about it in the crash log) — which shows that
installing the bridge breaks nothing, and nothing more: no app has an adapter, so no call crossed. On iOS
nothing has run at all; the Objective-C lookup is compiled for its targets only. The bridge is the part that now *says so correctly*, per method, and that will carry
a call once there is something to call. Still owed for "complete the plugin bridge": the catalogue's
standing for all 150 entries in the product itself (step 5b, with Java as the default adapter language and
the narrower rule for where native files may be), a build path that compiles an adapter into an app, and
one adapter with a body executed on the Android emulator.

**Storage.** Free disk fell to 17 GiB during these runs. 16 GiB of it was build units of `scion-cli` from
source states no checkout has any more (1,288 of 1,833, none touched in the last hour); removed while no
compiler ran, with the host incremental cache (8 GiB). 40 GiB free afterwards.

**The whole gate, once, as a rehearsal — and a fourth thing it would have refused (`5fcc852`).** Two of
the gate's own steps had been failing unseen, so the method was changed again: not only the lint and the
tests, but **the whole gate was run once on the branch head** (`1456cbd`, in a worktree of its own, 50
stepped commands, 22 minutes warm), as a rehearsal and not as evidence for a candidate. 46 steps passed.
Three failed because the generated documents are stale, which is by design until the surface settles; with
them regenerated in that worktree, `scion check --strict --require-tools` passes, `cargo check` included.
**One failed for a real reason:** the native-input checks are tested against the defects they were written
for — each fault is a patch that puts one back — and two of the nine patches no longer applied, since the
state work rewrote `Runtime::set_viewport` and moved the Android host's viewport code at step 1. A check
whose fault cannot be built any more has stopped being tested, and nothing said so. Both patches were made
again from the code as it is; applied one at a time each still builds for the host and for Android; the
self-test passes, 23 of 23.

That makes four failures of the gate that sat on the branch between step 1 and now, none caused by the
step that found it, and none visible to a per-crate test run: a lint in a crate nobody touched again, a
doc test of another crate, an unlinted enum, and a fault patch. **What this means for C3:** a candidate is
cut only after a rehearsal of the whole gate passes but for the generated documents, and the rounds are
then run by somebody else.

**Step 5b done — `d7af793` (the standing of all 150 catalogue entries, in the product).** The audit had
its judgements in a script beside the report: the catalogue itself said nothing, and `scion plugin add`
generated a crate for anything. Now every entry has one standing, read or declared, never assumed:

| Standing | Entries | `scion plugin add` |
|---|---|---|
| verified — ran against the real service or SDK, evidence named | **0** | |
| partial — an HTTP client tested against a generated mock; and secure storage | 40 | adds, and says so |
| missing — the contract is there, nobody has written the native half | 69 | adds, and says what is still to do |
| defective — the entry itself is wrong; an adapter would inherit it | 26 | adds, with each defect |
| delegated — the framework has it as `sdk::*` | 13 | **refuses**, names the module |
| unsupported — needs an iOS app extension | 2 | **refuses**, with the reason |

**The 16 entries the first summary left unclassified have an explicit disposition**: 13 delegated and both
unsupported are refused with the reason (one refusal refuses the whole list, and nothing is written), and
the fourteenth, `universal-links`, is deliberately *not* marked delegated — the router receives the link,
but nothing else writes the associated-domains entitlement into a build, so refusing the entry would take
away the one way to get it. It is *missing*, with a note that says both. The four vendor SDKs that were
listed as operating-system frameworks are tier C; RevenueCat and OneSignal name the vendor's library with
the coordinates resolved for the audit, and Adapty and Qonversion no longer name Play Billing as theirs
and are *defective* until somebody looks theirs up. Hence 26 defective where the audit said 27, 13
delegated for 14, 69 missing for 67: 0 + 40 + 26 + 69 + 13 + 2 = 150, held by a test, and the README's
sentence about the catalogue is held to the same numbers by another.

**Three places told people something else, and are corrected**: the README ("the app registers the native
adapter"), the generated guide, and — the one that costs an agent a turn — what `scion docs --task` says
about a capability Scion lacks, which sent an agent to `scion plugin add` for entries that can never be a
plugin and told it to link an adapter by hand.

**SCION005 is narrower.** A `scion-plugin.toml` beside a `Cargo.toml` used to open `native/ios/` and
`native/android/` to Swift, Kotlin and Java. The manifest of an HTTP plugin did that too, and so did the
one `scion ai init` writes into an app: any app could keep Swift by adding a file with that name. Now the
manifest has to name the phone under `[plugin] native`, which both generators write.

**Evidence on the exact tree:** the gate's workspace lint and the lints for both iOS targets, Android and
wasm are clean; its workspace test step runs 2,413 tests and 2,412 pass (the generated documents fail).

**Still owed for the bridge (5c, after step 6, because it touches Android packaging):** Java as the
language of a generated Android adapter, a build that compiles an adapter into an app, and one adapter
with a body run on the emulator. Until then every native plugin is *blocked* on a phone — which is now
what the catalogue, the CLI, the guide, the README and the task context all say.

**Step 6 is under way** with two build workstreams, one for the networking and storage work and one for the
Android UI and runner (the only one that may use the emulator). Each works in a worktree of its own and
hands back a commit; the coordinator lands them in order, and whoever is second rebuilds the runner.

**`scion ai init` no longer reports success for nothing — `cd87101`.** It wrote a manifest section that
named native archives for two engines that do not exist, with a placeholder where each digest should be,
and the increased-memory entitlement into the app's `Entitlements.plist`; then it exited 0. Nothing reads
the section. The entitlement *is* read: a store build was then signed for a capability the app has no use
for and its profile may not allow. For every backend the command now exits with an error, says why that
one has nothing to set up, and writes nothing; a test runs it for each against a directory that must stay
as it was. 2,411 of 2,412 workspace tests.

**The disk, twice.** Three build workstreams and the coordinator each leave build units for every state of
their checkout. At 00:10 free space fell to 12 GiB and the storage guard ended two workstreams' verification
runs with exit 75 — correctly: both reported *blocked*, deleted nothing, and neither called its work done.
What was reclaimed, each time with the build lock held so that no compiler was running: build units that
nothing had touched for an hour, the incremental caches and the `scion verify` harness — about 4,000 units,
43 GiB, free space 12 → 55 GiB. The guarded gate refuses to start anything below its floor, the reclaim
included, so the reclaim takes the lock directly.

**Step 6, first half, done — `82666f1` + `fa6dbf4` (networking, storage and offline; A9-build).** A9 had
written a client, storage and a queue of offline changes without a compiler. The build workstream brought it
onto the branch, made it build for every target, and changed three things on the way that matter more
than the port:

- **A9's client resent a request after a timeout or a lost connection.** That is the retry the owner
  ruled out: nobody knows whether the first one arrived. It now retries only after a clear no, or when
  the server was never reached. `NetError::Unreachable` means exactly that — nothing was sent — and ends
  as *blocked*.
- **A request no longer prints its session.** The `Debug` text of a request and a response had the header
  values, the query of the address and the body, and error texts quoted whole addresses with their query
  on all three hosts. The test A18 had written for this and held back, because it had to fail until the
  source was fixed, is on the branch now and passes, with a second one for responses.
- A9's own test of the retry pause compared an empty list; corrected.

Thirteen old defects were put back one at a time, and each made its test fail. **Evidence on the exact
tree:** the gate's workspace lint; `scion-ios` for the Simulator (with and without DevTools) and for a
phone; `scion-android` for its target; the wasm crates — clean. The gate's workspace test step: 2,465
executed, **2,464 passed**, 1 failed (the generated documents). The fault-patch self-test: 23 of 23 [30
December: that self-test ran at 00:07, before the commit and before its last rebase, so not on the exact
tree; later runs cover it. Review of C3, claim 17]. The
wasm ABI fingerprint changed (a `host_storage` import, and the tag of the new error); the API freeze
checklist and the changelog say so.

**Not executed, and said so by the workstream:** everything that needs a device — a real Keystore and a
restored backup (the steps are written down), the Keychain, `NSURLSession`'s error mapping, storage in a
real browser. **Open, for the owner:** (1) `?` on a `NetError` still turns it into *failed*, so a plain
`fetch` inside `load_with_retry` resends after a timeout. The new `Client` does not, and the recipes use
it now; closing the old path for good means `NetError` can no longer be printed, as was done for plugin
errors — a change to a frozen type. (2) The offline queue sends a change again on its next run when the
first attempt was inconclusive: same idempotency key, and the app starts the run, but nobody is asked.
Ruled by the coordinator for now: allowed for the queue, never for a payment, and the guide has to say
that a server which ignores the key applies the change twice. Seven more types outside these crates still
print credentials in `Debug` (`ShipOptions`, `IosSigningConfig`, `IosDeployCliOptions`, `SignOptions`,
`AuthKind`, `HotDevOptions`, `QrServeState`). The two labs still keep browser data in memory.

**Step 7 is written and waits for its verification.** The Apple UI workstream committed nine commits and was
stopped by the same full disk before any of them was verified as committed. They are moved onto the
branch with the networking work and their whole verification is running now. The Android half of step 6
is still with its workstream, which has the emulator.

**Step 7 done — nine commits, `9d55f85` to `28cdd18` (native Apple UI; A2-build).** A2 had written it
without a compiler; the build workstream made it build and split it into commits that each say one thing:

- **A text field says what it is for** — keyboard, content type, capitals, correction — and the stock
  fields use it, so a saved password and a message code can fill them.
- **On iOS:** glass for chrome only, the app's own light or dark appearance, scroll edges, a second mount
  that starts clean, and a sheet whose content paints nothing keeps the system's material.
- **Dynamic Type's largest sizes are Apple's published ones**, ending at 53 points (3.1 times the default),
  where a table had stopped at 2.35.
- **An `Effect::task` runs on a thread of its own on iOS, from the first screen on.** Until now it ran on
  the main thread: a slow task, such as a request to a model, froze the app until it ended. The patch that
  had been written for this set the spawner *after* the app's first build, so the first screen's tasks
  would still have blocked; the workstream found that and set it before.
- **An app extension gets a target of its own** in the build that Xcode makes, and a build that cannot
  make one says so: `scion ship` without Xcode refuses such an app, and `scion dev` and `scion deploy`
  leave the extension out and say it. Only a notification service is supported.
- **The two catalogue entries that need an extension stay `unsupported`,** with reasons that are true now:
  only a build with Xcode can make an extension, only that one kind, and no plugin adapter can go into it.
- **A production ship keeps its archive and its dSYMs, and a test says so again** — the coverage the owner
  asked to have back. It ships the framework's demo through the production stage with stand-in tools and
  finds the dSYMs in the cache and in `out/`, also after a cache hit.

**Evidence on the exact tree** (`c0dc2d7`, which is these nine commits on the networking work): the gate's
workspace lint; **all ten iOS lint runs** (the Simulator and a phone, each with no feature, hot reload,
OTA, both, and DevTools); Android; wasm; the fault-patch self-test — all clean. The gate's workspace test
step: 2,493 executed, **2,492 passed**, 1 failed (the generated documents). The ignored test in which
Xcode itself reads the generated project and builds the extension, unsigned, for a device: passed on the
landed tree, and it is a step of the gate now.

**Blocked, and it is news for the owner: a real archive cannot be made on this Mac.** The workstream prepared
one more check, a real unsigned `xcodebuild archive` of the demo with an extension. Xcode refused it:
*"iOS 26.2 is not installed. Please download and install the platform from Xcode > Settings >
Components."* Building one target against the iPhone SDK works, which is why the gate's release builds
and the extension test pass; archiving a scheme for a device does not. So every staged or production iOS
build of `scion ship` on this machine is *blocked* until that platform is installed — a download of
several GB, which is the owner's to allow. The production archive test above runs with stand-in tools
for that reason, and it does not show that Xcode makes the archive.

**Nothing of step 7 has been seen.** There is no Simulator on this machine and no phone attached. Eleven
rows need one, and each is *blocked*: bars that float and stay legible; content that fades once under a
bar; no glass on cards in a list; a dark app on a light phone; the half-height sheet's material; Reduce
Transparency; keyboards, saved passwords and message codes; VoiceOver inside web pages and maps; pictures
after an embedded screen is reopened; the largest text size; a slow task on the first screen. Compiling
for both iOS targets is not visual acceptance, and this report does not offer it as such.

**Step 6, second half, done — `885b32f` (native Android UI and runner; A3-build).** A3 had written it
without a compiler; the build workstream built it, ran it on the emulator, and found two defects that only a
device shows:

- **Background tasks on Android**: a job service in the runner, and `sdk::background_tasks` reintroduced
  whole — module, API, feature and the `<service>` in the manifest together with the class it names. (An
  earlier attempt had declared the module without the class; the index would have called Android wired.)
- **Backup rules** in the manifests generated for an app. A9 and A3 had each written them; one set of
  names and tests remains, and the template XML is the only source.
- **A host that leaves frames alone**, a switch with the touch area of its drawn size, vibrator and
  network bodies.
- **Found on the emulator and fixed: `SecureStorage` failed on every thread Rust starts**, so in every
  background effect. The emulator showed the failure and then the fix.
- **Found and fixed: an app packaged from the workspace root with `--package` lost every `[sdk]` module
  of its own `scion.toml`** — its permissions were simply not in the APK — and the rule that checks SDK
  declarations (SCION021) still passed it.

**Evidence on the exact tree** (`c855897`): the six lint stages; the Android lint again with seven of the
crate's features on; the gate's workspace test step — 2,506 executed, **2,505 passed**, 1 failed (the
generated documents); the fault-patch self-test (one patch, of the Java, was remade with the same edit);
`scion check --static-only`; the slow scaffold test, the release allocation test, and the acceptance
tests of the motion and native-input apps.

**On the Android emulator** (Android 16, arm64; logs under `~/.scion/evidence/framework-09-2026-12/step6-a3/`):

| What | Outcome |
|---|---|
| Motion acceptance, 18 of 18 scenarios, empty crash log | passed on a commit shortly before the final one; *not executed* on the final commit |
| The switch is 143 by 88 px; taps 3 px above and 16 px below hit it, 26 px below does not; the slider keeps its touches | passed |
| The keyboard inset: `kb=331.6` dp, which is the 912 px Android announced | passed |
| The job service with the app's process killed: storage, secure storage, network, the next run, expiry | passed, on the final commit |
| Backup and reinstall: app data comes back, the secure file does not, and the vault answers `LeftBehind` | passed for what was seen. The control without the backup rules gave the same `LeftBehind` and its files could not be listed, so that the *rules* did it is not shown [added 30 December from the workstream's own note; review of C3, claim 42] |
| A device-to-device transfer | *inconclusive*: the same result, and no proof that the transfer rules were what was used |
| An undeclared or refused permission gives a reason | passed |

**Not executed:** a task that the system starts in its own time; a restart of the phone; TalkBack; the
shown-password field on a device; start-up time. **Blocked:** anything on a real phone.

**A gap in the gate, found by the workstream and closed:** the gate's Android lint compiled none of
`scion-android`'s features, and an error behind one of them would have passed. Seven of them are a step
now; the crate has more, which no lint compiles yet, and the gate's own comment says so.

**Step 8 done — nine commits, `882537b` to `ed5a823` (motion and gestures; A4-build).** A4's audit had
found that most of what the directive called missing already existed, and that what was broken in it was
the work. Built and landed:

- Compositions keep their parts' repeats, a scroll drives every target, and a view can follow another
  (`.follows(..)`, links inside the engine with no host code). `shared_element` and `keyboard_docked`,
  which no host ever read, are gone.
- **Android follows the system's reduced-motion setting.** It never told the engine; the hosts do now,
  and a finger stops an effect of the platform.
- **Under Reduce Motion an entrance fades in where it is**, over 150 ms and without travelling, where it
  had landed at once. This is the one place where a ruling of the coordinator changed an acceptance check
  (scenario 13). **The ruling as recorded was for entrances and exits; the brief said entrances, and the
  workstream followed the brief and said so: an exit still ends at once.** That is safe — nothing moves — and
  it is half of what was ruled. A staggered entrance ignored Reduce Motion on the phones altogether (on
  iOS it still rose and scaled), which the audit had missed; fixed on every host.
- **`.on_pan` hears the whole drag**, on a view that also has `.on_pan_motion(..)`; the guide offers it
  with that condition. The test drives the web guest; for the two phone hosts a test only reads their
  source.
- Rolling numbers and the parallax header play in a browser. `lottie` and `rive` have a view and calls
  with types in the catalogue, so they are *missing* an adapter and no longer *defective*; Rive has
  deprecated the API its entry wraps, and the entry says so.
- What each kind of motion costs, in thread CPU time: under 20 µs per frame for 48 views in a release
  build, 265 µs for layout transitions. In a debug build the same test took 2.05 ms against a 2 ms budget
  and would have failed at random, so it is held to the budget only in release, as a step of the gate.

Twenty faults were planted one at a time — the nine the audit listed and eleven more — and each made a
test fail. **Evidence on the exact tree** (`6a60629`; one count in a document was corrected afterwards):
the gate's workspace lint; all ten iOS lint runs; Android, also with its features; wasm; the gate's
workspace test step, 2,540 executed, **2,539 passed**, 1 failed (the generated documents); the fault
patches, 23 of 23; the motion acceptance app on the host, 18 of 18.

**No device has shown any of it moving.** Not executed: the acceptance run on the Android emulator with
scenario 13, the system's own switch (`animator_duration_scale 0`), and the rolling numbers and the
parallax header in a real browser. Blocked: everything on iOS — the fades, the still skeleton, a drag that
stops a platform effect. The coordinator runs the emulator part next.

**The motion work on the Android emulator — twelve runs, one failure, and it is *inconclusive*.** The
acceptance app built from the branch with the Android and the motion steps in it ran six times: five runs
passed all 18 scenarios, one passed 17. Scenario 13, the one the Reduce Motion ruling changed, passed all
six times. The failure is one check of scenario 4: a layout transition reversed in mid-flight should
continue from where the card is at the speed it had, and in that run the card was 3.7 points from where
the check expected it. For comparison the app from before the motion work ran six times as well, and
passed all six. One in six against none in six proves nothing in either direction. The numbers suggest
that the check measured the wrong interval for one late frame, and that the engine did keep the card's
speed — the card moved on downward, as it should — but that is a reading of twelve runs, not a finding,
and the check has not been changed. The record, with the table and what is not done, is
`docs/evidence/framework-09/motion/emulator-2026-12-30.md`.

**A network error keeps its state through `?` — `fd1809b`; and the catalogue's `background-tasks` is
delegated — `158fbc4`.** The first closes the path the networking step had left open: `NetError` can no
longer be printed, so the conversion that turned a timeout into something `load_with_retry` sends again no
longer compiles, and `?` gives a `Failure` of the same state. Thirteen places printed one. The host's
`cargo check` found six of them; the iOS lints, the wasm build and the doc tests of the workspace run
found the other seven, in three rounds — which is the argument for running all of them every time. It is
the second change to a frozen type in two days and is recorded as one for the owner to confirm. The second
follows from the Android step: the framework has background tasks itself now, so the catalogue entry would
only generate a second implementation without an adapter. The catalogue stands at 0 verified, 40 partial,
24 defective, 70 missing, 14 delegated, 2 unsupported. On the tree with both: every lint target, the fault
patches, and the gate's workspace test step, 2,540 of 2,541.

**Every build step of the integration map is on the branch.** What is left before a candidate is cut: the
build path for plugin adapters and one adapter run on the emulator (with its build workstream now), the rule
list in the generated guide, the generated documents, and a rehearsal of the whole gate on that head —
one is running on the current head meanwhile, to find what the last three steps broke while there is
still time to fix it.

**The second rehearsal, and a fifth break — this one the coordinator's own (`06eae82`).** The whole gate
ran again on the head with every build step of the map (`158fbc4`; 54 stepped commands, 20 minutes). 50
steps passed. Three failed for the generated documents, as designed; with them regenerated in that
worktree `scion check --strict --require-tools` passes, `cargo check` included. **One failed for a real
reason: the full-stack app that `scion new` writes no longer compiled.** Its client for the server turned
a network error into text with `to_string()`, which the change of an hour earlier (`fd1809b`) had taken
away. That change had been through the workspace lint, all ten iOS lints, Android, wasm, the fault
patches and 2,541 workspace tests, and none of them could see it: a template is text until something
scaffolds an app and builds it, and the one test that does is slow and ignored by default — one of the
two that were in no step of the gate until the day before. It is a step now, which is the only reason
this was found before a candidate was cut.

So the per-landing check was still too narrow, a third time: first per crate, then the workspace lint and
tests, and still not the gate's other steps. **From here to the candidate, a change lands only after the
whole gate has run on its tree.** There are two left: the adapter build path, and the generated documents.

**Step 5c done — a native plugin call has run on a device (`ff361f1`, `04ac5f1`, `0105c26`, `95a7614`; A14-adapters).**
Until now the bridge could only say, correctly, that every native plugin is *blocked*. After this step
that is no longer true on Android:

- **Java is the language of a generated Android adapter** (`--kotlin` asks for the other): the build that
  uses no Gradle has `javac` and `d8` and no Kotlin compiler.
- **A Scion build compiles an app's adapters.** The Java under `native/android/` of the app's plugin
  crates is compiled against the platform and the runner and goes into the package as a second dex. Three
  of the four ways an Android package is made do it (the APK, the `.aab` without Gradle, the generated
  Gradle project); the fourth, a script the acceptance apps use, says by name which plugin it leaves out.
  A Kotlin adapter, and a plugin that needs a Maven library or a pinned archive, are *unsupported* there
  and refused by name. The manifest parser had dropped `[android] maven` silently, so no build could have
  refused such a plugin; it reads it now.
- **`device-power` has an adapter with a body**, and an example app, `examples/plugin-probe`, whose plugin
  crate is exactly what `scion plugin add device-power` writes (a test holds the two equal).

**On the Android emulator** (Android 16, arm64; the hash of every package read back from the device):

| Package | What the app reported | What the emulator itself said |
|---|---|---|
| the adapter as it is | both calls and six events of the stream **passed**: level 1.00 charging; then 0.37 not charging; then low power; then thermal *serious* | `dumpsys battery`, the battery saver setting and the thermal service gave the same values at each point |
| the same app, one method taken out of the adapter's table | that method **unsupported**, refused on the Rust side before any call; the other two passed | |
| the same app with no adapter | **blocked** | |
| the acceptance script's package | **blocked**, and the script names the plugin it left out | |

In the first three packages the app's library and the runner are the same bytes; what differs in what
they say comes from the second dex. Stopping the stream removed the receiver, and `keep_awake(false)`
took the flag off the window.

**Two defects that only the device showed, both fixed:** a task that `cx.spawn` started in a keyed child
waited for the next touch — a button's request was answered when another button was pressed — because a
flush starts its tasks before it builds such children (`04ac5f1`, one line in the runtime and a test);
and a stream that was dropped before it began left its receiver registered in the runner (`ff361f1`).

**The catalogue can now say "Android only".** `device-power` is *verified on Android*, with the path of
its evidence; the README's sentence is: 0 entries verified on every phone they are for, 1 verified on
Android only, 40 partial, 69 missing, 24 defective, 14 delegated, 2 unsupported.

**Evidence on the exact tree** (`95a7614`): the workspace lint, wasm, Android plain and with features, iOS
on both targets with five feature sets each, the fault patches, the motion acceptance app on the host;
the gate's workspace test step, 2,566 executed, **2,565 passed**, 1 failed (the generated documents).

**Not executed:** a real phone; Android below 16; an `.aab` with an adapter; a Gradle build (none is
installed); `scion dev` on a device with an adapter. After a hot reload an app runs in the interpreter,
which has no plugin bridge, so plugins are *blocked* there; the guide says so, from the code, not from a
run. **Blocked:** everything native on iOS. Nothing was written for it, and on iOS every native plugin is
still *blocked*. An app in safe Rust has no way to write to the device's log: the example runs
`/system/bin/log`, and a real API for it is missing.

**Held for the candidate and landed with it:**

- **Seven types that hold a credential no longer print it** (`ee32c28`): the options of `ship`, `deploy`
  and `dev`, the signing configuration, the agent protocol's authentication, and the state of the QR
  preview server, whose manifest also carried the token inside two addresses. Nothing printed them; one
  `{:?}` in an error message would have been the first.
- **The iOS host's SDK modules are linted** (`e2de822`). The gate linted `scion-ios` in five feature sets
  and never with one of its twenty `sdk-*` features, `voice` or `background`; the Android step's agent had
  found the same hole on Android. Turned on, iOS failed once: the fallback that sets the badge on iOS 15
  calls a method deprecated since 16, inside a needless `unsafe`. Both hosts with every `sdk-*` feature are steps
  of the gate now (56 stepped commands). [30 December: first written as "every feature", which does not
  hold. The Android host's `hot-reload`, `ota`, `devtools`, `motion-acceptance` and `voice` and the iOS
  host's `motion-acceptance` are in no step; review of C3, finding 8]
- The guide's rule list names the module rules and the two limits (`e6e5e2a`).
- **`ARCHITECTURE.md` and `llms.txt` are regenerated, once, last** (`a7b0232`). Their test had failed in
  every run since step 1, by design.


**Candidate C3 is cut: `c0be972`.** The assembled tree — the adapter work, the four held commits, the
regenerated documents — went through the whole gate before it touched the branch. The first run, on
`a7b0232`, passed 55 of 56 steps. The one that failed was `cargo deny check`: the plugin crate of the new
example is committed exactly as `scion plugin add` writes it, a generated crate carries no licence field
(rightly, since in somebody's app it is theirs), and the licence check refused it. No build workstream runs the
dependency check; the whole gate does. Unpublished crates of this workspace are now exempt from the
licence list, which is the setting cargo-deny has for them, and everything from a registry is held to the
list as before (`c0be972`). **On `c0be972` the whole gate passed: 56 of 56 stepped commands, last line
`full-gate: passed`**, 673 seconds warm; its workspace test step ran 2,570 tests and all 2,570 passed, for
the first time since step 1 with no test set aside; the tree was clean after the gate's own
`docs --write`.

**What that run is, and is not.** It is the first time in this effort that a candidate passed the whole
gate. It is also one run, warm, by the coordinator who assembled the candidate — exactly the kind of
evidence the two earlier candidates were found wanting on. **Whether C3 passes is decided by the
independent rounds**, cold and warm, by a workstream that built none of it and may change nothing; they are
running now, and their record will be `docs/evidence/framework-09/c3-gate-rounds.md`. And the gate runs
nothing on a phone, a simulator or an emulator: a green gate is not device acceptance, and production
readiness stays NO-GO.

**The independent review of C3, and a round that does not count** (30 December, after the cut).

*The review.* A second workstream that built none of it read C3 against both reports and ran nothing
(`docs/evidence/framework-09/acceptance/c3-acceptance.md`). Of 55 claims, **42 hold, 9 do not, 4 cannot be checked from the record**. The numbers hold.
What does not hold is corrected where it stands in this report, each time in square brackets with the
date. It has twelve findings, and the reviewer would not release from C3 before the first four are
fixed: (1) a store build served from the shell cache runs its checks as a preview, so a
vulnerability, a DEGRADED check or a verify that did not run only warns, also with `--upload`; (2) plain
`scion ship` with a release key returns a distribution-signed package as a success, because the refusal
written for the owner's ruling is asked on the staged path alone; (3) that refusal keeps `--stage
post-dev` from finishing with a properly signed build; (4) on Android a background task opens a different
SQLite database from the app's and both report success. The second and third are in the code written for
the ruling on strict validation (`aee37bc`); the first is older (`015b4e7`, 9 December). The gate could
see none of the three: its staged-ship test uses a package that is not distribution-signed. The others: an iOS build that leaves out a Swift
adapter in silence, pickers that report a failure as "nothing chosen", `--with-local-ai` doing nothing,
a masked secret that `scion mcp search` lets an agent guess letter by letter, gate steps that lint
neither host with every feature, and eight smaller ones.

**C3 is therefore not a candidate to release from, and a candidate C4 follows.** Three workstreams are fixing
the findings in three worktrees (ship and signing; the Android host and runner; MCP, the check receipt
and two networking types), each with a test seen to fail first. The coordinator adds the missing lint
steps, lands the three through the whole gate, regenerates the documents, cuts C4, and then runs what
the review found had never run on a candidate's own packages: one emulator session (motion, job service,
backup, `device-power`, and a row written by a background task and read by the app) and `scion verify`
on both labs. One reading was made without the owner: a `post-dev` build is distribution-signed and
store-bound, so it is checked strictly, neither exempted nor refused (§8.2).

*The round.* The first independent round on C3 took the lock at 04:07:17. At 04:08:51 the main checkout
folder was renamed by stray keyboard input at the machine (`scion` became `44DGT`; a second Desktop
folder was renamed the same way at 04:13:07). Every linked worktree points at the main checkout by path,
so git stopped answering in all of them; two tests of the workspace step failed with `fatal: not a git
repository`; and the Cargo fork, which names its build root after the main checkout when git answers and
after the worktree's folder when it does not, began to compile the workspace again into a second root.
The round was stopped during step 25 (23 steps had exited 0, the workspace test step 101) and is
**void**: it has no exit status and says nothing about C3 either way. Its log is kept as
`~/.scion-gate/logs/c3-r1-cold.log`, and the verifier's files in `~/.scion-gate/logs/c3-evidence/`.
The coordinator copied the repository's git data to `~/.scion-gate/backup/`, told the owner, renamed the
folder back at 04:24:00 (the same folder; nothing was relinked) and deleted the stray build root with the
lock held. The verifier had lost its shell with the path and had stopped; a new verifier was
started, and its void conditions name this case: a round is void if the checkout's path or the worktree's
git link changed while it ran. The fork ignores `build.build-dir`, so the build root cannot be pinned
against a rename; it can only be detected.

*The rounds that count.* The second verifier ran three rounds on C3 itself (`docs/evidence/framework-09/c3-gate-rounds.md`,
`0290769`): `c3-r1b-cold`, `c3-r2-warm` and `c3-r3-restore`. Each ended with exit 0 and a last line of
`full-gate: passed`, 56 of 56 steps; the three agree on every step and on all 3,243 test results (3,227
passed, 16 ignored; the workspace step 2,570 of 2,570 each time). The coordinator read the three logs
again and counted the same. The verifier's watcher is a corrected copy of the first verifier's: that one
looked at the git link only every twentieth sample and could have missed a rename undone within
seconds. Proved on a scratch repository through the real lock, it found no foreign build in any round.
The test race of the previous candidate is gone: the binary that failed 130 of 200 repeat runs on C1
failed 0 of 200.

**C3 passes its gate, and repeatably. What that is not:** (1) **no round compiled C3 from nothing.**
The first round was meant to be cold and was a restore: the shared store had been filled by the
assembler's own run, each round compiled one crate of the workspace, and SCION016 read the same two iOS
release binaries three times. A cold build of C3 is *not executed*. (2) Three agreeing rounds do not
exclude a rare race: a fault that fails up to 63% of rounds can still pass three. (3) The gate leaves
things unrun, which the rounds list: eight ignored tests that are in no step, routes in `scion verify`
(*unsupported* there: the app the gate verifies declares none), the two limits (skipped: none are
configured), and everything on a device. (4) It tests none of the review's findings. For C4 the first
round will be made cold by emptying the workspace's build root first, with nobody else building.

**The fixes of the review: candidate C4 is `2cdbf8f`** (30 December), the published commit that passed the whole gate with
what three readings and a test of the finished program had found fixed. Later commits change documents alone, and its gate
says nothing about them. Three workstreams took the findings of the first review, confirmed each
against the code, and changed it. A fix has a test that was seen to fail first, unless the table says
otherwise. The coordinator joined them, added the lint steps, corrected `AGENTS.md` and regenerated the
documents.

| Finding | What the code does now | What holds it, and what does not |
|---|---|---|
| 1, 2, 3: store checks | One rule. A build that is bound for a store or signed for distribution gets the strict checks, from a cached shell as from a new one, with `--stage` or without. The key is read before the build; if it cannot be read, the finished package is held to the same checks. `post-dev` is checked and then delivered. `post-dev --ad-hoc` stays advisory | Eight cases on a cached shell, the plain command with a real release key on Android, `post-dev` with a distribution-signed stand-in. On iOS the tests were seen failing on a weakened build, not on the old code. *Not executed*: a real Apple identity, an upload, a Gradle build, a cloud VM |
| 4: a task's directories | The app and a background task ask Android for each directory through one function. A directory that cannot be told makes the call fail with the reason. The app's stored data did not move | A host test of the rule and a test that reads the source. **Only a phone can show the behaviour: *not executed***; the procedure is at the end of `native-ui/android.md` |
| 5: iOS adapters | An iOS build refuses by name an adapter that lies as source in `native/ios/` with no `.xcframework` pinned, and notes a plugin that brings nothing | Ten command lines. `scion plugin new` wrote such a source, which would have stopped every iOS build of the app; it writes a template now, as `scion plugin add` does |
| 6: pickers | Only a cancel is an empty list. No activity is *blocked*, a call that threw is *not executed*, an activity made anew is *inconclusive* | Tests on the host and on a desktop JVM. The same defect on iOS is fixed and only linted. **28 other calls** log their failure now and still cannot tell the app: their signatures are frozen (knowledge entry 0042 stays open) |
| 7: `--with-local-ai` | Refused as *unsupported*, with a non-zero exit | Seen failing first |
| 8: lint steps | Every feature of both hosts is in a lint step: seven steps more, 63 in all | All seven were clean the first time |
| 11: guessing a secret | `search` matches the masked line. Worse than reported: `password = "…"` with spaces around the sign was never masked, so `search` printed it. Three more tools could show a credential and are fixed | Left as it is: `patch_apply` still confirms a guess at a *whole* line |
| 12: smaller ones | `get_stores` of a release build says *unsupported*; `scion sdk status` exits non-zero; the receipt of `scion check` names what it did not read and says that the phones were not compiled; `aps-environment` follows the signature; a store package may not carry the motion probe; two types of `scion-net` print lengths and not content | Release builds of the browser host and the wasm guest gave the same empty answer, and say *unsupported* now |
| 9, 10 | Nothing: they are about evidence | *Not executed* so far |

**Evidence.** The whole gate on the joined tree (`1b37a8f`): 63 of 63 steps, `full-gate: passed`, 2,609 of
2,609 workspace tests, 1,531 seconds. One run, by the coordinator who joined it. After it the process
records were reworded; the change touches no code beyond one comment, the text of a test fixture and the
name of the gate's own directory.

**A run that hung, and why.** A later partial run stood still for 37 minutes. It had been started without the
project's JDK, so the signing tests called this machine's default one, whose `keytool` starts and never
ends (knowledge entry 0020). `scion ship` waited for it without a limit. The gate sets the JDK itself and is
not affected. A tool of the JDK or the Android SDK now has one minute to read a key and five to sign; then it is
stopped, and the error says that the JDK may not work and how to pick another. Apple's `codesign` has no limit: it can
wait for a person at a Keychain dialog.

**The first public commit did not pass the gate.** The work was published as one commit, `537bb3a`, and the gate
ran on that commit too, although its code had passed. One test failed: `scion handoff` keeps the record of a
branch under 20,000 bytes, and a commit that changes all 49 knowledge entries made one of 77,611. The test had
been right all along; no earlier commit had asked that much of it. The record now gives the newest five entries
in full, the others by title and marked so, and says how many commits it does not list, where it used to report
the 40 it showed as all there were. The gate was stopped after 27 of 63 steps. **`537bb3a` is therefore not a
candidate**, and neither are the seven that were tried after it. The eighth is C4:

| Commit | Steps that ended | Outcome |
|---|---|---|
| `537bb3a` | 27 | *failed*: the record above |
| `7599f9f` | 24 | *inconclusive*: the terminal the gate ran in was closed. It runs apart from one now (`scripts/gate/detached.sh`) |
| `8184dc3` | 40 | *failed*: two steps, one test. Knowledge entry 0005 named a test that this commit renames |
| `c7f752a` | 0 | *not executed*: `full-gate.sh` had no executable bit in a fresh checkout |
| `62ee308` | 3 | *inconclusive*: the gate's Cargo shim took a test's missing storage guard for a full disk and stopped the run |
| `45f562c` | 67 of 67 | ***passed***: 2,622 of 2,622 workspace tests, 3,282 in all steps, 1,601 seconds. No candidate all the same: the third reading below had found two ways to a masked secret by then |
| `9f9cac9` | 67 of 67 | ***passed***, 1,285 seconds. No candidate either: a test of the finished program found a way around the check of patches |
| `3f82a51` | 25 | stopped by hand, all 25 passed: the reference apps were being repaired |
| **`2cdbf8f`, candidate C4** | **69 of 69** | ***passed***: 2,634 of 2,634 workspace tests, 3,297 in all steps, every screen of both reference apps, 1,555 seconds, by who assembled it; and three rounds by a verifier, one from nothing |

**The second review** ([`c4-acceptance.md`](evidence/framework-09/acceptance/c4-acceptance.md), read at `4865d74` by
somebody who had built none of it) confirms F1, F3, F5, F7, F8 and F12, and most of F2, F4 and F6. It found ten things,
four of which it would not release with, and the gravest were in the newest scripts:

| Finding | What the code does now | What holds it |
|---|---|---|
| 1, 9: backup | A worktree that git cannot read stops the backup; it used to count as clean, and the backup then proved itself *passed* without that work. Links are followed, no two folders share an archive, what comes back is compared byte for byte, and what is not in the backup is named | A test that breaks one worktree's link, seen failing first, and six more |
| 2: setup script | A download with a wrong checksum is deleted and nothing of it runs. Bash ignores `set -e` in a condition, so it was installed. `rustup` has a recorded checksum too | Three of four tests failed on the reviewed script |
| 3: C4 | It was described as something that exists. The table above and §8 say what is so | |
| 4: signing | An Android key counts as a debug key only by the three names that the Android SDK and Scion give theirs. `scion build`, `deploy` and `phonycode build` refuse a certificate for distribution: they run none of the checks a distributed build is owed, and `scion ship` does | A table of names; an `.app` that stays unsigned with a stand-in certificate for distribution. *Not executed*: a real one |
| 5: secrets in `search` | A private key is masked from its first line to its last, whatever is put in between, also right behind a certificate. Masked too: values below their name (YAML, TOML, JSON, code broken over lines), beside a name that is a value (`name: DB_PASSWORD`, `value: …`), in XML elements, and in single quotes in JavaScript. `patch_apply` refuses a patch after which more of a masked line could be read, under whatever name the disk opens the file | Tests of these forms and of such patches, which failed on the reviewed code. It stays a guess by name and shape: `--read-only`, and no secrets in the tree, is what protects them |
| 6: picked documents | One that could not be copied is a failure with its reason, as a photo was already, and no half of it stays | On a desktop JVM. On a phone: *not executed* |
| 7: dependency audit | An answer without a list of vulnerabilities counts as "did not run" | A test of the reading |
| 8: acceptance of a new machine | The signing rows look at what `scion ship` really says; *blocked* no longer exits 0; the installation is added up over all runs of the setup script | Five tests with stand-in commands |
| 10: smaller | An exit that only travels gets a fade when motion is reduced on its way. The sentence on time limits above and three in the guides were too wide | The exit's test failed on the reviewed engine |

**A third reading,** of these fixes ([`c4-fixes-review.md`](evidence/framework-09/acceptance/c4-fixes-review.md),
`4865d74..45f562c`), found seven of the ten closed, the one on C4 open and now said to be, and those on `search` and on
the restore closed in part. It would not release with the first of these two. A Mac's disk opens `a.yaml` as `a.YAML` too,
and under that name a patch could uncover a masked value; and a key joined to a certificate without a line break was shown
whole. It also found that the new masking hid most of some source files, that the restore guide failed for the main
checkout, and that the backup missed what git had been told not to look at. All of it is fixed, with tests that failed on
what was read. The table above describes the code after that.

**Then somebody tried to break it.** A tester who had built none of it used the finished program (`9f9cac9`) with secrets
made up for it, for twenty minutes. Of 39 patches written by hand and 87,000 random ones, one kind made a masked line
readable: a stray carriage return at its end changes what the line is when a patch rewrites the file. `search` also
showed private keys in ten forms, four of them everyday ones (put together by PHP, Java or a shell, or encoded in Base64 once more), and
secrets under names it did not know, such as `apiKey`, `secretKey` and `JWT_KEY`. Now a line that a patch does not touch
stays the same to the byte, which also ends a fault of its own: every patch of a file with Windows line ends had
rewritten all of them. A key is known by the shape of its lines wherever it stands, a name by its last words however they
are joined, and files that are made to hold credentials (`.netrc`, `.npmrc`, `.pgpass`, `*.tfvars` and others) are not
shown. The tester's own scripts, run again, get past none of it; 159,000 random files with 70,000 patches, with stray
carriage returns among them, neither. **What it cannot do:** the rule goes by name and shape. A password under a name
that says nothing is shown, and a secret does not belong in a working tree.

**Both reference apps pass `scion verify`.** Eleven of their screens did not, and behind them were seven faults, all of
them at large type or on the narrowest phone. Three were in the components, so every app had them: a status pill ran off
the screen, the legend of a donut chart lost its names, and the arrows of the calendar shrank to 25 points. The others were rows in which an
amount pressed the name beside it to nothing; the amount goes to the next line now, and a recycled row grows with the
type. A day of the calendar is 39 points wide on a phone of 320, where seven of 44 do not fit; the component says so, and
the report counts it as justified, not as passed. Tests hold all of it at three times the type size, and the
gate opens every screen of both apps (69 steps).

**Found on the way:** every run of the two labs' tests left a few hundred folders in the system's temporary
directory, 3,331 of them in one day on this machine. They remove their own now, also when a test fails, and so do two
test files of `scion-platform` that were found the same way afterwards.

**The gate's own scripts had three faults** from their move into the repository, and running them from there found all
three. The shim that puts Cargo under the storage guard looked for the real Cargo in `PATH` and took the stand-in of a
test, which handed back to it, for ever. It took a storage guard that was not there for a full disk. And
`full-gate.sh` was not executable, which the self-test hid by starting it through `bash`. The self-test has all three
cases now.

**A machine that can be set up again** (30 December). The gate ran under a lock, a storage guard and a self-test
that existed on one machine, two scripts looked for a JDK on one external disk, and nothing said how to begin
on a new Mac. Now:

- `scripts/setup/bootstrap.sh` installs the versions in `versions.env`, from their publishers and
  checked, and says what only a person can do. `scripts/setup/acceptance.py` then does a developer's work,
  measures it, and gives each check one of the six states. `scripts/setup/rehearse.sh` runs that in a clone from
  the network with an empty home folder, an empty environment and Cargo as Rust ships it.
- `scripts/gate/` holds all of the gate. `env.sh` takes a JDK only when it can make a key.
- **The Android runner builds to the same bytes** on any day and in any time zone, so whoever builds it can
  compare it with `scion.lock`. The archive carried its date; `classes.dex` is unchanged.
- `scripts/recovery/backup.py` puts what is on no server into one encrypted image and proves it by restoring:
  every ref, every file by its SHA-256, and the uncommitted work of each worktree. `RESTORE.md` is the way
  back, and `PRIVATE_HISTORY_SYNC.md` the plan for a private repository, which waits for the owner to name one.

*Not executed:* the bootstrap's downloads, which only a fresh machine tests. The results are in
`SCION_MACHINE_RECOVERY_REPORT.md`.

**What the integration cost the plan's assumption that code written without a compiler is the risk.**
Eleven workstreams were written without one. They built with very little change — one missing `match`
arm in 4,800 lines of the bridge, nothing at all in the architecture work. What broke, six times, was
found by widening what was run: per crate, then the workspace, then the whole gate. Two lints and a doc
test that no later step looked at; fault patches that no longer applied; a scaffold template broken by
the coordinator's own change; a licence check that the last step's example did not pass; and on a device, two defects in code that had
passed everything else — a task that waited for the next touch, and secure storage that failed on every
thread Rust starts.

### 4.1 Wave 1 research results — what changed the plan

**A12 (Apple signing and distribution, `7733772`, all code-read).** Two findings acted on at once,
because each is a false *passed*:

1. **A staged iOS build could change the Apple developer account without asking.** `release.rs`
   passed `-allowProvisioningUpdates` on every `xcodebuild` archive and export; Apple documents that
   flag as permitting Xcode to register bundle ids and create certificates and profiles. It did not
   need `--upload`, and the dry run did not mention it. **Fixed:** the flag is emitted only with an
   explicit `--allow-provisioning-updates`, which is declared in the options table (so
   `p6_declared_options_are_read` enforces that it is read) and adds a report note naming what Xcode
   may do. Without it a build that needs provisioning fails in Xcode with a provisioning error — a
   visible *blocked*, not a silent account edit. This is the directive's "require appropriate
   authorization for account changes" applied to the one place it was missing.
2. **The Xcode probe could not fail on a Mac.** `scion check` looked for `xcrun`, which is a shim in
   `/usr/bin` on every Mac, Xcode or not — so the `DEGRADED` path from `16cb7bc` could never report a
   missing Xcode. **Fixed:** the probe now takes `xcode-select -p` and counts Xcode as found only when
   that developer directory carries `Platforms/iPhoneOS.platform`; the Command Line Tools alone do
   not. *Blocked* is now representable.

A12 also corrected the brief: staged builds **do** generate an `.xcodeproj` and let Xcode sign;
`notarytool` does not replace `altool` for iOS uploads; `strip = "symbols"` does not prevent
symbolication (the dSYMs being overwritten later does); `panic = "abort"` disables Scion's own
`catch_unwind`-based crash reporter in release; and `scion ship` *does* verify the app being shipped
since `f97f23a` (the `AGENTS.md` row is stale). Open defects it recorded, Apple's response untested:
vendor frameworks dropped on the direct path mostly without warning; store builds on the direct path
signed with the development push entitlement; `[links] hosts` has no effect on iOS; the SDK version
is never checked although Apple has required the iOS 26 SDK since 2026-04-28; the generated privacy
manifest always declares no tracking and no collection; `--cloud` can only produce ad-hoc builds.

**A1 (repository and competitive audit, `3ceaca9`).** Four corrections already folded into this
report and 08.3's. Defects no report recorded, found by reading and not reproduced: on-device AI
cannot answer (the Apple and llama.cpp backends error on every path, `candle` is an empty feature,
and the README sells both as working); AI failures are swallowed — a refused connection waits
forever and the hybrid router cannot fall back once an engine has claimed availability; Android
`permissions::request` reads the status before the user can answer the prompt. Competitive position,
stated without flattery: ahead on installed size, built-in architecture rules and (in design only)
the one-command layout audit; behind in most other areas; the cheapest serious gap is that text
fields cannot request an email or number keyboard or offer a saved password. Startup time is unknown
against all twelve frameworks. There is **no FRAMEWORK-09 or FRAMEWORK-10 directive in the
repository** and `FRAMEWORK_07_3_REPORT.md` was required but never written.

**Owner rulings received 2026-12-29 (the table below is resolved by them; kept for the record):**
**AndroidX — approved**: the base runner stays lightweight; optional plugins and capabilities may bring
AndroidX, Material, Compose, WorkManager, CameraX, Media3, Credential Manager, Play Billing, FCM and
other official dependencies; unused optional capabilities must not grow the app. **Swift and ObjC
adapters — approved**: isolated framework adapters where Apple's APIs require them, a dedicated Swift
adapter for StoreKit 2, generated extension targets for WidgetKit, ActivityKit, Live Activities, App
Intents, notification and share extensions; SCION004/005 to distinguish authorized native directories
from ordinary Rust code; business logic and primary APIs stay Rust-first. **Plugin bridge — priority**:
extend `scion-plugin`, complete the Rust↔Swift/Kotlin bridge, audit all 150 entries, never report an
unexecuted native operation as success. **Commercialisation — approved** (StoreKit 2, Play Billing,
APNs, FCM, RevenueCat interop); macOS-hosted `StoreKitTest` behind the lock; no automatic retry of an
ambiguous purchase; partial refunds reconcile verified transaction and entitlement data under explicit
app policy; no real charges. **Signing — strict checks for every distribution-signed or store-bound
artifact even without upload**; dev builds advisory with visible limits; restore production dSYM
coverage with a genuinely verifiable app; explicit owner authorization for uploads, submissions,
releases, certificate and account changes; signed approval independent of SDLC profile; the owner
designates the approval key separately — never generated, assumed, disclosed or substituted; Play
internal-testing workflows may be prepared, uploads need separate authorization; organisation accounts
preferred; Firebase dev/staging configuration prepared without creating external resources.
**SDLC — Hybrid approved for Scion**; all six profiles supported; metadata outside binaries; regression
gate infrastructure moved or packaged into a reproducible version-controlled workflow where practical —
no machine-local script as the sole source of release acceptance; `ReceiptStore::passing` fixed.
**Windows iOS — continue W21–W24 on compliant work only**: Windows-native Rust development, host-side
testing and SDK-independent compilation, toolchain contracts, authorized remote macOS providers, secure
artefact transfer, device-provider interfaces, mock-provider tests, IDE contracts, DX, capability
negotiation; **Apple SDK installation, linking on non-Apple hardware and virtual iOS execution are
blocked pending qualified legal review**; fix the `scion phonycode` false-success defects now.
**Hardware**: heavyweight builds resume only on adequate, reliably charging power; follow the fixed
integration sequence; do not re-run tests against superseded candidates.

**Rulings the owner must make before Wave 3 briefs are written** — surfaced, not blocked on:

| Decision | Tension | Affects |
|---|---|---|
| **AndroidX and Material** | The directive names WorkManager, CameraX, Compose interop and Material 3; the standing decision is that the runner bundles no androidx. A14: keep it out — platform APIs cover most of the list; only Play Billing, FCM, Maps and ML Kit lack one. **A13: Play Billing itself depends on `androidx.core` and `androidx.activity`**, so "none in any app" removes Billing, FCM and Play Integrity; **recommended wording: "the runner bundles none; a plugin may bring it"** | A3, A13, A14 |
| **Windows-first iOS: proceed at all?** (W21) | Apple's Xcode/SDK agreement (§2.5, §2.7) and Developer Program agreement (§2.6) bar Apple's software on non-Apple computers, "or to enable others to do so"; BYO-SDK, WSL and process separation do not change that. Recommendation: off a Mac, linking answers *blocked* until written agreement; the PC compiles a static library, a Mac links. **W22–W24 are held on this ruling.** Engineer's reading — obtain legal advice | owner, W21–W24 |
| **Virtual iPhone on a Mac — also blocked?** (W23) | W23 assumed the ruling covers it; the CLI currently defaults to a virtual iPhone when no USB phone is present | owner |
| **May a Windows CI job be added?** (W23) | Would exercise the Windows CLI faults (path separators, `.gitattributes`, unmeasurable disk) using nothing on this Mac | owner |
| **Counsel: may the virtual-iPhone client remain in a published crate if unreachable?** (W23) | Deleting it is the cautious choice | owner / counsel |
| **May the iPhone XR be used for the first device checks?** (W22) | They reset its privacy choices, restart it and install an app | owner |
| **Pairing: Scion's own prompt, or Apple's programs?** (W22) | W22 suggests Apple's programs for the first release | owner |
| **Counsel: may Scion speak undocumented protocols to Apple's Windows service; how do the terms treat the developer disk image and profiles on a PC?** (W22) | all device libraries rest on reverse-engineered protocols | counsel |
| **Should `scion ship --cloud` lose its default image?** (W24) | it is third-party-hosted with Xcode preinstalled — §2.9/§5.1(d) exposure; recommended yes | owner |
| **May a PC ever upload directly?** (W24) | recommended no for now — the Mac could no longer check the file is the approved one | owner |
| **Who asks Apple or a lawyer, and under which accepted agreements and country?** (W24) | no one has yet; a review must know which agreements were accepted | owner |
| **Play Console account: personal or organisation?** (A13) | A personal account needs 12 testers for 14 days before production | owner |
| **May a Firebase project be created for FCM testing?** (A13) | Nothing about FCM delivery can be verified without one | owner |
| **May Scion upload to Play at all?** (A13) | Recommended: testing tracks only, starting with internal, a person running every upload | owner |
| **Swift in an app for widgets/extensions** | No build path can produce an extension, `SCION004`/`SCION005` refuse any Swift, Kotlin or Gradle file, yet the plugin catalogue offers `home-widgets` and `live-activities`. A12 recommends allowing Swift in one directory; the alternative is marking both unsupported on iOS | A2, A11, A14, W24 |
| **Swift in one *framework* crate** (A10's reframing) | StoreKit 2's async API is Swift-only; one adapter crate with one Swift directory lets the app stay Rust. If no, only Apple's deprecated API remains and it needs a backend. Distinct from the app-level question above and not yet asked | A10, A14, A2 |
| **May a Mac-hosted `StoreKitTest` target run behind the build lock?** (A10) | It would take the adapter to "tested on macOS" — not iOS evidence, but far above code-read | A10, coordinator |
| **Partial refund default** (A10) | Suggested: take back that share of a consumable, keep everything else | owner |
| **Strict store checks for any release-signed build** | A build signed with a distribution certificate but without `--upload`/`--stage production` gets only advisory checks today | coordinator (`ship.rs`) |
| **Signature on every store upload, even without an SDLC profile?** (A16) | Today only the store credentials stop an agent from releasing; A16 left that behaviour alone | coordinator (`ship.rs`), A16 |
| **Which key is the owner's approval key?** (A16) | It should demand a touch or passphrase each time | owner |
| **Should this repository adopt the Hybrid profile?** (A16) | Its gate lives in `~/.scion-gate/`, outside the repo, and would have to move in first | owner |

**A14 (native libraries and interoperability, `3c0d45c`, all code-read).** Two corrections to the brief
that change Wave 3: **a plugin contract already exists** — `scion-plugin` holds a 150-entry catalogue,
Swift and Kotlin generators and pinned archives, but nothing connects the Rust half to the native half,
so the 111 entries needing native code cannot run; Wave 3 extends it rather than designing a second
contract. And `.with_native_view` runs on Android (already corrected above). Conclusions, as stated:
30 of 36 Apple frameworks need no Swift, AuthenticationServices is the best first addition, and
widgets/Live Activities/share extensions need an app-extension target no build path makes; on Android
most of the list has a platform API so **androidx should stay out of the runner**, with Play Billing,
Firebase Cloud Messaging, Maps and ML Kit the four with no platform equivalent — which is A14's input
to the AndroidX ruling below; let Xcode and Gradle resolve packages (Scion already writes a `maven` key
and then ignores it); bundle no third-party provider, Supabase fitting best because it needs no native
SDK. Sizes given are compressed downloads, not app growth.

Defects A14 found, with the owner each goes to:

| Defect | Effect | Owner |
|---|---|---|
| `ScionActivity.aar` carries the demo app's manifest | a brownfield host gains a second launcher icon plus camera and microphone permissions | A3 |
| photos and media-library modules request `READ_MEDIA_IMAGES` | Play restricts it and neither module needs it | A3, A15 |
| browser module places `<intent>` inside `<application>` | the Android build should fail — **inferred; one packaging run settles it**, routed to P2 | P2 → A15 |
| `push::install_remote` stores a transport nothing starts | a correct Firebase driver would still error | A11, A13 |
| release `panic = "abort"` | the documented panic firewall and crash callback rely on `catch_unwind` and do nothing in release (A12 found the same) — a `panic::set_hook` still runs under abort, which is the likely shape of the fix | A7, A20 |
| an embedded screen on iOS opens once per process | the second open shows an empty view | A2 |
| the 16 KB page-size check ignores the RELRO rule | the nine Scion libraries comply; vendor libraries go unchecked; Google blocks failing updates from 2027-02-01 | coordinator (`store_audit.rs`) |

Also noted for W21: `crates/scion-cli/src/phonycode_cli.rs` already exists. The Windows addendum's W1
("audit existing … before introducing new modules") applies to it first.

---

## 5. P1 — Comprehensive route verification · APPROVED, deferred

`RouteTrait::every_route()` is approved and is implemented **after** P9's frozen series concludes. It
extends the existing router and verification architecture; **no second routing system.**

Required enumeration: tab roots, nested screens, modal routes, parameterized routes with declared
fixtures, authentication-dependent routes, deep links, and empty/loading/error states.

Two constraints carry the weight:

- **The mounted route is confirmed through observed application state**, never inferred from a
  requested identifier. This is the defect 08.3 §4.13 closed, and the new capability must not reopen it.
- **Debug-only route fixtures must not become release authentication bypasses.** The existing lab
  readers are `#[cfg(debug_assertions)]` and return `None` in release precisely so a shipped binary
  cannot be deep-linked past its passcode by an environment variable. That property is preserved.

Reporting is per route and separates **requested, observed, verified, failed and unsupported**.

*Design credit: P7, from the 08.3 investigation. Its three reasons are recorded in 08.3 §4.13.*

---

## 6. P2 — Application-wide quality verification

*Pending. Interfaces under investigation: `--all-screens`, `--all-flows`, `--visual --all-screens`.*
Reuses existing verification infrastructure.

Coverage required: layout overflow, zero-sized components, interactive overlap, unreachable controls,
navigation correctness, missing assets, placeholder content, accessibility, font scaling, light and dark
appearance, keyboard behaviour, safe areas, loading and error states.

**The acceptance test for this section is fault planting on non-entry screens.** A verifier that covers
26 screens and only ever detects faults on screen 1 has not been shown to work. P6 established that five
of `scion verify`'s eleven detectors had never been shown to fire at all — `zero_area`,
`sibling_overlap`, `interactive_overlap`, `placeholder_copy`, `release_links_interpreter` — and
`crates/scion-cli/tests/p6_every_verify_check_fires.rs` now covers that on the entry screen. The
non-entry case is open.

---

## 7. P4–P9

*Pending; each section states its evidence tier before its findings.* P4 native SDK behaviour · P5
premium visual quality · P6 performance completion · P7 developer convenience · P8 clean architecture
acceptance · P9 complex application development workflow.

**P9's timing rule, recorded now so it cannot be softened later:** the elapsed time includes debugging,
builds and acceptance, and **failed attempts are not excluded from the result.** Token consumption is
measured when the inference server is available; until then deterministic context size and developer
effort are reported **separately**, never combined into one figure.

---

## 8. Remaining production blockers

**Production readiness: NO-GO** (30 December 2026). Candidate C4, `2cdbf8f`, passed the whole gate,
its own packages did what they should on one Android emulator
([`c4-emulator.md`](evidence/framework-09/acceptance/c4-emulator.md)), and three independent rounds of the gate, the first of them a build from nothing, passed and
agree in every one of 3,313 test results ([`c4-gate-rounds.md`](evidence/framework-09/c4-gate-rounds.md)). **So C4 has passed its own
gates.** That does not change the verdict: the
gate compiles, lints and tests on this Mac, an emulator is no phone, and nothing has been seen on iOS.

### 8.1 What stands between C4 and a release

| Blocker | State | What would lift it |
|---|---|---|
| **What was repaired after C4 is in no accepted candidate** | C3 was not accepted (`docs/evidence/framework-09/acceptance/c3-acceptance.md`), and three reviews led to C4. A fourth (`c4-last-fixes-review.md`), by a reader who wrote none of it, covers C4's last fixes without the masking of secrets: no screen was exempted instead of repaired, and no failed round can pass. Its eight findings are closed since, together with the rows below that say "after C4". The last fixes of the masking have been read by nobody but who wrote them, by decision. The whole gate passed once on all of this, on `50c3de6`, after a run on `48e1c9b` that *failed* in three of 69 steps: one run, by who wrote it | independent rounds on it, or on what comes after it |
| **A new text size left an open screen with its old sizes** | found by the fourth review, older than C4, *closed* after it: text grew, and what had been computed from the text size while the screen was built stayed, such as the height of the rows in a recycled list. The tree is built again over its state now, as it was already when light and dark switch, on both hosts Seen on the emulator: a list takes its new rows, and a half-filled form keeps what was typed (`after-c4-large-type.md`) | a phone, and iOS |
| **Large type breaks words in both reference apps** | found on the emulator after C4, *open*: 490 places in Finance Lab and 257 in Travel Lab where a word is broken although the screen has room for it, 33 of them at the usual size. `scion verify` reports them now and does not fail on them. The worse half was amounts cut to "$2.…", 217 of them: *closed*, and a new one fails the check. Icons that stood beside the middle of their circles, and a back button in two lines, were faults of the framework and are *closed*, too (`after-c4-large-type.md`) | segmented controls with fewer or shorter labels, and rows that wrap; then the check can fail |
| **C4 was built from nothing once** | Three independent rounds *passed* and agree: from nothing in 2,299 seconds, then warm and restored in 784 and 782. The last two repeat the running of the tests and not the compiling | a second build from nothing, best on another machine |
| **A new app was not checked for SCION021 at first** | found by the rounds, *closed* after C4: the check asks Cargo offline, and a scaffolded app resolved a newer `jni` than the framework has, so `scion check` said *NOT RUN*, and only `--require-tools` failed on it. `scion new` brings the framework's versions now, fitted to the app by Cargo and without a network, and where the check still cannot ask it says what to run. A new app is also built with the versions the framework is tested with | the next candidate's gate |
| **`scion verify` audited an app in other versions than it ships with** | found while the row above was repaired, *closed* after C4: the harness resolved versions of its own, the newest of the day. For Finance Lab 52 of 360 crates were others than in the lockfile (among them `indexmap`, `smallvec`, `tokio` and `wasmi`; `taffy`, which computes the layout, was the same), and once resolved they stayed when the app's lockfile changed. It starts from the app's lockfile now, needs no network, and compiles nothing twice for it. C4's own results for both labs were measured with the newest versions of 30 December | the next candidate's gate |
| **`round.sh` ended with 0 also after a failed round** | found by the rounds, *closed* after C4: it exits 0 when the round counts and the gate passed, 1 when it counts and the gate did not pass, 3 when it does not count, and a test asks for each | nothing; the next candidate's rounds use it |
| **Android beyond one emulator session** | C4's own packages *passed* every part on one virtual device, Android 16, arm64: a task's database, the pickers and their failures, the native plugin, backup and restore, ten runs of the motion app (`docs/evidence/framework-09/acceptance/c4-emulator.md`) | a phone |
| **iOS has only been looked at** | since 30 December the host runs under Mac Catalyst and in the iOS 26.3 Simulator (iPhone 17 Pro), and the gallery starts there with `scion dev`. Until then every iOS row said compiled and never seen. The eleven rows of the Apple UI work, fades, gestures and the SDK modules have not been gone through yet | the packages `mac-host` and `native-ios` of `docs/evidence/framework-10/register.md`, and then a phone |
| **A real iOS archive** | *blocked* until 30 December, 17:20, when the owner allowed the iOS platform to be installed. Xcode archives the gallery since, unsigned: the app, its symbols, icons and privacy manifest. It also showed a fault that nobody could see before: the project Scion generates does not link Metal, so an app with a shader cannot be archived without a hand. That is *open* | the project links what the compiler says the app needs; then a signing identity |
| **GitHub's own CI** | *not executed* on this line: the workflows run on `main` and on pull requests. So nothing of it has been built on Linux since it was published | a pull request, which is the owner's to open |
| **Android on hardware** | *not executed*: no phone, no Android before 16, no restart, no TalkBack | a phone |
| **Signing, stores, commerce, push** | *blocked*: no Apple or Google account, no Firebase project, no Play Console; no purchase can be made on any path | accounts, and the owner's decisions of §4.1 |
| **Native plugins** | one of 150 catalogue entries has run, on the emulator. On iOS all are *blocked*: no build compiles a Swift adapter | an iOS adapter build path, which needs the two rows above |
| **The reference apps have bars and chrome of their own** | Both pass `scion verify` since 30 December, and the gate asks for it: Finance 33 of 33 screens in 792 scenarios, Travel 40 of 40 in 960. (The "25 of 33" and "37 of 40" given here before were the screens that passed.) What is left is their migration to native navigation, tab bars and glass chrome, which the owner ordered for after the gates pass: *not executed* | that migration, and a look at it on a phone |
| **Legal** | *blocked pending review*: Apple's SDK off a Mac, a virtual iPhone on any host | counsel, by the owner's ruling. The CLI blocks both by construction |
| **Performance** | nothing measured on a phone; no 60 or 120 FPS is claimed | a device |

### 8.2 Decisions made in integration that are the owner's to confirm or overrule

| Decision | Why it was made without asking | Where |
|---|---|---|
| **`NetError` can no longer be printed**, and `?` turns it into a `Failure` of the same state | with `Display`, a timeout became *failed* through `?` and `load_with_retry` sent the request again — the retry the owner ruled out. It is a second change to a frozen type | `fd1809b`, `ai/API_FREEZE_CHECKLIST.md` |
| **`PluginError` can no longer be printed either**; the telemetry queue's retry hint is no longer public | the same trap for a payment over HTTP whose answer was lost | `70b3046` |
| **The offline queue may send a change again** when its first attempt was inconclusive | same idempotency key, and the app starts the run. Never for a payment; a server that ignores the key applies the change twice, and the guide has to say so | `82666f1` (as A9 designed it) |
| **Under Reduce Motion an entrance and an exit fade** over 150 ms, in place, also when the preset only travels | ruled for both. What was leaving when the setting comes on stays where it is and fades there | `f92f140` and after |
| **`universal-links` is not marked delegated** in the catalogue | nothing else writes the associated-domains entitlement into a build | `d7af793` |
| **`scion plugin add` refuses** the 14 delegated and 2 unsupported entries | a generated crate for one would look like a plugin and could never be one | `d7af793`, `158fbc4` |
| **`scion ai init` refuses** for every backend | it wrote an entitlement a store build is then signed for, for engines that do not exist | `cd87101` |
| **Java is the default language of a generated Android adapter** | the build without Gradle has no Kotlin compiler | `0105c26` |
| **Unpublished crates of the workspace are exempt from the licence list** | a generated plugin crate carries no licence field, rightly | `c0be972` |
| **The whole gate is in the repository**, its lock, guard and rounds too, and sixteen steps were added to it | slow tests, feature sets and a release-only budget that no gate had ever run | `52cbe5b` and after |
| **A `post-dev` build gets the strict store checks**, so a DEGRADED check now stops it too; with `--ad-hoc` it stays advisory | it is distribution-signed and store-bound, and the ruling is strict validation for every such artifact. As first built, the stage was advisory and the late refusal made it unable to finish | review of C3, finding 3 |
| **The main checkout folder was renamed back** by the coordinator, 15 minutes after stray keyboard input renamed it, without waiting for an answer | a second folder had been renamed the same way, every worktree, the build cache and the workstreams' shells depended on the name, and the rename is undone in one step | the passage on C3's void round, above §4.1 |
| **An iOS build refuses a plugin adapter it cannot compile**, in `ship`, `dev`, `deploy`, `build`, `open` and `bench` | left out, it only showed on a phone. `scion plugin new` keeps its Swift as a template, so that a new plugin does not stop every iOS build | `efedc20` and after |
| **An app with `sdk-sqlite` and without `sdk-filesystem` keeps its databases in `files/` on Android**, which is backed up; turning the second on later opens new, empty ones | changing it moves an app's data. The proposal: let the first imply the second, as on iOS, and adopt a database that is there | `native-ui/android.md` |
| **When some of several picked items cannot be read, the rest arrive as a success** | the callback has a place for items or for an error, and is frozen | `native-ui/android.md` |
| **`scion build`, `deploy` and `phonycode build` sign nothing with a certificate for distribution** | the ruling is strict validation for every distribution-signed artifact, and these commands run no checks. `scion ship` makes the package, and `scion deploy --app <ipa> --no-sign` installs it | second review, finding 4 |
| **An Android key without a name, or with "debug" in it, counts as a release key** | only the names of the Android SDK's key and Scion's own say that a key is worth nothing | second review, finding 4 |
| **`patch_apply` still confirms a guess at a whole line** that holds a credential | refusing it would refuse valid patches, and a writable server runs code anyway; `--read-only` is what protects files | `cf718b3` |

### 8.3 Still open from earlier in this report

The owner's list in §4.1 stands as it was: the approval key, the Play Console account, a Firebase project,
use of the iPhone XR for first device checks, pairing through Apple's programs or Scion's own prompt, the
default image of `scion ship --cloud`, whether a PC may ever upload, who engages counsel and under which
agreements, and the default for a partial refund.
