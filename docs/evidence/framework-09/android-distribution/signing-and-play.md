# Android: from a signed bundle to Google Play, at HEAD

A13, 2026-12-29. Code read at `07f0bf1`; the commits since `32ec6c7` changed documents only. Nothing was built, signed or uploaded, no keystore was opened and
no Play Console account exists to test against. Companion documents: [credential-and-identity.md](credential-and-identity.md),
[gap-matrix.md](gap-matrix.md).

**Sources.** `file:line` is Scion at HEAD, in `crates/scion-cli/src/` unless a path is given. **[Google]** is Google's documentation, listed at the end. **[recorded]** is an earlier run written down
in `docs/SIGNING_READINESS.md`. **[inferred]** is reasoning nothing here confirmed.

## Summary

- **Building and signing work, on record.** A signed `.aab` was made without Gradle; `bundletool` accepted it, and the APKs made from it all verified **[recorded]**. Nothing has ever been uploaded.
- **Everything after the file is missing.** `--upload` refuses Android (`ship.rs:1764-1766`). There is no code for tracks, rollouts or release status.
- **Scion meets the target API rule today**: it sets 36, which Google has required since 31 August 2026. The number is a constant with no expiry, so next August it will go stale in silence.
- **A new app can have three signing certificates, not one.** Google now signs new apps with a second, quantum-resistant scheme. App links and Google sign-in need **all** the fingerprints. Scion neither generates nor checks the file that lists them.
- **The first upload of a new app cannot be automated.** Google's API only works on an app that already has one package.
- **A personal developer account needs 12 testers for 14 days before production.** This belongs in the owner's plan now, because no engineering shortens it.

## 1. Keys

| Key | Who holds it | If it is lost | What Scion does |
|---|---|---|---|
| **Upload key** | The developer. RSA, 2048 bits or more **[Google]** | Google resets it on request | Signs with it. Never makes one |
| **App signing key** | Google, made by Google by default. RSA 4096 | Not the developer's problem | Nothing. It cannot see it |
| **Quantum-resistant pair**, Android 17 and later | Google. A new classical key **and** an ML-DSA-65 key | as above | **Nothing knows about it** |
| **Debug key** | Every machine, `~/.scion/cache/debug.keystore`, password `android` | Made again | `debug_keystore` (`ship.rs:2923`) |

New apps join Play App Signing automatically, with Google's keys. A developer who wants to keep their own key has to change it **before the first open-testing or production release** **[Google]**. For apps in several stores that is a real decision, and it can be made only once.

### What Scion does well

- A release without a keystore is refused (`ship.rs:2595-2601`).
- Passwords come from the environment or a file, are passed on through the environment, and are refused as arguments (`signing.rs:316-332`, `ship.rs:2783-2832`).
- The finished file is opened and its certificate read back. A debug key is reported as `debug-signed`, whatever the options said (`signing.rs:75-137`).
- A key that expires before 22 October 2033 is reported (`signing.rs:18`, `:121`).
- Scion never says `store-ready` for Android, because only Google knows the upload key and the version codes already used. That is honest and should stay until §4 exists.

### What is missing

| # | Sev. | Gap | Evidence | Fix |
|---|---|---|---|---|
| **S1** | medium | **The key's type and size are not checked.** Google wants RSA, 2048 bits or more. An elliptic-curve key fails inside `jarsigner` with an unclear message, because the algorithm is fixed; a 1024-bit RSA key would sign, and Google would refuse the upload | `ship.rs:2813-2817`; `signing.rs:113-123` | Read them from the certificate that `inspect_android` already has. Report under `missing` |
| **S2** | medium | **Nothing helps with fingerprints** (§3) | no match for `assetlinks` in the tree | A command and a check |
| **S3** | low | Build tools before version 35 fall back to 4 KB alignment with no message | `ship.rs:2853-2854` | Say so, and refuse for a store build |
| **S4** | low | `scripts/package-android-apk.sh` puts the debug password on a command line. It is a fixed, public password | script, lines 119-134 | Leave it. Say in the script that it must never take a real key |

**Do not add a command that creates the upload key.** It is one `keytool` line, the result has to be kept for years, and a tool that makes keys gets blamed for losing them. `scion doctor` can print the line.

## 2. The package formats

