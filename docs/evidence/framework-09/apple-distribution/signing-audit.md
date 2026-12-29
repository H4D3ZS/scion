# Apple signing and capabilities: what `scion ship` does at HEAD

A12, 2026-12-29. Read at `431a793`. Nothing was built, signed or uploaded, and no Apple account, keychain
or certificate was touched. Companion documents: [distribution-audit.md](distribution-audit.md),
[diagnostics.md](diagnostics.md).

## How to read this

**Tier.** Every row is **code-read**. No iOS row reached a higher tier in this pass, and none can on this
machine without an account and a device. Where a test or an earlier record exists, the row names it; none
was run again.

**Classification.**

| Word | Meaning here |
|---|---|
| verified | the code at HEAD does it, and a test in the tree or a committed record covers it. Not "seen on a device" |
| partial | does part of it, or does it on one build path and not another |
| defective | does something wrong, or drops something without failing |
| missing | nothing does it |
| delegated | handed to an Apple tool; Scion only passes arguments |
| unsupported | cannot be expressed in the current build |

**Source of a claim.** `file:line` is read at HEAD. **[Apple]** is Apple's documentation, listed at the
end. **[inferred]** is reasoning that nothing here has confirmed.

`ship.rs`, `release.rs`, `signing.rs`, `xcode.rs`, `store_audit.rs` and similar are in
`crates/scion-cli/src/`; `deploy/signing.rs` is `crates/scion-ios-deploy/src/signing.rs`.

## There are three signing paths, not one

The brief treats the build as one that makes no `.xcodeproj`. That holds for one path of three.

| | A. Direct | B. Staged with Xcode | C. Deploy |
|---|---|---|---|
| Command | `scion ship --platform ios`; also `--stage` without a team or with a certificate file | `--stage post-dev` or `production`, with `[ios] team_id` and no certificate file | `scion deploy --ios --app` |
| Chosen at | `ship.rs:1960`, `release.rs:731` | `release.rs:604-615` | `deploy/signing.rs:508` |
| Xcode project | none | **generated** in `~/.scion/cache/ship/.../build/App.xcodeproj` (`xcode.rs:64`) | none |
| Signs with | in-tree `scion-codesign` | `xcodebuild archive` and `-exportArchive` (`release.rs:675-687`) | `scion-codesign` |
| Embeds vendor frameworks | no | yes (`xcode.rs:408`, `:445`) | signs those already in the bundle |
| Extensions | no | no target is generated | signs an `.appex`, without its entitlements or profile |
| Evidence | host tests and a recorded `codesign --verify --strict` (`docs/SIGNING_READINESS.md`) | tests with a **stand-in** `xcodebuild` (`tests/release_tests.rs:862`) | host tests with made-up certificates |

`docs/SIGNING_READINESS.md:91` sends owners to path B. So the recommended store path does not use the
pure-Rust signer at all on its first build, and its real `xcodebuild` run has never been recorded.

`generate_ephemeral_xcodeproj` (`ship.rs:1549`) is a leftover. It writes a project with `targets = ()`, and
only a test calls it (`tests/ship_tests.rs:198`). It is not evidence of an Xcode path.

## Which app does `scion ship` verify?

**At HEAD: the app being shipped.** `verify_app` (`ship.rs:1153`) finds the package with `cargo metadata`,
runs `run_verify_project` on its directory (`:1165`), and rejects a report about another app. The bundled
report is used only when the package is `hello-lippie` and its source equals the copy in the binary
(`:1206`). `f97f23a` made this change; five tests cover it (`tests/ship_verifies_the_app_tests.rs`).

`AGENTS.md:236` describes `fe66e23` and says so, so it is true of that commit and out of date for HEAD. Two
clauses are stale:

- "its verify step audits the bundled reference app, not the app being shipped": fixed by `f97f23a`.
- `cargo audit` runs "if it is installed", with findings that "block only with `--strict`": since `51e8ea0`
  a store build blocks on findings, and on an audit that could not run (`ship.rs:826`, `:938`).

## Audit

