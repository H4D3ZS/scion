# SCION — Comprehensive Completion Report

**Status: engineering integration in progress; production readiness NO-GO.** This report is the
directive's final deliverable (§18). It is written incrementally: each section names its evidence
source and states its tier. No section below claims anything a workstream has not stated, and nothing is
marked complete because it compiles. Where a result is pending it says *pending* and what it waits on.

The companion documents this one aggregates: `docs/SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md` (the
milestone narrative, every finding with its workstream and commit), `docs/evidence/framework-09/workstream-ownership.md`
(ownership, waves, and the **integration map** at its end), and the per-workstream evidence under
`docs/evidence/framework-09/`.

**Commit hashes** in this report are those of the development line. It was published as one commit on
30 December 2026, so most of them cannot be looked up in the public repository.

---

## 1. Exact commits and implementation provenance

| Candidate | Commit | What its evidence covers |
|---|---|---|
| Frozen regression candidate (08.3) | `431a793` | four rounds (P9): **not green, not repeatable** — one deterministic failure, one 10% race; `docs/evidence/framework-08/audit/gate-repeatability.md` |
| Integrated candidate C1 (08.4) | `d2c3133` | three rounds (C1-rounds): **not green, not repeatable** — stale generated docs and a 65% test race; `docs/evidence/framework-08/audit/c1-gate-rounds.md` |
| Integrated candidate **C3** | **`c0be972`** | cut 30 December after every step of the integration map and `scion docs --write`. The assembler's own run of the whole gate: 56 of 56 stepped commands, `full-gate: passed`, 2,570 of 2,570 workspace tests — one run, warm, **not the acceptance**. Independent cold and warm rounds by a workstream that built none of it: the first round is **void** (the checkout folder was renamed under it, §1.2); **three further rounds passed and agree**, 56 of 56 steps each with the same 3,243 test results, and none of them was a cold build (`docs/evidence/framework-09/c3-gate-rounds.md`). **An independent review by reading does not accept C3 as a candidate to release from** (§1.2) |
| Candidate **C4** | **`2cdbf8f`** | C3 plus the fixes for what three readings and a test of the finished program found (§1.2). The whole gate on this very commit: 69 of 69 steps, `full-gate: passed`, 2,634 of 2,634 workspace tests, and every screen of both reference apps, 33 and 40, by its assembler; then **three independent rounds, the first from nothing: all passed, 69 of 69 steps, and all agree on 3,313 test results** (`docs/evidence/framework-09/c4-gate-rounds.md`). Its own packages on one Android emulator: every part *passed*, the motion app in ten runs of ten (`docs/evidence/framework-09/acceptance/c4-emulator.md`). *Not executed*: a phone, iOS, a reading of its last fixes. Of the published commits before it two passed the gate and were not taken, and six failed, were stopped or could not start; the milestone report has the table and each cause |

**The integration map, as landed on `feat/scion-stability-04`** (29–30 December; every step was written
without a compiler by one workstream and built, linted and tested by another or by the coordinator):

