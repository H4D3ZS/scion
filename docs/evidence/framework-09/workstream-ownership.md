# SCION comprehensive completion — workstream ownership, waves and integration order

## The constraint that shapes everything below

This machine has 8 GB of RAM, ~22 GiB free against an enforced 10 GiB reserve, one Android emulator,
no iOS simulator (creating one is forbidden) and no attached device. **Four concurrent workstreams is the
measured ceiling for workstreams that build.** Research and design workstreams that never touch `cargo` are
cheaper, but each is still a process, so they are added in groups, not all at once. The directive's
"do not leave assigned workstreams unlaunched" is satisfied over the milestone, in waves, exactly as
08.3's "approximately 12 workstreams" was. Every build goes through `~/.scion-gate/gate` (machine-wide
`lockf`), and device loops never hold that lock.

## How this reconciles with 08.4

08.4 said "completion, not expansion" and "do not begin another broad framework expansion after this
milestone." The comprehensive directive is broad. The interpretation applied: **the comprehensive
directive supersedes 08.4's scope statement; every 08.4 hard rule survives** because the new directive
restates each one — do not interrupt P2/P7/P9, preserve the frozen candidate and all evidence, the
six-state verification contract, `every_route()` only after P9's series, 10 GiB reserve, shared-cache
locking, no stash, authorship, no push, NO-GO until device and distribution evidence. Where a new
workstream would conflict with closing a confirmed defect, closing the defect wins.

## Ownership — exclusive module ownership per workstream

Two workstreams never hold the same path. "Design" means documents under `docs/evidence/framework-09/`
only; "code" names the crates the workstream may edit.