| Capability | Class | What the code does | Evidence |
|---|---|---|---|
| Team discovery | partial | Reads `--team-id`, `SCION_IOS_TEAM_ID` or `[ios] team_id`. Path A takes the team from the certificate. Nothing lists teams, and nothing compares the certificate's team, the profile's and `team_id` | `release.rs:161`, `ship.rs:1773`ff |
| Bundle ID syntax | verified | Checked on the command line, in `[app]`, and in the finished plist | `app_identity.rs:108`, `store_audit.rs:170` |
| Bundle ID ownership | partial | With no `bundle_id`, a store build ships as `com.scion.<package>`, version 0.1.0, build 1, and is not refused. New apps get `com.example.<id>`, also accepted | `ship.rs:417`, `:361`; `scaffold.rs:196` |
| Bundle ID registration | delegated | Only as a side effect of `-allowProvisioningUpdates` (S1) | `release.rs:1005` |
| Certificate loading | verified | `.p12`, or certificate and key as PEM or DER. Passwords are refused as flags | `ship.rs:1773`, `signing.rs` `refuse_secret_arguments` |
| Certificate judgement | verified | Chain to Apple's root, Apple's extensions, and dates, read back from the signed file. A certificate that only has Apple's name counts as `debug-signed` | `signing.rs:161`, `:197`, `:236` |
| Certificate creation | delegated | Side effect of S1 | `release.rs:1005` |
| Certificate revocation | missing | No code path. **Keep it so** | no match in the tree |
| Profile parsing | partial | Name, team, app ID, entitlements, devices. `ExpirationDate` and `DeveloperCertificates` are not read (S5) | `deploy/signing.rs:107`, `:207` |
| Profile type and app ID | verified | A mismatched bundle ID stops path A. A device profile is reported as not a store profile | `signing.rs:259`, `:274` |
| Profile creation | delegated | Side effect of S1 | `release.rs:1005` |
| Device registration | missing | `-allowProvisioningDeviceRegistration` is not passed. `allows_device` exists, and only tests call it, so a deploy to an unlisted phone fails at install | `deploy/signing.rs:169` |
| Keychain | partial | Paths A and C never use it. Re-signing a cached shell runs `codesign` with a keychain identity, `Apple Distribution` by default; no check that one exists | `release.rs:847-868` |
| Development or distribution | partial | Told apart correctly, but only reported. `--stage production` can end `ok: true` and `development-signed`; only `--upload` refuses | `release.rs:871-888`, `ship.rs:2427` |
| Signature check after signing | partial | The cached-shell path runs `codesign --verify --strict`. Path A only parses its own signature; the fork removed its verifier | `release.rs:866`; `scion-codesign/README.md` |
| Entitlements | defective | Merged from plugins and SDK modules; values are not reconciled with the profile (S3) | `signing.rs:274-314` |
| Embedded framework signing | partial | Works in B by Xcode's `CodeSignOnCopy` and in C inside-out. A drops the frameworks (S2) | `xcode.rs:408`; `deploy/signing.rs:790` |
| Extension signing | **unsupported** in A and B, defective in C | See "Where the zero-Xcode line is" | `xcode.rs:479-501` |
| Capability reconciliation | defective | See the matrix below | |

## Defects, most serious first

### S1. A staged build may change the Apple account without asking

`provisioning_args` adds `-allowProvisioningUpdates` to both `archive` and `-exportArchive`, always
(`release.rs:980`, `:998`, `:1004-1005`), with the App Store Connect key if one is set.

Apple's manual for Xcode 26.3, on this machine: "For automatically signed targets, xcodebuild will create
and update profiles, app IDs, and certificates." The generated project is automatically signed
(`xcode.rs:461`).

So `scion ship --stage post-dev` can register an App ID and create certificates. `--upload` is not needed,
the plan lists only `xcode-archive`, and `--dry-run` does not mention it. With the default bundle ID above it
could register `com.scion.<package>` on the owner's team. The rule for this project is that account changes
need explicit human authorization every time. This one has no gate.

