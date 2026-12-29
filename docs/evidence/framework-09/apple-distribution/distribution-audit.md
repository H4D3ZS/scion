# Apple distribution: from archive to App Store, at HEAD

A12, 2026-12-29. Read at `431a793`. Nothing was built, uploaded or validated. The words in the **Class**
column, the paths A, B and C, and the source labels are defined in
[signing-audit.md](signing-audit.md). Every row is **code-read**.

## Audit

| Step | Class | What happens at HEAD | Evidence |
|---|---|---|---|
| Archive | delegated | Path B: `xcodebuild archive`. Path A makes no archive | `release.rs:675`, `:961` |
| IPA | verified (A), delegated (B) | A: `zip` of `Payload/`. B: `-exportArchive`, method `app-store-connect` | `ship.rs:1877`, `release.rs:985`, `:1026` |
| `--export-archive` | unsupported | Refused, and names `--stage` instead | `ship.rs:1963` |
| Artefact validation, local | partial | Checks the plist, executable, privacy manifest, forbidden code, signature state. The published file must have the audited SHA-256. **The SDK version is not checked** (D1) | `release.rs:1069`, `:1110`; `ship.rs:2245`, `:2288` |
| Artefact validation, Apple's | delegated | `altool --validate-app`, only with `--upload`. Success is the only way to `store-ready` | `ship.rs:2421-2450` |
| dSYM, first build | verified | Made from the same link as the shipped binary | `symbols.rs:60`, `:113` |
| dSYM, kept per release | defective | Overwritten or deleted (D2) | `symbols.rs:125`; `release.rs:916-920` |
| Symbols to Apple | partial | Path B asks for them (`uploadSymbols`). A never sends any; a repacked B package loses them (D2) | `release.rs:1034`, `:713` |
| Symbolication of a report | missing | No command. `dist/symbols/manifest.json` records the dSYM's UUID | `symbols.rs` |
| Upload | delegated | `altool --upload-app` with an API key. iOS only | `ship.rs:1644`, `:2449` |
| TestFlight | partial | An upload lands there. Nothing manages groups, testers, notes or beta review | |
| Processing status | missing | Reported as "uploaded" as soon as `altool` exits 0. Its output, with the delivery ID, is thrown away | `release.rs:241`, `ship.rs:2450` |
| Metadata | missing | No name, description, keywords, screenshots or age rating | |
| In-app purchases | missing | Catalogue plugins only call the runtime side. Products belong to A10 | |
| Review status | missing | | |
| Submission, release, phased release | missing | **Keep it so**; see the table of authorizations | |
| Privacy manifest, API reasons | partial | Generated from declarations, checked against Apple's categories, checked again in the package. Binaries are not scanned for the APIs | `ship.rs:177`; `store_audit.rs:26`, `:104` |
| Privacy manifest, collected data | defective | Always empty (D3) | `ship.rs:205` |
| Privacy manifest, tracking | defective | Always `false` (D3) | `ship.rs:201` |
| Purpose strings | partial | Empty ones are refused. The SDK defaults, such as "Record audio.", pass and ship | `store_audit.rs:204`, `sdk_modules.rs:119` |
| Export compliance | missing | `ITSAppUsesNonExemptEncryption` is never written or mentioned by the CLI. One line in a checklist | `docs/SIGNING_READINESS.md:95` |
| Version and build number | partial | Format is checked. A reused build number is found only by Apple | `store_audit.rs:170` |
| `--cloud` | defective | Cannot make a package a store takes (D4) | `ship.rs:1663`, `:2457` |

### Is a store-bound build gated?

`16cb7bc` does what its message says. A `DEGRADED` check or a verify that never ran now blocks when the build
is store-bound (`ship.rs:1072-1150`), and one test covers it
(`tests/store_audit_tests.rs:451`). "Store-bound" means `--upload` or `--stage production` (`ship.rs:827`).

That leaves one way around. `scion ship --platform ios --p12 dist.p12 --provisioning-profile store.mobileprovision`
makes a `release-signed` package under the **advisory** policy. It can then be uploaded with Apple's
Transporter. The owner's ruling is written for stages, so this is a question for the owner, not a defect:
should a build that ends `release-signed` be held to the same policy?

