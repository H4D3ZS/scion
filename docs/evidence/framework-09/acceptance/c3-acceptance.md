# Independent acceptance review of candidate C3 (`c0be972`)

30 December 2026, by reading only: nothing was built and no test was run. Code is cited at `c0be972`, reports at
`c37a1ea`, whose code is the same (three documents differ). Logs are in `~/.scion-gate/logs/`, device evidence in
`~/.scion/evidence/framework-09-2026-12/`. **Read** means the lines were opened. **Inferred** means the behaviour follows from
them and was not seen.

**Verdict.** The numbers in the reports are mostly right: test counts, step counts, hashes and the emulator tables match the logs.
What does not hold is concentrated in `scion ship`, where the reports state a protection that covers one path of two and breaks the
stage it does cover, and in one data defect that two workstreams made together. Production stays NO-GO, as the reports say. I would
not accept C3 as a candidate to release from before findings 1 to 4 are fixed.

---

## 1. Findings, most serious first

### F1. A store build served from the shell cache is not held to the store checks

`crates/scion-cli/src/release.rs:479-483` runs the preflight with `dry_run: opts.dry_run || shell.is_ok()`. `AuditPolicy::for_ship`
(`ship.rs:889-896`) turns *store-bound and dry run* into `Preview`, and `blocks()` is true for `Blocking` alone. So on a cache hit of
`--stage production`, also with `--upload`:

- a known vulnerability, a lapsed exception and an audit that could not run do not block (`ship.rs:1028`, `1041`, `1127`);
- a DEGRADED check does not block (`ship.rs:1159`), and neither does a verify that did not run (`ship.rs:1158`).

The late check does not catch it. `strict_checks_owed` (`release.rs:907`) is asked with the real options, which say `Blocking`, so it
concludes that the strict checks already ran. A verify that ran and failed still blocks.

*Consequence:* the first production ship of a shell is checked; every later one from the cache, including the one that is uploaded,
only warns. A vulnerability published in between ships. The line is older than this range (`015b4e7`, 9 December).
*Sure:* read, all four places. *Settled by:* a test that ships production twice with a `cargo-audit` that reports a vulnerability
the second time.

### F2. "A distribution-signed artifact under advisory checks is refused" does not hold for the plain command

