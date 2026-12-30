# SCION: machine recovery report

Whether the Mac this was written on can be erased without losing work, and how a new one is brought to the same state.
Written on 30 December 2026, before the owner formats it. **This report authorizes nothing: the owner formats the machine,
after opening the encrypted backup from a place that is not this Mac.**

| Question | Answer |
|---|---|
| Is every finished change on GitHub? | **Yes.** The branch holds candidate C4 and everything finished after it (§1) |
| Did the candidate pass its gates? | **Yes, all of its own:** the whole gate, both reference apps, the emulator, and three independent rounds, one of them from nothing (§2). Production readiness stays NO-GO |
| Is there an encrypted backup that restores? | **It restores, and sealing it was rehearsed at full size. The real image is not made yet:** that needs a passphrase, which only the owner can choose (§3) |
| Is there a copy of it outside this Mac? | **Not known here.** Only the owner can make and confirm it |
| Can a new Mac be set up from the repository? | **Yes, as far as a used Mac can show it:** a clone in an empty home folder did all of a developer's work, 27 of 27 checks that ran. The downloads of a really fresh Mac are *not executed* (§4) |

## 1. The published line

| | |
|---|---|
| Repository and branch | `github.com/H4D3ZS/scion`, `feat/scion-stability-04` |
| Latest verified remote commit | `50c3de60fd5b6e2c3facbd7dd9a1293c46bd98b08a96584c779552a806a04564`, read back with `git ls-remote` on 30 December 2026, 15:21 (UTC+8). The commit with this report follows it and changes documents alone |
| Candidate C4 | `2cdbf8fc74b1f5da49048d54f2dd9ad5ad9b4d45d260913eec0515f4f8db8511`, an ancestor of it |
| Base of the published line | `75a7f0b`, the head of `feat/scion-motion-responsive` |

`main` is unchanged. Nothing was force-pushed, and no public branch or pull request was rewritten or deleted.

**What is not on GitHub:** the detailed history behind the published commit (`history/scion-stability-04`, 579 commits),
16 older working branches, uncommitted work in two old worktrees, device evidence, gate logs and private notes: 629
commits in all that are on no server. They are in the backup (§3), and nowhere else.

**Private history status: *blocked*.** [`PRIVATE_HISTORY_SYNC.md`](PRIVATE_HISTORY_SYNC.md) is the plan for a private
repository, with the commands and the checks. Nothing of it is uploaded until the owner names one.

## 2. Candidate C4

**`2cdbf8f`.** What the table says is about this commit and no later one.

| Gate | Result |
|---|---|
| The whole acceptance gate on the exact commit | *passed*: 69 of 69 steps, last line `full-gate: passed`, 2,634 of 2,634 workspace tests, 3,297 in all steps, 1,555 seconds. One run, by who assembled the candidate |
| Finance Lab and Travel Lab, `scion verify` | *passed*: 33 of 33 screens in 792 scenarios, 40 of 40 in 960 |
| Emulator, the candidate's own packages, Android 16 | *passed* in every part, the motion app in ten runs of ten ([`c4-emulator.md`](evidence/framework-09/acceptance/c4-emulator.md)) |
| Independent rounds by a verifier who built none of it | *passed*, three of three, 69 of 69 steps each: from nothing in 2,299 seconds, warm in 784, restored in 782. All agree on 3,313 test results ([`c4-gate-rounds.md`](evidence/framework-09/c4-gate-rounds.md)) |
| A phone, iOS, a store, a real signing identity | *not executed* or *blocked* |

**After C4.** The commits up to `50c3de6` repair what the rounds, a fourth review and a look at both reference apps on the emulator
had found. The whole gate passed on `50c3de6`: 69 of 69 steps, 2,644 of 2,644 workspace tests, 3,309 in all steps, 842 seconds with a
warm store. It is one run, by who wrote the commits. The run before it, on `48e1c9b`, *failed* in three steps, for four reasons that are in
`50c3de6`. No independent round has been run on either, so C4 is still the accepted candidate.

**Production readiness is still NO-GO.** What stands between C4 and a release is listed in
`SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md` §8.1.

