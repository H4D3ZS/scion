# Android commerce and distribution: gap matrix, and the manifest design

A13, 2026-12-29. Code read at `07f0bf1`; the commits since `32ec6c7` changed documents only. Nothing was built, run, signed or uploaded. Details are in
[play-billing-contract.md](../commerce/android/play-billing-contract.md), [fcm-contract.md](../commerce/android/fcm-contract.md),
[signing-and-play.md](signing-and-play.md) and [credential-and-identity.md](credential-and-identity.md).

**Class** is one of verified · partial · defective · missing · delegated · unsupported. **Tier** is the best evidence on record: emulator, recorded run, headless test, or code-read. **Ruling** marks what waits on
the androidx decision. Files are in `crates/scion-cli/src/` unless a path is given; `Host`, `Store` and `platform/` are as in the other documents.

## 1. What to do first

| Order | What | Needs |
|---|---|---|
| 1 | **Backup rules** for `SecureStorage` (C1) | nothing |
| 2 | **Manifest reconciliation**, §3: SCION021, `<queries>`, the `.aar` manifest, permission reasons | nothing |
| 3 | Notification taps that reach a screen; `register()` that starts its transport | nothing |
| 4 | The Maven path, with the audit and ABI changes that go with it | the androidx ruling, and Gradle |
| 5 | Billing, then FCM, as plugins | 4, and the owner's accounts |
| 6 | Uploads to the internal track | the owner's Play Console account |

**Items 1 to 3 need no ruling, no library and no account.**

## 2. The matrix

### Commerce

| Capability | Class | Tier | Evidence | Ruling |
|---|---|---|---|---|
| Play Billing plugin | missing | — | `crates/scion-plugin/catalog.toml:101-116`: JSON names only, nothing calls an adapter | **waits** |
| Consuming a purchase | missing | code-read | not among the five operations, `catalog.toml:113` | waits |
| `maven` key | defective | code-read | written at `scion-plugin/src/generator.rs:113`, dropped at `plugin.rs:319-332` | waits |
| Gradle required for a Maven plugin | defective | code-read | only `aar_url` counts, `release.rs:638` | waits |
| Release audit accepts Google's libraries | defective | code-read, dex not built | `release.rs:1139`, `release_audit.rs:29-34`, `:153-157` | waits |
| Launch mode safe for purchases | defective | code-read, plus Google's documentation | `ship.rs:1557` | no |
| Server verification, Pub/Sub, refunds | delegated | — | belongs on the developer's server | no |
| External payments, alternative billing | not assessed | — | | |

### Messaging

| Capability | Class | Tier | Evidence | Ruling |
|---|---|---|---|---|
| FCM plugin | missing | — | `catalog.toml:1250-1262`, on the deprecated token API | **waits** |
| `push::install_remote` | defective | code-read | `platform/push.rs:133`, `:219-226` | no |
| Notification tap, any kind | defective | code-read | `ScionActivity.java:72-78`; `Host:871-872`, `:998-1002` | no |
| Link at cold launch, to the router | partial | headless | `crates/scion-android/src/hook_bus.rs:52-67`; `scion-ui/src/router_host.rs:892` | no |
| Local notification, at once | partial | code-read; permission status on the emulator **[P2]** | `Host:984-1025` | no |
| Local notification, delayed | defective | code-read | lost with the process, `Host:963-1021` | no |
| Channels, icon | partial | code-read | one of each, fixed, `Host:903`, `:952-961`, `:993` | no |
| Permission: "not asked yet" | defective | code-read | `Host:1057-1064`; `scion-android/src/sdk/mod.rs:278-284` | no |
| `google-services.json` | missing | — | no reader | no |
| FCM's native library passes `228e91a` | defective | **measured** | [relro-datastore.txt](../commerce/android/data/relro-datastore.txt) | waits |
| ABI filter in the Gradle project | defective | code-read | none in `gradle.rs:167-188` | waits |

### Signing and Google Play