| Step | What | Commit(s) | Workspace tests on the exact tree |
|---|---|---|---|
| 1 | State: an appearance switch keeps the app's state; six outcomes | `5cc197c` | (step verified per crate; see §1.1) |
| 2 | Verify opens every declared route | `9f2d47f`, lint fix `3b6cae4` | (per crate) |
| 3 | Tooling; the virtual iPhone is blocked by construction; nothing links off a Mac | `3faee54`, `aee37bc` | 768 of 770 (three crates) |
| 4 | Clean architecture: nine layers, module-level rules, two limits | `6a884d7` | 982 of 983 (five crates) |
| — | Two failures of the gate's own first steps, found by the first whole-workspace run | `a4f022d` | 2,373 of 2,375 |
| 5a | The plugin bridge | `70b3046` | 2,406 of 2,407 |
| — | Fault patches of the native-input checks, found by a rehearsal of the whole gate | `5fcc852` | 23 of 23 (self-test) |
| 5b | The standing of all 150 catalogue entries, in the product | `d7af793` | 2,412 of 2,413 |
| 9 | Scion Intelligence and `scion-ai`; `scion ai init` refuses | `59c9e3a`, `cd87101` | 820 passed, 2 failed (two crates, in the shared checkout, which held a test the commit does not have); 2,411 of 2,412 |
| 6 | Networking, storage, offline · native Android UI and runner | `82666f1`, `fa6dbf4` · `885b32f` | 2,464 of 2,465 · 2,505 of 2,506 |
| 7 | Native Apple UI, nine commits | `9d55f85` … `28cdd18` | 2,492 of 2,493 |
| — | The gate's step list is in the repository and checks itself | `52cbe5b`, `709837e` | (self-test of the gate) |
| 8 | Motion and gestures, nine commits | `882537b` … `ed5a823` | 2,539 of 2,540 |
| — | A network error keeps its state through `?`; `background-tasks` delegated | `fd1809b`, `158fbc4` | 2,540 of 2,541 |
| — | The `fullstack` scaffold template, which `fd1809b` broke and the second rehearsal of the gate found | `06eae82` | the CLI tests, two slow tests and the workspace lint; no device lint, no workspace test step |
| 5c | A build path for Android plugin adapters, and one adapter run on the emulator | `ff361f1`, `04ac5f1`, `0105c26`, `95a7614` | 2,565 of 2,566 |
| — | Held for the candidate: credentials not printed; iOS and Android SDK features linted; the generated documents; the licence check | `ee32c28`, `e2de822`, `98aa7e8`, `a7b0232`, `c0be972` | the whole gate, 56 of 56; 2,570 of 2,570 |

In every row the one failing test is the generated project documents, regenerated last by design (in the
rows with two, the other is a test that was held back on purpose and has since landed).

### 1.1 What the evidence of the early steps is not

Steps 1 to 4 were linted and tested **for the crates they changed**. The gate lints and tests the
workspace. The first whole-workspace run, at step 5, found two failures of the gate's first steps that
had been on the branch since step 2, and a rehearsal of the whole gate found a third kind since step 1.
All are fixed, and from `a4f022d` on every landing of a workstream ran the gate's workspace lint, the
device-target lints and its workspace test step on the exact tree. Two small fixes of the coordinator's
did not: `5fcc852` had a compile check and the self-test, and `06eae82` the CLI tests, two slow tests and
the workspace lint; the whole-gate runs after them cover both. The rows above say which is which.

*Corrected on 30 December after the independent review (§1.2), which found three things wrong in this
section as first written: "every landing" was not true of those two commits; step 9's first figure was
820 passed and 2 failed, not 820 of 821; and the networking step's fault-patch self-test ran before that
step's last rebase, not on the exact tree (later runs cover it).*

All commits are authored `H4D3ZS` and carry no trailers. The work is published on `feat/scion-stability-04` since
30 December; nothing has been merged to `main`.

### 1.2 Candidate C3 after its cut: a round that does not count, and a review that does not accept it

**The review.** An independent review of C3 by reading, with nothing run (`docs/evidence/framework-09/acceptance/c3-acceptance.md`), checked 55 claims
of the two reports against the logs and the code: **42 hold, 9 do not, 4 cannot be checked from the
record.** The numbers hold: the gate run, the test counts of every step but one, the catalogue counts,
the emulator tables. What does not hold is corrected in place in this report and marked as corrected.
Its findings in the code are not a matter of wording, and the first four make C3 unfit to release from:

| Finding | What | State |
|---|---|---|
| 1 | A store build served from the shell cache runs its checks as a preview: a vulnerability, a DEGRADED check or a verify that did not run only warns, also with `--upload`. Older than this range (`015b4e7`) | fixed (`d528355`): what a cache hit need not compile no longer decides which policy applies |
| 2 | Plain `scion ship` with a release key returns a distribution-signed package as a success after advisory checks; the refusal is asked on the staged path only | fixed (`d528355`): the key is read before the build and decides the policy; where it cannot be read, the finished package is held to the same checks |
| 3 | That refusal keeps `--stage post-dev` from ever finishing with a properly signed build, after the whole build | fixed (`d528355`): the stage is checked strictly before the build and delivered when it passes |
| 4 | On Android a background task opens a different SQLite database from the app's, and both report success | fixed (`b08fc38`): both ask Android for each directory through one function, and a directory that cannot be told makes the call fail. The app's stored data did not move. On a device: *not executed* |
| 5 to 7, 11, 12 | An iOS build leaves out a plugin's Swift adapter without a word; Android pickers report a failed call as "nothing chosen"; `--with-local-ai` does nothing and says nothing; `scion mcp search` lets a masked secret be guessed letter by letter; eight smaller ones | fixed (`efedc20`, `b08fc38`, `666758e`, `cf718b3` and others). The one on `search` was worse than reported: `password = "…"` with spaces around the sign was not masked at all. Android's 28 calls that dropped a failure now log it, and still do not tell the app |
| 8 | The gate lints neither host with every feature: the Android host's `hot-reload`, `ota`, `devtools`, `motion-acceptance` and `voice` and the iOS host's `motion-acceptance` are in no step | fixed (`8a4541f`): seven lint steps more, 63 in all, and all seven were clean |
| 9 | C3 has no emulator evidence of its own beyond `device-power`: the motion app, the job service and the backup ran on earlier builds with other runners | *not executed* at C3. C4 has all of it, on its own packages: *passed* |
| 10 | The labs' failing routes were measured on the tree of step 2 | fixed on 30 December: all routes of both pass, and the gate opens them (§11) |

**C3 will not be released from. C4 is C3 with these fixes** and those of the two readings after it. Each finding was
confirmed against the code before it was changed, and each fix has a test that failed first, or is named in the
milestone report as one that has none. C4 has had an emulator session of its own, and three independent rounds. One reading was made without the owner
and is theirs to overrule: a `post-dev` build (TestFlight, Play Internal Testing) is distribution-signed
and store-bound, so under the ruling on strict validation it is checked strictly, not exempted and not
refused.

**The round that does not count.** The first independent round on C3 took the build lock at 04:07:17 on
30 December. At 04:08:51 the main checkout folder was renamed by stray keyboard input at the machine.
Every linked worktree lost its git link, two tests failed with `fatal: not a git repository`, and Cargo
began to build into a second root named after the worktree. The round was stopped during step 25 and is
**void**: it says nothing about C3 either way. Its log is kept (`~/.scion-gate/logs/c3-r1-cold.log`).
The folder got its name back at 04:24:00 and every worktree link works as before; new rounds were started
by a new verifier, whose void conditions now name this case.

**The rounds that count.** That verifier ran three rounds on C3 itself (`docs/evidence/framework-09/c3-gate-rounds.md`). Each ended
with exit 0 and `full-gate: passed`, 56 of 56 steps, and the three agree on every step and on all 3,243
test results (3,227 passed, 16 ignored). No foreign build ran during any of them. The test race that
failed 130 of 200 repeat runs on the previous candidate failed 0 of 200. **So C3 passes its gate, and
repeatably. What the rounds are not: none compiled C3 from nothing.** Every round took almost all units
from the shared store that the assembler's own run had filled, and audited the same two iOS release
binaries three times: a cold build of C3 is *not executed*. Three agreeing rounds do not exclude a rare
race either. And a gate that passes says nothing about the review's findings above, which no step tests.

---

## 2. Capability and competitive gap matrices

Source: A1, `docs/evidence/framework-09/audit/{capability-matrix,competitive-matrix,directive-reconciliation}.md`
(`3ceaca9`), all read at `431a793`. Classification: verified · partial · defective · missing ·
delegated · unsupported, with tier. Headline, in A1's words: ahead on installed size, built-in
architecture rules and (in design only) the one-command layout audit; behind in most other areas;
the cheapest serious gap — text fields could not request a keyboard or offer a saved password — is
now written as one cross-host contract row (A2, A3), *pending build*. Startup time is unknown against
all twelve frameworks. **No FRAMEWORK-09 or FRAMEWORK-10 directive exists in the repository.**

---

## 3. Native Apple and Android library catalogues, and the plugin bridge

