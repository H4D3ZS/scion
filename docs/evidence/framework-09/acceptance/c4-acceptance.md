# Second acceptance review: the fixes after candidate C3, read at `4865d74`

30 December 2026, by reading only: nothing was built and no test was run. Code is cited at `4865d74`, the head of
`feat/scion-stability-04`. The first review is [`c3-acceptance.md`](c3-acceptance.md). **Read** means the lines were opened,
**inferred** means that the behaviour follows from them and was not seen.

**Verdict.** The fixes in `scion ship` are real: F1 to F3 are closed on every path the first review named, with one kind of Android
key left over, and a second command that signs without them (4 below). Most of the other findings are closed too. The serious defects are in the newest scripts. A backup can leave
out uncommitted work and then prove itself *passed*, and the setup script installs a download whose checksum is wrong. I would not
release with findings 1 to 4, and I would erase no machine on the strength of `backup.py` before finding 1 is fixed.

---

## 1. Findings, by harm

### 1. A backup loses the uncommitted work of a worktree that git cannot read, and verifies as *passed*

`scripts/recovery/backup.py:100` asks `git status` with `check=False`, and answers `""` for a folder that is not there. An error is then
the same as a clean tree: line 102 goes on to the next one, `worktrees.json` records an empty status, and the manifest does not list
the worktree. `verify` compares with what was recorded (line 264 skips it as well), so it ends with `"result": "passed"` and no fault.

*For whom:* whoever erases a Mac after it. The case has happened here: when the main checkout was renamed, git stopped answering in every
linked worktree. The main checkout still lists them, so `create` runs to its end and takes none of their work. A worktree on a disk that is
not mounted is the same case.
*Sure:* read end to end; the run is inferred. *Settled by:* a test that breaks one worktree's `.git` link and expects `create` to fail and
name it. **Do not release with it.**

### 2. `bootstrap.sh` installs a download whose checksum does not match

`scripts/setup/bootstrap.sh:39` runs each installer as `if ( set -e; $install ) && …`. Bash ignores `-e` in the condition of an `if`, also when
it is set inside it (`man bash`, `set -e`). So when `fetch` returns 1 for a wrong checksum (line 45), `install_jdk` goes on to unpack the
archive (91), and `install_android` unpacks, moves and then **runs** the tools (105 to 109). If the result looks right, the part is reported
as *installed*. The message about the checksum scrolls by.

*For whom:* everybody who sets up a machine with it. The checksum is the only protection that `SETUP.md` and the script's header promise.
*Sure:* read, and the shell's manual. *Settled by:* `fetch … || return 1` at both callers, and a test with a wrong digest. **Do not
release with it.** Also, the header says that everything is "checked against the checksum recorded there". `rustup` is piped from its
address into `sh` with no checksum (line 74).

### 3. No commit is known to have passed the gate since the work was published

`docs/SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md:1736` and `:1934` define C4 as "the first commit after `537bb3a` that passes the whole gate", and
speak of it as something that exists. Line 1942 gives it "one run by its assembler". The logs in `~/.scion-gate/logs/` say:

| Commit | Steps that ended | Outcome |
|---|---|---|
| `1b37a8f`, before publication | 63 of 63 | passed |
| `537bb3a` | 27 | failed, stopped |
| `7599f9f` | 24 | inconclusive, the log breaks off |
| `8184dc3` | 40 | failed: two steps ended with 101 on one test, `every_committed_entry_is_valid`; then stopped by hand |
| `4865d74`, read here | none | not executed |

`c26acbe` corrects the entry that failed that test. After it came the gate's own new scripts, the recovery and setup scripts and a new runner
build, none of which a whole gate has run on. *Settled by:* a whole gate on one named commit, and that hash in the report. **There is no
candidate to release before that.**

### 4. An Android release key without a common name, or with the word "debug" in it, is taken for a debug key

`crates/scion-cli/src/signing.rs:209`: a certificate with no common name, or one with the word `debug` or `adhoc`, is `DebugSigned`. Both the
question before the build (`expected_state`) and the one after it (`hold_to_signature`) use this, so
`scion ship --platform android --format aab --keystore release.jks` with a key named `O=Example Ltd, C=PH` ends with exit 0 under advisory
checks. `--stage post-dev --ad-hoc` with that key does too. A test holds the choice for a missing name. `--stage production`, and
`post-dev` without `--ad-hoc`, are strict whatever the key says.