| Capability | Class | Tier | Evidence |
|---|---|---|---|
| Signed `.aab`, and the APKs made from it, without Gradle | verified | recorded run | `docs/SIGNING_READINESS.md:11-19`; `ship.rs:2574-2776` |
| Reading the signature back; debug keys named | verified | headless | `signing.rs:75-146`, tests from `:480` |
| Passwords kept off command lines | verified | headless | `signing.rs:316-332`, `ship.rs:2783-2832` |
| Upload key type and size | missing | code-read | `signing.rs:113-123` |
| Certificate fingerprints, `assetlinks.json` | missing | code-read | link filters written at `links.rs:125`, nothing checks the file |
| Target API 36 | verified | headless | `store_audit.rs:18`, `:326-355` |
| A date on that rule | missing | code-read | a comment only |
| Version code up to Google's limit | missing | code-read | any `u32`, `ship.rs:393` |
| 16 KB: load segments | verified | headless | `ship.rs:145-153` |
| 16 KB: RELRO | verified, with a note | headless; compared with Google's four examples | `ship.rs:167-180`. Refuses one library that looks safe |
| 16 KB: `common-page-size`, bundle setting, dev builds | missing | code-read | `ship.rs:44`; `aab.rs:57-80`; `android_package.rs:167-178` |
| 16 KB: a run on such a system | missing | — | **not executed** |
| Upload, tracks, rollout, status | missing | code-read | refused, `ship.rs:1764-1766` |
| Pre-launch report | delegated | — | Play Console. **Blocked**: no account |
| Store listing, declarations | delegated | — | a person's work |
| Edge-to-edge | partial | emulator **[P2]** | bars exact, keyboard inset wrong, cutout not read, `Host:683-700` |

### Identity

| Capability | Class | Tier | Evidence | Ruling |
|---|---|---|---|---|
| `SecureStorage`: set, get, survive a restart | verified | emulator **[P2]** | `Store:56-92` | no |
| `SecureStorage` after a restore | **defective** | code-read | no backup rules in any manifest; `Store:32-48` makes a new key | no |
| `SecureStorage::delete` | partial | code-read | no failure reported, `Store:95` | no |
| `EncryptedSharedPreferences` | unsupported, on purpose | — | deprecated by Google | no |
| Biometric prompt | partial | code-read | `Host:1430-1477` | no |
| Biometrics protecting a secret | missing | code-read | no `CryptoObject` | no |
| Passkeys, passwords | missing | — | `catalog.toml:502-513` | **waits** |
| Sign in with Google | missing | — | `catalog.toml:476-489` | waits |
| Play Integrity | missing | — | `catalog.toml:3982`, pins 1.4.0; current is 1.7.0 | waits |
| Key attestation | missing | — | platform API, no library | no |

### Manifest

| Capability | Class | Tier | Evidence |
|---|---|---|---|
| Permissions of an enabled SDK module reach the package | verified | code-read by P2 and me; covered in part by tests | `plugin.rs:856-896` |
| A feature with no declaration is found | **defective** | **emulator** **[P2]** | `check.rs:601-604` |
| `<queries>` | **defective** | **`aapt2` run** **[P2]** | `sdk_modules.rs:310`, `:405`; `plugin.rs:897-904` |
| Settings of a workspace member's own `scion.toml` | defective | code-read | `plugin.rs:643` reads the root only |
| Unneeded restricted permissions | defective | code-read (A14) | `sdk_modules.rs:138`, `:155-156` |
| Hardware features | missing | code-read | no `<uses-feature>` anywhere |
| `.aar` manifest | **defective** | compared, byte for byte | §3.4 |

## 3. Manifest and permission reconciliation

### 3.1 The problem, restated

A capability has two switches. **The Cargo feature puts the code in. `[sdk] enabled` in `scion.toml` puts the permission in.** Nothing compares them.

**P2's report needs two corrections:**

1. It says `scion sdk add` sets both. The command is `scion add`, and **it sets one**. It writes `scion.toml` and only *prints* the Cargo feature to add (`sdk_modules.rs:604-617`). So the supported route is itself a way into the gap: a developer who stops after the command has the permission and no code.
2. P2's probe did not go through `scion ship`. It was packaged by `scripts/package-android-apk.sh`, which copies the template manifest. That explains `CAMERA` and `RECORD_AUDIO` there. `scion ship` and `scion dev` write their own manifest, with `INTERNET` alone (`ship.rs:1544`), and **do not have that leak**.

