# App Store Connect from Windows

W24, 2026-12-29. Code read at `dd78a10`. **No Apple account, no request to the API, no upload.** Companions:
[REMOTE_MACOS_BUILD_PROVIDER_CONTRACT.md](REMOTE_MACOS_BUILD_PROVIDER_CONTRACT.md) ("the contract" below), [COMPATIBILITY_RULING_BOUNDARY.md](COMPATIBILITY_RULING_BOUNDARY.md).

**An engineer's reading, not legal advice.** Labels as in the contract: **[terms]**, **[Apple]**, `file:line`, **[inferred]**. "The specification" is Apple's OpenAPI file for the App Store Connect API, version 4.6.1. I searched it with a program, all 1,032 paths.

## 1. Result

1. **Apple documents this API for any computer that can send HTTPS.** I found no clause and no page that limits it to a Mac. One general clause needs a lawyer's glance (§2).
2. **Reading is safe to offer from Windows. Writing is not, by default.** Apple can limit a token to named `GET` requests. It cannot limit one to "upload this file".
3. **The key stays on the Mac.** The brief asks for a Windows client and for credentials that never touch the PC. Both work if the Mac makes the token (§5).
4. **Uploading does not need a Mac, but making the thing to upload does.** Apple ships an uploader for Windows. It wants a file that only Xcode exports, and Scion does not ask Xcode for it.
5. **There is no way to validate from Windows.** `altool --validate-app` runs on a Mac only, and the specification has no equivalent.
6. **Apple's requirements are on two pages that differ today.** A check that reads one of them misses the April 2027 rule (§7).
7. **No artifact made on Windows is promised to be accepted.** Only Apple's answer about that very file counts, and Scion has none on record from any host.

## 2. Is it permitted?

| For | Text or fact |
|---|---|
| **[Apple]** | The API "enables the automation of actions you take in App Store Connect", and its Xcode Cloud part is meant for "custom back-end systems" |
| **[Apple]** | Transporter, the uploader, supports "Microsoft Windows 11 or later (64-bit system)" and Red Hat Enterprise Linux, and accepts the same keys and tokens |
| **[Apple]** | "You can upload your app binary with the App Store Connect API." No host is named |
| **[terms]** Program agreement §2.1 | account services may be used through "App Store Connect", with "authentication credentials (e.g., keys, tokens, password)" |

| To check with a lawyer | Text |
|---|---|
| Program agreement §2.8 | services reached by keys are to be used "only through the mechanisms provided by Apple for such access and only for use on Apple-branded products" |
| Program agreement §2.1 | access "only through the Program web portal … or through Apple-branded products that are designed to work in conjunction with the Program (e.g., Xcode, App Store Connect …)" |
| Xcode agreement §2.7 | not to use "the Apple Software or Apple Services on any non-Apple-branded computer". There "Apple Services" are those provided "under this Agreement", which is not the Program agreement |

I read "for use on Apple-branded products" as describing the app that uses a service, not the computer that calls it. The other reading would forbid Apple's own Transporter for Windows, and every push server on Linux. **[inferred]**

**Three rules that hold on every host** **[terms]**: each team member uses their own account or credentials (§2.1); a third party may not submit an app or use TestFlight for a member (§2.9); nobody may ask members for their credentials (§2.1). So Scion must never offer
a hosted relay for App Store Connect. **[Apple]** adds: "Don't share your keys, store keys in a code repository, or include keys in client-side code."

## 3. What `scion ship` does today

| Step | Where | Works on Windows |
|---|---|---|
| Reads `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_PRIVATE_KEY_PATH` | `cli/ship.rs:1630` | yes |
| Builds a token header and claims, **unsigned**, for a dry run | `:1654` | yes, and useless: it cannot be sent |
| Validates: `xcrun altool --validate-app` | `:2477` | no |
| Uploads: `xcrun altool --upload-app` | `:2481` | no |
| Reads processing, TestFlight or review status | nothing does | — |
| Sends metadata | nothing does | — |
| Lets Xcode change the account, only with `--allow-provisioning-updates` | `cli/release.rs:1033` | no |

- `altool` is still documented by Apple for App Store uploads, beside Xcode, Transporter and the API. A12 has the details, and the flags whose names have moved.
- **The state `store-ready` is set after validation and before upload** (`cli/ship.rs:2478`). Processing has not begun at that point, and Apple can still refuse the build.
- The output of `altool` is dropped on success (`cli/release.rs:237-243`), and with it the delivery ID that `altool --build-status` needs.

## 4. Four ways to upload