## Defects

### D1. The SDK version is never checked

**[Apple]** Since 28 April 2026, uploads must be built with Xcode 26 or later and an SDK for iOS 26.
`audit_macho` reads `LC_BUILD_VERSION`, but only its platform and minimum OS (`store_audit.rs:374`,
`:407-412`). The SDK version is the next word in the same load command. An app linked against an older SDK
passes every local check. This can happen: `docs/IOS_DEPLOY.md` shows `scion sdk import-ios` with
`iPhoneOS18.2.sdk`.

This Mac has Xcode 26.3 and the iOS 26.2 SDK, so it meets the rule today. The next rise usually comes in
spring **[inferred]**.

**Fix.** Read the word, compare it with a constant that has a date and a link, as
`MIN_ANDROID_TARGET_SDK` already does (`store_audit.rs:18`). Host-testable: `store_audit_tests.rs` already
builds Mach-O headers.

### D2. Crash symbols exist, and are then lost

**What the release profile does.** The brief asks what `strip = "symbols"` and `panic = "abort"` do to crash
reports.

- **`strip` alone does not cost symbolication.** Both paths keep debug information for the dSYM and strip
  the shipped binary. Path A overrides the profile with `debug = line-tables-only` and
  `split-debuginfo = packed` (`symbols.rs:60`). Path B builds the library unstripped and lets Xcode write
  the dSYM and strip the app (`xcode.rs:152`, `:488`, `:493`). `docs/BUILD_TOOLCHAIN.md:372` still says a
  release "cannot symbolicate a crash"; that is out of date.
- Reports then have function, file and line, but no local variables, since only line tables are kept.
- **`panic = "abort"` ends the app at every Rust panic, and switches off Scion's own crash reporter.** See
  D6.

**Where the symbols go missing.**

| Case | What is lost |
|---|---|
| Path A, any second build | `dist/symbols/ios/<package>.dSYM` is deleted first (`symbols.rs:125`). No version or build number is in the path, so the dSYM of a release dies with the next build. `/dist` is also in `.gitignore` in this repo |
| Path A, upload | The package holds `Payload/` only, so Apple gets no symbols |
| Path B, `post-dev` | The `.xcarchive` is kept for `production` only; for `post-dev` it is deleted (`release.rs:916-920`). TestFlight is where crashes are meant to be found |
| Path B, reused shell | The package is unzipped, signed and zipped again from `Payload` alone (`release.rs:713`, `ship.rs:1897`). A `Symbols/` directory that Xcode exported beside it is dropped **[inferred that Xcode puts it there]** |

**[Apple]** "You must retain the Xcode archive for each build of your app you distribute." Without uploaded
symbols, reports arrive "without the symbol names", and Xcode adds them only if the right dSYM is on the Mac.

Nothing compares the UUID of the dSYM with that of the shipped binary. The manifest records the first only.

**Fix.** Store symbols as `dist/symbols/ios/<version>-<build>/`, keep the archive for both store stages, zip
every top-level directory, and compare UUIDs with `dwarfdump --uuid`, failing on a difference.

### D3. The privacy manifest cannot tell the truth for some apps

`NSPrivacyTracking` is the literal `false`, and `NSPrivacyTrackingDomains` and
`NSPrivacyCollectedDataTypes` are literal empty lists (`ship.rs:201-206`). No setting changes them.

- Nine catalogue entries carry `NSUserTrackingUsageDescription`. For those apps the manifest contradicts the
  prompt. The audit sees this and only warns (`store_audit.rs:159`), and there is nothing the developer can
  do about the warning.
- Any app with accounts, analytics or location collects data, and its manifest says it does not.
  **[Apple]** "You need to provide this information for your app or third-party SDK on all platforms."