**Two apps in this repository have the gap now.** I asked Cargo which SDK features each app really resolves for Android:

| App | Features | `[sdk]` | Result |
|---|---|---|---|
| `scion-remote` | browser, camera, filesystem | **no `scion.toml` at all** | The QR scanner has no `CAMERA` permission |
| `android-contract-probe` | clipboard, device, haptics, network, push, secure-store, system-ui | none | P2's two silent failures |
| `scion-go` | all of them | all of them | Right with `--dir apps/scion-go`. **Shipped from the repository's root, its own `scion.toml` is not read**, and every permission is lost (read, not run) |
| finance, travel, gallery, hello-lippie | none | none | Right |

### 3.2 What SCION021 must compare

Four sets, for one app and one platform:

| Set | From |
|---|---|
| **F**, code that is in | `cargo tree --offline -p <app> --target <triple> -e normal --prefix none -f '{p}\|{f}'`, the line for `scion-platform` |
| **E**, declared | `[sdk] enabled`, from the root **and the app's own directory** |
| **R**, reasons | what the registry, each plugin and the app itself ask for, each with its owner |
| **M**, what is there | the merged manifest. At `scion ship`, the one **read back from the finished package** |

**Use `cargo tree`, not the text of `Cargo.toml` and not `cargo metadata`.** Features can come through another crate, and only this form keeps apps in one workspace apart. I ran it for the seven apps above: it separates them, takes no build, and needs no network. It must be given the same `--features` as the build.

| Rule | Condition | Severity | Message |
|---|---|---|---|
| **a** | In F, not in E, and the module needs something in the manifest | **error** | "`sdk-haptics` is compiled in but its permission is not declared: run `scion add haptics`" |
| **b** | In F, not in E, needs nothing (`clipboard`, `filesystem`) | none | |
| **c** | In E, not in F | **error for a store build**, warning otherwise | "declares `CAMERA` for code that is not in the app" |
| **d** | In R, not in M | error | The merge lost something |
| **e** | In M, not in R | **error** | "`RECORD_AUDIO` has no owner". This catches a leak from any template or library |
| **f** | A restricted permission in M with no written reason | error for a store build | Names Google's declaration form |
| **g** | `enabled` names an unknown module; a usage text without its module | as today | |

- **The skip must go.** Today an empty `[sdk]` returns "nothing to check" (`check.rs:602-604`), which is exactly the broken case. It is right only when F is empty too.
- If Cargo cannot answer, the result is **`Inconclusive`** and blocks a store build. It must not be a pass.
- Rule **f** needs a list with a date and a link for each entry, starting with the photo and video permissions. `[android.permission_reasons]` in `scion.toml` holds the reason.
- The same comparison finds A11's P7 on iOS, with `Info.plist` texts and entitlements in place of permissions. **One rule, two platforms.**

**After that: remove the second switch.** Derive E from F, and let `[sdk]` keep only the texts and the reasons. Then the gap cannot exist. I put the check first because it is small and changes no file format.

**Where the script fits.** `package-android-apk.sh` bypasses all of this. It should take its manifest from the CLI, or print that the result is a probe and proves nothing about permissions.

### 3.3 At run time

A check stops a developer. It does not help a package that was built another way. The runner can read its own declared permissions with `getPackageInfo(.., GET_PERMISSIONS)`:

- **Before** any call that needs a permission, look it up. If it is not declared, return `Blocked(PermissionNotDeclared)`, and in a debug build log the line to add.
- `haptics::impact` returns nothing and `network::status` returns a value that looks real. Both must be able to say so. **`network::status` is the urgent one**: it said "offline" on a phone that was online **[P2]**. "Cannot tell" has to be a possible answer.
- `with_host` drops every Java exception with `.ok()` (`scion-android/src/sdk/mod.rs:150`). A `SecurityException` must become an outcome.

### 3.4 What the `.aar` manifest must not carry

`ScionActivity.aar` holds a copy of the demo app's manifest. I compared the two: identical. `scripts/build-android-runner.sh:64` copies it in.