| Way | Host | Needs | Verdict |
|---|---|---|---|
| `altool` | Mac | key on the Mac | *exists*. **Default, run by the provider** |
| Transporter | Windows, Linux, Mac | the `.ipa`; on Windows and Linux also `-assetDescription`, an `AppStoreInfo.plist` "exported from Xcode"; a key, or a token given with `-jwt` | possible from a PC. **Off by default** |
| API: build uploads | any | the same files, a token | the same |
| Xcode Cloud | Apple | a workflow | the contract, §9 |

**The missing file.** Xcode writes `AppStoreInfo.plist` when the export options contain `generateAppStoreInformation`. Its help text: "should Xcode generate App Store Information for uploading with iTMSTransporter? Defaults to NO." Scion's export options do not set it (`cli/release.rs:1052-1074`).
One line of XML makes the Windows route testable. Path A, which does not use Xcode's export, cannot produce the file. **Do not write it by hand.**

The specification has three kinds of file, `ASSET`, `ASSET_DESCRIPTION` and `ASSET_SPI`. A create request requires a name, a size, a type and a kind. It does not say which kinds an upload must contain. **Not assessed:** that takes a real upload.

**Why uploading from the PC is off by default.** An upload uses `POST`. **[Apple]** a token's `scope` accepts only `GET`. So the PC would hold a token with every power of the key's role, for up to 20 minutes, and the Mac could no longer check that the uploaded file is the one the owner approved.
On the Mac, that check is one comparison of digests. If the owner wants it anyway: a key with the Developer role, two minutes, one token for one approved upload, and a receipt that says the binding was not enforced.

## 5. A token without the key

```
PC:  scion provider status --build 52
Mac: checks the request against a fixed list, signs a token for exactly those GET requests, two minutes
PC:  sends the GET requests itself, or lets the Mac do it and return the answer
```

| Rule | Basis |
|---|---|
| ES256, `aud: appstoreconnect-v1`, at most 20 minutes | **[Apple]** |
| **Always a `scope`**, listing full paths such as `GET /v1/builds/<id>` | **[Apple]** requests outside it are rejected. `limit`, `cursor` and `sort` are ignored in the comparison |
| Two minutes for one question | **[Apple]** gives this as the example for "a one-off request" |
| Never in a log, a receipt, an argument or a file | the standard-input method in `cli/ota.rs:346-356` already does this for uploads |
| One key per purpose: reading; uploading. Prefer individual keys of a user who sees one app | **[Apple]** a team key reaches every app. An individual key has the apps and role of its user, and cannot reach certificates and profiles |
| Lowest role that works | uploading and viewing builds: Developer. Submitting, external testers: App Manager **[Apple]** |
| Slow down on `X-Rate-Limit`; 429 is **inconclusive**, not failed | **[Apple]** about 3,500 requests an hour in its example, for each key |

**Simplest version first: the Mac asks and returns the answer.** Then no token leaves it. Sending tokens to the PC only helps when the Mac sleeps, and then it cannot make tokens either.

**A developer with no Mac at all** can still use this: Apple's web page works in any browser, and a personal machine or CI environment with a guarded secret can hold a read key. The owner's rule says "never on the PC", so Scion's own client does not offer to store a key there.

## 6. What could be done from Windows

"Read" rows need no permission. "Gated" rows need the signed permission of the contract, §7.

| Question or action | Endpoint | Kind |
|---|---|---|
| Is the upload done? | `GET /v1/apps/{id}/buildUploads`, `/v1/buildUploads/{id}`: `AWAITING_UPLOAD`, `PROCESSING`, `FAILED`, `COMPLETE`, with coded errors and warnings | read |
| Is the build processed? | `GET /v1/builds/{id}`: `PROCESSING`, `FAILED`, `INVALID`, `VALID`; also `minOsVersion`, `expired`, `usesNonExemptEncryption` | read |
| Can testers have it? | `GET /v1/builds/{id}/buildBetaDetail`: internal and external state, `MISSING_EXPORT_COMPLIANCE` among them | read |
| Beta review | `GET /v1/builds/{id}/betaAppReviewSubmission` | read |
| App Review | `GET /v1/apps/{id}/reviewSubmissions`; `appVersionState` of a version, such as `INVALID_BINARY`, `METADATA_REJECTED`, `PENDING_DEVELOPER_RELEASE` | read |
| Next free build number | `GET /v1/builds` for the app and version | read |
| Do the bundle ID and its capabilities match `scion.toml`? | `GET /v1/bundleIds`, `/bundleIdCapabilities` | read |
| When do certificates and profiles expire? | `GET /v1/certificates`, `/v1/profiles` | read. A profile's content is in the answer: ask only for the fields needed, because of question 4 |
| Which Xcode versions does Xcode Cloud have? | `GET /v1/ciXcodeVersions` | read |
| Crash signatures | `GET /v1/builds/{id}/diagnosticSignatures` | read |
| Upload | `POST /v1/buildUploads`, `POST` and `PATCH /v1/buildUploadFiles` | **gated**, on the Mac by default |
| Testers, groups, beta review | `POST /v1/betaAppReviewSubmissions` and others | **gated** |
| Text, screenshots | several | **gated**. Changes what the public will see |
| Submit for review | `POST /v1/reviewSubmissions`, then `PATCH` | **not offered** |
| Release, phased release | `POST /v1/appStoreVersionReleaseRequests` and others | **not offered** |
| Register App IDs and devices, make certificates and profiles | `POST` on each | **gated**, on the Mac |
| Revoke, delete | `DELETE` on each | **not offered** |
| Create the app itself | **not in the API**: `/v1/apps` has only `GET` | a person, in a browser. Any host |

