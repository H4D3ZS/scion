# Signing readiness

What Scion can package and sign, what was checked, and what an owner still has to do before a store
takes an app. Nothing has been uploaded to a store: no Apple or Google credentials were available.

## What works

Checked on macOS (Apple silicon) with `examples/scion-gallery` and a throwaway key, deleted afterwards.
The checks ran on the host, not on a phone.

| Check | Result |
| --- | --- |
| `scion ship --platform android --format aab` | builds a signed bundle, without Gradle |
| `bundletool validate` | passes |
| `bundletool build-apks`, default and universal | 6 split APKs and one universal APK; all of them verify |
| 16 KB pages | library segments are aligned to `0x4000`; `zipalign -c -P 16 4` passes on every APK |
| Manifest | min SDK 24, target SDK 36, `INTERNET` only, one exported activity (the launcher), not debuggable |
| Same binary everywhere | the library and the dex have the same SHA-256 in the audit, the bundle and every APK |
| Same bytes twice | the unsigned bundle is identical; see below |
| `scion ship --platform ios --ad-hoc` | `codesign --verify --strict` passes; the executable is the audited one |

**Reproducible builds.** Two builds of the same source on the same machine gave the same unsigned
bundle. The signed files differ in one entry, `META-INF/*.RSA`, which holds the signature and the time of
signing. `scion ship` reports the SHA-256 of the unsigned bundle in its notes; compare that one.
Only the app crate was compiled again between the two builds. Builds on two machines were not compared.

**Audit.** The release audit (SCION016) reads every library and dex in the `.aab`, then makes the APKs
that phones get and audits those too. A binary in an APK that is not in the audited bundle is an error.

**The iOS signature.** Apple's `codesign` accepts what Scion's own signing code (`crates/scion-codesign`)
writes, both ad-hoc and with a certificate. That certificate was self-signed, and Scion reported the
`.ipa` as `debug-signed` even though it was named like one of Apple's.

**Not checked:** App Store and TestFlight validation, signing with a real Apple certificate and profile,
Play Console upload, and Xcode's archive export.

## Package states

`scion ship` reads the state from the signature of the finished file, not from the options, and reports it
as `signing.state`. `signing.missing` lists what a store will refuse, and `signing.unproven` what a store
needs and this machine cannot tell.

| State | Android | iOS |
| --- | --- | --- |
| `unsigned` | not produced | the output of `--cloud` |
| `ad-hoc-signed` | does not exist | `--ad-hoc`: no certificate, does not install on an iPhone |
| `debug-signed` | `--ad-hoc`, or the debug key of the Android SDK or of Scion, by its name | a certificate that Apple did not issue |
| `development-signed` | does not exist | an Apple Development certificate, or a profile that allows a debugger |
| `release-signed` | any other key | an Apple Distribution certificate |
| `store-ready` | never reported | only after Apple's own validation accepted the file (`--upload`) |

`release-signed` does not mean that a store takes the file. Android cannot be `store-ready`, because only
Play Console knows the upload key and the version codes already used. A key's name is all that tells a
debug key from a release key, so a debug key with another name is reported as `release-signed`.

`--upload` refuses files that a store cannot take: ad-hoc signed ones, and Android packages, which go
through Play Console.

## Secrets

Passwords come from the environment, or from a file. As flags they are refused, because other processes
can read a command line.

| Variable | Value |
| --- | --- |
| `SCION_ANDROID_KEYSTORE_PATH`, `SCION_ANDROID_KEY_ALIAS` | the upload keystore and its key |
| `SCION_ANDROID_KEYSTORE_PASS`, `SCION_ANDROID_KEY_PASS` | their passwords; the second defaults to the first |
| `SCION_IOS_P12_PATH`, `SCION_IOS_P12_PASSWORD` | the Apple certificate with its private key |
| `SCION_IOS_CERT_PATH`, `SCION_IOS_KEY_PATH` | the same as two files, instead of a `.p12` |
| `SCION_IOS_PROVISIONING_PROFILE` | the App Store profile |
| `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_PRIVATE_KEY_PATH` | the App Store Connect API key, for `--upload` |

Add `_FILE` to a password's name to give a file that holds it, such as `SCION_ANDROID_KEYSTORE_PASS_FILE`.

## Owner checklist: Google

- [ ] Install bundletool 1.18.3. `scion doctor` prints the command. Scion refuses a jar with another
      SHA-256, unless `BUNDLETOOL_JAR` names it.
- [ ] Set `JAVA_HOME` to JDK 21, the version these checks used. JDK 26 crashed at every start on the test Mac.
- [ ] Create a Play Console account and the app, with the application id that `scion ship` uses.
- [ ] Create an upload key that is valid after 22 October 2033, back it up, and turn on Play App Signing.
- [ ] Add a launcher icon. Scion does not put one in the package yet, and reports it as missing.
- [ ] Build with `scion ship --platform android --format aab`, with a new version code for every upload.
- [ ] Fill in the store listing, content rating, data safety form and privacy policy.
- [ ] Upload the `.aab` to the internal testing track, and install it from there on a phone.