**Fix.** Leave the flag out unless `--allow-account-changes` is given. Say in the plan and the dry run what
the flag lets Xcode do. Without it Xcode uses the profiles it has, and a missing profile becomes a
**blocked** result that names the flag.

### S2. Path A ships without the frameworks an app asked for

`ship_ios` never mentions an xcframework, a `Frameworks/` directory or `[ios] frameworks`.

- `scion ship --platform ios` with a plugin that pins `xcframework_url`: nothing is embedded, and nothing is
  said.
- `--stage` with a `.p12`: the plugin case is refused (`release.rs:627-637`), but `[ios] xcframeworks` is
  not looked at. The note says "packaged without Xcode and [ios] team_id".

If the Rust code links the vendor's symbols, the linker fails. If it goes through `scion_plugin::linked`, the
package builds, passes the audit, and the feature returns `PluginError::NotLinked` on the user's phone
(`crates/scion-plugin/src/client.rs:55`). 52 of the 150 catalogue entries are tier C, the vendor-artifact
tier.

**Fix.** One check for both entrances: if any plugin or `[ios] xcframeworks` needs a framework and the path
is A, refuse as **unsupported** and name path B. This is small and needs no Apple account to test.

### S3. Push is signed for development in a path A store build

The `push` SDK module declares `aps-environment=development` (`sdk_modules.rs:107`).
`app_entitlements` sets the application identifier and copies three keys from the profile;
`aps-environment` is not one of them (`signing.rs:302-307`). The warning compares **keys**, not values (`:298`). An App Store profile grants
`aps-environment`, so nothing is reported and the app is signed `development`.

**[Apple]** A profile's entitlements are an allowlist that a claim has to fit, and Xcode sets this
value from the profile. Path B is therefore not affected. Path A will be refused at upload or fail to
register for production push **[inferred]**; which of the two was not tested.

The same key-only comparison passes a wrong merchant ID, app group or associated domain.

**Fix.** Take `aps-environment` from the profile, as Xcode does. For the rest, compare values and refuse one
the profile does not allow. The existing fixture profile in `signing.rs` tests this on any host.

### S4. `[links] hosts` does nothing on iOS

`hosts` is documented in the code as "Universal/App Link hosts" (`links.rs:17`). Android gets a verified
intent filter per host. iOS reads only `scheme` (`links.rs:85-88`), and `associated-domains` appears nowhere
in `scion-cli`. **[Apple]** Universal links need `com.apple.developer.associated-domains` with
`applinks:<host>`. The option is accepted and has no effect. The entitlement can only be had by adding the
`universal-links` plugin and writing the domain a second time, in place of `applinks:example.com`
(`catalog.toml:3297`).

**Fix.** Turn each host into an `applinks:` value in the merged entitlements. That makes the capability
visible to the checks below.

### S5. A profile that cannot work is found late or never

**[Apple]** A profile has an `ExpirationDate`, and `DeveloperCertificates` lists who may sign with it.
Neither is parsed. An expired profile, or a certificate that is not in it, is embedded and signed. The
report's `unproven` list mentions revocation, not expiry. Both facts are in a file that Scion already
decodes, so they can be checked before the compile.

### S6. The same input has two names

| | `scion ship` | `scion deploy` |
|---|---|---|
| Certificate | `SCION_IOS_P12_PATH` | `SCION_IOS_P12` (`ios_deploy.rs:30`) |
| Profile | `SCION_IOS_PROVISIONING_PROFILE` | `SCION_IOS_PROFILE` (`:32`) |

Someone who follows `docs/IOS_DEPLOY.md` and then runs `scion ship` is told that no credentials were given.
Accept both names in both commands.

## Capability reconciliation

There is no single table of what a capability needs. Each edge is separate code, and several are absent.