**Webhooks** report upload, TestFlight and review changes, and need a public HTTPS address. A PC has none. Ask instead, first after a minute, then more slowly.

**Metadata can be compared, not validated.** The specification has no path for a dry run. From a PC, Scion can check without an account that lengths, locales, image sizes, the privacy policy address and the version format look right, and with a read token that the listed
languages, age rating and export answer exist. A clean result says *no problem found by Scion*. It does not say *valid*.

### What the answers mean

The six states describe **Scion's operation**. Apple's own word is always shown beside them, unchanged.

| Apple says | For the claim "the upload succeeded" |
|---|---|
| upload `COMPLETE` and build `VALID` | passed |
| upload `FAILED`; build `FAILED` or `INVALID` | failed, with Apple's codes |
| `AWAITING_UPLOAD`, `PROCESSING` | inconclusive. Ask again later. **Never turned into failed by a time limit** |
| 401, 403 | blocked: `account-key-refused` |
| 404 for a build just sent | inconclusive |
| 429, 5xx, no network | inconclusive |
| a word that is not in the table | inconclusive |
| not asked | not executed |

`WAITING_FOR_REVIEW`, `IN_REVIEW`, `REJECTED` and the like answer another question. "Apple approved it" is passed only for `PENDING_DEVELOPER_RELEASE`, `PENDING_APPLE_RELEASE`, `PROCESSING_FOR_DISTRIBUTION` or `READY_FOR_DISTRIBUTION`.

## 7. Requirements, checked when the build is made

### What Apple asks today