**Who is affected:** only an app that embeds Scion. Scion's own Gradle path takes `classes.jar` out and leaves the manifest (`gradle.rs:120-133`). No host app has ever been built, so the merge itself is **[inferred]** from Google's merge rules.

| In the file now | Effect on a host | Verdict |
|---|---|---|
| `CAMERA`, `RECORD_AUDIO` | Asks for both, on Play's page too. Play also **hides the app from devices without a camera or a microphone**, because each permission implies the hardware | remove |
| `INTERNET` | Usually there already | remove, and document |
| `MAIN` / `LAUNCHER` filter | A second icon, "Hello Lippie" | remove |
| `VIEW` filter, scheme `scion` | Every host answers `scion://` links | remove |
| `scion.native_lib = hello_lippie` | Loads a library the host does not have | remove. The host sets it |
| `launchMode="singleTask"` | Decides how the host's tasks behave, and can close a purchase screen | remove. The host decides |
| `exported="true"` | Any app can start Scion's screen inside the host | **`false`** |
| `label`, `theme`, `supportsRtl` on `<application>` | Merge conflicts, or the host takes them over | remove |
| `extractNativeLibs`, `enableOnBackInvokedCallback` on `<application>` | **Changes how the whole host is installed and how Back works in it** | remove. The second can go on the activity |
| `versionCode`, `versionName`, `package="com.scion.hello_lippie"` | The library claims to be the demo | `package="dev.scion.runner"` |
| `targetSdkVersion` | The host decides | remove; keep `minSdkVersion` 24 |

What is left:

```xml
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="dev.scion.runner">
    <uses-sdk android:minSdkVersion="24" />
    <application>
        <activity
            android:name="dev.scion.runner.ScionActivity"
            android:exported="false"
            android:enableOnBackInvokedCallback="true"
            android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|uiMode|fontScale|density|keyboard|keyboardHidden"
            android:windowSoftInputMode="adjustResize" />
    </application>
</manifest>
```

- **Two files, two jobs.** The template stays for the probe script. The library gets `library-manifest.xml`. While there is one file, the leak will come back.
- Leave `CAMERA` and `RECORD_AUDIO` out of the template too, and let the script add what a probe needs through `SCION_APK_PERMISSIONS`, which P2 made for that.
- Add `proguard.txt` with keep rules for `dev.scion.runner` (A14).
- **Test:** open the `.aar`, and assert no `<uses-permission>`, no `<intent-filter>`, `exported="false"`, and no attribute on `<application>`. It needs a zip reader and nothing else.
- Rebuilding the `.aar` changes the hash in `scion.lock` (`android_aar_sha256`). **A3 owns the runner**, so this is A3's change.

### 3.5 Where fragments go

`AndroidPluginConfig` has one list for XML, called `activities`, and everything in it lands before `</application>` (`plugin.rs:897-904`). The browser module's `<intent>` goes in through it (`sdk_modules.rs:405`). `aapt2` refuses the result: "unexpected element <intent> found in <manifest><application>" **[P2]**. So `scion-go` should fail to package for Android with its own settings **[inferred: that app was not packaged]**.

**For the browser module the right fix is to delete the fragment.** Google says opening a URL with `startActivity` "doesn't require package visibility", and that no `<queries>` is needed **[Google]**. `scionOpenUrl` does only that, and handles the case where no app answers (`Host:1325-1336`). That repairs the build today, in one line.

**The structure still needs fixing**, because Billing and other libraries do need `<queries>`:

| Element | Parent | Merge rule |
|---|---|---|
| `<uses-permission>` | `<manifest>` | by name. Keep the widest `maxSdkVersion`; drop the limit if anyone needs none |
| `<uses-feature>` | `<manifest>` | by name. `required="true"` wins, as in Google's merger |
| `<queries>` | `<manifest>` | **one block.** Add to it if there is one. Remove duplicates by content |
| `<package>`, `<intent>`, `<provider>` | `<queries>` | an `<intent>` needs exactly one `<action>` |
| `<activity>`, `<activity-alias>`, `<service>`, `<receiver>`, `<provider>`, `<meta-data>` | `<application>` | by name. The same name with different content is an error that names both owners |

