# Diagnostics: what a developer is told when Apple's side fails

A12, 2026-12-29. Read at `431a793`. No failure was provoked: what Scion prints is read from the code, and
what Apple's tools print is marked **[general knowledge]** where I could not quote a document. Paths A, B
and C are defined in [signing-audit.md](signing-audit.md).

## What exists to build on

| Piece | What it does | Gap for Apple failures |
|---|---|---|
| `scion doctor` (`doctor.rs`) | probes before a build. Each check has a name, `ok`, `optional`, `detail` and a `fix` to paste | iOS has two target checks and one Xcode check. Store checks never have a `fix` (`ship.rs:1299-1317`) |
| `scion ship` preflight | runs the store checks, and the part of `doctor` that a release needs | for iOS that part is **one** check, the Rust target (`ship.rs:1246-1247`) |
| `scion diagnose` (`diagnose.rs`) | reads a log, matches a table of signatures, says how sure it is | knows `scion deploy`'s messages, not `scion ship`'s, and none of `xcodebuild`'s |

The brief names `doctor` as the pattern to extend. `diagnose` is the other half: `doctor` is for what can be
known **before** a build, and `diagnose` for what a tool said **after** one. Both should be extended, and
neither replaced.

## Five faults in the machinery

These matter more than any single message.

1. **The Xcode check cannot fail.** `scion check` probes `xcode` by looking for `xcrun` on `PATH`
   (`check.rs:448`). macOS installs `/usr/bin/xcrun` with the system, as a stub that finds the real tool; on
   this Mac it is a root-owned system file. So a Mac without Xcode still gets `xcode: pass`. The new rule that
   a `DEGRADED` check blocks a store build (`16cb7bc`) cannot catch it. This is *blocked* reported as
   *passed*, the exact fault the six states are for.

2. **The fix for a missing Simulator tool is wrong.** `doctor` says `xcode-select --install`
   (`doctor.rs:371`, repeated in `diagnose.rs`). That installs the Command Line Tools. They hold no `simctl`,
   `altool`, `actool` or `xcodebuild`: I checked the directory on this Mac. A developer who follows the
   advice gets the same failure again.

3. **When Xcode is unusable, the error is about something else.** With `[ios] team_id` set,
   `xcodebuild_available()` decides between Xcode and the direct path, and its answer is only yes or no
   (`xcode.rs:552`). On "no", path A runs, finds no certificate file, and stops with "no iOS signing
   credentials supplied: pass --p12" (`ship.rs:2015`). The note that explains the switch is in the report,
   and the report is not printed when there is an error.

4. **`run_logged` shows the last 40 lines** (`release.rs:237-250`). `xcodebuild` tends to print the
   `error:` line early and end with a list of failed commands **[general knowledge]**. The cause can be cut
   off, and the full log is not kept anywhere.