| From | To | State | Evidence |
|---|---|---|---|
| Plugin or SDK module | entitlements | verified | `merge_ios_entitlements` in `plugin.rs:834` |
| Plugin or SDK module | `Info.plist` purpose strings | verified for what is declared; an empty one is an error | `store_audit.rs:204` |
| Code that uses a protected API | purpose string | missing. Only declarations are compared, never the binary | |
| Plugin or SDK module | privacy manifest, API reasons | verified for what is declared | `store_audit.rs:80`, `:104` |
| App groups entitlement | `UserDefaults` reason `1C8F.1` | verified | `store_audit.rs:96` |
| Tracking purpose string | `NSPrivacyTracking` | defective: a warning, with no way to fix it. Nine catalogue entries carry that key | `ship.rs:201`, `store_audit.rs:159` |
| Entitlements | profile | defective: keys only (S3), and a note, not a failure | `signing.rs:298` |
| `[links] hosts` | associated domains | defective (S4) | `links.rs:85` |
| Entitlements | App ID capabilities | delegated in B with S1, missing in A | |
| Vendor framework | its own privacy manifest and signature | missing. **[Apple]** the bundle that holds a library needs its own manifest | `release.rs:1099` reads the app's only |
| `system-ui` SDK module | `UserDefaults` reason `CA92.1` | declared, but the iOS adapter has no `UserDefaults` call. Harmless, and inaccurate | `sdk_modules.rs`; `scion-ios/src/sdk/system_ui.rs` |

**Design.** One declarative table in `scion-cli`, one row per capability: entitlement key and value shape,
`Info.plist` keys, privacy reasons, frameworks, the App Store Connect capability type, and whether it needs
an extension. Existing generators read from it. Two checks use it:

1. **Offline, before the compile:** declared against generated against profile. Needs no account.
2. **With a key, read-only:** `GET /v1/bundleIds` and its `bundleIdCapabilities` relationship, compared with
   the table. A difference is reported with the fix. Without a key the result is **blocked**.

Writing capabilities (`POST` or `DELETE /v1/bundleIdCapabilities`) stays out. It is an account change, and
Xcode does it when S1's flag allows it.

## Where the zero-Xcode line is

An app stays free of Xcode while it is **one executable, Apple's own frameworks, and no nested code**.

| The app needs | Direct path | Generated project | What crosses the line |
|---|---|---|---|
| Rust code, system frameworks | yes | yes | nothing |
| A static vendor library linked by Cargo | possible, not a supported option | yes | the option |
| A dynamic vendor framework | **no**, dropped (S2) | yes | embedding |
| A tier B or C plugin adapter | no | yes, from an `.xcframework` | the adapter is Swift, and its guide builds it with `xcodebuild` (`plugin.rs:1389-1401`) |
| Notification, share or other extension | **no** | **no**, the project has one target (`xcode.rs:479-501`) | a second product with its own bundle ID, profile and entitlements |
| Widget or Live Activity | **no** | **no** | all of that, and SwiftUI. **[Apple]** "You build widgets using SwiftUI" |

**The catalogue has already crossed it.** Two entries promise what no build path can produce:

- `home-widgets` (`crates/scion-plugin/catalog.toml:3818`): "Home Screen widget timelines and shared data".
- `live-activities` (`:1467`): "Lock Screen and Dynamic Island Live Activities".

Both need a widget extension to show anything **[inferred for Live Activities]**. A plugin can link
`WidgetKit` and ask for a reload, but there would be no widget to reload. Neither entry mentions it. Mark
both **unsupported on iOS** until an extension target exists, and add the "needs an extension" column to the
catalogue.

**What the signer can and cannot do.** Signing nested code is not the obstacle. The fork signs children
before parents, and Apple's `codesign --deep --strict` accepts an app that holds an extension
(`scion-codesign/tests/signing/main.rs:162`). What is missing is everything around it:

- Entitlements are deliberately not inherited by nested bundles (`signing_settings.rs:269`), which is
  right, and neither caller supplies any for the extension.
- Path C signs an `.appex` with an identifier only (`deploy/signing.rs:589-601`), embeds no profile in it,
  and lists it under `signed_nested_items` as if done. It would not install **[inferred]**.
- That test puts a framework inside the extension. **[Apple]** On iOS "a nested bundle, like an app
  extension, can't include a framework." The signature is valid; the layout is not one to ship.