| | `.apk` | `.aab` |
|---|---|---|
| Built by | `aapt2` + `zip` + `zipalign -P 16` + `apksigner` (`android_package.rs:79-140`, `ship.rs:2840-2876`) | `aapt2 --proto-format` + `bundletool` 1.18.3, pinned by hash + `jarsigner` (`aab.rs:42-52`, `ship.rs:2879-2892`) |
| Checked by | `apksigner verify`, SCION016 | `bundletool validate`, SCION016 on the bundle **and on the APKs made from it**, a full `jarsigner -verify` (`aab.rs:57-80`, `signing.rs:87-101`) |
| For | Direct installation, other stores | Google Play. The production stage refuses an `.apk` (`release.rs:556-561`) |

**The version code** comes from `--build-number`, which defaults to 1 (`ship.rs:393`) and accepts any 32-bit number. Google's highest is 2,100,000,000 **[Google]**. Scion does not check that, and cannot know the last one used without the API. It says so under `unproven` (`signing.rs:69`).

**Outside Google Play.** Since 30 September 2026, Android itself checks that an app's developer is verified, for apps from participating stores in Brazil, Indonesia, Singapore and Thailand; the rest of the world follows in 2027 **[Google]**. An app
published on Play is registered automatically in nearly every case. **A Scion user who only hands out `.apk` files will need to register**, and the documentation does not mention it.

## 3. Three certificates, and the things that depend on them

Google's page is explicit: an app with quantum-resistant signing has three keys, and "you must copy the fingerprints for three keys and register each of them" with other services **[Google]**.

| Depends on a fingerprint | What fails if one is missing |
|---|---|
| **App links** (`assetlinks.json`) | `https` links open the browser on some phones and the app on others, by Android version **[inferred]** |
| **Passkeys** | The same file is required. Creation fails |
| **Sign in with Google**, Maps, other keys restricted by app | Fails for the phones whose key is not registered |

Scion writes `autoVerify` link filters for every host in `[links]` (`links.rs:125`), so an app **already depends on this file**, and nothing mentions it. A developer who runs `keytool` on the upload key and publishes that value gets a file that never matches, which is Google's own warning on the subject.

**Proposal: `scion links verify`.** It reads the hosts from `scion.toml`, fetches each `/.well-known/assetlinks.json`, and checks the content type, the package name and the relations. It takes the expected fingerprints from `[android] signing_fingerprints`, which the owner copies from Play Console once. **Only a
public file is read.** Outcomes: `Passed`; `Failed` with the difference; `Blocked` when no fingerprints are configured; `Inconclusive` when only one is listed, because the app may have three.

## 4. Uploading, tracks and rollouts

### The tracks

| Track | Name in the API | Who | Notes **[Google]** |
|---|---|---|---|
| Internal | `qa` | up to 100 people, by email | Ready within minutes. May skip review |
| Closed | the name you gave it; `alpha` is the first | lists or groups | **12 people, 14 days without a break,** before a personal account made after 13 November 2023 can publish |
| Open | `beta` | anyone | Needs production access first |
| Production | `production` | everyone | Percentage rollout for **updates**, and by country |

Someone who joins the internal test stops receiving the closed and open ones.

### What the API can do

```
edits.insert ─► edits.bundles.upload ─► edits.tracks.update ─► edits.validate ─► edits.commit
     (nothing below is visible to anyone until the commit) ──────────────────┘
```

Four limits decide the design **[Google]**:

1. **The app must already have a package.** The first upload is by hand. So are the legal declarations and un-publishing.
2. **One open edit per account.** Starting a new one silently cancels the old one. So does anyone who saves something in Play Console.
3. **By default a commit cancels a review that is under way** and starts another. Use `changesInReviewBehavior=ERROR_IF_IN_REVIEW`, always.
4. A rollout never grows by itself. Someone sends each new percentage. Halting it stops new downloads; **people who have the bad version keep it**. There is no way back, only a newer version code.

### Proposal

| Command | Does | Needs a person? |
|---|---|---|
| `scion ship --platform android --upload --track internal` | insert, upload, assign, validate, commit | **Yes**, `--upload` on that command line |
| `... --track <closed name>` | the same | Yes |
| `... --track production` | creates the release as a **`draft`** and stops | A person presses the button in Play Console |
| `scion ship --platform android --validate-upload` | everything **except** the commit, then deletes the edit | Yes: it cancels other open edits |
| `scion release status` | reads tracks, percentages and version codes | No |