## 3. The backup

Made on 30 December 2026 at 15:23 (07:23:17 UTC) with [`scripts/recovery/backup.py`](../scripts/recovery/backup.py), at commit `50c3de6`.
It replaces the ones made earlier that day, and has the logs and pictures of both gate runs after C4.

| | |
|---|---|
| Folder | `scion-backup-2026-12-30T0723Z`, 60 files and a manifest, 3.25 GiB (3,492,545,427 bytes) |
| SHA-256 of `MANIFEST.json`, which names the SHA-256 of every other file | `8b058a1b3d135c4604fd625d100e479888c38b0c1e9ab0779f1f4725f88ea78b` |
| Encrypted image and its SHA-256 | ***not executed***: made by the command below, which writes `scion-backup-2026-12-30T0723Z.dmg` and a `.sha256` file beside it. Its SHA-256 differs with every sealing, so it stands in that file and not here |
| The same sealing, rehearsed on a copy of the backup before this one, with a passphrase that was thrown away | *passed*: 1.12 GiB in 70 seconds, a wrong passphrase refused, everything restored from the inside |

**What a restoration from the folder alone brought back,** into an empty repository: 596 of 596 refs at the recorded commit, among them
20 of 20 branches, 3 of 3 tags and 35 of 35 worktree heads; a complete object graph with 1,507 commits; the uncommitted work of 3 of 3
worktrees, file by file; 60 of 60 files with the recorded SHA-256. *Passed*, no fault. What is not in it, it says: one ignored build
folder, and of the gate's state a credential and what is made again.

**To seal it,** on the Mac that has it: this takes the newest backup there is. It asks for a passphrase twice, encrypts with
AES-256, tries a wrong passphrase, and restores from the sealed image once more:

```sh
cd ~/scion-recovery && b=$(ls -d scion-backup-*Z | tail -1) && python3 "$b/backup.py" seal "$b"
```

**Independent restorations.** Twice a verifier who had made neither the backup nor its script followed the guide in an empty home
folder, with the public repository and the backup folder alone. Both times every branch, tag and worktree came back at its recorded
commit, the uncommitted work was identical file by file, and the archived files matched their originals. The first test found four faults
around it, in the guide and in what the script says about damage. The second found none that touches this repository, and broke the
script on purpose with small ones: a repository nested in another was dropped without a word, an edit made while the backup ran
could be missed, and some settings made a good backup look bad. All of this is repaired, and each has a test (21 in all).
The backup named above was made after both tests, with the repaired script. It has every ref the second verifier had, and the saved
changes of the two old worktrees are the same bytes. *Not executed:* an independent test of this very folder, and all of it on another
machine.

[`RESTORE.md`](RESTORE.md) is the way back. A copy of this report inside a backup was written before that backup was made, and describes
the one before it: what you hold stands in its own `MANIFEST.json`. The image needs nothing but macOS and its passphrase, which nobody but the
owner has.

**It is a secret for as long as it exists.** It holds private notes in which a credential was once written. Encrypting or
deleting the image does not revoke that credential: it is changed where it was issued (§6).

## 4. A new machine

[`SETUP.md`](SETUP.md) is the guide, `scripts/setup/bootstrap.sh` does it, and `scripts/setup/acceptance.py` checks and
measures the result ([`FRESH_MACHINE_ACCEPTANCE.md`](FRESH_MACHINE_ACCEPTANCE.md)).

| Needed | Version | Installed by |
|---|---|---|
| macOS on Apple silicon | 26.2 here | |
| Xcode, iPhone SDK | 26.3, 26.2 | **by hand** |
| Rust with clippy; targets `aarch64-apple-ios`, `aarch64-apple-ios-sim`, `aarch64-linux-android`, `wasm32-unknown-unknown` | 1.98.1 | `bootstrap.sh` |
| `cargo-deny`, `cargo-audit` | 0.20.2, 0.22.2 | `bootstrap.sh` |
| rustup | 1.29.4 | `bootstrap.sh`, SHA-256 checked |
| Eclipse Temurin JDK | 21.0.13+9 | `bootstrap.sh`, SHA-256 checked |
| Android platforms, build-tools, NDK | 36 and 37.0, 37.0.0, 30.0.16248370 | `bootstrap.sh`, after Google's licences are accepted |
| Android emulator image, optional | Android 16, arm64, Pixel 5 | `bootstrap.sh --emulator` |