- `DiskSpace` with reason `E174.1` is declared for **every** app (`store_audit.rs:50`). **[Apple]** that
  reason requires that the app "must behave differently based on disk space in a way that is observable to
  users". A search of the core, UI, iOS and platform crates found no disk-space call. A false declaration
  is a smaller risk than a missing one, but it is still false. Whether the linked standard library pulls the
  API in has to be read from a built binary.

**Fix.** A `[privacy]` table in `scion.toml` (`tracking`, `tracking_domains`, `collected`), merged with
what plugins declare. An app with a tracking prompt and no `[privacy]` answer fails a store build. Never fill
in a default for data collection: ask.

### D4. `--cloud` cannot produce a store package

1. It refuses certificate files (`ship.rs:1686-1722`), and the command run in the VM passes no signing
   option except `--ad-hoc` (`:1663-1683`).
2. Inside the VM, `resolve_ios_signing` finds nothing and returns an error, so the run fails unless
   `--ad-hoc` was given. `docs/SIGNING_READINESS.md:45` says the result is `unsigned`; no path at HEAD makes
   an unsigned package.
3. `tart exec` starts right after `tart run`. The comment says "Wait briefly for Tart guest agent
   readiness", and no code waits (`:2498-2507`).
4. The VM image has to have `scion` and the Rust iOS target. Nothing installs or checks them.

Classify it as **ad-hoc only** until a design for secrets in the VM exists. `tart` is not installed here, so
all of this is code-read.

### D5. An upload fails late, or succeeds without a trace

- Credentials are first read after the build, the audit and the signing (`release.rs:718`,
  `ship.rs:2417`). A missing `ASC_KEY_ID` costs a whole release build.
- The dry run says "App Store Connect upload **ready**" when three variables are set (`ship.rs:2064-2077`).
  It does not look at the key file, the certificate, or Apple. With `--stage` it does not look at all.
- On success the output of `altool` is discarded (`release.rs:241`), and with it any warning and the
  delivery ID that `--build-status` needs.
- After `--validate-app`, the state is `store-ready` and `missing` is emptied, before the upload and before
  Apple has processed anything. The word promises more than it knows. `uploaded` and `processed` should be
  states of their own.

### D6. The crash firewall does nothing in a release build

