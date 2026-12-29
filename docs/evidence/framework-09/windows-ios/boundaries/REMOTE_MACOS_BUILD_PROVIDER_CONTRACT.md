# Remote macOS build provider

**Version 0.1, proposed.** W24, 2026-12-29. Code read at `dd78a10`. Nothing was built, signed, uploaded or connected to, and no Apple account was used.
It specifies the `remote-macos` builder that [W21's contract](../phonycode/PHONYCODE_TOOLCHAIN_CONTRACT.md) §5 left open, and changes nothing else in it.
Companions: [APP_STORE_CONNECT_FROM_WINDOWS.md](APP_STORE_CONNECT_FROM_WINDOWS.md), [COMPATIBILITY_RULING_BOUNDARY.md](COMPATIBILITY_RULING_BOUNDARY.md).

**This is an engineer's reading of Apple's terms, not legal advice.**

**Labels.** **[terms]** is text of an Apple agreement. **[Apple]** is Apple's documentation, manual or API specification. `file:line` is Scion, with `cli/` for `crates/scion-cli/src/`.
**[inferred]** is reasoning that nothing here confirmed. Everything not marked *exists* is a proposal.

## 1. Result

1. **The provider is a Mac that the developer owns, or leases alone.** On such a Mac, building, signing and uploading can all happen. A shared service run by someone else can compile and test,
   but the Program agreement keeps it away from distribution certificates, App Store submission and TestFlight (§2).
2. **Scion must not run this as a service.** It ships the program that runs on the developer's Mac, and nothing hosted.
3. **Two accounts on that Mac, not one.** Building a project runs its code: build scripts, macros and Swift. An account that builds must not be able to reach the signing keys (§4).
4. **For a store build, send source.** A static library compiled on the PC is fine for development, but nothing on the Mac can prove which source it came from (§3).
5. **The symbols come back with every build**, checked by UUID, whether or not the `.ipa` does (§5).
6. **Extension targets are approved and not built.** Scion's project generator writes one application target (`cli/xcode.rs:479`). §8 is the contract for the rest.

## 2. Who can be the provider

| | Provider | Build and test | Hold the distribution certificate | Upload to App Store Connect | Basis |
|---|---|---|---|---|---|
| **P1** | The developer's own Mac | yes | yes | yes, when authorized | Xcode §2.2.A: computers "owned or controlled by You". Program agreement §2.1 foresees a member's own Mac running "macOS Server or Xcode Server", used "for Your own development purposes" with "Your own Apple Account or other authentication credentials" **[terms]** |
| **P2** | A whole Mac, leased | yes | yes **[inferred]** | yes, when authorized **[inferred]** | macOS licence §3.A: at least 24 consecutive hours, and "sole and exclusive use and control" by the lessee **[terms]** |
| **P3** | Xcode Cloud | yes, with two obstacles (§9) | not needed: Apple keeps the key | yes, when authorized | Apple's own service. Program agreement §3.3.8.A **[terms]** |
| **P4** | A shared runner of another company (GitHub-hosted and similar) | yes | **no** | **no** | Program agreement §2.9 and §5.1(d), below |
| **P5** | A virtual Mac on P1 or P2 | yes | only if it stays on that Mac | no; the host does it | macOS licence §2.B(iii): up to two extra copies on a Mac that runs macOS, for development and testing **[terms]** |
| — | A service run by Scion's authors | **not offered** | | | Members may not be asked to hand over credentials or distribution certificates (§2.1), and virtual copies may not serve a "service bureau" (macOS §2.B) **[terms]** |

**The clauses that decide P4.** W21 searched the agreement for other terms and did not report these.

- §2.9: a third party, a "Service Provider", may help a member use Apple's software. But "You may not use a Service Provider to submit an Application to the App Store or use TestFlight on Your behalf."
- §5.1(d): "You are prohibited from providing or transferring Your Apple Certificates that are used for distribution or submission to the App Store to a Service Provider".
- §5.1(b) gives an example of what not to do: "upload Your Apple Certificate for App Store distribution to a cloud repository for use by a third party".

GitHub documents storing an Apple signing certificate as a secret for its runners. **Common practice is not permission**, as W21 said of xtool. Whether a rented runner makes its owner a "Service Provider" is question 6b in
[the ruling boundary](COMPATIBILITY_RULING_BOUNDARY.md). Until it is answered, P4 is limited to building and testing without distribution signing.

**The contract asks which kind it is.** `provider add --kind own|leased|xcode-cloud|shared` records the developer's answer. Scion cannot check it. The kind decides which operations are offered: signing for distribution and upload answer **blocked** with
`provider-kind-not-permitted` on `shared`.

## 3. What is sent

| | A. Source | B. Static library |
|---|---|---|
| Sent | a Git bundle of one commit, `Cargo.lock`, the request | `libapp.a`, its compile receipt, the assets, `scion.toml`, any Swift directories, the request |
| The Mac does | everything | link, Swift, extensions, asset catalog, sign, package |
| C or Swift crates | work | C that needs SDK headers: **blocked**, `needs-sdk-headers` |
| Store-bound | **yes** | **no**: refused as **blocked**, `provenance-not-local` |
| Evidence today | none | none. W21's experiment has not been run |

**Why B cannot ship.** SCION016 decides that a binary belongs to a source by finding the Cargo unit it came from and asking Cargo whether that unit is current (`cli/release_audit.rs:342-385`).

- On the Mac there is no such unit for a library made on a PC. The result is DEGRADED, and a store build stops on that (`cli/ship.rs:1118-1128`). That is the right answer.
- On the PC the check cannot run either: its stand-in compiler is a shell script (`cli/release_audit.rs:469`). It also reads only Mach-O executables (`:582`), and a `.a` is an archive.
- The receipt from the PC says what the library was made from. **It is a claim by the PC, and the Mac records it as one.**

Lifting this needs the Mac to build the same source and get the same bytes. Two computers have never been compared.

**Rules for A**

1. The bundle holds committed files only. A store build refuses a dirty tree. A development build may send one, and the receipt says `dirty: true`.
2. Path dependencies outside the repository are listed, and either sent as their own bundles or refused. An app today compiles the framework from a checkout, so this is the normal case, not a corner.
3. **Before sending, look for keys**: `.p12`, `.p8`, `.mobileprovision`, `.jks`, private-key headers. One found is **failed**, with the file named. Leaving it out silently would hide that it is committed.
4. Registry crates are not sent. The Mac fetches them with `--locked`, which checks each hash in `Cargo.lock`.
5. The input's SHA-256 names the job.

**Rules for B**

1. Compile with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` and `CARGO_PROFILE_RELEASE_STRIP=none`, as the generated build script does (`cli/xcode.rs:152`). The release profile strips, and what is stripped on the PC cannot be put back.
2. Remap paths. Debug information otherwise carries the developer's home directory into the dSYM.
3. **Give the library its own input.** The build script keeps an existing `libscion_app.a` when a text file beside it has the right fingerprint (`cli/xcode.rs:169-174`). That is a cache, not a check. The provider must compare the library's own digest.

## 4. The Mac: two accounts

```
 Windows PC                         Mac
 ──────────                         ─────────────────────────────────────────────
 scion provider submit  ──ssh──▶    scion-build   no keys. Runs the project's code.
                                        │  unsigned app + dSYMs + receipt
                                        ▼
                                    scion-sign    keychain, .p8. Runs no project code.
 receipt, symbols, .ipa ◀──ssh──        │  only with an authorization that matches
                                        ▼
                                    App Store Connect
```

- **`scion-build`** is a standard user, not an administrator. It has no keychain item and no App Store Connect key.
- **`scion-sign`** takes a finished bundle and an entitlements file. It never runs Cargo, a build phase or a script from the project.
- The bundle is passed by digest. `scion-sign` reads the files itself and compares.
- One job at a time, with the machine's build lock held (`cli/build_lock.rs`).

**An open question, and one experiment.** `xcodebuild archive` normally signs in the same process that runs the build script, so the two accounts need an unsigned archive that is signed later. Two ways:

1. Archive with signing off, then let Scion's own signer seal the bundle, inside out, with explicit entitlements for each nested bundle. Path A and the deploy path already sign this way, but supply no entitlements for extensions (A12).
2. Archive with a development identity that has no access to distribution keys, and re-sign on export.

Neither was tried. Until one works, an ordinary single-account build is possible, and its receipt must say `key_isolation: "none"`.

## 5. What comes back

| Returned | Always | Notes |
|---|---|---|
| Receipt, signed by the provider | yes | §11 |
| dSYMs: the app, each extension, each framework Scion built | **yes, or the job is failed** | below |
| Build log, last lines and full file | yes | secrets removed |
| Test result bundle | if tests ran | |
| `.ipa` | on request | see the profile note |
| `.xcarchive` | on request; **kept on the Mac in every store-bound case** | sent as one closed file. Not unpacked on Windows |
| `AppStoreInfo.plist` | if the PC is to upload | needs a new export option, see the companion document |

**Symbols, because this is where they are lost.** **[Apple]** says: "You must retain the Xcode archive for each build of your app you distribute." Four faults that A12 found are still in the code:

- the dSYM directory is deleted before each new one is written, and no version is in its path (`cli/symbols.rs:125`);
- the archive survives only for `production`, and is deleted for `post-dev`, which is TestFlight (`cli/release.rs:941-944`);
- `package_ipa` puts only `Payload` in the `.ipa`, which drops a `Symbols` directory beside it (`cli/ship.rs:1929`);
- nothing compares UUIDs.

A provider makes each of them worse, because the job directory is deleted. So the contract requires:

1. Symbols go to `symbols/ios/<bundle id>/<version>-<build>/<uuid>/`. An existing directory with other contents is an error, never overwritten.
2. For each executable in the package, the UUID in its `LC_UUID` equals the UUID of a returned dSYM. A missing or different one is **failed**.
3. **The PC checks this again** from the bytes. Reading a UUID needs no Apple tool.
4. The Mac deletes a job only after the PC has confirmed the digests of what it received. For store-bound builds the Mac keeps the archive as well.
5. Whether a real crash report then resolves is a separate claim, **not executed**.

**A signed `.ipa` contains a provisioning profile.** The agreement restricts "Provisioning Profiles on or in connection with devices other than Apple-branded products" (§2.6) **[terms]**. That is W21's question 4, and it also touches what is sent *back*. Apple's Transporter for Windows takes an `.ipa`
as input **[Apple]**, so Apple plainly expects signed apps on a PC. I read holding one as acceptable, and signing on the PC as still blocked.

## 6. Transfer

SSH, because Windows 10 and 11 include an OpenSSH client and macOS includes the server. Scion opens no port and adds no protocol of its own.

| Rule | How |
|---|---|
| The Mac is identified before first use | the owner reads the host key's fingerprint on the Mac and enters it. No trust on first use. A changed key is **blocked** |
| The PC gets one program, not a shell | `restrict,command="scion provider serve --stdio"` in `authorized_keys` |
| No forwarding | agent, X11 and port forwarding off on both sides (`restrict` does it on the Mac) |
| The PC's key is hard to steal | a hardware key (`ed25519-sk`), or a key with a passphrase |
| Files are checked twice | digest before sending and after receiving. A difference is **failed** |
| Names cannot escape | relative names with `/`; no `..`, no absolute path, no links, no Windows device names; sizes limited before unpacking |
| Lost connection | **inconclusive** until the Mac is asked again by job digest. Never run again unasked: a second upload is not harmless |
| Reach from outside | the developer's own VPN. Do not put the Mac's SSH port on the internet |

Messages are the JSON lines of W21's contract §7. Files travel as a length, a digest and bytes on the same channel.

## 7. Keys, credentials and permission

### Where each secret lives

| Secret | Where | Never |
|---|---|---|
| Distribution certificate's private key | keychain of `scion-sign`, or with Apple if cloud-managed | the PC, the repository, `scion-build`, a P4 provider |
| Development certificate's key | the same | the PC, the repository |
| App Store Connect key (`.p8`) for upload | `scion-sign` | the PC, the repository, an environment variable of a build |
| App Store Connect key for reading | `scion-sign`, which hands out short tokens limited to named `GET` requests | the PC gets the token, not the key |
| Provisioning profiles | `scion-sign` | a repository |
| Apple Account password | **nowhere.** Not used | |
| The provider's receipt-signing key | `scion-sign`. Made by the owner | |
| The owner's approval key | wherever the owner decides. **Not made, chosen or assumed here** | the Mac's build account, an agent, automation |
| The PC's SSH key | the PC | |

**Cloud-managed certificates** remove the most dangerous row: Apple holds the distribution key. **[Apple]** Xcode 13 or later signs that way when "a local signing certificate is not found". When a manually signed archive is exported with automatic signing, Xcode "will create provisioning profiles and managed cloud signing certificates as necessary, but will
not register devices, register app IDs, or modify app ID settings". That is an account change, so the first use needs permission. It is a smaller change than `-allowProvisioningUpdates` allows during `archive`, and Scion has one switch for both
(`cli/release.rs:1033`). **Split the switch.**

Today `scion ship` reads the `.p8` path from the environment of the process that builds (`cli/ship.rs:1630-1644`). On a provider that has to change.

### What needs the owner's explicit permission

Every row is refused by default. **Permission is a signature, not a flag**, because the PC can set any flag.

| Action | Permission covers | Notes |
|---|---|---|
| Upload a build | one `.ipa`, by SHA-256 | |
| Give a build to external testers, or submit it for beta review | one build, one group | |
| Submit for App Review | one version and build | no Scion command. Keep it so |
| Release, or start or change a phased release | one version | **[Apple]** "You can't cancel this request". No Scion command. Keep it so |
| Create a certificate, cloud-managed or not | team and type | |
| Revoke a certificate; delete an App ID or profile | — | never offered |
| Register an App ID, change its capabilities | bundle ID and the list | **each extension needs its own App ID** |
| Create or renew a profile | bundle ID, type | |
| Register a device | the device | |
| Create or change an Xcode Cloud workflow; start a run that can distribute | workflow, commit | |
| Change privacy, age rating, export compliance or pricing answers | — | a person answers in App Store Connect |
| Accept an agreement | — | the Account Holder only |

**Form.** The approval record and `ssh-keygen -Y verify` check that A16 designed ([traceability](../../sdlc/traceability.md) §6.2), with these fields added. They apply in every SDLC profile, as the owner ruled.

```json
{ "action": "upload", "team": "<id>", "bundle_id": "com.example.app", "version": "1.4.0", "build": 52,
  "ipa_sha256": "<…>", "provider": "<receipt key fingerprint>", "expires": "2027-01-05T00:00:00Z", "nonce": "<random>" }
```

1. **The Mac verifies it**, against an `approvers` file that the owner put on the Mac. A copy in the submitted repository is not trusted.
2. It is for one action on one file, until it expires, once. A used nonce is remembered.
3. Missing, expired or not matching: **blocked**, `authorization-missing`. Nothing else in the job is undone.
4. The order is fixed: build, audit, return the digest, *then* the owner signs that digest. Permission cannot be given to a file that does not exist yet.

**A second barrier that Apple enforces.** **[Apple]** A Developer role may upload builds. Submitting for review and inviting external testers need App Manager or higher. So the upload key gets the Developer role, and it cannot submit or release even if stolen.
A team key reaches every app of the team. An individual key has only the apps and role of its user **[Apple]**, so prefer one of a user who sees this app alone.

## 8. Extension targets and Swift

The owner approved all of these. **None can be built today**, on any host: one target, no dependencies, no embed phase (`cli/xcode.rs:479`).

| Kind | Extension point | Swift needed | Also needs |
|---|---|---|---|
| Widget (WidgetKit) | `com.apple.widgetkit-extension` | yes, SwiftUI | an App Group to share data with the app |
| Live Activity, Dynamic Island (ActivityKit) | in the widget extension **[Apple]** | yes | `NSSupportsLiveActivities` in the app, iOS 16.1 or later **[Apple]** |
| App Intents | in the app, or `com.apple.appintents-extension` | yes | Xcode extracts metadata from the source while building **[inferred, A14]** |
| Notification service | `com.apple.usernotifications.service` | no | the app's push capability |
| Notification content | `com.apple.usernotifications.content-extension` | no | |
| Share | `com.apple.share-services` | no | an App Group, to pass the content on |
| StoreKit 2 adapter | **not a target**: Swift compiled into a framework crate | yes | the `[ios]` build of that crate |

Extension points are from the templates in Xcode 26.3 **[Apple]**. The last column is **[general knowledge]** unless marked.

**Declared in `scion.toml`**, as A12 proposed, so a PC can write and check it without a Mac:

```toml
[ios.extensions.widget]
kind = "widget"                  # one of the kinds above
sources = "ios/widget"           # Swift, in an authorized directory (SCION004, SCION005)
bundle_suffix = "widget"         # com.example.app.widget
min_ios = "16.1"
entitlements = ["com.apple.security.application-groups=[group.com.example.app]"]
```

| Checked on the PC, no Mac | Checked on the Mac |
|---|---|
| kind known; directory authorized; suffix valid; App Group the same on both sides; extension's oldest iOS not below the app's; version and build number inherited, not set | compiles; correct product type and embed phase; own `Info.plist` with the right extension point; own profile that allows its entitlements; own dSYM; signed before the app |

- **One generator**, for the Mac and for the provider. The provider runs `scion`, not its own templates.
- Each extension has its own App ID and profile. If they do not exist, the result is **blocked** with `profile-missing` and names them. It does not register them.
- SCION016 already reads "frameworks and extensions included" (`cli/release_audit.rs:80`). Everything else that reads only the main bundle must follow: the store audit, the signing report, symbols, and re-signing of cached shells.
- No Rust in an extension at first. An extension is a separate process with little memory, and shares data with the app through the App Group. A Rust extension is a separate decision.
- **"It built" proves no feature.** A widget appears, a Live Activity updates and an intent runs only on a device. Those are **not executed**.

**What this means on Windows:** a developer writes the widget's Swift on the PC, without completion or a preview from Apple's tools. `scion check` finds the mistakes in the table's first column. The Mac finds the rest.

## 9. Xcode Cloud as a provider

It is the only provider that a PC can drive entirely over a documented Apple API: start a run (`POST /v1/ciBuildRuns`), read its state, download the archive and test results (`ciArtifacts`) **[Apple]**. No Mac to keep, and no distribution key anywhere. Three facts limit it:

1. **The first workflow needs a Mac.** **[Apple]** "You need to configure your first Xcode Cloud workflow in Xcode." The API agrees: `ciProducts` can be listed and read, not created. One session at a Mac, then none.
2. **It wants a committed Xcode project.** **[Apple]** If a tool "dynamically generates or edits your project or workspace, the initial configuration of Xcode Cloud and subsequent builds may fail." Scion generates its project and keeps it out of the repository. Using Xcode Cloud means committing it, and a check that it is current.
3. **Rust has to be installed in each run, and nobody here has tried.** Scripts may not use `sudo`, which `rustup` does not need. But Apple also writes that it "deletes any files a custom build script creates". Whether a toolchain survives to the build phase is **not executed**.

Membership includes 25 compute hours a month **[Apple]**. Mapping of its states: `SUCCEEDED` is passed only after the artifact's digest and symbols were checked; `FAILED` is failed; `ERRORED` is inconclusive; `CANCELED` and `SKIPPED` are not executed.

## 10. Operations and the six states

Names, exit codes and order of precedence are W21's (§2 there). `scion provider <operation>` is new.

| Operation | passed | failed | unsupported | not executed | blocked | inconclusive |
|---|---|---|---|---|---|---|
| `add`, `probe` | host key matches; versions agree; Xcode found | | host is not a Mac | | unreachable; licence of Xcode not accepted; Xcode too old for the project's pin | answers changed during the probe |
| `submit` | both digests agree | a key was found in the source; digest differs | a dirty tree, for a store build | dry run | disk reserve; another job runs | connection lost |
| `build` | package made and audited; symbols match | compile, link or audit error; UUID differs | extension kind not known; Rust in an extension | an earlier step failed | profile or SDK missing; library from a PC in a store build | SDK digest changed; job cannot be found again |
| `test` | tests ran and passed | a test failed | needs a phone, on a provider without one | none were found | no Simulator runtime installed | a result bundle that cannot be read |
| `sign` | the signature was read back and verified | profile does not allow an entitlement | | not asked for | no key; `shared` provider; expired profile | file changed between two reads |
| `validate` | Apple's validation accepted this file | Apple refused it | | not asked for | no account key; no network to Apple | no answer, or a warning that is not understood |
| `upload` | Apple reports the build **processed** and valid | Apple refused it | | not asked for | authorization missing | sent, and the result is not known |
| `fetch` | digests agree | digest differs | | | job was deleted | connection lost |

- **Zero tests is not a pass.** It is *not executed*.
- **"`altool` exited 0" is not `upload: passed`.** Today `scion ship` stops there and throws the output away (`cli/release.rs:237`, `cli/ship.rs:2481`).
- A missing authorization is *blocked*, not *failed*. Nothing is wrong with the build.

**Native tests on the provider**

| Tier | Runs | Evidence it gives |
|---|---|---|
| `StoreKitTest` in a small Mac app | on the Mac, no Simulator | "tested on macOS". Not iOS evidence (A10). Behind the lock |
| XCTest and XCUITest | in a Simulator **on the provider** | "Simulator" |
| The same on a phone attached to the provider | | "phone". A phone attached to the *PC* is W22's |

The Mac this repository lives on may not create Simulators, so it cannot be the provider for the second row.

## 11. Receipts

They extend W21's receipt (§8 there), which extends SCION016. **SCION016 keeps its job, and does it on the Mac, where Cargo built the binary.** The record of audited binaries stays as it is (`cli/release_audit.rs:41-50`). New fields only:

```json
{
  "contract": "0.1", "operation": "build", "state": "passed",
  "builder": { "kind": "remote-macos", "provider_kind": "own", "xcode": "26.3 (17C529)", "macos": "26.2",
               "scion": "<commit>", "key_isolation": "two-accounts" },
  "job": { "input_sha256": "<…>", "mode": "source", "attempt": 1 },
  "provenance": { "judged_by": "scion-016", "where": "provider", "unproven": [] },
  "targets": [
    { "bundle_id": "com.example.app",        "kind": "app",    "uuid": "<…>", "sdk_version": "26.2", "min_os": "15.0" },
    { "bundle_id": "com.example.app.widget", "kind": "widget", "uuid": "<…>", "sdk_version": "26.2", "min_os": "16.1" } ],
  "symbols": [ { "uuid": "<…>", "sha256": "<…>", "matches": "com.example.app" } ],
  "authorizations": [ { "action": "upload", "state": "blocked", "reason": "authorization-missing" } ],
  "requirements": { "state": "passed", "checked": "2026-12-29", "table": "<version>" },
  "not_proven": [ "runs on a phone", "accepted by App Store Connect" ]
}
```

- **`mode: "library"`** adds `library_sha256` and the PC's own receipt under `claimed`. `provenance.unproven` then always names the executable.
- **The Mac signs the receipt**: `ssh-keygen -Y sign -n scion-provider-receipt`. The PC checks it against the key entered at `provider add`. This shows which Mac answered. It does not make a dishonest Mac honest.
- The PC repeats what needs no Mac: digests, UUIDs, the SDK version in `LC_BUILD_VERSION`, the SCION016 scan. A difference is **failed**, whatever the receipt says.
- No user name, computer name, address, path outside the job, device number or secret.

**Reproducible, honestly.** The claim is *same source, same Mac, same digest before signing*, and only after building twice from an empty directory. If that was not done, the field is `not executed`. Signatures and `.ipa` files differ every time today (W21 §8).

## 12. Preparing a release

| Step | Where | State today |
|---|---|---|
| 1. `scion check`, headless `scion verify`, Android | PC | code exists; **not executed** on Windows |
| 2. Requirements check | PC, then the Mac | proposed, see the companion document |
| 3. Build, test and audit | `scion-build` | proposed |
| 4. Symbols kept, UUIDs compared, on both computers | both | proposed |
| 5. Strict signing and package checks | `scion-sign` | the owner's rule for everything signed for distribution; being written |
| 6. Apple's validation | `scion-sign` | *exists* on a Mac: `altool --validate-app` (`cli/ship.rs:2477`). It sends the package to Apple, so the owner should know it happens |
| 7. The owner signs the digest | owner | proposed |
| 8. Upload, then wait for processing | `scion-sign` | upload *exists* on a Mac; waiting does not |
| 9. TestFlight, review, release | a person in App Store Connect | stays there |

## 13. `scion ship --cloud` is not this

It starts a virtual Mac **on the same Mac** with `tart` (`cli/ship.rs:2489-2572`). A PC cannot run it: `tart` needs Apple's virtualization on a Mac. It is P5 at best. To become a remote provider it would need:

| It has | It would need |
|---|---|
| a local program, `tart` | a connection to another computer (§6) |
| the whole project directory shared, writable, with everything uncommitted in it (`:2527`) | a job made of one commit (§3) |
| an image from a public registry, with Xcode inside, as the default (`:401`) | an image the developer makes from their own Xcode download, or none. Question 3 in the ruling boundary |
| no wait for the guest, despite the comment (`:2533`) | a readiness check with a time limit |
| `scion` and the Rust target expected inside | a probe that says what is missing |
| no signing files, and `--upload` refused (`:1718-1750`) | nothing. **That refusal is right.** Sign outside the machine that builds |
| only the `.ipa` comes back | symbols, log and receipt (§5, §11) |
| no digest of what the VM was given | §11 |

So the useful change is not to extend `--cloud`. **Build the provider for P1 first, rename `--cloud` to `--vm`** (W21 proposed the same), and let the provider use a virtual machine inside as its clean room, if the Mac has the memory. The default image is a
68 GB download before unpacking, read from the registry today.

## 14. Acceptance

| # | Test | Needs |
|---|---|---|
| 1 | Every operation reaches each of its states, with a stand-in provider | any host |
| 2 | A changed host key, a changed byte, `../` in a name, a file that is too large: each refused | any host |
| 3 | A key file committed to the project: `submit` is failed and names it | any host |
| 4 | An authorization for another file, expired, used twice, or signed by a key that is only in the submitted repository: blocked | any host |
| 5 | A dSYM with a different UUID: failed on the Mac **and** on the PC | any host |
| 6 | A library from a PC in a store build: blocked | any host |
| 7 | A build script that tries to read the keychain and the `.p8` as `scion-build`: cannot | a Mac |
| 8 | Connection cut during `build` and during `upload`: inconclusive, then resolved by asking, with no second upload | two computers; the upload half needs an account |
| 9 | An app with a widget extension: built, signed, both UUIDs match, `codesign --verify --deep --strict` passes | a Mac, certificate |
| 10 | From a Windows PC, all of it | a PC and a Mac |

Tests 1 to 6 can be written now. **7 to 10 have no evidence at all.** W21's experiment for the static library and the signing experiment in §4 come before 9.

## 15. Where the brief and earlier work need correcting

| Said | Found |
|---|---|
| "Trusted infrastructure" is enough for keys | It also has to be the developer's own. The Program agreement bars distribution certificates from a third party, however trusted (§2) |
| Account credentials are never on the PC, **and** a PC runs a JWT client | A JWT is signed with the `.p8`. Both hold only if the Mac makes the token and the PC gets a short, read-only one. See the companion document |
| Send "the static library a PC can compile" | Yes for development. It cannot pass SCION016 for a store build |
| What comes back is `.ipa`, `.xcarchive`, dSYMs | Also a signed receipt, and the profile inside the `.ipa` brings in question 4 |
| The contract gets a Windows developer extension targets | It moves the build. The targets themselves do not exist on a Mac yet |
| W21: rented Macs need 24 hours and sole control | Correct. The lessor must also notify Apple in advance, and either the lessor or the lessee may virtualize, not both (macOS §3.A, §3.D) |

## Not assessed

- Any provider, connection, build, signature or upload. **Nothing here was run.**
- The terms of any company that leases Macs or runners.
- Whether Swift, Cargo and Xcode behave under two accounts as §4 needs.
- Cost.

## Sources

- **[terms]** [Xcode and Apple SDKs Agreement](https://www.apple.com/legal/sla/docs/xcode.pdf) EA2002; [Program License Agreement](https://developer.apple.com/support/downloads/terms/apple-developer-program/Apple-Developer-Program-License-Agreement-English.pdf) LYL262; [macOS Tahoe licence](https://www.apple.com/legal/sla/docs/macOSTahoe.pdf) EA1955. Read 29 December 2026. Digests are in the ruling boundary.
- **[Apple]** [Cloud-managed certificates](https://developer.apple.com/help/account/certificates/cloud-managed-certificates/); [first Xcode Cloud workflow](https://developer.apple.com/documentation/xcode/configuring-your-first-xcode-cloud-workflow), [project requirements](https://developer.apple.com/documentation/xcode/setting-up-your-project-to-use-xcode-cloud), [build scripts](https://developer.apple.com/documentation/xcode/writing-custom-build-scripts), [compute hours](https://developer.apple.com/xcode-cloud/); [Submit an app](https://developer.apple.com/help/app-store-connect/manage-submissions-to-app-review/submit-an-app), [external testers](https://developer.apple.com/help/app-store-connect/test-a-beta-version/invite-external-testers), [upload builds](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds/); [release request](https://developer.apple.com/documentation/appstoreconnectapi/post-v1-appstoreversionreleaserequests); [debugging information](https://developer.apple.com/documentation/xcode/building-your-app-to-include-debugging-information); [Live Activities](https://developer.apple.com/documentation/activitykit/displaying-live-data-with-live-activities); [App Store Connect API specification](https://developer.apple.com/sample-code/app-store-connect/app-store-connect-openapi-specification.zip) 4.6.1; `xcodebuild -help` and the extension templates of Xcode 26.3 (17C529).
- `sshd(8)` on this Mac for `restrict` and `command=`; [Microsoft](https://learn.microsoft.com/en-us/windows-server/administration/openssh/openssh_install_firstuse) for the Windows client; [GitHub](https://docs.github.com/en/actions/how-tos/deploy/deploy-to-third-party-platforms/sign-xcode-applications) for certificates on runners; the registry manifest of `ghcr.io/cirruslabs/macos-sequoia-xcode:latest` for its size.