`scripts/setup/versions.env` is the list the scripts read.

### Measured

`scripts/setup/rehearse.sh` on this Mac (8 GB of memory): a clone from GitHub, an empty home folder, an empty environment, and Cargo as Rust
ships it. The SDKs, the JDK and the toolchain were there already. **27 checks *passed*, none failed, 3 *not executed*** (a device, a real
signing identity, the whole gate), and nothing was left behind in the checkout.

| Figure | Value |
|---|---|
| Clone | 5 seconds, 20 MB of history |
| First build of the toolchain commands, from nothing | 135 seconds |
| Every crate for this Mac | 34 seconds |
| An app after one changed line | 0.4 seconds |
| Android host, iPhone, Simulator, wasm | 21, 24, 23 and 5 seconds |
| The Android runner, built again to the same bytes | 19 seconds |
| A new app: made, its tests, `scion check`, `scion verify` | 0.2, 36, 4 and 249 seconds |
| Optimized Android package, iPhone binary | 40 and 58 seconds |
| All checks together | 15 minutes |
| Storage | 6.4 GiB of build files, 0.5 GiB of downloaded crates, 8.5 GiB in all |
| Installation time | ***not executed***: nothing had to be installed here |
| Manual steps | none here. On a fresh Mac three: Apple's command-line tools, Xcode, and Google's licences |

The first rehearsal, four hours earlier, had two failures: `scion doctor` without `rustup`, and a file that `scion ship` left in the checkout.
Both are fixed.

*Not executed:* `bootstrap.sh` has not installed anything on a fresh Mac. Its downloads, and the hour that a person
spends with Xcode, are measured when the machine has been formatted: run `scripts/setup/acceptance.py --clean` then.

## 5. What was machine-local and is not any more

| Before | Now |
|---|---|
| The gate ran under a lock, a storage guard, a Cargo shim and a self-test that existed on one machine | `scripts/gate/`, with their tests as its first steps |
| The gate and two scripts named one JDK's directory, one NDK version and an external disk | `scripts/gate/env.sh` looks, and takes a JDK only when it can make a key |
| Whether the Android runner matches its sources could be checked on the machine that built it | it builds to the same bytes anywhere: compare with `scion.lock` |
| Independent rounds were judged by a script in a log folder | `round.sh` and `watch.py`, and a test that each reason voids a round |
| Nothing said how to begin | `SETUP.md`, `bootstrap.sh`, `acceptance.py`, `rehearse.sh` |

Moving the gate into the repository cost it five defects, and running it from there found them: a shim and a test's
stand-in that called each other for ever, a missing storage guard that was reported as a full disk, a script without its
executable bit, a setup that installed a download with a wrong checksum, and a backup that called itself complete without
the work of a worktree it could not read. Each has a test now.

## 6. What only the owner can do

1. **Copy the encrypted image and its `.sha256` file to a place outside this Mac,** open it there with the passphrase, and
   compare the checksum. Only then is there a backup.
2. **Move the signing keys by hand.** No script here reads, copies or backs up a private key: not the App Store Connect
   keys in `~/.appstoreconnect/private_keys` (Apple offers each for download once), not the identities in the keychain
   (export them as `.p12`), not a keystore. Nothing of them is in the image.
3. **Change, where it was issued, one credential of a private service that is not part of Scion.** It was once written
   into private notes, so it is treated as exposed. It is in no file and no commit of this repository (checked by value).
   *Not executed.*
4. **Name a private repository** for the detailed history, if it should be on a server.
5. **Xcode and Google's licences** on the new machine.
6. The decisions listed in `SCION_FRAMEWORK_08_4_COMPLETION_REPORT.md` §4.1 and §8.2: signing key, store accounts, a
   phone, the iOS platform download, legal review.