`crates/scion-core/src/crash.rs` promises that a panic in a native entry point becomes a `CrashReport` and
the app goes on. It does this with `catch_unwind` (`crash.rs`, `guard`). Under `panic = "abort"` there is
no unwinding to catch: the process ends first. The root `Cargo.toml` knows this for OTA ("`OtaManager`'s
`catch_unwind` cannot run under `abort`"), and `STABILITY_04_REPORT.md:202` saw release builds abort on
Android. The module's own documentation does not say it.

The panic **hook** does still run, but it only stores the location and prints to standard error. The sink
that would log or send the report is called after the catch (`report_panic`), so never in a release. On iOS
no sink is installed in any build: `scion-ios` calls `guard_mut` and `install_panic_hook`, and never
`set_crash_sink`.

So a user's crash gives Apple's report, `SIGABRT` with a backtrace that a kept dSYM can name, and the panic's
message is not in it **[inferred]**. The tests pass because tests unwind.

**Fix.** Call the sink from the hook when the build aborts (`cfg!(panic = "abort")`), and give iOS a sink that
writes to the unified log. The owner of `scion-core` and `scion-ios` decides. Changing the profile to
`unwind` is the alternative, and costs size.

## `altool`, and what a move costs

**`notarytool` is not the successor.** The brief and some guides pair the two. `notarytool` manages
"submissions to the Apple notary service", which is for macOS software outside the Mac App Store. What Apple
ended on 1 November 2023 was *notarization* through `altool`. An `.ipa` is never notarized. Nothing in Scion
should move to `notarytool`.

**`altool` is not deprecated for App Store uploads.** Apple's current help names it, with `--upload-app`,
beside Xcode, Transporter and the API. The details are less settled:

| | Scion passes | Manual of the current tool, `altool(1)` | Manual of the old tool, `altool(7)` |
|---|---|---|---|
| Upload | `--upload-app --file` | `--upload-package <file>`; "can also be specified as `--upload-app -f`" | "DEPRECATED use `--upload-package`" |
| Platform | `--type ios` | `--platform` or `-t` | `--type` |
| Key | `--apiKey`, `--apiIssuer` | `--api-key`, `--api-issuer` | `--apiKey`, `--apiIssuer` |
| Key file | `--p8-file-path` | listed for `--generate-jwt` | not listed |
| App | not passed | `--apple-id`, bundle ID and versions in the synopsis | not required for `--upload-app` |

Every flag that Scion passes is still present as text in the installed `altool` binary, so they are probably
accepted **[inferred]**. Whether validation works without `--apple-id` is **inconclusive**: the manual lists
it as required, and I was not to run the tool. The only test uses a stand-in `xcrun` that accepts anything.

**Two steps, of different sizes:**

| | Step 1: current `altool` flags | Step 2: App Store Connect API |
|---|---|---|
| What | `--upload-package`, `--platform`, `--api-key`, `--output-format json`; keep the delivery ID; `--build-status` | a small client: status first, upload later |
| Gains | processing status, warnings, no deprecated spelling | upload without a Mac; precise errors and states |
| New code | arguments and one JSON reader | ES256 token, HTTP calls, file reservation, chunked `PUT`, commit |
| New dependencies | none | none needed: `p256` and `ring` are in `scion-codesign`, and `ota.rs:352` already sends a secret header to `curl` through standard input |
| Needs | the app's numeric Apple ID, from `--list-apps --filter-bundle-id` or `[ios] apple_id` | the same |
| Loses | nothing | `--validate-app` has no equivalent I found. Errors come after the upload, so `store-ready` would change meaning |

`build_asc_jwt_unsigned_payload` (`ship.rs:1622`) is not a head start. It builds an unsigned token whose only
use is to print its length in the dry run.

**Recommendation.** Do step 1 now. Do step 2 for **reading** only: bundle ID capabilities, builds and their
`processingState`, review state. Upload through the API only when a host without a Mac needs it, and keep
`--validate-app` on a Mac.

**[Apple]** The upload is `POST /v1/buildUploads`, `POST /v1/buildUploadFiles`, the returned `PUT`
operations, then `PATCH /v1/buildUploadFiles/{id}`. States are `AWAITING_UPLOAD`, `PROCESSING`, `FAILED` and
`COMPLETE`. A build's `processingState` is `PROCESSING`, `FAILED`, `INVALID` or `VALID`. A token lives at
most 20 minutes for most requests, and a `scope` can limit it to named `GET` requests. The read-only client
should always set one.

## What must have human authorization

| Operation | Can the CLI do it today? | Is it gated? | Should be |
|---|---|---|---|
| Create or change an App ID, certificate or profile | **Yes**, through `-allowProvisioningUpdates` | **No.** Any staged build with a team | a flag, off by default: S1 in the signing audit |
| Register a device | No | | the same flag, naming the device |
| Change capabilities | Only through Xcode, as above | **No** | the same flag |
| Revoke a certificate, delete a profile or App ID | No | | never in the CLI. Print the page to visit |
| Upload a build | Yes, with `--upload` | By the flag, the preflight and Apple's validation. No question is asked, which suits CI | keep; print app, version, build and team first |
| Give a build to external testers | No | | explicit flag, if it is ever added |
| Submit for App Review | No | | never without a person. If added: a separate command, never a flag of `ship`, never in CI |
| Release an approved version | No | | not in the CLI. **[Apple]** "You can't cancel this request" |
| Answer export compliance, age rating, data collection | No | | a person answers; the CLI only refuses to go on without an answer |

**Agents.** `scion mcp` has no ship or upload tool. It has `scion_ios_deploy`, which installs a development
build and is withheld in read-only mode (`mcp.rs:1079`). An agent with a shell can still run
`scion ship --upload`, or trigger S1. Neither command knows who is calling. That is why the account flag has
to be off by default.

## Design: export compliance

`[ios] uses_non_exempt_encryption = true | false`, written as `ITSAppUsesNonExemptEncryption`. If it is not
set, the CLI writes nothing and a store build reports "not answered". It must not guess `false`. **[Apple]**
Encryption that is built into the system is "typically" exempt, and the value covers every linked library.
Scion can help by listing the cryptography crates in the app's own dependency tree.

## Proposed changes

| # | Change | Built on | Test |
|---|---|---|---|
| P1 | SDK version in `audit_macho`, with a dated constant | existing parser | host |
| P2 | symbols per version and build; keep archives for `post-dev`; keep all package directories; compare UUIDs | `dwarfdump` | host |
| P3 | `[privacy]` in `scion.toml`; drop `DiskSpace` if no binary uses it | existing generator | host; the second part needs a built binary |
| P4 | call `--cloud` ad-hoc only, wait for the guest agent, correct the two documents | `tart` | host for the text; run is **blocked** |
| P5 | check key, key file and identity before the compile; keep the delivery ID; states `uploaded` and `processed` | `altool` | host with a stand-in; live run **blocked** |
| P6 | current `altool` flags | `altool` | host for arguments; live run **blocked** |
| P7 | read-only API client | App Store Connect API | recorded responses; live run **blocked** |
| P8 | export compliance answer | plist generator | host |
| P9 | crash sink from the hook under `abort`; a sink on iOS | `os_log` | host for the hook, in a child process that aborts; iOS part **blocked** on a device |

P1 to P5 answer D1 to D5, and P9 answers D6. `ship.rs` is the coordinator's file, so P3 to P6 go there. P9
belongs to A2 and the owner of `scion-core`. The rest is A15's.

## Documents that are out of date

I may only write in this directory, so these are for their owners.

| Where | Says | At HEAD |
|---|---|---|
| `AGENTS.md:236` | two clauses about verify and `cargo audit` | see the signing audit |
| `docs/SIGNING_READINESS.md:92` | without `--stage` the `.ipa` has no icon file | since `bae9ab7` path A compiles `Assets.car` when Xcode is installed (`app_icon.rs:240`). The `DT*` part is still right, apart from `DTPlatformName` |
| `docs/SIGNING_READINESS.md:45` | `--cloud` gives an `unsigned` package | it fails, or is ad-hoc |
| `docs/BUILD_TOOLCHAIN.md:372` | a release cannot be symbolicated | it can, with its dSYM |
| `signing.rs:219` | the icon is something "which Xcode makes" | path A makes it too |

## Not assessed

- Any answer from Apple: validation, upload, processing, TestFlight, review. **Blocked**: no account.
- Whether a real crash report symbolicates with a dSYM that Scion kept. **Blocked**: no device.
- Whether the UUIDs of a real dSYM and binary match. **Not executed**: no build in this pass.
- What a real `xcodebuild -exportArchive` puts beside `Payload/`. **Not executed**.

## Sources

- `altool(1)`, `altool(7)`, `notarytool(1)`, `xcodebuild(1)`, Xcode 26.3 (17C529), from the installed manuals.
- [Upcoming requirements](https://developer.apple.com/news/upcoming-requirements/)
- [Upload builds](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds/)
- [Building your app to include debugging information](https://developer.apple.com/documentation/xcode/building-your-app-to-include-debugging-information)
- [Privacy manifest files](https://developer.apple.com/documentation/bundleresources/privacy-manifest-files) and [API reasons](https://developer.apple.com/documentation/bundleresources/app-privacy-configuration/nsprivacyaccessedapitypes/nsprivacyaccessedapitypereasons)
- [Complying with encryption export regulations](https://developer.apple.com/documentation/security/complying-with-encryption-export-regulations)
- App Store Connect API: [build uploads](https://developer.apple.com/documentation/appstoreconnectapi/build-uploads), [builds](https://developer.apple.com/documentation/appstoreconnectapi/builds), [review submissions](https://developer.apple.com/documentation/appstoreconnectapi/review-submissions), [release requests](https://developer.apple.com/documentation/appstoreconnectapi/post-v1-appstoreversionreleaserequests), [tokens](https://developer.apple.com/documentation/appstoreconnectapi/generating-tokens-for-api-requests)