- Give `AndroidPluginConfig` three new fields: `queries`, `features`, `components`. Keep `activities` as an old name for `components`, and **refuse** any element in it that does not belong inside `<application>`.
- `<provider>` is allowed in both places and means two things. The field decides.
- `audit_android_manifest` checks that the XML is well formed, not that elements are in the right place (`store_audit.rs:244-324`). Add the table above to it. Then `scion check` finds this without the Android SDK.
- **On the Gradle path Google's own merger does this for libraries.** These rules are for what Scion writes. Rules **d** and **e** then run on the finished package, which is why M must be read back from it.

**Hardware features.** Because `CAMERA` implies a required camera, any app with `sdk-camera` is hidden on Play from devices without one, and `audio` does the same for a microphone **[Google]**. An app that only *offers* scanning loses those users without knowing. The SDK registry should emit `<uses-feature ... required="false">` for each, and let the app say `required = true`.

### 3.6 Tests that prove it

| Test | Tier | Fails today? |
|---|---|---|
| F without E gives an error, for every module that has a permission | headless | yes |
| Empty `[sdk]` with a feature on is not "nothing to check" | headless | yes |
| A member's own `scion.toml` is read when shipping from the root | headless | yes |
| **Each of the 20 modules, enabled alone, gives a manifest `aapt2 link` accepts** | needs the SDK | **yes, for `browser`** |
| All 20 together | needs the SDK | yes |
| A permission with no owner is refused | headless | yes |
| The `.aar` manifest carries nothing of §3.4 | headless | yes |
| Undeclared `haptics` and `network` say so | emulator, P2's probe | yes |

The fourth would have caught the `<queries>` defect on the day it was written. `aapt2 link` takes well under a second for one manifest **[inferred]**, so it belongs in the normal gate where an SDK is installed.

## 4. Where the brief, or an earlier report, was wrong

| Claim | What I found |
|---|---|
| "Registration tokens and rotation" | Deprecated since FCM 25.1.0. The design uses installation IDs |
| "Play Integrity, App Attest's analogue" | In purpose. In mechanism, hardware key attestation is closer |
| A14 and P2: the manifest leak, "confirmed by P2 from `aapt2`" | P2 confirmed it in a **probe packaged by a script**, not in a host that merged the `.aar`. The identical files are confirmed. The merge has never been run |
| P2: "`scion sdk add` sets both" | `scion add` sets one and prints the other |
| A14: passkeys through the platform API first | Google's reference tells apps not to, and does not document the passkey type there |
| A14: `<queries>` must be moved | For the browser module it should be deleted |
| "The 16 KB check now includes the RELRO half" | It does, faithfully to Google's formula. That formula also refuses a library FCM brings |
| "Four capabilities with no platform equivalent" | True. The consequence was not stated: **a ruling of "no androidx in any app" removes all of them** |

## 5. Needs the owner

1. **The androidx ruling, worded for apps and not only for the runner.** Recommended: *the runner bundles none; a plugin may bring it*.
2. **A Play Console account**, personal or organisation. Personal means 12 testers for 14 days before production.
3. **A Firebase project**, for FCM.
4. **Whether to let Scion upload at all**, and if so to the internal track only, as recommended.
5. A phone. Nothing here replaces one.

## 6. Not assessed

Without a Play Console account: acceptance of any package, real purchases, the pre-launch report. Without a phone: hardware keys, biometric sensors, sleep and delivery, 16 KB hardware. Without a build: the size each library adds, whether an adapter compiles, whether SCION016
really refuses the merged dex, which DataStore version Gradle picks. Without the ruling: every row marked "waits".

**Sources used only here:** [`<uses-feature>`](https://developer.android.com/guide/topics/manifest/uses-feature-element) ·
[`<queries>`](https://developer.android.com/guide/topics/manifest/queries-element) ·
[package visibility, use cases](https://developer.android.com/training/package-visibility/use-cases) ·
[manifest merging](https://developer.android.com/build/manage-manifests). Read 29 December 2026.
