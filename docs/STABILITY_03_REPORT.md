# SCION-STABILITY-03 report

2026-12-23, branch `feat/scion-stability-03`. Code measured and gated: `8c6becc`. Nothing has been
pushed, merged to `main` or published.

**Verdict: not ready for production. Ready for review and merge into `main`.** Every gate that can
run on this machine passes except Android App Bundle packaging. Motion has not been accepted on a
physical phone, no store-signed package exists, and `.aab` packaging is untested. See
[section 14](#14-production-readiness).

This report describes `8c6becc`. Later work is in [STABILITY_03_1_REPORT.md](STABILITY_03_1_REPORT.md), and
corrections below are dated.

Labels used below: **simulator**, **emulator** and **browser** mean the app ran there. **Host** means
unit or integration tests on the Mac. **Compile-only** means it built and was not run.

## 1. Commits

`git log --reverse d2f8c2f..8c6becc` lists all 58. By area:

| Area | Commits |
| --- | --- |
| Exits, FLIP, gestures, resting pose | `611faaa` `bd71c3e` `5228984` `04fc1ac` `86d4cb8` `9149b19` `ad6ff00` `0f87e72` |
| Allocation-free motion frames | `3da3539` `87a8a0d` `6c928d0` |
| Acceptance app, probes and recorded runs | `2d01735` `4f94bc3` `f4a6a11` `14f2a9c` `b805732` `ee85106` `5bc94b2` `f0d4421` `4b0c6ac` `3b1a56b` |
| Build lock | `42924e1` `d533b37` `482299b` `28380e3` `7cd4801` |
| Toolchain portability | `c945d98` `e13a881` `4aa95dd` `2238071` `b636fe6` |
| Diagnosis and knowledge | `80f464d` `02913ae` `c937ce5` `0c2253b` `9a2279f` `19e532f` `0b71320` |
| Agent workflow | `a0bf5f9` `38f4521` `b752144` `af127e0` `9d6e43b` `1d710a4` |
| Security and release audit | `29e4950` `fdda777` `e88ec0a` `3a8fc50` `9d98900` `8c6becc` |
| Core and Android fixes, docs, benchmarks | `a25c4bb` `d1eda03` `0a9b170` `0508757` `d3dd4d6` `332e20d` `70f9afa` `29ce9a2` |

## 2. Completed and pending

| Phase | State |
| --- | --- |
| P0 baseline, P1 build lock, P2 Android motion, P3 web motion | Complete |
| P4 acceptance | Complete on simulator, emulator and browser. **Pending on a physical iPhone and Android phone** |
| P5 toolchain | Complete on Apple silicon. Linux, Windows and Intel Mac untested |
| P6 diagnosis, P8 knowledge | Complete; 8 failure signatures have no recorded real failure behind them |
| P7 agent workflow | Tools and tasks complete. **No agent has been run on the tasks** |
| P9 performance | Complete for one machine. No comparison with other frameworks was made |
| P10 regression | Complete except `.aab` packaging |

*Correction, 2026-12-23:* agents have since been run on the tasks (P7). The results and their limits are
in [STABILITY_03_1_REPORT.md](STABILITY_03_1_REPORT.md).

## 3. Runtime acceptance

18 scenarios, release builds of `0f87e72`. `8c6becc` was not rerun: since then the only library
changes are the SQLite and QR decoder versions, the SQLite value binding and a feature dependency.

| Platform | Kind | Result |
| --- | --- | --- |
| iOS 26.3.1 | Simulator | 18 of 18, real Home and return |
| Android 16 | Emulator | 18 of 18, real Home and return |
| Chrome 152 | Browser | 18 of 18, background transition scripted |
| iPhone XR | Physical device | **Not run**: locked, and its developer disk image would not mount |
| Android phone | Physical device | **Not run**: none available |

*Correction, 2026-12-23:* these are the first runs, on `0f87e72`. Later, one of three emulator runs
failed scenario 4; after `16a870d`, 6 of 6 passed.

Gestures were injected where the OS recognizer queues its samples, so the recognizers themselves are
unverified. Real touch, VoiceOver, TalkBack and the OS Reduce Motion switch are on the
[manual checklist](MOTION_ACCEPTANCE.md#manual-touch-checklist).

## 4. Build coordination

- Every cargo call and cleanup made by `scion` takes one machine-wide lock; a test fails if a new call
  bypasses it. Contention exits 75.
- A raw `cargo test` whose build root looks idle while another project builds lost its binaries in
  20 of 20 runs. With the guard, or through the lock, it lost them in 0 of 20.
- The original clippy and test overlap did not reproduce: 0 of 70 raw and 0 of 70 managed. Those zeros
  say nothing about the lock. That the fork's cleanup caused the original incident is an inference.
- **Not protected:** cargo run by hand, IDEs and rust-analyzer. The Xcode script runs unlocked if no
  current `scion` is installed. Tested on macOS only.

## 5. Toolchain portability

The same six steps exited 0 on upstream Cargo and on the fork, and 243 core and layout tests passed
on both. Upstream took 489 s and 3,640 MiB; the fork took 576 s and 3,738 MiB. These were single runs
on a loaded machine, so they are not a speed comparison. Cross targets were compile-only. Upstream is
the documented default; sccache is off by default. See [BUILD_TOOLCHAIN.md](BUILD_TOOLCHAIN.md).

## 6. Compile time and storage

Apple M1, 8 GB, `-j4`, median of 5, with a browser using about one core throughout.

| App build, seconds (fork / upstream) | Host | iOS | Android |
| --- | --- | --- | --- |
| Clean | 24.32 / 24.64 | 56.02 / 56.77 | 43.95 / 43.72 |
| App edit | 0.43 / 0.40 | 0.57 / 0.55 | 0.44 / 0.36 |
| Core edit | 1.43 / 1.46 | 2.13 / 2.35 | 1.79 / 1.75 |
| Clean, MiB written | 289.8 / 300.2 | 764.8 / 778.9 | 320.7 / 340.3 |

- The lock adds a median 46 ms to a no-op build.
- `scion dev` delivers an edit in 0.57 s, before device transfer and first frame. **The goal of under
  300 ms is not met.**
- Untouched scaffold, release: iOS 1,605,744 bytes, Android library 1,282,688, web guest 700,940.
- Raw data: `benchmarks/devenv/results/2026-12-23-m1-8gb/`.

## 7. Runtime performance

Acceptance scenario 18, release.

| Platform | Frame p50 / p95 / p99, ms | Dropped | Step and apply p95 | Peak memory |
| --- | --- | --- | --- | --- |
| Chrome 152 | 16.7 / 18.1 / 18.6 | 0 of 1,231 | 0.20 ms | 1.6 MB, guest only |
| iOS Simulator | 16.7 / 16.7 / 16.7, nominal | 0 of 1,232 | 0.21 ms | 39.2 MB |
| Android emulator | 33.3 / 66.7 / 66.7 | **373 of 559** | 2.17 ms | 154.9 MB |

*Correction, 2026-12-23:* the table above is from `3b1a56b`. Later runs replaced those result files:

| Platform | Frame p50 / p95 / p99, ms | Dropped | Step and apply p95 | Peak memory |
| --- | --- | --- | --- | --- |
| Chrome 152 | 16.7 / 16.8 / 17.6 | 0 of 1,221 | 0.20 ms | 1.7 MB, guest only |
| iOS Simulator | 16.7 / 16.7 / 16.7, nominal | 0 of 1,232 | 0.31 ms | 40.3 MB |
| Android emulator | 50.0 / 83.3 / 100.0 | **333 of 416** | 4.17 ms | 154.4 MB |

The emulator renders in software, so its drops do not predict a phone, and nothing here shows that a
phone is smooth. A steady drag frame made 7, 60 and 513 allocator calls at 1, 50 and 500 nodes; it now
makes none (host tests).

## 8. Diagnosis

`scion diagnose` matches build, signing and SDK failures offline with fixed rules, masks credentials,
and labels anything inferred. `scion knowledge` searches and validates verified entries. Both are also
MCP tools. Layout and motion rules have only been tested on constructed input. See
[SCION_INTELLIGENCE.md](SCION_INTELLIGENCE.md).

## 9. Knowledge entries

Ten entries, `0001` to `0010`, in `ai/knowledge/`. `0001` is unchanged and a test enforces that. Entries
are data: nothing edits code, tests or gates from them, and none reach a production binary.

*Correction, 2026-12-23:* `ca837ee` added `0011`, and `0012` was added with the fixes that followed, so there are now twelve.

## 10. Agent workflow

| Reply, bytes | Before | After |
| --- | --- | --- |
| `tap_node` | 10,253 | 163 |
| `run_verify` | 9,765 | 1,293 |
| `inspect_tree` | 9,289 | 4,691 |
| Unknown command | 8,164 | 261 |
| `tools/list` | 8,249 | 9,060 |

Six app tasks with acceptance checks are in `benchmarks/agentic`. Time, tokens, failed builds and
success rate are **unmeasured**. See [AGENT_WORKFLOW_AUDIT.md](AGENT_WORKFLOW_AUDIT.md).

*Correction, 2026-12-23:* a comparison has since been run; see
[STABILITY_03_1_REPORT.md](STABILITY_03_1_REPORT.md).

## 11. Regression

On `8c6becc`, all 26 steps of the full gate exited 0: 1,009 tests passed, 0 failed, 9 ignored.

| Check | Result |
| --- | --- |
| Clippy, warnings as errors: host, iOS, Simulator, Android, wasm | Pass |
| `scion check --strict`, including the release binary audit | Pass, 0 diagnostics |
| `scion verify` | Pass, 0 violations |
| SDK artifacts, knowledge, generated docs | Pass |
| `cargo audit` | Pass; the existing ignore list for `apple-codesign` dependencies still applies |
| APK: 16 KB alignment, signature | Pass, debug certificate |
| IPA: loaders, sockets, interpreter, development strings | None found; ad-hoc signature |
| Android library imports | No `dlopen` or socket calls. Imports `dlsym`, probably from the Rust standard library; not confirmed |
| AAB | **Fail: `bundletool` is not installed** |

The upgrade in `8c6becc` cleared RUSTSEC-2026-0459, RUSTSEC-2026-0253 and RUSTSEC-2026-0002.

## 12. Checksums

| Artifact | Source | Bytes | SHA-256 |
| --- | --- | --- | --- |
| Gallery IPA | `8c6becc` | 883,866 | `2b2528172ffc413f95ef756ff94d5b5c0bfdf3a0cec9ed740dec07eec6b17561` |
| Gallery APK | `8c6becc` | 930,322 | `57d7734256f32348a689209b4913112ed1b98b4986e55282097eaccd4dacb26e` |
| Acceptance, Simulator binary | `0f87e72` | 1,693,248 | `fa674c3c88150afeb84b6dd992b9b9a36dfdf53642ea4f04d9ac3d0fc20a3a47` |
| Acceptance, APK | `0f87e72` | 770,582 | `6ea730c15ae7348493d2feb7ceaac07f5a6471720f306fb3014844ebb0415149` |
| Acceptance, `app.wasm` | `0f87e72` | 800,706 | `11fbfa3118f8eb137367a4709a3888501e1e2c7128e95e52087e296f1fec2ddc` |

## 13. Defects and blockers

**External blockers:** an unlocked iPhone that accepts the developer disk image, an Android phone,
store signing credentials, and `bundletool`.

**Defects:**

- `scion dev` fails offline, because it resolves dependencies for every platform.
- iOS and Android do not emit every event: `FocusChanged` and `Pan` are wired nowhere, `Submit` and
  `LongPress` only on Android, `Refresh` only on iOS.
- Web has no `Scroll`, `Swipe` or `Navigation` events, no platform views and none of the 20 SDK modules.
- iOS ignores `SetImagePlaceholder` and `DismissOverlay`.
- Release velocity does not affect which detent a pan settles on. An interrupted FLIP restarts at zero
  velocity.
- `MotionBatch::frame_mut` is quadratic: 5 µs at 50 nodes, 217 µs at 500.
- On Windows, tool lookup omits `.exe`.
- The first `scion verify` of an app that does not compile took 173 s.
- List rows need a distinct `.tag(..)` to exit, and at most 64 exits play at once.

**Suspected, not reproduced:** a rebuild may lose scroll position; older `scion_layout::motion`
entrances may replay on a rebuild; on Android an exiting web view, text field or surface may still
take touches.

## 14. Production readiness

**No-go for production.** What is missing:

1. All 18 scenarios and the manual touch checklist on a physical iPhone and a physical Android phone.
2. A distribution-signed IPA and AAB, accepted by TestFlight and Play internal testing.
3. Release frame timings from a physical Android phone.

**Go for merging into `main`**, once the owner has reviewed it.

## 15. Next milestone, in order

1. Physical-device acceptance on both platforms.
2. Signed store packages, including the first `.aab`.
3. Event parity on iOS and Android, then a stated web support level.
4. Offline `scion dev`, and an edit loop under 300 ms measured to first frame.
5. Run agents on the six tasks and publish the results. *(Run on 2026-12-23: [STABILITY_03_1_REPORT.md](STABILITY_03_1_REPORT.md).)*
6. Linux and Windows development hosts.