- **`store-ready` for Android** then has a meaning: `edits.validate` accepted this exact file, by hash. That is the counterpart of Apple's `altool --validate-app`. Until I or anyone has run it, what it really checks is unknown; Google's page says only "Validates an app edit".
- **Raising a percentage, halting and completing a rollout should not be in Scion at first.** Halting is urgent and the console does it in two clicks. Raising is exactly what must not be automatic.
- **The credential** is a service account invited in Play Console. Give it release rights for testing tracks only, and none for money. The one that reads purchases ([play-billing-contract.md](../commerce/android/play-billing-contract.md) §7) must be **another account**, kept on the server.
- It is given as `SCION_PLAY_SERVICE_ACCOUNT_FILE`, as the passwords are now. Never in `scion.toml`.
- No Google library is needed: a signed JWT, a token, and five requests. `build_asc_jwt_unsigned_payload` (`ship.rs:1654`) shows the pattern for Apple.

### What must need a person

| Action | Why |
|---|---|
| Anything that uses `--upload` | It publishes to people |
| Production: the first release, every percentage, the end of the rollout | It cannot be taken back |
| Choosing Google's key or your own | Only once |
| Resetting the upload key, or upgrading the signing key | Affects every later version. Google allows one upgrade a year |
| Content rating, data safety, target audience, permission declarations, financial features | Legal statements by the developer |
| Prices, products, refunds | Money |
| Inviting users or service accounts | Access |
| Testers' email addresses | Other people's personal data |

An agent may build, check, read a status and prepare. **It never holds a credential that can commit.**

## 5. Rules with a date

| Rule | Date **[Google]** | Scion |
|---|---|---|
| New apps and updates target API 36 | 31 August 2026. An extension ran to 1 November 2026, now over | **Met**: 36 everywhere (`store_audit.rs:18`, `ship.rs:1542`, `gradle.rs:169`, `:174`) |
| Existing apps target API 35 to stay visible to new users on newer phones | 31 August 2026 | Met |
| **The next one: probably API 37** | probably August 2027 **[inferred from the yearly pattern; not announced on the page I read]** | A constant with a comment. Add a date after which `scion doctor` warns that it needs checking |
| Edge-to-edge | Enforced at target 35 on Android 15. **At target 36 on Android 16 the opt-out no longer works** | Met by design, see below |
| 16 KB pages | Updates that fail are blocked from **1 February 2027** | Mostly met, §6 |
| Photo and video permissions | Since 28 May 2025 | **Broken** by `photos` and `media-library` (A14, finding 1) |
| `READ_CONTACTS`, for target 37 | 27 January 2027 | Not used |
| Billing Library 8, then 9 | 31 August 2027, 2028 | None used |

**Target 36 changes two more things.** `onBackPressed` is no longer called on Android 16; Scion uses the new callbacks (`ScionActivity.java:83-133`). And on screens 600dp wide or more, a locked orientation is **ignored**; `sdk::system_ui::set_orientation` returns nothing and its documentation does not say so.

**Edge-to-edge.** The runner makes the bars transparent and sends the insets to Rust (`ScionHost.java:632-700`). P2 measured both safe-area insets as exact on an API 36 emulator, and found the **keyboard inset wrong**: 430 pixels of the screen stay hidden while typing. A14 found that the display cutout is not read
(`ScionHost.java:686`). Google names cutouts as something to handle for this rule. On a phone with a side cutout in landscape, content can sit under it **[inferred]**.

## 6. 16 KB pages: what is checked now, and what is not

**Checked** on Scion's own library and on every library in the finished package (`ship.rs:64-182`, `release_audit.rs:146`):

1. Every load segment is aligned to 16 KB.
2. **New in `228e91a`:** RELRO ends on a 16 KB boundary, or exactly at the end of its load segment.

I ran rule 2 over Google's four published examples. It agrees with all of them ([relro-datastore.txt](../commerce/android/data/relro-datastore.txt)).

**Not checked, or not right:**