5. **`diagnose` cannot read `ship`'s own error.** `ship` prints one JSON object, `{"ok": false, "error":
   "…"}` (`main.rs`, end of `cmd_ship`). `diagnose_with` takes any JSON object as a report, looks for
   `diagnostics`, `checks` and `violations`, finds none, and answers that it does not recognise the input
   (`diagnose.rs:216`, `:2384`). Signatures for "missing ASC_" and "store preflight failed" exist and cannot
   match when that object is the whole input. The second wants its text at the start of a message, so it
   cannot match inside the JSON at all. Its test passes on a hand-made file, `store_preflight.txt`, which
   the manifest calls "the error `scion ship` prints". It starts with `error: `, and `ship` does not print
   that.

## State, and how to say it

`DoctorCheck` has two booleans, so it can say passed, failed, or failed but optional. An Apple check needs
more: "no key, so nobody asked Apple" is neither. Add one field, and keep the old ones for readers of the
JSON:

```rust
/// Outcome in the vocabulary of the verification contract. `ok` stays true only for `Passed`.
pub state: CheckState,   // passed | failed | unsupported | not_executed | blocked | inconclusive
```

`scion check` already draws part of this line with `Skip::NotRun`, `NotAskedFor` and `NothingToCheck`
(`check.rs:80`). Use one shared type for both. A store build treats *blocked* as the owner ruled for the
audit: it stops, and says what is missing.

## Messages: today and wanted

"Today" is what the code prints, shortened. An empty **Id** in "today" means nothing recognises it.

### Xcode and SDK

| Failure | Today | Wanted |
|---|---|---|
| Xcode not installed | `xcode: pass` from `check`; "xcrun simctl unavailable, fix: `xcode-select --install`" from `doctor` | **blocked** `ios:xcode`: "Only the Command Line Tools are selected (`/Library/Developer/CommandLineTools`). Path B, `altool` and app icons need Xcode. Install it from the App Store, then `sudo xcode-select -s /Applications/Xcode.app`" |
| Xcode installed, not selected | the same | the same check, second sentence only |
| Licence not accepted, first launch not done | "no iOS signing credentials supplied" (fault 3), or the tail of a log | **blocked** `ios:xcode`: quote `xcodebuild`'s first line. Fix: `sudo xcodebuild -license accept`, then `xcodebuild -runFirstLaunch` |
| SDK older than Apple takes | nothing. The build passes every check | **failed** `ios:sdk`: "Built with the iOS 18.2 SDK. Since 2026-04-28 App Store Connect takes iOS 26 or later. Update Xcode, or import a newer SDK" |
| iOS platform not downloaded | tail of a log | **blocked**: name the platform and where to get it (Xcode, Settings, Components). Say that it is a large download; do not start it |
| `team_id` set, path A chosen | a note that is lost on failure | say it first: "Not using Xcode, because …" |

### Linker

| Failure | Today | Wanted |
|---|---|---|
| Undefined symbols from Rust | `native.undefined-symbol`, good | also: if a plugin or `[ios] xcframeworks` is configured and path A is in use, say "the direct path does not link vendor frameworks" |
| Undefined symbols in path B | not recognised. The signature needs rustc's "linking with" line, and here Xcode's `ld` is speaking | the same id, from "Undefined symbols for architecture" alone, as **probable** |
| `framework 'X' not found` | not recognised | `native.framework-missing`: "Add it to `[ios] frameworks`" for one of Apple's; `[ios] xcframeworks` for another |
| Built for Simulator, linked for a device | "executable is built for Mach-O platform 7, not iOS devices (2)" from the audit | add: "a Simulator library is in the way; build with `--target aarch64-apple-ios`" |
| No `libscion_app.a` | tail of a log | `native.host-library-missing`: the Rust build in the "Compile Rust" phase failed. Show **its** error, not Xcode's |

### Certificates

| Failure | Today | Wanted |
|---|---|---|
| Wrong `.p12` password, `ship` | "apple-codesign failed to parse .p12: …" (`ship.rs:1794`) | `signing.identity-unreadable`, which `deploy`'s wording already gets. One message for both |
| `.p12` password not set | taken as an empty password (`ship.rs:1984`), so the same error as a wrong one | "`SCION_IOS_P12_PASSWORD` is not set", if the empty one fails |
| Variables of `deploy` set, `ship` run | "no iOS signing credentials supplied" | "`SCION_IOS_P12` is set; `scion ship` reads `SCION_IOS_P12_PATH`", until both are accepted |
| Expired certificate | listed under `missing` after the build | **failed** `signing:certificate` before it: name, date, and where to make a new one |
| Development certificate for a store | `ok: true`, `development-signed`; only `--upload` refuses | **failed** for `--stage production`, before the compile |
| No identity in the keychain | `signing.no-identity`. Its advice, `--p12` and `--profile`, is `deploy`'s; `ship` has `--provisioning-profile` | name the right flag for each command |
| Keychain locked, or no permission in CI | tail of a log | `signing.keychain-locked`, from `errSecInternalComponent` or "User interaction is not allowed" **[general knowledge]**: unlock it, or use a `.p12`, which needs no keychain |
| Certificate limit reached | tail of a log | `signing.certificate-limit`: "Your team has as many as Apple allows. Revoking one affects everybody who signs with it. Choose one yourself at developer.apple.com". Scion never offers to do it |

### Profiles and entitlements

| Failure | Today | Wanted |
|---|---|---|
| Profile for another bundle ID | clear, "provisioning profile `X` is for Y, not Z" (`signing.rs:284`), but `diagnose` does not know it | add the signature. Check it before the compile |
| Profile expired | nothing | **failed** `signing:profile`: name and date |
| Certificate not in the profile | nothing. It fails on the phone or at Apple | **failed** `signing:profile`: "`X` does not list this certificate. Download the profile again after adding it" |
| Phone not in the profile | nothing from Scion; the install fails | **failed** before the install: UDID, and the page to register it. `allows_device` already has the answer |
| Entitlement not in the profile | a note, "does not grant `K`" | **failed** for a store build: key, wanted value, allowed value, the plugin that asked, and the capability to turn on |
| Entitlement value differs | nothing (S3) | the same message |
| No profile, no permission to change the account | does not occur, because Xcode is always allowed to (S1) | **blocked** `signing.profile-missing`: "No profile for `com.example.app`. Make one at developer.apple.com, or run again with `--allow-account-changes`, which lets Xcode create App IDs, certificates and profiles in team ABCDE12345" |
| Extension or vendor framework on path A | nothing (S2) | **unsupported**: "The direct path packages one executable. `admob` needs a framework. Set `[ios] team_id` and use `--stage`" |

### Upload

| Failure | Today | Wanted |
|---|---|---|
| `ASC_*` not set | clear, but after the whole build | **blocked** before it |
| Key file missing | clear, after the build | the same |
| Key without the right role | tail of `altool` | `asc.forbidden`: "The key may not upload. It needs Account Holder, Admin, App Manager or Developer" |
| No app record | tail of `altool`. The `unproven` list warns of it | `asc.no-app`: "Create the app for `com.example.app` in App Store Connect" |
| Build number used | tail of `altool` | `asc.build-number-used`: "Raise `[app] build` above 7" |
| Rejected with an `ITMS-` number | tail of `altool` | keep the number and Apple's text whole. Do **not** translate them: Apple changes them, and a wrong gloss is worse than none. Add the matching local check, if one exists |
| Uploaded, then fails processing | never known | state `uploaded`, not `store-ready`, and the command that asks for the status |

## New `doctor` checks

Same struct, same style. All are read-only. "Tool" checks run in `doctor` and in the preflight of an iOS
ship; "signing" checks run once an identity or profile is named.

| Name | Reads | Blocks |
|---|---|---|
| `ios:xcode` | `xcode-select -p`, `xcodebuild -version` | path B, `--upload` |
| `ios:sdk` | `xcrun --sdk iphoneos --show-sdk-version`, or the imported SDK | store builds |
| `ios:actool`, `ios:altool` | `xcrun --find` | icons; `--upload` |
| `signing:path` | the options | nothing: it says which path runs, and why |
| `signing:certificate` | the `.p12` | store builds |
| `signing:keychain-identity` | `security find-identity -v -p codesigning` | re-signing a cached shell |
| `signing:profile` | the profile: dates, app ID, certificate, type | store builds |
| `signing:entitlements` | entitlements against the profile | store builds |
| `asc:key` | variables set, key file readable and in PEM form. Says "present", never "ready" | `--upload` |
| `asc:access` | one scoped `GET`, only with `--online` | `--upload` |
| `store:export-compliance` | `scion.toml` | store builds, as "not answered" |

`ios:xcode` replaces the probe in `check.rs:448`, and `ios:xcrun-simctl` keeps its name and gets the right
fix. `run_ship_doctor`'s list then becomes a choice by path, not one fixed entry.

**Rules for the text**, from what `doctor` already does well:

- Name the thing: this profile, this date, this team. Not "a provisioning problem".
- One fix that can be pasted. If it needs `sudo`, a download or an account, say so before the command.
- Never print a password, key or token. `diagnose` masks them already (`mask_secrets`).
- Never offer a fix that revokes, deletes or submits.
- `diagnose` says *probable* unless the matched line states the cause.

## Order of work

1. Fault 1, the check that cannot fail. It weakens a gate that shipped today.
2. Faults 3 and 5, and the `simctl` fix. Small, and each sends people the wrong way now.
3. Checks that move a late failure before the compile: `signing:*`, `asc:key`, `ios:sdk`.
4. Keep the full log beside the cached project, and show the first `error:` line before the tail (fault 4).
5. Signatures for `xcodebuild` and `altool`. **Collect real output first.** `diagnose` has fixtures for other
   tools, and a needle written from memory is a guess. Until someone runs path B with a real team, these
   stay **blocked**.

Items 1 to 4 can be tested on a host with stand-in tools, as `release_tests.rs` does.

## Not assessed

- The real words of `xcodebuild`, `codesign` and `altool` in these failures. The brief rules out running
  them. The tree holds two captured `codesign` messages (no identity, unsigned) and none of `xcodebuild` or
  `altool`.
- Whether a Mac without Xcode behaves as in fault 1. This Mac has Xcode. The conclusion rests on the probe's
  code and on `xcrun` being part of the system.
