# Fifth independent reading: `529b88a5..f322c6c7`

Read on 1 January 2027, from 23:26, at `f322c6c7` with a clean tree. 57 commits, 136 files.

The states used here are passed, failed, unsupported, not executed, blocked and inconclusive. No device, Simulator or emulator was
used. Everything that says "shown on a JVM" ran the runner's own Java, unchanged but for its one native method, over the repository's
stand-ins for Android (`crates/scion-android/tests/jvm`), on a desktop JDK 21. That is not Android.

## Phase 1: findings from the code

Written before any page under `docs/evidence/`, any review or any note was opened. What was seen earlier without being looked for is
under "Sources".

### 1. A download can reach the app as complete with half of its bytes zero (Android). High.

`templates/android-runner/src/dev/scion/runner/ScionTransfers.java:192-206`, with `:378` and `:420`.

A job waits up to 30 seconds for the run before it. If that run has not ended, the job gives up and then, in `finally`, removes **itself**
from `ALIVE`. The run it was waiting for is still alive and is no longer in the map. The next job finds nobody, and two threads have one
`.part` file. The comment above says "Two must not write one file".

The first run never looks at `stopped` between its start and the first byte it copies (`:420`). When it comes back from connecting it opens
the file without append (`:378`), which cuts it to nothing under the other run. That one goes on writing at its old place, so the front of
the file is zeros. The length is right at the end, so the check of the length passes and the app hears `Done`, status 200. The first run
also writes its old copy of the job's JSON over the newer one.

Shown on a JVM (`transfers-probe.java.txt`, part 2): first run held while it connects and told to stop; second job gives up after 30 s and
asks for another; third job moves 150,000 bytes; the first goes on and the file is 0 bytes; the app is told `1|200` with a file of 300,000
bytes, **149,412 of them wrong**. State: **failed**.

It needs a run that outlives its stop by about a minute: a name lookup or a connection attempt to several addresses, when the network
went away, which is also when Android stops the job. How often a phone gets there: *not executed*. Settled by a phone or emulator with a
server whose address does not answer, and the job stopped and started again twice.

### 2. A `POST` that never connected ends as "may have arrived" and is not tried again (Android). High, and new in this range.

`ScionTransfers.java:196-198`, `:405`, `:420`, and the `catch` in `move`.

If the system takes the job back while it connects, `stop()` can only call `disconnect`, which does nothing before there is a connection
(`ScionNet.java:147` says so, and looks again there; this class does not). The run goes on, connects, writes `sending` to the disk, sees
`stopped` before the first byte, and ends the transfer as `Inconclusive`. The upload is forgotten. `onStopJob` had answered the system
that it wants another job.

Shown on a JVM (part 1 of the same probe): the server received **0 requests and 0 bytes**, the app hears `3` (unknown), the job's file is
gone. The same probe over the Java of `529b88a5`: the app hears nothing, the file is kept, and the next job sends it. State: **failed**, a
regression. The correction for 1 and 2 is the same: look at `stopped` after the wait and again after connecting, before `begins`; and leave
the earlier run in `ALIVE` when the wait was in vain.

The repository's own two harnesses over the same Java pass (`OK`, exit 0), so nothing that runs today sees 1 or 2.

### 3. `scion verify --gate` says `check passed` for a check that is not the one the guide names, and for one that was degraded. Medium.

`crates/scion-cli/src/gate.rs:165-174`; `crates/scion-cli/src/check.rs:594-600` and `:498-500`; `skills/scion/SKILL.md:80-83`.

- The guide's step 4 is `scion check --strict`, and it says that `--gate` "runs 4 to 6 at once". The gate calls `run_check`, the default one.
  `docs_sync`, `release_binary_audit` (SCION016) and `sdk_consistency` are then "needs --strict" and do not run. A project that fails the
  guide's step 4 can pass the command that is said to contain it.
- `Stage::new("check", report.passed, ..)` takes `passed`, which is true for `GateStatus::Degraded`. On a computer without an Android SDK the
  line says `passed`, with the word "degraded" at its end and not which check did not run; the exit code is 0 and the JSON has
  `"outcome": "passed"`. The module's own rule is "What did not run is 'not executed', never 'passed'" (`gate.rs:4`).

Shown by reading. Running it: *not executed* (it needs the toolchain built). Settled by a scaffolded app with a stale generated page, and by
one run with no Android SDK.

### 4. The tools of `scion mcp` do not see an edit outside `--root`, and do not say so. Medium.