*For whom:* a developer with such a key who uses the plain command. The JSON report lists "a release key" as missing, and the command exits 0.
*Sure:* read. *Settled by:* taking a key for a debug key only by the names the Android SDK and Scion give theirs, and any other key that
was passed with `--keystore` as a release key.

**The same gap beside `scion ship`.** `scion build --ios --release --p12 dist.p12 --profile store.mobileprovision` (also `scion phonycode build`) signs an
`.ipa` with whatever certificate it is given and exits 0. It audits the binaries (SCION016, `ios_deploy.rs:627`) and asks for no dependency audit,
no `scion check` and no `scion verify`. The rule in `ship.rs` speaks of `scion ship`; the report's table says "a build that is … signed for
distribution". Whether the ruling covers this command is the owner's to say. **I would not release before both are closed or ruled out.**

### 5. `scion mcp` can still be made to show a masked private key

`redact.rs:533` hides the lines of a key only while each looks like one. `patch_apply` inserts a line without having to match any context
(`workspace.rs:633`). One inserted comment under `-----BEGIN PRIVATE KEY-----` ends the hiding, and `search` then prints the rest of the key.
The key's lines are unchanged, so the insertion can be taken back. It needs a server without `--read-only` and a key in a file that `search`
reads. The milestone report names only the guess at a whole line as left over.

A secret whose value stands on the next line (a YAML `|` block, a TOML `"""` string, `<key>…</key>` and `<string>` in a plist), or in an Android
`<string name="api_key">`, is not recognised at all and is printed. *Sure:* read; not tried. *Settled by:* hiding everything up to
`-----END`, and a test of each form.

### 6. A document that could not be copied is delivered as a success

F6 is fixed for the empty list, and not for this: `ScionHost.appendDocument` (`ScionHost.java:1710-1726`) still catches every exception of the copy
that the app asked for with `copy_to_cache`, and hands over the document with no `local_path`. A full disk looks like a document that was not
copied, with no reason in the answer or in logcat. The new test of `ScionPicks` has a reader of its own, so it does not reach this one.
*Sure:* read. *Settled by:* letting the exception go to `ScionPicks`, as `appendPhoto` does.

### 7. A dependency audit whose answer has no list of vulnerabilities is a clean one

`ship.rs:1161` reads `report["vulnerabilities"]["list"]` and takes a missing list for an empty one. The exit status is not looked at. Any other JSON
gives `clean: true`, and a store build passes. The lines are older than C3, but the strict checks now rest on `clean`.
*Sure:* read; no version of the tool that does this is known to me. *Settled by:* "did not run" when the list is not an array.

### 8. The acceptance of a fresh machine passes without having tested

- `scripts/setup/acceptance.py:178`: "a dry run of a store build says what it would need" is *passed* for any output without the word
  `panicked`, whatever the exit status. A compiler error passes.
- Line 244: only *failed* gives exit 1. A machine with every target *blocked* exits 0, though the header says that only *passed* is good.
- Line 230 reads the newest `bootstrap` record alone. After a manual step the script has to be run again, and then says *present*. So
  "manual interventions" is always "nothing" and the installation time is about 0 s on the machine for which they were wanted.

*Sure:* read.

### 9. More about the backup and the restore

| Where | What |
|---|---|
| `backup.py:69-76` | a path in `--extra` that is a symbolic link is saved as the link alone. `verify` counts one member and is content |
| `backup.py:121` | `.name` and `name`, or `a/b` and `a_b`, get the same archive, and the second replaces the first without a word |
| `backup.py:123`, `verify` | a listed folder that was not there is in the manifest, and `verify` ends *passed* without naming it |
| `backup.py:112` | without the gate's state directory nothing is saved, and nothing says so |
| `backup.py:108` | ignored files (`.env`, local settings) are not saved. Neither the script nor `RESTORE.md` says it |
| `backup.py:84`, `:193` | the folder is made with ordinary permissions and stays in the clear after `seal`; nobody is told to delete it |
| `backup.py:276` | "compares their status" compares file names. The content is held by the hash of the patch, not by a comparison after it is applied |
| `RESTORE.md`, step 2 | "A branch that is checked out and is behind stops the fetch" is wrong for the command above it: `--update-head-ok` switches that check off. The branch moves, the files do not, and `git status` shows the new commits undone |

The seal is right as read: AES-256, the passphrase on standard input only, a wrong one tried, and the image verified from the inside.

### 10. Smaller