## Owner checklist: Apple

- [ ] Join the Apple Developer Program, and register the bundle id with the capabilities the app uses.
- [ ] Create an Apple Distribution certificate and an App Store provisioning profile for that bundle id.
- [ ] Set `[app] icon`, and build with `scion ship --stage production --platform ios`. This path uses
      Xcode, which makes the icon file and the `DT*` keys. Without `--stage` the `.ipa` has neither.
- [ ] Create the app in App Store Connect, and an API key that may upload builds.
- [ ] Check that `PrivacyInfo.xcprivacy` and the App Privacy answers match what the app collects.
- [ ] Answer the export compliance question. Scion does not write `ITSAppUsesNonExemptEncryption`.
- [ ] Run with `--upload`. Scion asks Apple to validate the `.ipa` first, and uploads it only if it passes.
- [ ] Install the build from TestFlight on an iPhone.

## Correction, 2026-12-28: what the gates before `fe66e23` proved

Nothing above, and no other report, was changed. This section says how far their claims hold.

**The defects.** `~/.scion-gate/f7-full.sh` ended with status 0 whatever failed. Each of its steps printed
its own `exit <n>`, so a reader could see a failure, but no script could. The preflight of `scion ship`
verified the demo bundled with the CLI instead of the app being shipped. Both are fixed.

**What the script can have hidden.** It was written on 28 December at 09:22. The gates of STABILITY-03 and
04 ran `full-gate.sh`, which keeps every exit code, and AGENTIC-05 and 06 ran single commands. So only
FRAMEWORK-07 depends on it. For its claims, the per-step exits were read again from the logs and the
session records. Times are local (UTC+8).

| Claim | Status | Evidence |
| --- | --- | --- |
| STABILITY-03: 26 of 26 steps on `8c6becc` | confirmed | `p10-final.log`: 26 exits, all 0 |
| STABILITY-03.1: 36 of 37 steps on `e8eafc7` | confirmed | `full-final.log`: 36 exits 0; `scion check` exited 1, as reported |
| STABILITY-04: 44 of 46 steps on `8795ed2` | confirmed | `final-8795ed2.log`: 44 exits 0, 2 failures, as reported |
| STABILITY-04: both failures pass after `9238127` | confirmed by targeted reruns, as reported | the whole gate was not run again |
| AGENTIC-05, 05.3 and 06: test totals of `scion-cli` | consistent with the logs that are left | `a53-full*`, `a55-full`, `a56-final`, `a6-full`: 0 failed, but for one earlier run (`a53-full`) that was repeated |
| FRAMEWORK-07.1, first table: 705 and 562 passed | confirmed | 13:08: every step exited 0 |
| FRAMEWORK-07.1, `259df68`: 1282 passed, workspace clippy | confirmed | `f71-gate4.log`, 13:52: exit 0 under `set -e` |
| FRAMEWORK-07.1, last table: 729 and 562 passed | confirmed | 15:47: every step exited 0 |
| FRAMEWORK-07.2: 739, 565, 48 and 33 passed, 5 device targets | confirmed | 19:25 and 19:30: every step exited 0 |
| FRAMEWORK-07.2: "clippy workspace" is clean at `ed70ff2` | overstated, not verifiable now | that run covered 8 packages; the last run with `--workspace` was at 14:05, before later commits |
| That any FRAMEWORK-07 round was a full gate | no report claims it, and it is false | `full-gate.sh` was last run on `8795ed2`, on 25 December |

No count in a report was found to be false. Several rounds in between did fail (among them those
of 16:15, 17:37, 18:03 and 18:22, and the last one, at 19:58, on generated documents that were out of date),
and the script exited 0 each time. No report cites them. The rounds ran on a working tree with changes in it, so they prove the
tree of that moment, and not exactly the commit named next to them.

**What was missed.** The quick round left out `motion-acceptance`, and nobody ran it by hand. It passed 17 of 17
on `8795ed2` and fails 3 of 17 at `fe66e23`. Which commit broke it is not known. The FRAMEWORK-07.1 tables
do not name this suite, so they are not false, but "gate" there did not include the test made for motion.

**What the wrong preflight means.** `scion ship` did check, audit and sign the right app. Only the layout
and accessibility result under `preflight.verify` was the demo's. For every package shipped before this
fix, that result says nothing about the package. An older `scion` run on an app whose only button is
10 points wide reports `verified app: hello-lippie, passed` and exits 0. The current one refuses it.

**The oldest iOS version is 15.0**, from `store_audit::MIN_IOS_VERSION`, and nothing else states it. The
audit used to accept 13.0, but the runtime calls an iOS 15 method without a check at every start. Device
builds targeted 16.0 under an `Info.plist` that promised 15.0, and so did `scion build --release --platform
ios`. No device with iOS 15 was tried.