`crates/scion-cli/src/mcp/app.rs:508` and `:605`. `source_of` walks only below the root. `project_app` (`verify.rs:2696-2706`) wants the root
to be the app's own package, so in a workspace with its app in `apps/shop` the root is that folder, and a shared crate beside it is not
looked at. After an edit there `open_app` answers from the old build, and no answer has `stale`, although the tool's description says "After
an edit it builds again". `scion dev` watches such crates (`hot_dev.rs`, `watch`). `fresh: true` builds again. Shown by reading; running it:
*not executed*.

### 5. The default `scion dev` still packages an app under the identity of the workspace. Medium.

`crates/scion-cli/src/hot_dev.rs:344`, used at `:880`, `:905`, `:921`, `:926` and `:943`. `directory_of` was made so that "an app is packaged as
itself from every directory of its workspace", and only `run_dev` (`scion dev --once`) and the shipping commands call it. Without `--once`
the project is `workspace_root`, so for an app that is a member of a larger workspace its own `scion.toml` is not read: it gets
`com.scion.<package>` and the assets of the root, from any directory, its own included. In this repository that is every example with a
`scion.toml`. Older than this range; what is new is a correction that covers one of two commands. Shown by reading, and `cargo metadata` in
`examples/plugin-tour` names the repository as `workspace_root`, which has no `scion.toml`. Starting it: *not executed*.

### 6. A share that is given up frees no room while its reader hangs (Android). Low to medium.

`ScionShared.java:178-184`. "What it has brought goes in the same moment in which it is no longer counted". The file is deleted while the
copying thread still has it open, so its blocks stay until that thread ends, and `bytes` is already 0. Shown on a JVM
(`share-probe.java.txt`): with a limit of 10,000,000 bytes, 20 shares of 9,000,000 each were taken, and **19 deleted files were still open,
holding 171,000,000 bytes**. State: **failed** on a JVM. On Android closing the sender's stream may end the read at once for a plain pipe,
and not for a provider that serves through the file system: *not executed*. The free half of the disk is measured and still holds.

### 7. The recorder of free space cannot see the kind of fall it was written for, and breaks its own rows. Medium for the evidence.

`scripts/gate/space.sh`.

- It looks for the cause when two samples that follow each other differ by more than 2 GiB (`:25`, `:68`). Its head says it was written after
  12 GiB went inside eight minutes, which is about 0.1 GiB a sample. The record of this evening shows it: 25.9 GiB down to 16.7, largest
  step 0.8 GiB, **no look at all**. The self-test passes because it says `--last 30`.
- `holder_now` takes every `run.sh` under any `lockf`, whichever lock that is. The gate's self-test starts such jobs on a lock of its own. The
  live file has rows torn over several lines for it (`land-tests`, `t-3`, `t-2`), 5 torn lines beside 127 whole ones.
- The head says every five seconds. The `du` of the shared folder is in every sample, and the middle gap between rows was 13 seconds.

Shown in `~/.scion-gate/logs/disk.tsv`, read at 23:35. State: **failed**.

### 8. On Android no plugin works in a process that has no screen; on iOS it does. Low to medium.

`crates/scion-android/src/process.rs:20-44` and `jni_bridge.rs` (`crate::plugins::install` only in `nativeInit`); iOS has it in `launch.rs`, with the
reason "The handler of a silent push may have a widget drawn again, which is a plugin's". `ready` says that it installs "what a handler may
use". On Android a handler of a push, a task or a transfer that calls a plugin gets `blocked`, and the guides do not say it
(`docs/NATIVE_PLUGINS.md`, `docs/NOTIFICATIONS.md`). Shown by reading; *not executed*.

### 9. "No packet to another computer" is not so for names. Low.

`crates/scion-cli/src/mcp/app.rs:333-334`. Under the same profile a program on this Mac could not connect to an outside address (refused, as
meant) and **did get the address of an outside name**: the system's resolver asks for it. So the name of every server the app calls leaves the
computer, and whatever an app puts into one. Connections are held: **passed**. The sentence, and "whatever library asks", are wider than
that.

### 10. A transfer that the system refuses leaves its file, with its headers. Low.

`ScionTransfers.java:130-134`. The file is written before `schedule`. `RESULT_FAILURE` forgets it; an exception, which newer versions throw for too
many jobs, does not. It has the headers, such as a token, and lies there until the next transfer or the next start. Older than this range.
Shown by reading.

### What was looked at and held

- **The packed runner is the one these sources make: passed.** `scripts/build-android-runner.sh` in a copy of the tree gave the same
  `classes.dex`, the same `ScionActivity.aar` and the same `scion.lock`, byte for byte.