| # | Workstream | Owns (code) | Owns (design) | Wave |
|---|---|---|---|---|
| — | **P2** Android runtime (08.3) | `examples/android-contract-probe/`, Android evidence | — | done `5824019`,`f3bd6e9`,`a9251fb`; **P2-finish** running its last ~2 min |
| — | **P7** Lab visual acceptance (08.3) | `examples/scion-finance`, `examples/scion-travel` | `docs/evidence/framework-08/audit/labs-visual.md` | matrix done 53/53 (Travel 25/27, Finance 19/26); **P7-finish** re-auditing and committing |
| — | **C1-rounds** | nothing — own worktree, C1 = `d2c3133` | `audit/c1-gate-rounds.md` | **running** — gates every Wave-2 build |
| — | **P9** Regression (08.3) | nothing — own worktree, pinned `431a793` | `audit/gate-repeatability.md` | **done** — 4 rounds, not repeatable, candidate never green (`95c2ba3`,`371aea7`) |
| 1 | **A1** Repository & competitive audit | none | `audit/` | 1 · done `3ceaca9` |
| 14 | **A14** Native libraries & interop | none | `native-libraries/` | 1 · done `3c0d45c` |
| 14b | **A14-bridge** Rust↔Swift/Kotlin plugin bridge (**owner priority**) | `scion-plugin`, bridge surface in `scion-platform`, bridge files in `scion-ios`/`scion-android`, runner Java for the bridge | `plugin-bridge/` | 3 · **5a done `70b3046`** — built with one change; no adapter has a body and no build compiles one into an app, so every native plugin is still *blocked* on a phone; 5b (catalogue standing, Java default, narrower SCION005) open |
| 12 | **A12** Apple signing & distribution | none (design pass) | `apple-distribution/` | 1 · done `7733772`; two fixes landed `d45e43c` |
| 10 | A10 StoreKit & commercialisation | none (design pass) | `commerce/apple/` | 1b · done `f1e7df0` — no purchase possible today; Swift needed in one framework crate, not the app |
| 11 | A11 APNs & Apple system services | none (design pass) | `apple-services/` | 1b · done `8eeea25`,`db6adb9` — 13 iOS push defects; entitlement must come from the profile |
| 13 | A13 Android commerce & distribution | none (design pass) | `commerce/android/`, `android-distribution/` | 1b · done `339c330` — no Android commerce today; secrets backed up without their key |
| 16 | A16 SDLC methodology profiles | none (design pass; stays outside app binaries) | `sdlc/` | 1b · done `5ab3fec`,`07f0bf1` — eight JSON record kinds under `docs/sdlc/`, approvals computed from SSH signatures |
| 17 | **A17** Comprehensive quality verification | `crates/scion-cli/src/verify.rs`, `scion-router` (`every_route()`), verify tests, `receipts.rs` | `verification/` | 2 · written (uncommitted; backup `~/.scion-gate/scratch/a17/a17-uncompiled.tgz`) — **A17-build** after C1 |
| 6 | A6 State management | `scion-core` signals, `scion-ui` state, `Theme::watch`/`cx.dark_mode()` (dead across all examples — P7), `guest.rs` viewport rebuild, `hosts.patch`, `apps.patch` (approved) | `state/` | 2 · phase 1 done (WIP `1075997` in `wt/a6-state` on `9046d75`; work stopped) — **A6-build-2** relaunches phase 2 when the battery allows |
| 7 | A7 Mobile lifecycle | `scion-core/src/lifecycle.rs`, host lifecycle adapters, `LaunchReason`, IME inset path, runner re-pin | `lifecycle/` | 2 · **done `9046d75`** — 787 host tests, runner re-pinned with the library manifest, `Arrivals::hold` fixes a lost link |
| 8 | A8 Clean architecture | `context_layers.rs` (+ approved lines in `check.rs`, `context_scope.rs`, `project_docs.rs`), scaffold templates | `architecture/` | 2 · **done `6a884d7`** — built first time; three of its tests expected one finding where the rule gives two (a wrong-way use that closes a circle), corrected to ask for both |
| 2 | A2 Native Apple UI | `crates/scion-ios` mounter/controls, extension-target generator in `xcode.rs`, `native/ios/` adapter convention, iOS contract rows, `Property::Entry` | `native-ui/apple.md` | 3 · written (`wip/a2-apple-ui` on `9046d75`) — **A2-build** after A6/A17/coordinator land (touched `ship.rs`, `check.rs`, `release.rs`, `runtime.rs`, 3 `scion-ui`, `xcode.rs`) |
| 3 | A3 Native Android UI | `crates/scion-android` mounter, runner Java (`ScionJobService`, launch hook, backup rules in generated manifests, Switch touch area, vibrator/network bodies, password reveal) | `native-ui/android.md` | 3 · written (`67c209f` on `wip/a3-android`) — **A3-build** after A14-bridge-build (one comment conflict); runner re-pin then |
| 4 | A4 Motion & gestures | `scion-core` motion engine, `scion-ui` motion builders, web motion playback; Lottie/Rive as bridge plugins; reduced motion | `motion/` | 3 · written (`wip/a4-motion` `ff36a2d`…`09c161e`) — **A4-build** per the map; four patches to A7/A3, A2, A15, A14-bridge; `.on_pan` conflict settled by test |
| 5 | A5 Performance | `benchmarks/`, DevTools recorder (preserve `c09b04b`) | `performance/` | 3 — never overlaps a gate round |
| 9 | A9 Networking & offline | `scion-net`, `scion-platform` storage semantics, wasm `host_storage`, `scion-ota` guest start (`9f4449e`), `ScionSecureStorage.java` semantics | `infrastructure/` | 3 · written (`wip/a9-infrastructure`, 8 commits on `544ce55`) — **A9-build** after A6-build-2; Java lands with A3's, then one runner re-pin |
| 15 | A15 Developer tooling & dependencies | `phonycode_cli.rs`, `ios_deploy.rs` (off-Mac link attempts, sign-only false success — approved), `main.rs` `sdk import-ios`/`ios-status`, `plugin.rs` merge + queries routing, `library-manifest.xml`, `skills.rs`, `scion-web` UA styles, `IOS_DEPLOY.md`/skills ios-deploy docs | `tooling/` | 3 · written (`9e03e51` notes; code uncommitted, backup `~/.scion-gate/scratch/a15/a15-unbuilt.tgz`) — **A15-build** after A17-build |
| 18 | A18 Scion Intelligence & RSI | `scion-ai`, `task_context.rs`, `mcp.rs` sensitive data, intelligence entries 0041–0050, skills content; frozen benchmarks untouched | `intelligence/` | 3 · **part 1 done `59c9e3a`**; part 2 after A9 (held test, `scion ai init`, iOS task spawner); entries 0041–0050 wait for a human reviewer |
| 21 | **W21** PhonyCode architecture & SDK management | none in the workstreams (external repo; audits + contracts only) | `windows-ios/phonycode/` | 3 · done `0074d61` — **Apple's terms bar the SDK on non-Apple computers; W22–W24 held on the owner's ruling** |
| 22 | **W22** Physical iOS device provider | `scion-ios-deploy` (contract only) | `windows-ios/device-provider/` | 3 · done `7897a8e`,`17ec0de` — log-step failure after launch, untyped errors, `idevice` accepts any TLS cert → A15-build |
| 19 | A19 Reference apps & visual acceptance | labs — **after C3's gates pass**: migrate Finance and Travel to native navigation, native tab bars and Liquid Glass chrome (chrome only), then remaining visual, motion, keyboard, responsive, a11y and workflow defects; native screenshots when a device exists | `reference-apps/` | 4 — gated on a candidate whose gates pass. C3 was not accepted (row 20), so it waits for C4's rounds: not launched |
| 23 | **W23** Rax-vPhone target & Windows DX | contracts only | `windows-ios/rax-vphone/`, `windows-ios/dx/` | 4 · done `ff0d64d`,`1d9151c` — **the CLI already probes/defaults to a virtual iPhone; gating it is A15-build's first item** |
| 24 | **W24** Apple compatibility, licensing, remote macOS | none | `windows-ios/boundaries/` | 4 · done `6a3de2d` — provider must be the developer's own Mac (§2.9, §5.1(d)); macOS licence bars virtual iOS on Macs too |
| 20 | **A20** Independent security, regression & integration acceptance | none — reads everything, changes nothing | `acceptance/` | 5 · **done on C3 `c0be972`** (`22290fb`; the reviewer's own commit is `86b53ca`), by reading only. 55 claims: 42 hold, 9 do not, 4 cannot be checked. Twelve findings; **it would not release from C3 before the first four are fixed**: store checks that a cache hit turns into warnings, plain `scion ship` returning a distribution-signed package as a success, `--stage post-dev` unable to finish, a background task that opens another database on Android. The nine claims are corrected in both reports (`253d25e`). To be run again on C4 |

Coordinator keeps: `crates/scion-cli/src/ship.rs`, the milestone reports, `docs/evidence/framework-09/`
index files, and integration commits.

## Integration order and dependency contracts

1. **P9 concluded** on `431a793`: four rounds, not repeatable (10% race, fixed `e1535b5`), candidate never green. All evidence kept.
2. **Integrated candidate C1 = `d2c3133`** (cut 2026-12-29): accepted 08.3 work + every coordinator fix landed today + P2's and P7's committed results. C1 gets its own cold and warm rounds (workstream **C1-rounds**, fresh worktree). Nothing from P9's series transfers to it.
3. **Wave 2 code** lands on top of C1 behind the lock: A17 first (`every_route()` and the six-state
   verify contract are the instrument every later acceptance is measured with), then A6/A7/A8.
4. **Wave 3** native and infrastructure work, each workstream in exclusive crates, serialized on the lock;
   A3 waits for the emulator; A5 never overlaps a gate round.
5. **Wave 4** reference apps and Windows DX contracts.
6. **A20** runs last against the final integrated candidate, cold and warm, and writes the acceptance
   section of `SCION_COMPREHENSIVE_COMPLETION_REPORT.md`. It changes nothing.

Dependency contracts between workstreams are written down before the dependent workstream launches, in the
owning workstream's design directory, and named in the dependent workstream's brief.

## Windows-first iOS addendum (W1–W11)

Recorded as received. W1–W4 join Wave 3 and W5–W8 Wave 4, per the addendum's own placement. For this
workstreams the W workstreams produce **source audits, interface contracts, compatibility specifications,
provider integration plans and mock-provider contract tests** — not external repositories, not
emulators, not SDK redistribution. Hard lines, verbatim in spirit: no Apple SDK, header, framework,
firmware or credential distribution; BYO-SDK alone does not establish license compliance; no
protection bypass, Apple ID spoofing, App Store extraction or attestation circumvention; Rax-vPhone,
ChefKiss, QEMU and `reims_vgpu_c.dll` are not modified, built or imported; no heavyweight builds
outside the coordinator's serialized queue.

## Evidence tiers (unchanged)

compiled · code-read · headless · emulator · simulator · physical device. On this machine iOS never
exceeds code-read/compiled; Android reaches emulator. Headless or web evidence is never iOS visual
acceptance. No sustained-FPS claim without a physical device. Six-state outcomes everywhere: passed ·
failed · unsupported · not executed · blocked · inconclusive.

## Integration map — where every unbuilt piece sits and the order it lands (2026-12-29 evening)

Builds are gated on reliable power (≥50% or a stronger adapter holding). Every step runs through
`~/.scion-gate/gate`, uses device targets for host checks (host `cargo check` skips the iOS host and
the Android JNI bridge), and commits with a pathspec. One runner re-pin, after A3's and A9's Java land.

| Order | Workstream | Code lives | Base | Overlaps / hazards | Commit then |
|---|---|---|---|---|---|
| 1 | **A6-build-2** — **done**, `a5f03c0` → branch `5cc197c` (20:1x) | `~/.scion-gate/wt/a6-state` | `9046d75` | `controls.rs` shared with A17 (0 conflicts on trial); adds `Failure::inconclusive`, `host_viewport()`, `hosts.patch`, `apps.patch`; **also**: masking at snapshot creation in `scion-core` (A18's live leak), secrecy marker independent of visibility, status-bar text and largest text sizes (A2) | fast-forward/cherry-pick to branch |
| 2 | **A17-build** — **done `9f2d47f`** (1,067 tests; both targets; 14/14 plants; labs now fail verify) | main checkout (backup `~/.scion-gate/scratch/a17/a17-uncompiled.tgz`) | branch | shares `scion-cli/Cargo.toml` + `Cargo.lock` with A18; `check.rs` with A8's patch; labs' `routes.rs`; **also**: `restore_nav_state` undoing the route at a switch (A6), verify skipping switch touch-size (A3), SCION004/005 `native/{ios,android}/` beside `scion-plugin.toml` (A14-bridge) | commit in place |
| 3 | **A15-build** — **done `3faee54`** (+ lint fix `3b6cae4` for step 2's `receipts.rs`); build workstream interrupted, finished by the coordinator; verified as the exact tree in a clean worktree: 768 tests / 49 targets, clippy `-D warnings`, wasm32 | main checkout | branch | open, recorded: Windows checkout hygiene, W22's D1/D3/D7/D8/D12; `plugin-new.patch` moves to step 5 (it deletes the generator the bridge replaces) | done |
| 3b | coordinator — **`aee37bc`** (strict signing refusal + `scion-remote` `filesystem`); probe mutex landed with A7 (`9046d75`); `background-tasks` module **withdrawn** (A3-build reintroduces it whole); `sdk_modules.rs` field + test committed whole by A15-build | branch | api/release/ship/store-audit targets green (79 tests) | done except `sdk_modules.rs` |
| 4 | **A8-build** — **done `6a884d7`** (coordinator; 982 tests / 64 targets on the exact tree, clippy `-D warnings`, the slow server test run by name, `scion check --static-only` on this repository) | `~/.scion-gate/a8-architecture.patch`, three-way applied cleanly in `~/.scion-gate/wt/a8-build` | `b6d006d` | `check.rs` merged by 3-way; SCION004/005 tightening moves to step 5, where the bridge defines the native-code marker; `docs.rs`'s rule list does not name SCION029/030 yet (step 10) | built, linted, tested in the worktree, cherry-picked (the branch had one docs commit more) |
| 5 | **done.** 5a `70b3046` (the bridge), 5b `d7af793` (every entry's standing in the catalogue), **5c `ff361f1` `04ac5f1` `0105c26` `95a7614`** (A14-adapters: Java adapters, a Gradle-free build that compiles them into a second dex, `device-power` with a body; **on the emulator a native plugin call ran** and its values matched `dumpsys`; method removed → *unsupported*, no adapter → *blocked*; two defects the device showed are fixed) | `~/.scion-gate/wt/a14-build`, `~/.scion-gate/wt/a14-adapters` (`wip/a14-bridge` `4549633` kept as it was) | `ff35178` | catalogue: 0 verified everywhere, 1 verified on Android only, 40 partial, 69 missing, 24 defective, 14 delegated, 2 unsupported. **On iOS every native plugin is still *blocked***: no build compiles a Swift adapter, and nothing can run | landed by fast-forward with the candidate |
| 6 | **done.** A9-build `82666f1` + `fa6dbf4` (2,464 of 2,465 workspace tests; landed 00:28) · A3-build `885b32f` (verified at `c855897`: 2,505 of 2,506, the six lints, the Android lint with features, fault patches, the slow scaffold test; landed 01:50; runner rebuilt on A9's Java) | `~/.scion-gate/wt/a9-build` · `~/.scion-gate/wt/a3-build` | `cd87101` · `01317c6` | emulator: job service with the process killed, backup and restore (`LeftBehind`), `kb=331.6` dp, the switch's touch area; motion 18/18 on a commit before the final one. Found on the device: `SecureStorage` failed on Rust-started threads. Open: `NetError` through `?` (being closed), seven types that still print credentials, a device-to-device transfer *inconclusive* | landed by fast-forward and by cherry-pick |
| 7 | **A2-build — done, nine commits `9d55f85`…`28cdd18`** (landed 00:44; 2,492 of 2,493 workspace tests, the workspace lint, all ten iOS lint runs, Android, wasm, fault patches 23/23; Xcode builds the extension target, now a gate step) | `~/.scion-gate/wt/a2-build`, verified at `c0dc2d7` on `fa6dbf4` (the tip the workstream left is tagged `a2-build-on-cd87101`) | `fa6dbf4` | task spawner set before the builder; both catalogue entries stay `unsupported` with reasons that are true now; production archive and dSYM test; Dynamic Type to Apple's 53 pt. **Blocked:** a real `xcodebuild archive` — Xcode says the iOS 26.2 platform is not installed (a download the owner has to allow). **Nothing of it has been seen**: eleven rows need a Simulator or a phone | cherry-picked by the coordinator onto the branch, which had four docs and gate files more |
| 8 | **A4-build — done, nine commits `882537b`…`ed5a823`** (landed 02:13 by fast-forward; verified at `6a60629`: 2,539 of 2,540 workspace tests, the workspace lint, all ten iOS runs, Android with and without features, wasm, fault patches 23/23, motion acceptance on the host 18/18; twenty planted faults each caught) | `~/.scion-gate/wt/a4-build` | `11172d7` | Android follows reduced motion; an entrance fades under Reduce Motion (scenario 13 changed; **exits still end at once, which is half of the ruling**); `.on_pan` documented with its condition; `lottie` and `rive` are *missing*, not *defective*; a release-only gate step for the motion budget. **No device has shown it moving** | the emulator run is the coordinator's, next |
| 9 | **done.** Part 1 `59c9e3a`; part 2: `scion ai init` refuses (`cd87101`), the held test landed with the networking work (`82666f1`), the iOS task spawner with the Apple work (`2417c2d`), one copy of the masking rules (part 1), and seven credential-holding types no longer print their secret (`ee32c28`) | main checkout | branch | the ten knowledge entries 0041–0050 are `open` and not in `index.json`: a person reviews and lists them | landed |
| 10 | coordinator — **done: C3 = `c0be972`** | `scion docs --write` once, last (`a7b0232`), then the whole gate on the assembled tree before it touched the branch | `ff35178` | first run 55 of 56 (`cargo deny`: the example's generated crate has no licence field) → `c0be972`; second run **56 of 56, `full-gate: passed`**, 2,570 of 2,570 workspace tests. One run, warm, by the assembler: not the acceptance | landed by fast-forward |
| 11 | fresh rounds workstreams (they built none of C3 and may change nothing but their report). **First verifier: round 1 void.** It took the lock at 04:07:17; at 04:08:51 the main checkout folder was renamed by stray keyboard input, git stopped answering in every worktree and Cargo began a second build root; stopped during step 25, log kept (`c3-r1-cold.log`); the verifier lost its shell with the path and stopped. Folder renamed back 04:24:00. **Second verifier: done** (`0290769`), rounds `c3-r1b-cold`, `c3-r2-warm`, `c3-r3-restore`: each exit 0, `full-gate: passed`, 56 of 56, and the three agree on all 3,243 test results. **None was a cold build** (every round restored from the shared store): a cold build of C3 is *not executed* | `~/.scion-gate/wt/c3-rounds` pinned at `c0be972` | C3 | cold + warm + cold again, void conditions written before round 1 and read before each result, P9's method, plus: void if the checkout's path or the worktree's git link changed during the round. Other workstreams' builds wait on the lock | `docs/evidence/framework-09/c3-gate-rounds.md` |
| 12 | **Fix-ship**, **Fix-android**, **Fix-mcp** — **done**, three workstreams that built none of C3 | `~/.scion-gate/wt/fix-ship`, `fix-android`, `fix-mcp` | the branch at C3's code | the review's findings: 1 to 3, 5, 7, 12 b/e/f (ship, signing, iOS adapters, `--with-local-ai`) · 4, 6 (Android task directories, pickers) · 11, 12 a/c/d/g (MCP search, receipts, two networking types). Each finding confirmed against the code first, each fix with a test seen to fail first; workspace lint, device lints and the workspace test step on the exact tree | landed as `b08fc38` … `97ccaf6`, 14 commits |
| 13 | coordinator — **done: C4 = `2cdbf8f`**. Joined on `1b37a8f` (63 of 63), published as `537bb3a`; then two more readings (`acceptance/c4-acceptance.md`, `acceptance/c4-fixes-review.md`), a test of the finished program, and their fixes. The table of every commit that was tried is in the 08.4 report | the branch | 12 | lint steps for the features no step compiles (finding 8); `AGENTS.md` made true (the review's §4); the gate, the setup and the backup in the repository; the labs' eleven failing screens; **the whole gate on the exact commit: 69 of 69** | C4 |
| 14 | fresh rounds workstream — **done**, 30 December, 11:48 to 13:00: three rounds, 69 of 69 steps each, from nothing, warm and restored; none void; 200 runs of the tests that raced before, without a failure | `~/.scion-gate/wt/c4-rounds`, pinned at C4 | C4 | as row 11, the first round after every build root had been emptied | `docs/evidence/framework-09/c4-gate-rounds.md` |
| 15 | coordinator — **done** | the emulator `scion_accept_api36`, C4's own packages | C4 | the motion app in ten runs, the job service, the backup, `device-power`, the pickers, a row written by a background task and read by the app: all *passed*; `scion verify` on both labs: all screens | `docs/evidence/framework-09/acceptance/c4-emulator.md` |

Not yet launched: A5 (performance — power and devices), A19 (reference apps — after 1 and 2 free the
labs; must switch both labs to native bars), A16-impl (SDLC records, `--methodology`, signed approvals
— after 4), A10/A11/A13-impl (commerce — after 5), a reading of C4's last fixes, and of the follow-up on
motion the system's animator scale (the check that failed once in six and the exits under Reduce Motion are done).