Claimed in the comprehensive report §6 and in the message of `aee37bc` ("Every distribution-signed or store-bound artifact gets the
strict store checks"). The only caller of `strict_checks_owed` outside its unit test is `release.rs:907`, on the staged path.
`scion ship` without `--stage` goes to `run_ship` (`main.rs`, `None => run_ship`). `ship_ios`, `ship_android` and
`execute_tart_cloud_build` read the signature in `audit_finished` (`ship.rs:2359`) and return `ok: true` whatever it is.

*Consequence:* `scion ship --platform android --format aab --keystore release.jks` or `--platform ios --p12 dist.p12` gives a
release-signed package with exit 0 after advisory checks. That is the case the owner ruled on. The unit test covers the decision
function; nothing tests that the path asks it. *Sure:* read, and a search of the crate.
*Settled by:* asking it in `audit_finished`, with a test on each platform.

### F3. The same refusal makes `--stage post-dev` unable to deliver what it is documented for

`post-dev` is `Advisory`. On iOS with Xcode it exports with the method `app-store-connect` (`release.rs:1079`), which signs for
distribution. On Android any key whose name does not say *debug* or *adhoc* is `ReleaseSigned` (`signing.rs:128`, `141`). `Doctor` runs
before `StoreShell` and `Deliver` (`plan_steps`), so a properly signed `post-dev` build ends in the error, after the whole build.
The guide still offers it: "`--stage post-dev` makes a TestFlight `.ipa` or Play Internal Testing `.aab`/`.apk`" (`docs.rs:375`).
`release_tests.rs` ships `post-dev` with stand-in tools whose package is not distribution-signed, so the gate cannot see this.

"The artifact stays on disk" (08.4 line 638, the comment at `release.rs:905`) is not true in general: a Gradle build and a re-signed
shell are in `self.work`, a temporary directory that is removed when the function returns (`release.rs:531`, `718`, `726`).
It holds for the first Xcode export and the direct packager, which leave it in the cache's build directory.

*Sure:* read. That Xcode's export carries a distribution certificate is inferred from the export method; no real export has run here.
*Settled by:* the owner saying whether `post-dev` is strict, or is not distribution-signed.

### F4. On Android a background task opens a different database from the app's, and reports success

- In the app, `sdk::filesystem::app_support_dir()` is `getNoBackupFilesDir()` (`ScionHost.java:1181`).
- In a process that the job service started, no `sdk::*` provider is installed: `install_all` is called from `nativeInit` alone
  (`jni_bridge.rs:1110`), and `background.rs` installs secure storage and the network only.
- The fallback is `$SCION_APP_DATA_DIR` (`scion-platform/src/sdk/filesystem.rs:76`), which `ScionJobService.java:144` sets to `getFilesDir()`.
- `sdk::sqlite::open` creates the directory and the file (`sqlite.rs:80-88`).

So `Database::open("shop")` is `no_backup/shop.db` in the app and a new, empty `files/shop.db` in the task. Both answer `Ok`. What the
task writes is never seen by the app, and it lies in a directory that is backed up, which the first was chosen to avoid.
`native-ui/android.md` §1 says that `sdk::*` calls "need an activity and do not work there". These do not fail; they answer with
another place. Neither report nor the module's documentation says so. The emulator run stored through the key-value store, which uses
one directory in both cases, so it could not show this.

*Sure:* read end to end; the run is inferred. *Settled by:* one row written by a task and read by the app on the emulator.

### F5. A native half in Swift is left out of an iOS build without a word

An Android build names every adapter it cannot compile, or refuses (`android_adapters.rs`). For iOS nothing looks: `ship.rs`,
`release.rs`, `xcode.rs`, `dev.rs` and `ios_deploy.rs` do not mention Swift adapters, and `native/ios/` is read for extensions only
(`xcode/extension.rs`). `scion check` accepts the file (SCION005), the build succeeds, and every method of the plugin is blocked on the
phone. The guide says that iOS adapters are among those "refused by name" (`docs.rs:516`); that is false. `scion plugin add` does say it
once. *Sure:* read, and searched. *Settled by:* the note, or the refusal, that Android has.

### F6. Android pickers turn a failure into "the user chose nothing"

`document_picker` and `photos` call their dispatcher with an empty text when the call into Java failed or there is no activity
(`scion-android/src/sdk/mod.rs:1232`, `1418`), and it ends as `Ok(vec![])`, which the API documents as a cancel
(`sdk/photos.rs`, `PhotosPickCallback`). `dir_for` answers `std::env::temp_dir()` when it cannot ask (`mod.rs:608`), so documents may be
written to a scratch directory. And 28 calls there still have the form `let _ = with_host(..)`. The milestone report names that form
in its own §3 as *failed* collapsed into *passed*; neither list of open defects has it. *Sure:* read.

### F7. `scion ship --with-local-ai` compiles nothing, and the code says it does

The engines were deleted in `59c9e3a`. The flag is still accepted by `ship`, `build` and `ai test`. Its documentation in the code is
"Compile native GGUF inference into the app" (`ship.rs:322`) and "`local-llama` links llama.cpp" (`ai.rs:86`); the feature is an empty
list (`scion-ai/Cargo.toml:28`). The guide is honest (`docs.rs:810`); the command is silent and exits 0. `scion ai init` was made to
refuse for this very reason (`cd87101`). *Sure:* read.

### F8. The gate does not lint "both hosts with every feature"

08.4 line 1600: "Both hosts with every feature are steps of the gate now". Does not hold. The Android line has the `sdk-*` features
and `background`. `hot-reload`, `ota`, `devtools`, `motion-acceptance` and `voice` of `scion-android` are in no step, and the first is what
`scion dev` puts on a phone. On iOS `motion-acceptance` is missing. The comprehensive report's wording ("every SDK feature on") is
right. The SDK features are also only ever compiled together, so one that needs another without declaring it would not show.
*Sure:* `scripts/gate/full-gate.sh` against the two `Cargo.toml`s.

### F9. Emulator evidence is about earlier builds, and the reports do not say that C3 has none of its own

Each row is right about the build it ran on. Put together:

| Evidence | Built from | Runner dex |
|---|---|---|
| Job service, keyboard, switch, backup | `c855897` and earlier | `96d9236c…` |
| Motion acceptance after the motion work | `4400e79` | `a807a833…` |
| `device-power` | the tree just before `95a7614` | `94099dec…`, the one C3 pins |

After the last motion run came `04ac5f1`, which changes when the runtime's flush starts tasks, and `ff361f1`, a new runner. **On C3 the
motion acceptance app, the job service and the backup run are *not executed*.** Section 8.1 lists the emulator as one of the limits and
omits this. *Settled by:* one emulator session on C3's own packages.

### F10. The failing routes of the two labs are quoted for C3 and were measured at step 2

"Finance 25 of 33 routes, Travel 37 of 40", under "As of candidate C3" (08.4 §8.1). The numbers are from `a17c-verify-*.log`, 29 December
20:41, on the tree of step 2. After it `scion-ui`, `scion-core` and `verify` changed (`4d38dda`, `885b32f`, `0e68157`, `f92f140`). No
later log verifies either lab, and no step of the gate does: it passes 56 of 56 while both reference apps fail. The state at C3 is
***not executed***.

### F11. An agent can still learn a secret from a file through `scion mcp`

`search` matches the raw line and masks the answer afterwards (`workspace.rs:273`, `mcp.rs:758-760`). Whether there is a hit says whether the
guess is right, so `password = "a`, `password = "b` and so on recover a masked value letter by letter. The report's "`scion mcp` shows an
agent no password" holds for what is printed, and not for what can be learned. The files are those inside `--root`.
*Sure:* read; not tried. *Settled by:* matching against the masked line.

### F12. Smaller ones, all read

| | Where | What |
|---|---|---|
| a | `mcp.rs:523-524` | `get_stores` of a CLI built for release answers `stores: []` and `history: []` beside the true `store_count`, and gives no reason |
| b | `main.rs:1354` | `scion sdk status` exits 0 when a pinned artifact differs or the lockfile is missing |
| c | `check.rs:730` | any directory called `t3code` is skipped by the static rules, and the receipt says `pass` over the rest without naming it. Swift or `unsafe` in it is never seen |
| d | `check.rs`, `cargo_check` | the line says "cargo check on the project manifest"; it is the host only, so code under `cfg(target_os)` for either phone was not compiled. The project learned that this week and the receipt does not say it |
| e | `sdk_modules.rs:111` | `sdk::push` writes `aps-environment=development` into the app's entitlements itself: what five catalogue entries are called *defective* for |
| f | `ship.rs`, `scion-ios-deploy/src/signing.rs:51` | nothing refuses a release with `motion-acceptance`, which can inject touches and read views and works in release. Only a comment says no shipping app enables it |
| g | `scion-net/src/sse.rs`, `ws.rs` | `SseEvent` and `Message` print their content with `{:?}`, although `Request`, `Response` and the bridge's messages do not. A token stream over SSE is the common case |
| h | `docs/TESTING.md` | "Tests that are ignored on purpose" lacks `p6_runner_calls.rs:299` and Travel's `cold_launch.rs:17` |

---

## 2. Claims against evidence

| # | Claim | Result |
|---|---|---|
| 1 | C3: 56 of 56, last line `full-gate: passed` | holds, `c3-pre-c0be972.log` |
| 2 | 2,570 of 2,570 workspace tests at C3 | holds (14 ignored) |
| 3 | 673 seconds | holds, 671.5 by the guard's own clock |
| 4 | `a7b0232`: 55 of 56, `cargo deny` failed | holds, exit 4 |
| 5 | First rehearsal: 46 of 50, 22 minutes | holds, 1,308 s |
| 6 | Second rehearsal: 50 of 54, 20 minutes, the scaffold test among the four | holds, 1,169 s |
| 7 | Step 1: 883 tests | holds |
| 8 | Step 2: 1,067 passed, 1 failed | holds |
| 9 | Step 3: 768 passed, 2 failed, in a clean worktree | holds |
| 10 | Step 4: 982 passed, 1 failed | holds |
| 11 | Step 9 part 1: "820 of 821", "on the committed tree" | **does not hold.** 820 passed and **2** failed (`coord-a18-final.log`), in the shared checkout, which held a test that the commit does not have |
| 12 | `a4f022d`: 2,373 of 2,375 | holds, and the report says why two |
| 13 | 5a: 2,406 of 2,407, and the lints, on the exact tree | holds; the run started 4 seconds after the commit |
| 14 | 5b: 2,412 of 2,413 | holds |
| 15 | `cd87101`: 2,411 of 2,412 | holds |
| 16 | Networking: 2,464 of 2,465 and the lints on the exact tree | holds |
| 17 | Networking: the fault-patch self-test on the exact tree | **does not hold.** It ran at 00:07, before the commit and before its last rebase. Later runs cover it |
| 18 | Android: 2,505 of 2,506 at `c855897` | holds |
| 19 | Apple UI: 2,492 of 2,493 and all ten iOS lint runs at `c0dc2d7` | holds |
| 20 | Motion: 2,539 of 2,540 at `6a60629`, ten iOS runs, Android with features | holds |
| 21 | `NetError` and `background-tasks`: 2,540 of 2,541, every lint | holds; run as a temporary commit whose code equals `158fbc4` |
| 22 | 5c: 2,565 of 2,566 at `95a7614` | holds; run after the last fixup |
| 23 | Cherry-picked landings carry the code that was tested | holds for steps 1, 4, 6 and 7: the trees differ in documents and, for step 7, the gate script |
| 24 | "From `a4f022d` on every landing ran the gate's workspace lint, the device-target lints and its workspace test step" (comprehensive §1.1) | **does not hold.** `5fcc852` has a compile check and the self-test. `06eae82` has the CLI tests, two slow tests and the workspace lint, no device lint and no workspace test step; it is also absent from the table |
| 25 | Thirteen planted networking faults and twenty motion faults, each caught | holds, 13 and 20 lines `CAUGHT` |
| 26 | Native-input self-test 23 of 23 | holds |
| 27 | Catalogue: 0, 1 on Android, 40, 69, 24, 14, 2 of 150 | holds, counted again from `catalog.toml` |
| 28 | "Seven catalogue entries are marked *defective*" for setting the push entitlement | **does not hold.** Seven set it; five are *defective*. `apns` is *delegated*, `live-activities` *unsupported* |
| 29 | A distribution-signed artifact under advisory checks is refused | **does not hold** (F2) |
| 30 | That artifact stays on disk | **does not hold** in general (F3) |
| 31 | Both hosts with every feature are steps of the gate | **does not hold** (F8) |
| 32 | `scion mcp` shows an agent no password | **does not hold** as an absolute (F11); masked fields, stores and the environment are masked |
| 33 | Labs: 25 of 33 and 37 of 40, as of C3 | **does not hold** for C3; holds for step 2 (F10) |
| 34 | `device-power`: two calls, six events, the system's values; *unsupported* and *blocked* in the variants | holds, `step5c/session.txt` |
| 35 | The first three packages share library and runner, byte for byte | holds, by size and CRC in the APKs |
| 36 | Motion on the emulator: five of six at 18, one at 17; six of six before | holds, all twelve logs, and both APK hashes |
| 37 | The scenario 4 failure is *inconclusive* | holds, and is well argued |
| 38 | Step 5a: the acceptance app starts with the bridge, 18 of 18 | holds |
| 39 | Job service with the process killed, on the final commit | holds, `session-3.txt` names `c855897` |
| 40 | Keyboard inset 331.6 dp is the 912 px announced | holds, 912 / 2.75 |
| 41 | Switch touch room | holds |
| 42 | Backup: data back, secure file not, `LeftBehind` | holds for what was seen. The control without the rules gave the same `LeftBehind`, and its files could not be listed, so that the *rules* did it is not shown. The workstream's note says so; the milestone report leaves it out |
| 43 | The archive is blocked by the missing iOS 26.2 platform | holds, `a2-archive.log` |
| 44 | Lint of the iOS SDK features failed once | holds |
| 45 | Three slow tests that were in no step are steps | holds |
| 46 | `NetError`, `PluginError` and `NativeFailure` cannot be printed with `{}`; `?` keeps the state | holds, read for the first and the last |
| 47 | Seven types no longer print their credential | holds, all seven opened. The RSA and Ed25519 key types in `scion-codesign` derive `Debug` and are safe because the pinned `zeroize` and `der` hide their content; the P-256 one was not followed |
| 48 | `scion ai init` refuses and writes nothing | holds, read |
| 49 | `scion-ai` has no bindings and forbids `unsafe` | holds |
| 50 | One author, no trailers, nothing pushed, not in the main line | holds, 91 commits and the remote refs |
| 51 | After C3 only documents changed | holds |
| 52 | The strict check passes in the first rehearsal once the documents are regenerated | cannot be checked: the output went to `/tmp`, and the kept log is empty |
| 53 | The same for the second rehearsal | cannot be checked, same reason |
| 54 | Fourteen of fourteen planted route faults | cannot be checked: no log of the plants, only the tests that hold them |
| 55 | The independent rounds agree | cannot be checked: round 1 was running |

The reports' account of their own method is good where it is self-critical: §1.1 of the comprehensive report, the correction about linting,
and "What that run is, and is not" are accurate and better than most.

---

## 3. Security, by reading

**What holds**

- **`unsafe`.** Outside `scion-ios` and `scion-android` it is in `scion-wasm-abi/src/guest.rs` alone. The other hits are strings, tests and prose.
- **Interpreter and DevTools in a release.** `ota` and `hot-reload` are a `compile_error!` in release in `scion-ios`, `scion-android` and
  `scion-ui`. `devtools` does compile in release, wider than the rule, as `AGENTS.md` says; the audit then finds `SCION_DEVTOOLS_PORT` in the
  finished package on both platforms and refuses it. The socket is on loopback unless a token of 16 characters is set.
- **Signing.** Passwords on the command line are refused; they come from the environment or a file and reach the Android tools through the
  environment. Xcode gets `-allowProvisioningUpdates` with the flag alone. `--cloud` refuses signing files. Its default image is a third
  party's `:latest` that gets the project directory; the owner's list has that.
- **`scion mcp`.** Paths are confined to the root with links followed, `.git` and `.cargo` cannot be patched, a remote bind needs a token, and
  a request from a web page is refused.
- **Plugin bridge.** A number crosses, never a pointer. The pending entry is removed under the lock before the end is delivered, so a second
  end and a late one find nothing. The iOS reply block captures nothing; a selector is looked up before it is sent. A Java exception in a
  method ends as *inconclusive*. One limit to write down: `launched` hands the link that opened the app to every plugin with the `launch` hook,
  and a sign-in callback is such a link.
- **Android manifest.** The activity is the only exported component; the job service has `exported="false"` and `BIND_JOB_SERVICE`. The secure file
  and the permission answers are left out of backup and transfer. Everything else in `files/` is backed up, the plain key-value file included.
- **Where Swift, Kotlin and Java may be.** `is_plugin_adapter` asks for the directory, the manifest beside a `Cargo.toml`, the phone and the language.
  The hole is not there but in the skipped directory names (F12 c).

**What does not** is F1, F2, F11 and F12 e, f and g.

---

## 4. `AGENTS.md` at C3

| Line | Statement | At `c0be972` |
|---|---|---|
| 37 | "`scion ai init` writes a placeholder for it" | **false** since `cd87101`: it refuses and writes nothing |
| 37 | the guest exports are at `guest.rs:302-390` | the imports are at 346-453 and the exports from 523 |
| 235 | verify runs "at font scales 1.0, 1.5 and 2.0" | **false**: also 3.1 on the Pro size (`verify.rs`, matrix entry 4) |
| 235 | verify "runs the app" | incomplete: since `9f2d47f` it opens every declared route, and passes an app that declares none on its launch screen, reported as `not-executed` |
| 236 | store-bound builds fail on a vulnerability, an audit that did not run, a DEGRADED check, a verify that did not run | **false** on a cache hit (F1) |
| 227 | an APK is assembled with `aapt2`, `zipalign` and `apksigner` | incomplete since `0105c26`: `javac` and `d8` as well when a plugin has a Java adapter |
| 216 | the `sdk::*` modules "have iOS and Android backends" | too wide: remote push, sharing a file and video capture are iOS only, and `voice` has a backend on neither |
| 129 | `MutationOp` at `mutation.rs:437` | 41 variants is right; line 446 |

Right as they stand: 19 crates; 34 listed members and 37 with the path dependencies; 17 widget kinds; `lazy_list` has no caller of
`build_lazy_item`; the tables of the JNI flush; the statement that `scion-ai` forbids `unsafe`. Other line numbers have moved, which the file's
header allows for, but at 289 commits after `fe66e23` they mislead more than they help. Examples: `mounter.rs:1242` is 1202, `runtime.rs:1153` is
1354, `ship.rs:1653` is 2030, `ScionViewMounter.java:4261` is 4509.

---

## 5. An event during the review that touches the gate rounds

At 04:08:51 the main checkout `/Users/dev/Desktop/scion` was renamed to `/Users/dev/Desktop/44DGT`, 94 seconds after round `c3-r1-cold`
took the lock. The repository is intact. Every linked worktree points at the old path, so `git` fails in all of them, the round's own
included. I did not do it and do not know who did, and repaired nothing. The round's written void conditions do not name this case. **A
failure of that round in a step that asks `git` says nothing about C3, and the round should not be counted either way until this has been
looked at.** The coordinator was told at once.

---

## 6. What I did not look at

- Nothing was run, so F1 to F7 are readings. No test was written for any of them.
- Not opened: `scion-ota` (the signature and rollback rules), `scion-web`, `scion-router`, `scion-agent-protocol` and `-cockpit` beyond
  `AuthKind`, `scion-ios-deploy` beyond signing, the CI workflows beyond one, the website, and the scaffold templates.
- `scion-ios` was read only at the bridge, the SDK registry, the browser and parts of the mounter. Its 616 lines with `unsafe` were counted, not reviewed.
- `scion dev`, `deploy`, `phonycode`, `device`, `bench`, `diagnose`, `knowledge`, `compose` and `cache` were not searched for silent successes.
- The virtual iPhone's block, the learning loop's limits, and the layer rules were taken from the reports.
- The research documents (commerce, APNs, SDLC, Windows) and the competitive matrix were not checked.
- Screenshots were not opened; the evidence used is text and JSON.
- The rest of 08.4 (before "Step 3 done") was read for context only, except §1 and §3.
- The independent rounds had not produced a result.
