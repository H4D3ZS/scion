# SCION-STABILITY-03.1 to 03.3 report

2026-12-23, branch `feat/scion-stability-03`. Code measured and gated: `e8eafc7`. The commit that adds
this report changes no code. Nothing has been pushed, merged to `main` or published.

**Milestone verdict: closed for everything this machine can test.** **Production verdict: no-go.**
No physical phone has run the final code, no store-signed package exists, and `.aab` packaging is
untested. See [section 14](#14-production-readiness).

This continues [STABILITY_03_REPORT.md](STABILITY_03_REPORT.md). Labels: **simulator**, **emulator** and
**browser** mean the app ran there. **Host** means tests on the Mac. **Compile-only** means it built
and was not run. **Read** means someone read the code and nothing was run.

## 1. Commits

`git log --reverse afe01d5..e8eafc7`, 23 commits:

| Area | Commit | What changed |
| --- | --- | --- |
| Release audit | `ca837ee` | Audits the finished package and ties evidence to its SHA-256; refuses stale binaries |
| Tests | `707d576` | A run in which too few tests ran now fails |
| | `16a870d` | Scenario 4 allows for how long a frame lasted |
| | `8a07aa0` | Records the reruns, and the failure before them |
| Core | `409a99d` | Interrupted motion, focus order, button widths, measurement |
| Net | `f869cde` | Socket open event, headers, no leaked reconnects |
| OTA | `64b244a` | An installed patch boots on every launch, not only the first |
| Platform SDKs | `7af3f56` | Same meaning on iOS and Android; no backend means an error; Android runner rebuilt |
| Web | `2c5f18d` | Operations the web mounter skipped |
| CLI | `6206bef` | Read-only MCP, SCION006, shell cache, storage and secret masking |
| CI | `848b922` | Token kept out of `.git/config`; unknown crate sources refused |
| Agent benchmark | `2fcc076` | The signup check counts visible text only |
| Acceptance app | `1397e85` | Covers the corrected edges |
| Docs | `eb131b2` | Wrong claims corrected; [agent efficiency plan](AGENT_EFFICIENCY_PLAN.md) added |
| Security | `8196861` `06bdb9b` | Cloud build quoting; signing keys and `.env` ignored |
| Found by running the apps | `b6312ea` | Says that system icons are iOS only |
| | `41edc27` | Android and web draw roots, placeholders and buttons they had dropped |
| | `65e8d37` | Fixes a race in the acceptance app itself |
| | `a9f48e3` | Text is drawn inside its own padding |
| | `1061993` | Pages scroll past a host-first view, and from a drag that starts on a button |
| | `59ada66` | Text follows a live change of system text size |
| | `e8eafc7` | Android follows a live change of display size |

## 2. Fix lanes

Eight lanes and three follow-up passes were reviewed, compiled and integrated one at a time.

| Lane | Integrated in | Evidence |
| --- | --- | --- |
| Core, motion, layout | `409a99d` `a9f48e3` `59ada66` | Host tests; all three virtual platforms |
| Networking | `f869cde` | Host tests |
| OTA | `64b244a` | Host tests; not run on a device |
| iOS and Android SDKs | `7af3f56` | Host tests; both targets linted; browser, permissions and location tried by hand on virtual devices |
| Web | `2c5f18d` `41edc27` | The generated script run against each operation; browser |
| CLI and release | `ca837ee` `6206bef` `8196861` | Host tests; a real IPA and APK |
| CI | `848b922` | Read only; no CI run has used it |
| Benchmarks and docs | `2fcc076` `1397e85` `eb131b2` | Self-tests; `scion check` |

The last five fixes came from opening the gallery and using it. The 18 scenarios had passed with those
defects present.

## 3. Runtime acceptance

**The final code, `e8eafc7`: 108 of 108.** Release builds, 18 scenarios, two runs each.

| Platform | Kind | Runs | Result |
| --- | --- | ---: | --- |
| iOS 26.3.1 | Simulator | 2 | 36 of 36, real Home and return |
| Android 16 | Emulator | 2 | 36 of 36, real Home and return |
| Chrome 159 | Browser | 2 | 36 of 36, background transition scripted |
| iPhone XR | Physical | 0 | **Not run** |
| Android phone | Physical | 0 | **Not run** |

**Earlier, `16a870d`: 216 of 216** in 12 runs (Android 6, iOS 3, browser 3). Those binaries are not
the final ones, so they show that the scenarios are repeatable and do not cover the later fixes.

Failures on the way, all kept with the evidence:

- One of three Android runs failed scenario 4 before `16a870d`. The check ignored frame length.
- One Android run failed scenario 12 at `41edc27`. The harness read a value from before the drag.

**What the 18 scenarios do not cover.** Gestures are injected after the OS recognizers. Real scrolling,
text size and display size were checked by hand, and are now items 12 to 15 of the
[manual checklist](MOTION_ACCEPTANCE.md#manual-touch-checklist):

| By hand | Simulator, `59ada66` | Emulator, `e8eafc7` |
| --- | --- | --- |
| Page scrolls from a card or button; a host-first view keeps its drag | Pass | Pass |
| Text size changed while the app runs | Pass | Pass |
| Display size to 540 and 360 and back to 440 | No such setting | Pass; pixel-identical on return |

### Platform coverage

Workstream B compared 103 capabilities on three platforms **by reading**, before the fixes:

| | Works | Partial | Error | Silent no-op | Missing | Unknown |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| iOS | 74 | 21 | 1 | 6 | 1 | 0 |
| Android | 65 | 29 | 1 | 7 | 1 | 0 |
| Web | 21 | 21 | 15 | 39 | 4 | 3 |

It has not been counted again. Since then iOS gained focus, submit and long press; Android gained focus;
web gained focus, return key, progress and other operations. In a debug bundle the browser console now
names each operation that does nothing. **Web still delivers only tap and text events.**

## 4. Build coordination

The machine-wide lock is unchanged in design. It adds a median 47 ms to a no-op build. All
[20 lock tests](../crates/scion-cli/tests/build_lock_tests.rs) pass, including many processes at once and
cancelling a build. Cargo run by hand, IDEs and rust-analyzer are still outside it.

## 5. Toolchain

`rustc 1.98.1`. Gates ran on the Cargo fork `1.102.0` (huacnlee 0.103.0-3). On upstream Cargo `1.98.1`
the core and layout tests pass and the CLI compiles. Linux, Windows and Intel Mac are untested.

The release packages in section 12 were built with the fork, whose binary could not be tied to its
source. **Build store releases with upstream Cargo.**

## 6. Compile time and storage

Apple M1, 8 GB, `-j4`, median of 5, measured at `8a07aa0` and not repeated since.

| App build, seconds | Host | iOS | Android |
| --- | ---: | ---: | ---: |
| Clean | 21.15 | 73.39 | 64.26 |
| New project, shared dependencies present | 9.87 | 27.68 | 25.01 |
| No change | 0.12 | 0.13 | 0.15 |
| App edit | 0.44 | 0.56 | 0.45 |
| Core edit | 1.36 | 1.96 | 1.74 |
| Peak memory, clean, MiB | 1,046 | 2,139 | 1,204 |

- `scion dev` delivers an edit in 0.56 s. **The goal of under 300 ms is not met.**
- Release build: iOS 50.0 s, Android 20.1 s, web 14.6 s.
- Untouched scaffold, release: iOS 1,605,736 bytes, Android library 1,284,360, web guest 700,940.

### Storage

**Why free space fell from about 74 GB to 32 GB: explained only in part.** Records start at 08:23 on
2026-12-23, when about 37 GB was already free, so they do not cover the first half of the fall. The
largest things on disk then and now are installed tools (iOS Simulator runtimes 20.5 GB, Android SDK
13.3 GB, Rust toolchains 9 GB) and Cargo build folders. When the tools were installed was not recorded.

A cleanup at 08:23 freed 11.7 GB. The next ten hours used 24.3 GB:

| Growth from 08:23 to 18:30 | GB |
| --- | ---: |
| Cargo build folders | 20.5 |
| Other measured folders | 0.4 |
| Not explained | 3.4 |

**Cause of that growth:** the Cargo fork keeps every replaced build unit unless `build.gc` is on, and it is off here.
One small test app held 1,640 units, 13.2 GB.

**Reclaimed**, after checking owner, reproducibility and that nothing was using them:

| What | Free space before and after |
| --- | --- |
| Folders of deleted test apps | 17.8 → 33.7 GiB |
| Incremental caches | 15.3 → 33.0 GB |
| Stale build units | 15.6 → 50.3 GiB |

Free now: 26.5 GiB, against a 16 GiB build threshold and a 10 GiB reserve. Neither was crossed. The
final gates used about 10 GiB of what had been freed, so this comes back without a permanent fix:

1. Record each checkout when it takes the build lock, so `scion gc` knows which units have an owner.
2. Test `build.gc = "never"` against automatic cleanup, watching for the lost test binaries that led to
   turning it off.
3. Have the preflight estimate use the size of the existing folder.

Duplicate files between folders come to under 0.1 GB. Deduplication is not worth building.

## 7. Runtime performance

Scenario 18, 20 seconds, release, two runs on `e8eafc7`.

| Platform | Frame p50 / p95 / p99, ms | Dropped | Step and apply p95 | Peak memory |
| --- | --- | --- | --- | --- |
| Chrome 159 | 16.7 / 18.6 / 18.7 | 0; 0 | 0.30; 0.30 ms | 1.6; 1.7 MB, guest only |
| iOS Simulator | 16.7 / 16.7 / 16.7, nominal | 0; 0 | 0.37; 0.36 ms | 39.6; 37.8 MB |
| Android emulator | 16.7 to 33.3 / 33.3 / 50.0 | **397; 410** | 0.68; 0.77 ms | 150.7; 149.1 MB |

**These are not phone figures.** The emulator draws in software. Nothing here shows 60 or 120 Hz on a
device.

`MotionEngine::step` takes 3.6 µs at 50 nodes and 183 µs at 500 (host, release), and a frame allocates
nothing. The growth is quadratic; it is a known limit.

## 8. Agents

Full analysis: [AGENT_EFFICIENCY_PLAN.md](AGENT_EFFICIENCY_PLAN.md).

| 72 sessions, 18 per kind | No guide | Full guide | Compact | Short with references |
| --- | ---: | ---: | ---: | ---: |
| Accepted, original check | 18 | 17 | 18 | 18 |
| Accepted, corrected check | 18 | 18 | 18 | 18 |
| Mean input tokens | 280,851 | 314,556 | 251,417 | 240,375 |
| Mean cost | $0.121 | $0.122 | $0.109 | $0.095 |

- **No saving is proven.** Compact and short used 20% and 24% less than the full guide; p = 0.18 each.
- Leaving out the three sessions that stalled does not change that.
- 87% of input is repeated context, but it is only 21% of cost.
- Of the 50, 75 and 90% targets, 50% needs about six requests, 75% has not been reached by any session,
  and 90% cannot be reached: the agent's own prompt is already larger.

| Question | Answer |
| --- | --- |
| Open-source tools | Keep prompt caching and ripgrep. Prototype rustdoc JSON in CI. Reject the rest |
| Context retrieval | Extend `scion docs` with `--task` and `--budget`. No second knowledge system |
| Local models | **Not evaluated.** The benchmark is ready; model downloads were not approved |
| Learning from failures | Six steps. A person approves every merge, and no proposal can edit its own judge |

None of this is implemented. It was held back until this milestone closed.

## 9. Diagnosis and knowledge

`scion diagnose`, `knowledge`, `api`, `docs`, `check` and `verify` work offline with fixed rules. There
are 12 verified entries: `0011` ties release evidence to its binary, and `0012` records a check that
judged hidden text. Added here: `diagnose` masks more kinds of secret, and a project file can no longer
replace a bundled entry. Nothing edits code, tests or gates from an entry.

## 10. Security and compliance

| Finding | State |
| --- | --- |
| Android runner older than its source | Fixed; the digest of the sources is pinned |
| OTA patch worked for one launch only | Fixed |
| ABI fingerprint missed bridge changes | Fixed |
| Read-only MCP mode ran project code | Fixed |
| QR preview server open to the network | Fixed; the wildcard CORS header remains |
| Project entry could replace a bundled one | Fixed |
| SCION006 missed `include!` and `#[path]` | Fixed. The compiler does not enforce it yet |
| CI token left in `.git/config` | Fixed. Actions are not pinned by commit, and no CI job audits dependencies |
| Shell cache ignored the compiler and an inherited runner | Fixed |
| Cloud build options pasted into a shell | Fixed |
| OTA signature omits the app and channel | **Open** |
| OTA accepts any version on a fresh install | **Open** |
| DevTools loopback has no token | **Open**, debug builds only |
| Scion Remote token appears in debug output and the socket URL | **Open** |

**Audit of the shipped packages:**

| Check | Result |
| --- | --- |
| SCION016 on the IPA and APK: loaders, interpreter, DevTools | 0 findings |
| IPA imports | System frameworks only; no `dlopen`, `dlsym` or sockets |
| Android library imports | No `dlopen` or sockets; imports `dlsym` |
| APK alignment and signature | 16 KB; valid, debug certificate |
| Licences, sources, bans | Pass |
| `cargo audit` | Passes with 14 documented exceptions |
| `cargo deny check` | **Fails on those same 14 advisories** |

`deny.toml` does not list the exceptions that `.cargo/audit.toml` does. They were not copied across to
make it pass. They name nine crates, which `.cargo/audit.toml` attributes mostly to `apple-codesign`.
None of the nine is in the gallery or Scion Remote for iOS or Android. The risk is to the
Mac that signs, through crafted archives or timing. The owner should accept them in one file with a
review date, or wait for `apple-codesign` after 0.29.0.

SCION016 is Scion's own rule. Passing it does not mean that Apple or Google will accept an app.

## 11. Regression

| Suite on `e8eafc7` | Result |
| --- | --- |
| Workspace tests | 1,130 found, 1,122 run, **1,122 passed, 0 failed**, 8 ignored |
| Three of the ignored tests, run on their own | Pass |
| The other five | Documentation examples, not run |
| Clippy, warnings as errors: host, iOS, Simulator, Android, wasm | Pass |
| `scion verify` | 22 scenarios, 0 violations |
| SDK artifacts, knowledge, generated docs | Pass |
| Upstream Cargo | Pass |

**36 of the 37 steps passed at first.** `scion check --strict` refused an old `libscion_remote.dylib`,
because the script rebuilt only the app and not its library. After both apps were rebuilt in full it
passed: 422 files, 0 diagnostics, 4 binaries audited.

| Release step | Result |
| --- | --- |
| Gallery IPA, ad-hoc | Pass |
| Gallery APK, debug certificate | Pass |
| Gallery AAB | **Fail: `bundletool` is not installed** |
| `cargo deny check` | **Fail**, section 10 |

`cargo fmt --check` reports 3,625 differences. The repository is not formatted with rustfmt, as
[TESTING.md](TESTING.md) says.

## 12. Checksums

All from `e8eafc7`. The acceptance APK, `app.wasm` and Simulator binary were hashed again where they ran.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| Gallery IPA | 904,285 | `5853956e0c3bdc947e4edbcba01912e1ad609d500185b6e017d8ebd9db77e8fd` |
| Its executable | 2,149,488 | `8c146b906313909c8c6c9d833ecfe69aaea4714dcfe0fd51b46d39cee337746a` |
| Gallery APK | 946,706 | `5cb8ab3be73f5928506d16f1013da064606d6ab0fd388fe025419d6b7266c9bf` |
| Its library | | `f4352f1c6761fcb4028a1c643dfbfee1f3d3f418d3fed3d1da0302a933a3e465` |
| Its `classes.dex` | | `6ad4f646942acce7d0df300f5095f33e0eae1c094502adaee6793b9bd709f02e` |
| Acceptance, APK | 786,966 | `582cb5762bc1f00687f7ebf6221f77a40d65216af8c5569a6b2efc605db2dff6` |
| Acceptance, Simulator | 1,747,136 | `bb89559d8390a384c21c596c6ac65bbcd00f851dd62858e16743deaa24a0c070` |
| Acceptance, `app.wasm` | | `f31102f5586572583fb2ab4495bb1eb998117e2002d84bc656ca48074494b837` |

The 216-scenario round at `16a870d` used:

| Artifact | SHA-256 |
| --- | --- |
| APK | `71aee7950b97c6501aa0d325f88a674bd0bd0c7ce93915cc4c4dfa71f697c2a6` |
| Simulator | `929d6561ae836aa3a4b70f84226f9e0b672e6ea6cc1beb9b489e0820a5207dc5` |
| `app.wasm` | `41447a42f70d68463d5a07c4d606b1e15899cc4e962452398b4b519c7568b8ed` |

Logs, results and screenshots are in `~/.scion/evidence/stability-03-1-2026-12/`, outside the
repository; the final runs are in `p7/`.

## 13. Known defects

**Can affect users:**

- Android: parallax, arc and shader radii, swipe rows and rubber band keep the old size after a live
  display change, until they are attached again.
- Android: audio players stay with the old activity after it is recreated. Permissions for the media
  library on API 29 to 32 are unverified.
- Android and web: no system icons. iOS: `on_pan` events are not delivered, and `placeholder_color` has
  no effect on a single-line field.
- iOS: stopping the camera blocks the main thread. An opacity change during an entrance ends at the old
  value.
- Web: borders persist after removal, accessibility roles are ignored, and scale and rotation apply in
  a different order.
- An `.on_tap` on a toggle replaces its own handler. A failed refetch loses its error.
- Over-the-air and hot-reload frames on Android need a `Screen` root.
- An interrupted FLIP restarts at zero velocity.

**Affects developers:**

- `scion dev` fails offline. `scion dev --qr` and `scion go` do not rebuild on edits.
- The acceptance app does not cover OS scrolling, text size or display size.

## 14. Production readiness

**No-go.** Still required:

1. The 18 scenarios and the manual checklist on a physical iPhone and a physical Android phone.
2. A distribution-signed IPA and AAB, accepted by TestFlight and Play internal testing.
3. Release frame timings from a physical Android phone.
4. For apps that use OTA: the app and channel in the signature, and a required minimum version.
5. A decision on the 14 advisories.

**Go for review and merge into `main`.** That step belongs to the owner.

**Needed from outside:** an unlocked iPhone that accepts the developer disk image, an Android phone, store
signing credentials, and `bundletool`.

## 15. Backlog, in order

| # | Work | Why |
| --- | --- | --- |
| 1 | Physical-device acceptance | Blocks production |
| 2 | Store-signed packages and the first `.aab` | Blocks production |
| 3 | OTA signature v2 and minimum version | Security |
| 4 | One advisory policy; CI audit job; actions pinned by commit | Security |
| 5 | Checkout records and a safe `build.gc` | Disk fills again without it |
| 6 | Acceptance for scrolling, text size and display size | Three defects passed all 18 scenarios |
| 7 | Remaining parity gaps, then a stated level of web support | Section 13 |
| 8 | Shorter guide, then harder agent tasks | First steps of the efficiency plan |
| 9 | Offline `scion dev`; edits under 300 ms | Developer loop |
| 10 | Comparison with React Native and Flutter | Prepared only |

**The comparison is not measured.** The protocol, six tasks and an aggregator exist and pass 33 tests. It
needs a larger Mac, both phones, a Flutter install and at least 180 sessions per framework and
platform. Until then, claims against other frameworks have no evidence here.