- `ScionStart`, `ScionJobService`, `ScionNotificationReceiver`, `ScionNotifications`, `ScionLaunch`: read, nothing found.
- `carry_on` and its sign-out (`crates/scion-core/src/background.rs`): the order of `has_begun` and `expired` is right in both directions.
- The book of transfers and the sign-in by name: read, nothing found.
- `refuse_another_app` and `directory_of`: reachable, and each refusal names both directories and the command to run.
- `no_build_app`, `compile_errors`, `money`, `scion_plugin::declare`, the plugin tour and its secure storage, the sign-in recipe: read, nothing
  found.

Provenance: every finding above is from the code alone, or from the code and a probe of it. `check/launch.rs` has comments that name what
earlier readers of that rule found; no finding here is about it.

## Phase 2: the claims

Begun at 23:37:35, after phase 1 was committed. Only what this range adds to `CHANGELOG.md`, `AGENTS.md` and the pages of
`docs/evidence/framework-10/` was taken.

### Claims that the code does not keep

| Claim | Where | What is so |
|---|---|---|
| "What did not run is 'not executed' in its answer and never 'passed'" | `intelligence.md`, part 2 | **failed**, by reading: a degraded check is `passed` (finding 3) |
| `--gate` "runs the tests, `scion check` and `scion verify`", and is one command for three | `intelligence.md`, `CHANGELOG.md`, the guide | The guide's own command is `scion check --strict`, and the default one runs (finding 3). So the 40 saved commands are counted against a check that does less |
| "An answer from an older build says that it is stale"; "After an edit it builds again" | `intelligence.md`, `AGENTS.md` | **failed**, by reading, for an edit outside `--root` (finding 4) |
| "A `POST` is sent once, a transfer has an end" | `CHANGELOG.md` | Not twice: passed on a JVM. But one that never left can end unsent, as "may have arrived" (finding 2) |
| Transfers are corrected, "passed, JVM"; "Two must not write one file" | `push-background-extensions.md`, points 5 and 6; the comment in the code | **failed** on a JVM for a run that outlives the wait (finding 1). The record has neither 1 nor 2 |
| F2, a share that stalled kept its room: "corrected; passed, JVM" | `push-background-extensions.md` | The count is corrected. The room on the disk is not free while the reader hangs (finding 6) |
| The requests of the app reach "this computer and no other" | `CHANGELOG.md`, `AGENTS.md`, `intelligence.md` | Connections: **passed** on this Mac. Names are still asked for outside (finding 9). That `native_picture` and `scion verify` are not held is said in the changelog and the guide. `AGENTS.md` and the server's own `network` text leave it out |
| "An app is packaged as itself" | the heading in `CHANGELOG.md` | True of the commands it lists. The default `scion dev` is not among them, and the changelog does not say so. `intelligence.md` does: "Open, the same cause". So finding 5 was known, and is one in the changelog alone |
| "Each module of the system finds the others in an app that was started without a screen" | `CHANGELOG.md` | True of the modules. Not of plugins on Android (finding 8) |

### Claims that were checked and hold

| Claim | How | State |
|---|---|---|
| The runner is rebuilt over the Java that landed with it, and the same sources give the same digests in another folder | built again in a copy, compared byte for byte | passed |
| 46 listed members, and Cargo sees 63 | `Cargo.toml`, `cargo metadata` | passed |
| The table of the twenty tasks: 257,256 → 247,320 bytes, 81 → 80, 135 → 94, 2 → 0 | the rows add up to the totals | passed, as arithmetic; the counting itself was not repeated |
| Twelve held-out tasks | `heldout.json` | passed |
| "Nothing" is made only of `-25300` | `crates/scion-ios/src/secure_storage.rs:15` and its use | passed, by reading |
| At most 64 notifications wait, on both systems | `ScionNotifications.java`, `notification.rs:570` | passed, by reading |
| No bare thread in the runner | all three `new Thread(` have a guard | passed, by reading |
| A sign-out stops what `carry_on` runs, and names it until its thread has ended | its test was run | passed, headless |
| `signed_in` in `on_launch` never takes the place of the name that is kept, and nothing of the next person is lost | `whose_phone_tests`, over real process starts, and the unit tests of `scion-platform` were run | passed, headless |
| `secure-storage` is not called missing | `declare_tests` was run | passed, headless |
| A share that hangs holds up nobody; a download that is nearly there is not given up; an upload whose file is gone ends at once | the repository's two JVM harnesses were run | passed, JVM |
| `loadNativeLibrary` takes a context, and every caller and guide here says so | searched | passed |
| `scion ship` and `scion build --release` refuse an app that is described elsewhere, and say what to give | reading | passed, by reading; not run |
| `mcp_drives_a_scaffolded_app_to_a_verified_change` exists and does what is said of it | reading | It is `#[ignore]`, so no ordinary run has it. The page does not say that |