Source: A14, `docs/evidence/framework-09/native-libraries/{apple,android,interop}.md` (`3c0d45c`); the
bridge and the catalogue, `docs/evidence/framework-09/plugin-bridge/{design,catalog-audit}.md`. Apple: 30
of 36 frameworks need no Swift; AuthenticationServices is the best first addition. Android: platform APIs
cover most of the list; Play Billing, FCM, Maps and ML Kit have none — **AndroidX approved for plugins,
the base runner stays lightweight** (owner).

**The bridge is on the branch (`70b3046`).** One system, extending `scion-plugin`: a native adapter
describes itself with the table it dispatches from, the app's table is compared with it at start, and
every call ends exactly once in one of six states. A plugin's error keeps its state through `?`: a
payment whose answer was lost does not become one that failed and may be sent again. **The catalogue says
where each of its 150 entries stands (`d7af793`)**, and the tools say it too:

| Standing | Entries | |
|---|---|---|
| verified on every phone it is for, or against its service | **0** | |
| verified on Android only | 1 | `device-power`: its calls ran on the emulator and matched what the system reports |
| partial | 40 | 39 HTTP clients tested against a generated mock; secure storage |
| missing | 69 | the contract is there, nobody has written the native half |
| defective | 24 | the entry itself is wrong; `scion plugin info` says how |
| delegated | 14 | the framework has it as `sdk::*`; `scion plugin add` refuses |
| unsupported | 2 | needs an iOS app extension that only a build with Xcode can make, and no adapter can go into one |

**A native plugin call has run on a device (5c).** A Scion build compiles the Java adapters of an app's
plugins into the Android package without Gradle, `device-power` has an adapter with a body, and on the
Android emulator its two calls and its stream passed with the values the system itself reports; with one
method taken out of the adapter that method was *unsupported* and nothing crossed for it, and with no
adapter the plugin was *blocked*. **What this is not:** one plugin, on an emulator, on Android 16. No
other entry has an adapter. A Kotlin adapter and a plugin that needs a Maven library are *unsupported* in
the Gradle-free build and refused by name. **On iOS every native plugin is still *blocked*:** no build
compiles a Swift adapter, and nothing can run there.

App extensions (A2, `140f0ef`): a notification service gets a target of its own in the build Xcode
makes; Xcode builds it, unsigned, for a device (a step of the gate). A real archive is *blocked* on this
machine (§12).

---

## 4. State management, lifecycle, networking

Lifecycle (A7, `9046d75`): `LaunchReason` on both platforms through the router behind the sign-in gate;
iOS notification delegate and background-task handlers installed before launch finishes; auto-dispose;
`Arrivals::hold` for the overlapping-activity link loss. On the Android emulator (A3, `885b32f`): the
keyboard inset is the 912 px Android announced (`kb=331.6` dp); a background task runs in a job service
with the app's process killed; after a backup and a reinstall the app's data is back, the secure file is
not, and the vault answers `LeftBehind` (a control run without the backup rules gave the same answer and
its files could not be listed, so that the *rules* did it is not shown). iOS: compiled only.

State (A6, `5cc197c`): the dead `Theme::watch` API deleted; an appearance switch rebuilds over existing
state (all three hosts had answered a light/dark switch with an empty runtime); queries have six outcomes
and never retry an inconclusive result on their own; a field that was ever masked stays masked for
everybody but the screen — which closed a leak found later in `scion mcp`, where a password the user had
asked to see was in the tree an agent reads (`59c9e3a`, with a test that failed first).

Networking and storage (A9, `82666f1`): a client that says how a request ended; **no retry after a
timeout or a lost connection** (the design as written had one); `NetError::Unreachable` for "nothing was
sent"; a request and a response no longer print their session, and a `NetError` can no longer be printed
at all, so `?` keeps the state of a timeout (`fd1809b`; a change to a frozen type, for the owner to
confirm); secrets say whether they may leave the device and return `LeftBehind` after a restore; storage
in a browser. On iOS an `Effect::task` no longer
runs on the main thread (A2, `2417c2d`). *Not executed:* the Keystore and a restored backup, the
Keychain, `NSURLSession`'s error mapping, a real browser.

---

## 5. Clean architecture and SDLC verification