**Design for extensions.** Do not build them without Xcode. Path B already hands the build to Xcode, so an
extension is one more target there:

```toml
[ios.extensions.widget]
kind = "widget"
sources = "ios/widget"           # Swift the app owns
entitlements = ["com.apple.security.application-groups=[group.com.example.app]"]
```

- Generated: a second `PBXNativeTarget`, a dependency, an "Embed Foundation Extensions" phase, an
  `Info.plist` and an entitlements file. Automatic signing gives it a profile (under S1's gate).
- Path A refuses such an app as **unsupported**, before it compiles.
- `inspect_app`, `audit_ios_app` and re-signing of cached shells have to visit every nested bundle. Today
  they read the main one. Re-signing only the outer app is correct while nested code is unchanged.

**This needs an owner's decision.** `AGENTS.md` says user code is 100% Rust. A widget cannot be. The honest
choices are to allow Swift in this one directory, as tier B adapters already do, or to declare widgets
unsupported. I recommend the first.

## Proposed changes

Each is an adapter over something Apple or the tree already has. "Host" means a test needs no account or
device.

| # | Change | Built on | Test | Owner of the file |
|---|---|---|---|---|
| S1 | `--allow-account-changes`; absent by default, shown in plan and dry run | `xcodebuild` | host: arguments | A15 (`release.rs`) |
| S2 | refuse vendor frameworks on path A | existing `missing_tool_note` | host | coordinator (`ship.rs`), A15 |
| S3 | `aps-environment` from the profile; compare values | existing profile parser | host | A15 (`signing.rs`) |
| S4 | `hosts` to `associated-domains` | entitlement merge | host | A15 (`links.rs`) |
| S5 | parse expiry and certificates; check before the compile | existing CMS parser | host | W22's crate, contract first |
| S6 | accept both variable names | none | host | A15 |
| S7 | refuse a store build with a defaulted or `com.example` bundle ID | `validate` | host | A15 |
| S8 | `codesign --verify --deep --strict` after path A on a Mac; elsewhere **not executed** | `/usr/bin/codesign` | host, macOS | coordinator |
| S9 | capability table, offline check | generators above | host | A15 with A11 and A14 |
| S10 | read-only capability check | App Store Connect API | recorded responses; live run **blocked** | A15 |
| S11 | extension targets | Xcode | host for the project file; build **blocked** on owner's decision | A15 |

Order: S1 first, since it can act on an account. S2 to S5 next: they stop packages that cannot work, and all
are host-testable.

## Not assessed

- Whether any real Apple certificate and profile works on any path. None is available.
- Whether path B archives at all. Its tests replace `xcodebuild`, and I was not to run it.
- What Apple says to S3, to an expired profile, or to a package without `DT*` keys. Needs an upload.
- Whether an Xcode login exists on this Mac, or what is in its keychain. I did not look.

## Sources

- `xcodebuild(1)`, Xcode 26.3 (17C529), read from the installed manual.
- [TN3125: Inside Code Signing: Provisioning Profiles](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles)
- [`aps-environment`](https://developer.apple.com/documentation/bundleresources/entitlements/aps-environment)
- [Supporting associated domains](https://developer.apple.com/documentation/xcode/supporting-associated-domains)
- [Placing content in a bundle](https://developer.apple.com/documentation/bundleresources/placing-content-in-a-bundle)
- [Creating a widget extension](https://developer.apple.com/documentation/widgetkit/creating-a-widget-extension)
- [Describing use of required reason API](https://developer.apple.com/documentation/bundleresources/describing-use-of-required-reason-api)
- App Store Connect API: [bundle IDs](https://developer.apple.com/documentation/appstoreconnectapi/bundle-ids), [capabilities](https://developer.apple.com/documentation/appstoreconnectapi/bundle-id-capabilities), [certificates](https://developer.apple.com/documentation/appstoreconnectapi/certificates), [profiles](https://developer.apple.com/documentation/appstoreconnectapi/profiles), [devices](https://developer.apple.com/documentation/appstoreconnectapi/devices)