### Claims that could not be checked

| Claim | State | Why, and what would settle it |
|---|---|---|
| 86 checks on an emulator, 0 failed | not executed here | No emulator. **By the page's own rule it does not count for `f322c6c7`**: it is for its runner "and with these Rust sources, and for no other". The Java is the same as at `44c9c091`; `crates/scion-ui` and `crates/scion-plugin`, which are in the package, are not. `44c9c091` is also not in this line, so a reader of the published branch cannot look at it. One run on the head settles it |
| Times of the deep sleep, of the freeze, and the given-again answer | not executed | the same |
| The section `storage` of `scripts/android-plugins.sh` | not executed | the page says so too |
| 504, 189, 501, 175 and 778 tests passed; the faults that were put back | not executed | They need the toolchain built. The machine had one job on the lock and 17 GiB free |
| Going dark takes about 162 ms, 10 % slower than the commit measured | not executed | needs the same hardware and an idle machine. The entry says that its cause is being looked for |
| One look of eleven of the example with Live Activities | not executed | needs a build for the Mac |
| What the Keychain answers without an entitlement | not executed | the same |

## What was not covered, and why

- **The notifications package up to `a3fe301b`** was read before by somebody else. It was spot-checked and not read again: the Java, the transfers
  and the sign-in by name in full, the rest of `push` in part. Findings 1, 2 and 6 are in that part. What came after `a3fe301b` was read.
- `scripts/android-notifications.sh`: the first 200 lines and the part `transfers`. `check/launch.rs` was read and not tried with cases of our own.
- `task_context.rs`, the benchmark's counter and its tasks: looked at, not judged. `migrate` pages, `llms.txt` and `ai/SKILL.md`: only where they
  touch a finding. The two labs: nothing of theirs is in this range.
- No whole suite, no lint, no build for a phone, no device of any kind.

## Sources, with times

All on 1 January 2027, local time.

- **Before the first line of code:** an index of working notes, one line for each, was shown with the task at its start. It names earlier
  milestones and says that purchases were "not ready to sell, three defects". It has no finding about this range. No note was opened.
- 23:26: the brief, and the subjects of the 57 commits. Some of those name a reading ("the corrections of the fourth reading").
- From 23:27: the code and its tests. `check/launch.rs`, `whom.rs` and `docs/NOTIFICATIONS.md` carry sentences about what earlier readers found.
  No finding is about those.
- About 23:33, before phase 1 was written: a search of the whole tree for two words printed **two lines of `CHANGELOG.md`** (17 and 19, on what is
  held and what is not) and one more at 23:34 (90, on `loadNativeLibrary`). The first two kept a remark about `native_picture` out of phase 1, where it would have been a finding.
- 23:35: `~/.scion-gate/logs/disk.tsv`, for finding 7.
- 23:37:30: phase 1 committed.
- 23:37:35: `CHANGELOG.md`, `register.md`, `native-adapters.md`, `catalogue-plan.md`, `intelligence.md` and `push-background-extensions.md`, the part that
  this range changes. After that a search of the folder printed single lines of `native-adapters-review.md` and `native-adapters-review-3.md`.
- Nothing else outside the repository was opened.

## Void and failed runs

- The first rebuild of the runner ended with exit 1: the copy lacked the list of digests of the SDK. **Void.** A comparison printed beside it said "same",
  because it compared the copies with what they were copied from. The second run, with the old `classes.dex` deleted first, is the one that counts.
- The first count over `disk.tsv` ended in an error, at a torn row. That is how finding 7 was seen.
- No job went through the build lock, so there is no `read5-` log. What ran directly was the Java, the rebuild of the runner and the tests of
  single crates.

The probes are beside this page: `fifth-reading/run_probe.py` puts the runner's Java and the stand-ins together and starts a harness. From the
root of the repository, with `JH` as the home of a JDK 21:
`python3 <here>/run_probe.py transfers.txt <here>/transfers-probe.java.txt <empty folder, as a full path> ScionTransfers,ScionStart`, and
`python3 <here>/run_probe.py shared.txt <here>/share-probe.java.txt <empty folder, as a full path> ScionShared,ScionFiles,ScionPicks,ScionStart`.
`BASE=529b88a5` takes the Java of that commit, which has no `ScionStart`.