Architecture (P5; P0-GATE `cfd7e45`; A8, `6a884d7`): nine layers (81 pairs, 35 allowed), held inside a
crate as well by reading its modules as the compiler finds them; two limits a project sets for itself
(circles of modules, file length), *skipped* and not *passed* where none is set — this repository sets
none. The scaffolded `standard`, `enterprise` and `fullstack` profiles build, pass their own tests and
lint clean (a slow test that no gate had ever run, now a step). SDLC (A16, `5ab3fec`): six profiles over
eight JSON record kinds outside every crate; approvals computed from SSH signatures, never typed;
**Hybrid approved for Scion**; implementation of the records and signed approvals *not started*.

**The gate.** All of it is in the repository since 30 December (`scripts/gate/`): the steps, the machine-wide
lock, the storage guard's shim, the lookup of a JDK that works and of the Android tools, the independent
rounds with the watcher that decides whether one counts, and the self-tests, which are its first steps. Only
its state is on the machine. Three slow tests that were in no step are steps now, as are lints of both hosts
with every feature and a release-only motion budget. The whole gate was run three times before a candidate was cut, and each run
found something that the lints and tests of a single step could not: fault patches that no longer
applied, a scaffold template that no longer compiled, a licence check (§1).

---

## 6. StoreKit, APNs, signing and distribution acceptance

**No purchase can be made with Scion today on any path** (A10: 37 capabilities, 2 verified plumbing,
18 missing); **no Android commerce works and nothing has ever been uploaded to Play** (A13). Contracts
written for StoreKit 2 (Swift adapter approved), Play Billing, APNs, FCM; owner rulings on ambiguous
transactions, partial refunds and no real charges recorded, and the catalogue's `storekit2` entry can
finish a transaction and `play-billing` can consume (`70b3046`). Signing: `-allowProvisioningUpdates`
needs `--allow-provisioning-updates` (`d45e43c`); a distribution-signed artifact under advisory checks is
refused on the staged path (`aee37bc`), **and only there**: the review of C3 found that plain `scion ship`
returns it as a success, that a cache hit turns the store checks into warnings, and that the refusal
keeps `--stage post-dev` from finishing (§1.2, findings 1 to 3). The push entitlement must come from the
provisioning profile (A11) — *not implemented*. Seven catalogue entries set it themselves: five are
marked *defective*, `apns` is *delegated* and `live-activities` *unsupported*; `sdk::push` sets it too.
**Production archives and their dSYMs have a test again** (`7b192a8`): a production ship of the demo
keeps both, also after a cache hit — with stand-in tools. **A real archive is blocked on this machine**
(§12). **All of this is code-read or headless; nothing has touched an Apple or Google account.**

---

## 7. Native screenshots and recordings

**None exist for iOS in this milestone.** No simulator may be created on this machine and no device is
attached; every iOS claim is compiled or code-read and labelled so, and the eleven rows of the Apple UI
work that need a device are listed as *blocked* in the milestone report. Android: emulator-tier evidence
only (P2: 29/29 kinds mount the contract's class on the pinned runner; the Android step's checks of §4;
the motion acceptance app after the motion work, six runs: five passed 18 of 18 scenarios and one 17,
which leaves one check *inconclusive*, see `docs/evidence/framework-09/motion/emulator-2026-12-30.md`;
logs under `~/.scion/evidence/framework-09-2026-12/`). **Each of these ran on the build of its own step,
with that step's runner. On C3's own packages only `device-power` ran; the motion app, the job service
and the backup are *not executed* at C3** (§1.2, finding 9). Web-host renders of both labs exist (P7) and are **not** iOS
acceptance.

---

## 8. Performance and binary-size measurements

Source: B3 (08.3), `benchmarks/perf/RESULTS.md`, `benchmarks/compare/README.md`. The DevTools recorder
wrote every op as text on the UI thread on each dropped frame — fixed `c09b04b`, preserved; its release
cost bounded at ≤0.21 ms per dropped frame on an M1 without images, **saying nothing about a phone**.
One comparison cell withdrawn and reinstated with the bound. **No sustained 60/120 FPS is claimed**; no
physical-device measurement exists in this milestone. A5 (performance completion) *not launched* —
needs power and a device.