| Rule | In force | [Upcoming requirements](https://developer.apple.com/news/upcoming-requirements/) | [Submitting](https://developer.apple.com/app-store/submitting/) |
|---|---|---|---|
| Xcode 26 or later, SDK for iOS 26 | since 28 April 2026 | yes | **no** |
| Target iOS 13 or later | since 9 September 2026 | yes | **no** |
| iOS 27 SDK or later, target iOS 15 or later | from April 2027 | **no** | **yes** |

Read on 29 December 2026. This Mac has Xcode 26.3 with the iOS 26.2 SDK, and Scion's floor is iOS 15.0 (`cli/store_audit.rs:23`). Today's rules are met. **In April 2027 the SDK rule will not be.**

**Nothing in Scion looks.** `audit_macho` reads the platform and oldest iOS from `LC_BUILD_VERSION`, not the SDK version beside them (`cli/store_audit.rs:374`, `:407`). A12 reported this as D1. It is still so.

### The check

**Step 1. Read the artifact.** For every executable, extensions included: the SDK version and oldest iOS from the binary; `DTXcode`, `DTXcodeBuild`, `DTSDKName` and `DTPlatformVersion` from its `Info.plist`. They must agree with each other. Runs on any host.
The binary's own number can be wrong: `rustc` without clang writes the deployment target there (W21, D6).

**Step 2. Compare with a table in Scion.** Each rule has its start date, both addresses, the date it was read, and the SHA-256 of the sentence it came from:

```toml
[[apple_requirement]]
id = "ios-sdk-26"
in_force = "2026-04-28"
min_sdk = "26.0"
min_xcode = "26.0"
source = "https://developer.apple.com/news/upcoming-requirements/"
read = "2026-12-29"
text = "Apps uploaded to App Store Connect must be built with Xcode 26 or later using an SDK for iOS 26, iPadOS 26, tvOS 26, visionOS 26, or watchOS 26."
```

**Step 3. Ask whether the table is still true.** Fetch both pages, take out the text, and look for each sentence, and for any other sentence that names an SDK, Xcode or a target version *together with* a date. **Do not hash the page**: its menus change. **Do not turn new text into a rule**: a person reads it and changes the table in a reviewed commit.

**Step 4. Let Apple answer.** On the Mac, `altool --validate-app`. After an authorized upload, the build's state.

| Result | When |
|---|---|
| passed | steps 1 to 3 ran, the artifact meets every rule in force **on the day of upload**, and both pages still say what the table says |
| failed | a rule in force is not met |
| inconclusive | the pages have new or missing sentences; the numbers in the artifact disagree; a number is absent |
| blocked | the pages cannot be reached. A store build stops |
| unsupported | the platform is not iOS or iPadOS |
| not executed | a development build that did not ask |

- A rule that starts within 90 days is shown on every build. Where Apple gives only a month, use its first day.
- Development builds run steps 1 and 2 and report. Builds signed for distribution need the full result, which follows the owner's rule on strict checks.
- The receipt keeps the table's version, the date and the state (contract §11). **A receipt from March says nothing about April**: the check runs again just before upload, even if the build is old.
- `ciXcodeVersions` says what Apple's builders offer, not what the store requires. Do not use it as the rule.

## 8. What each step proves

| Claim | Who can say it | From Windows |
|---|---|---|
| It has the right numbers in it | Scion | yes |
| Apple's published rules are met today | Scion, with step 3 | yes |
| Apple's validation accepts this file | Apple, through `altool` | the Mac asks |
| Apple received it | Apple: upload `COMPLETE` | read |
| Apple processed it | Apple: build `VALID` | read |
| It runs | a phone | W22 |
| Apple approved it | App Review | read |

Each line needs all the lines above it, except that a phone can come at any time. No line may be reported from an earlier one.

> **Windows-generated artifacts are never promised to be accepted.** This covers a static library compiled on a PC, an app linked from it on a Mac, and anything a future route produces. It is "accepted by Apple" only when Apple said so about a file with that SHA-256.
> Until then the receipt lists it under `not_proven`. Scion's documents and output must not say "App Store compatible", "store-ready" or "ready to submit" about it.

That applies to Macs too. No upload by Scion is on record.

## 9. What stays on a Mac

| Only there | Why |
|---|---|
| Linking, Swift, asset catalogs, extensions | Apple's SDK and tools |
| `altool`, and so Apple's validation before upload | part of Xcode |
| Making `AppStoreInfo.plist` and the archive | part of Xcode's export |
| Signing | a ruling, not a technical limit: question 4 |
| Creating the first Xcode Cloud workflow | **[Apple]** |

Everything else in App Store Connect works in a browser on any host, and so does a person's decision.

## 10. Order of work

| # | Change | Test |
|---|---|---|
| 1 | SDK version in `audit_macho`; the table; step 3 with saved copies of both pages | any host |
| 2 | `generateAppStoreInformation` in the export options; return the file | host for the text; the file itself needs a Mac |
| 3 | Keep `altool`'s output and delivery ID; states `uploaded` and `processed` after `store-ready`, and `store-ready` renamed | any host, with a stand-in |
| 4 | Read-only client on the provider, with recorded answers | any host. Live run **blocked**: no account |
| 5 | Tokens for the PC, if 4 is not enough | any host for the format. Live run blocked |
| 6 | Upload from the PC | only after a decision by the owner |

`p256` and `ring` are already in the tree, so signing a token adds no dependency (A12).

## Not assessed

- Every answer from Apple. No request was sent.
- Which roles each read endpoint accepts. Only uploading, viewing builds, submitting and external testing were read.
- Whether an upload without an asset description passes, and whether Transporter's `-jwt` accepts a two-minute token for a large file.
- Transporter's own licence, which must be accepted when installing it.

## Sources

- **[Apple]** App Store Connect API: [specification](https://developer.apple.com/sample-code/app-store-connect/app-store-connect-openapi-specification.zip) 4.6.1, [keys](https://developer.apple.com/documentation/appstoreconnectapi/creating-api-keys-for-app-store-connect-api), [tokens](https://developer.apple.com/documentation/appstoreconnectapi/generating-tokens-for-api-requests), [build uploads](https://developer.apple.com/documentation/appstoreconnectapi/build-uploads), [builds](https://developer.apple.com/documentation/appstoreconnectapi/builds), [webhooks](https://developer.apple.com/documentation/appstoreconnectapi/webhook-notifications), [rate limits](https://developer.apple.com/documentation/appstoreconnectapi/identifying-rate-limits), [Xcode Cloud](https://developer.apple.com/documentation/appstoreconnectapi/xcode-cloud-workflows-and-builds).
- **[Apple]** [Upload builds](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds/), [view builds](https://developer.apple.com/help/app-store-connect/manage-builds/view-builds-and-metadata), [submit an app](https://developer.apple.com/help/app-store-connect/manage-submissions-to-app-review/submit-an-app), [external testers](https://developer.apple.com/help/app-store-connect/test-a-beta-version/invite-external-testers); [Transporter User Guide](https://help.apple.com/itc/transporteruserguide/en.lproj/static.html) 4.2; `altool(1)` and `xcodebuild -help` of Xcode 26.3 (17C529).
- **[terms]** The agreements listed in the ruling boundary.
- A12's [distribution audit](../../apple-distribution/distribution-audit.md) for `altool` and what it does not check.