- **Reduced motion.** An exit that only travels (`SlideOutRight`) and is on its way when the setting comes on has no opacity track. `land_over`
  (`motion/play.rs:459`) ends its one track at once, so the view vanishes. The report (§8.2) says that it "stays where it is and fades there". A test covers
  `FadeOutDown` only. Exits that begin under the setting are right.
- **Time limits.** The minute and the five minutes hold for the JDK's and SDK's tools. `codesign` (`release.rs:897`), which can wait for a Keychain dialog,
  has none; the report's "one that signs has five" is too wide.
- **`bootstrap.sh`** takes any version of `cargo-deny`, `cargo-audit` and JDK 21 as *present*, while `versions.env` says "these and nothing newer". It
  also changes the default toolchain of `rustup`, which its list of what it leaves alone does not say.

---

## 2. F1 to F12

| | State | Read |
|---|---|---|
| F1 | fixed | a cached shell changes only what is compiled; the policy comes from the real options (`ship.rs`, `run_preflight_for`) |
| F2 | fixed but for finding 4 | `audit_finished` asks on iOS, Android and the cloud build, and deletes what it refuses |
| F3 | fixed | `post-dev` is strict from the start and is delivered when it passes; the message about where the package lies is true |
| F4 | fixed | app and task ask one function; a directory that cannot be told fails. `sdk-sqlite` without `sdk-filesystem` stays in `files/`, as the report says. On a device: not executed |
| F5 | fixed | every iOS build command refuses or notes |
| F6 | in part | finding 6; 28 calls say their failure in logcat only, as the report says |
| F7 | fixed | `ship`, `build` and `ai test` refuse |
| F8 | fixed | every feature of both hosts is in a lint step |
| F9, F10 | open, and said so | evidence on the candidate's own packages and on the labs: not executed |
| F11 | fixed for `search` | a value on one line can no longer be found by guessing; finding 5 is another way |
| F12 | a to h fixed | a sandbox push service under a distribution signature is refused as well |

**The ways to `scion ship`.** Strict before the build: `production`, `post-dev`, `--upload`, and a readable release key with or without `--ad-hoc`, on a
cached shell and a new one. Held to the same checks after it: a key that could not be read, a Keychain identity under `--ad-hoc`, and what a cloud VM
returns. `--dry-run` reports and exits 0, by design. Only finding 4 ends in success.

---

## 3. Claims against the code

| Claim about C4 (08.4) | Result |
|---|---|
| One rule for every build signed for distribution | does not hold for the keys and the second command of finding 4 |
| The same from a cached shell; a key that cannot be read is judged on the finished package | holds |
| `post-dev --ad-hoc` stays advisory | holds, unless a release key is given beside it, which is strict |
| App and task ask through one function | holds |
| Only a cancel is an empty list | holds |
| 63 steps, every feature linted | holds for `1b37a8f`; by counting, the script at `4865d74` has 65 |
| `1b37a8f`: 63 of 63, 2,609 tests | holds, from its log |
| `537bb3a` stopped after 27 steps | holds |
| `search` matches the masked line | holds |
| C4 exists and has passed | does not hold (finding 3) |
| What is leaving when motion is reduced fades where it is | does not hold for an exit that only travels |

**`SETUP.md`, `RESTORE.md`, `FRESH_MACHINE_ACCEPTANCE.md`.** Commands, variables and the storage limits are as the scripts have them, except:

- the checksum (finding 2), the fetch (finding 9) and the *signing* row (finding 8);
- "`scion ship --stage production --dry-run` says what a store build would still need", and that it "names the certificate and the profile": a dry run of
  a store stage returns before any key is looked at, and names neither;
- "builds then run two jobs less at a time": with 8 GB it is four jobs in all, on eight cores four fewer.

**What is public.** A search by pattern of the tracked files found no live credential, no private address that is not an example, no device identifier and no
home directory of a person. The private keys in `crates/scion-codesign/src/testdata/` are self-signed test files. A pattern finds only what it knows.

---

## 4. What I did not look at

- Nothing was run. Findings 1, 2 and 5 are the ones that most need a test.
- The Java of the runner beyond the pickers and the job service; whether the committed `classes.dex` comes from it.
- `scion-ota` and `scion ota publish`, `scion-router`, the remote-control apps, the website, the CI workflows, and the history before `HEAD`.
- `gradle.rs`, and Apple's rules for a real certificate. That a cloud VM or Xcode behaves as the code expects is inferred.
- `PRIVATE_HISTORY_SYNC.md` was read; its counts were not checked.
- `watch.py` was read for its reasons to void a round, not for races.