---

## 9. Developer convenience comparisons

Source: D1 (08.3): adding a widget went from 20 hand-edited files / 1.34 MB of context to 9 files /
0.63 MB, 37 KB near the edits; a `Stepper` that rendered nothing passed 1,509 of 1,509 tests before
the contract and does not compile after it. The representative-extension experiment against the
original baseline (owner's P7) — *pending*, after C3.

---

## 10. AI: what answers, and what was measured

`scion-ai` (A18, `59c9e3a`): a request to a model always ends, and says how, in one of the six states;
the router never asks the next engine after an inconclusive outcome. **The on-device engines are deleted,
not repaired, and report themselves unsupported**: their bindings declared two llama.cpp functions with
scalar arguments where the header takes a struct by value (checked again on this machine). `scion ai
init` set up those engines and an entitlement for them and exited 0; it now refuses and writes nothing
(`cd87101`). `scion mcp` prints no password to an agent, but one can still be guessed letter by letter
through `search`, which matches the raw line before it masks (§1.2, finding 11). The learning loop cannot approve changes to what
judges it; ten knowledge entries for this period's incidents are `open` and deliberately not in the
index, which a person fills.

Token and cost measurements: *not executed*. The inference server is unavailable; deterministic context
sizes are the only measured quantity. Nothing is estimated.

---

## 11. Comprehensive screen and workflow coverage

Until this milestone `scion verify` audited one screen per app — the one it boots on, 1 of 26 in each
lab — and `--screen` was inert end to end with a field recording the request as honoured (08.3 §4.13).
With A17 (`9f2d47f`): `Route::every_route()`, verify opens every declared route by default and confirms
each from the mounted tree, 14 planted faults on non-entry screens, 24 scenarios. **Every "passed verify"
in the record before `9f2d47f` means one screen.** Both labs *failed* it on the tree of step 2 (29 December: 25 of 33
screens passed in Finance, 37 of 40 in Travel), and at C3 it was *not executed*. **Since 30 December both pass: Finance 33 of 33
screens in 792 scenarios, Travel 40 of 40 in 960,** and it is a step of the gate. What verify does not judge, it says: text
inside sideways scrollers (their width), text without an opaque colour behind it (its contrast), and the empty and loading states,
which neither app declares a route for.

---

## 12. Remaining defects, unsupported features and external blockers

- **A real iOS archive cannot be made on this Mac.** `xcodebuild archive` answers that the iOS 26.2
  platform is not installed (Xcode, Settings, Components). Building one target against the iPhone SDK
  works; archiving a scheme for a device does not. Every staged or production iOS build is *blocked* here
  until the owner allows that download.
- **No iOS device or Simulator, no Android phone:** every iOS behaviour is compiled and unseen; Android
  is emulator-tier.
- **Plugins:** one of 150 entries has run, on the Android emulator. On iOS every native plugin is
  *blocked*: no build compiles a Swift adapter (§3).
- **Legal (W21, W24):** Apple's agreements bar Apple's SDK on non-Apple computers and iOS on non-Apple
  devices, including virtual iPhones on Macs. **Blocked pending qualified legal review** (owner). The CLI
  blocks the virtual iPhone by construction and nothing links off a Mac (`3faee54`).
- **Accounts:** no Apple or Google account, no Firebase project, no Play Console — every commerce, push,
  signing and store claim is *blocked* at acceptance tier.
- **Storage:** the machine's disk filled twice during integration; the guard ended the runs as *blocked*
  rather than as failed tests, and nothing was lost.
- **Decisions waiting for the owner:** the download above; whether `NetError` may stop being printable
  (a frozen type; it makes `?` keep the state of a timeout); whether the offline queue may resend a
  change whose first attempt was inconclusive (ruled yes for the queue, never for a payment); whether an
  entrance and an exit fade under Reduce Motion (ruled yes for both, and built); and the older list in
  `SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md` §4.1 (approval key, Play account, Firebase project, iPhone
  XR, `--cloud` image, counsel).

**Production remains NO-GO** until native-device, commercialisation and distribution acceptance exist.