| # | Gap | Weight |
|---|---|---|
| 1 | **A library that is probably safe is refused.** DataStore 1.1.7, which FCM brings, ends RELRO *past* its load segment, with nothing writable near. Rule 2 wants equality. See [fcm-contract.md](../commerce/android/fcm-contract.md), F1. **Keep the strict rule, because it is Google's wording**, and raise the dependency. Improve only the message: say that it is a vendor's library and name the archive. "Rebuild with" is no help for a file you did not build | medium |
| 2 | **Scion does not pass `common-page-size`.** With NDK r27 or older the app's **own** library would end RELRO on a 4 KB boundary and fail rule 2. The error tells the developer to add the flag; `ANDROID_16KB_LINK_FLAG` could simply include it (`ship.rs:44`). This Mac has r28 and r30, so nobody here sees it | medium |
| 3 | **The bundle's own alignment setting is not read.** Google's check is `bundletool dump config`, looking for `PAGE_ALIGNMENT_16K`. The pinned version passed by hand **[recorded]**. A developer's own `BUNDLETOOL_JAR` is not checked | low, because the libraries are compressed: `extractNativeLibs="true"` (`ship.rs:1552`) |
| 4 | **`scion dev` builds are not checked.** `build_debug_apk` passes the flag but never runs the check (`android_package.rs:167-178`) | low |
| 5 | **Code that assumes 4,096** cannot be seen by reading headers | unknown |
| 6 | **Nothing has run on a 16 KB system.** Google offers emulator images for it | **the real proof is missing** |

Compressed libraries avoid the zip alignment rule, at a price Google states: they are unpacked at installation, so the app takes more room. That is a choice to revisit with a size measurement, not a defect.

## 7. The pre-launch report

After an upload Google installs the app on several of its phones, crawls it for some minutes, and reports crashes, performance and accessibility problems **[Google]**. For a framework with no physical Android phone it is the **first run on real hardware anyone will see**, at no cost.

| | |
|---|---|
| Fits Scion | One launcher activity. Real Android views, so the crawler and the accessibility scan have something to read; P2 saw them in the accessibility tree |
| Give it | Up to three deep links, a test login, and a Robo script. `[links]` could supply the first |
| It cannot do | Buy anything **[Google]**. Probably not sign in with a passkey **[inferred]**. The phones are in the United States |
| Risk | An app that checks for a genuine phone may lock it out |
| Read it as | Its result is `Inconclusive` when it does not arrive. **A clean report is not "passed on hardware"**: it is a few minutes of tapping |

It has no place in the CLI: the documentation I read describes it in Play Console only.

## 8. Order of work

1. S1 and `common-page-size`. Small, no account needed.
2. `scion links verify`, and a documentation page on the three fingerprints.
3. A run on a 16 KB emulator image, when the emulator is free.
4. **The owner:** a Play Console account, and a decision on personal or organisation. Then one manual upload to the internal track.
5. `--upload --track internal` and `scion release status`. Not before 4, because nothing could test them.

## Sources and limits

**Google, read 29 December 2026:** [Play App Signing](https://support.google.com/googleplay/android-developer/answer/9842756) ·
[signing](https://developer.android.com/studio/publish/app-signing) ·
[target API policy](https://support.google.com/googleplay/android-developer/answer/11926878) ·
[target API guide](https://developer.android.com/google/play/requirements/target-sdk) ·
[testing tracks](https://support.google.com/googleplay/android-developer/answer/9845334) ·
[testing for personal accounts](https://support.google.com/googleplay/android-developer/answer/14151465) ·
[staged rollouts](https://support.google.com/googleplay/android-developer/answer/6346149) ·
[pre-launch report](https://support.google.com/googleplay/android-developer/answer/9842757) ·
[edits](https://developers.google.com/android-publisher/edits) ·
[tracks](https://developers.google.com/android-publisher/tracks) ·
[commit](https://developers.google.com/android-publisher/api-ref/rest/v3/edits/commit) ·
[validate](https://developers.google.com/android-publisher/api-ref/rest/v3/edits/validate) ·
[API access](https://developers.google.com/android-publisher/getting_started) ·
[version codes](https://developer.android.com/studio/publish/versioning) ·
[16 KB pages](https://developer.android.com/guide/practices/page-sizes) ·
[Android 15 changes](https://developer.android.com/about/versions/15/behavior-changes-15) ·
[Android 16 changes](https://developer.android.com/about/versions/16/behavior-changes-16) ·
[asset links](https://developer.android.com/training/app-links/configure-assetlinks) ·
[developer verification](https://developer.android.com/developer-verification) ·
[photo and contact permissions](https://support.google.com/googleplay/android-developer/answer/14115180).

The deadlines for API levels are on two Google pages that agree. The internal track's API name, `qa`, is on one page only.

**Cannot be assessed without a Play Console account:** whether Google accepts any Scion package; what `edits.validate` checks; the pre-launch report; review times; whether the app's name and icon are acceptable. **Without a phone:** everything in §6, rows 5 and 6, on real 16 KB hardware.
