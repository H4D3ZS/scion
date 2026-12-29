# Android native libraries: what Scion has, and what each would take

A14, 2026-12-29. Code read at `431a793`; line numbers are for that commit. Nothing was built or run. P2 is checking the Java
bodies on the emulator now, and its results are not used here. Companion documents: [apple.md](apple.md),
[interop.md](interop.md).

## Summary

- **Most of this list needs no androidx.** The platform has its own passkey, biometric, job, widget, back, photo picker, health,
  Bluetooth, NFC, sensor and location APIs. Only four rows have no platform equivalent: Play Billing, Firebase
  Cloud Messaging, Google Maps and ML Kit.
- **Today an app cannot add any Maven library, even with Gradle installed.** Plugins declare Maven coordinates and Scion throws them away. See
  [interop.md](interop.md) §1.
- **androidx is not a small addition.** Every library below that uses Kotlin brings the Kotlin standard library, whose archive alone is about six times the
  size of the whole Scion runner (`classes.dex`, 262,452 bytes).
- **Two defects can block a release:** the photos module asks for a permission Google Play restricts (finding 1), and turning on the
  browser module should break the Android build (finding 2, not run).
- **Remote push on Android has a socket with nothing behind it** (finding 3).

## What adding a library costs here

| Path | What it does with a library | Evidence |
|---|---|---|
| Direct, no Gradle (`scion dev`, `scion ship`) | Copies exactly one `classes.dex`: the runner's. No second dex, no library resources, no manifest merge. A pinned `.aar` is ignored in `dev` | `android_package.rs:114-140`, `:182-184` |
| Staged, with Gradle (`scion ship --stage`) | Takes the `.aar` files that plugins pin, from a folder. **No transitive dependencies**: Gradle's own guide says flat folders do not support POM metadata. **No shrinking**: R8 is not turned on | `gradle.rs:62-64`, `:186-188`, `:160-193` |

So the honest cost of the first androidx library is a new packaging step, and only after that its size. Adding a small Maven resolver
to the direct path is the wrong answer: it would mean resource merging, manifest merging and dexing as well. That is Gradle's job.

**Version limits of the generated Gradle project.** It uses Android Gradle Plugin 8.10.1, `compileSdk` 36 and `minSdk` 24 (`gradle.rs:15`,
`store_audit.rs:16-18`). From the published archives ([data/aar-metadata.txt](data/aar-metadata.txt)):

- `androidx.core` 1.20.0, the current one, needs `compileSdk` 37 and plugin 9.1.0. **It cannot be used.** Older versions can.
- Health Connect's client needs `minSdk` 26. Scion's is 24.
- The current plugin is 9.5.3.

**About the sizes.** "Closure" is the library plus everything it depends on, as compressed downloads. I resolved it from the published POM files with
[data/maven-closure.py](data/maven-closure.py), taking the highest version of each. It is an upper bound: shrinking removes much of it, and libraries share the
same base. It is **not** the growth of an APK, which I could not measure. Full output:
[data/maven-closures.txt](data/maven-closures.txt).

## Catalogue

**State** is one of verified · partial · defective · missing · delegated · unsupported. **Tier** is the highest evidence on record. `Host` is
`ScionHost.java` in the runner; `sdk` is `crates/scion-android/src/sdk/mod.rs`, and `platform/` is `crates/scion-platform/src/`.

| Library | State · tier | In Scion today | Platform API instead? | Min API | Permission or key | Library closure | What it would take |
|---|---|---|---|---|---|---|---|
| Google Play Billing | missing | Catalogue `play-billing` pins 8.3.0 (`catalog.toml:101`), accepted for new apps until 31 Aug 2027 | **None.** The library is the only route | 23 | `BILLING`, merged by the library | 9.2.1: 8.0 MB, 47 files | The Maven path, then a Java adapter. A13 owns the design. See finding 7 |
| Firebase Cloud Messaging | **defective** · code-read | `push::register` returns an error, honestly; the FCM socket is dead (finding 3) | **None** on Google devices | 24 | `POST_NOTIFICATIONS`, and Firebase keys as string resources | 26.0.3: 9.2 MB, 74 files | Maven path, a messaging service, and starting the installed transport |
| Credential Manager, passkeys | missing | Catalogue `passkeys` | **Yes, from API 34:** `android.credentials`. Below that only the library | 34, or 23 with the library | asset links file on the server | 1.6.0 with Play provider: 10.8 MB | Platform API first and "unsupported" below 34. Add the library only if an app needs older phones |
| Biometrics | partial · code-read | Platform `BiometricPrompt` (`Host:1442`) | **Yes**, in use | 28 to prompt, 29 to query | `USE_BIOMETRIC` | 1.4.0: 7.7 MB, not needed | Bind a Keystore key to the prompt (`CryptoObject`); today it only says yes |
| Android Keystore | partial · headless, on a desktop JVM | AES-256-GCM key, values in private preferences (`ScionSecureStorage.java:32-97`) | **Yes**, in use | 23 | none | none | Say what happens when the key is lost. `StrongBox` and user-authentication flags are absent |
| WorkManager | missing | No background work of any kind | **Yes:** `JobScheduler`. It lacks chained work, and long or periodic jobs need care across versions | 21 | `RECEIVE_BOOT_COMPLETED` for jobs that survive a restart | 2.12.0: 7.7 MB, plus 5 manifest components | One `JobService` class in the runner and a manifest entry. No library |
| CameraX | delegated to Camera2 · code-read | Preview, photo, torch, zoom, QR frames (`ScionCamera.java`). Movies unavailable (`Host:1890`) | **Yes**, Camera2 in use | 21 | `CAMERA` | view 1.7.0: 12.0 MB | Finish recording on Camera2. CameraX mainly buys fixes for odd phones, so revisit after device testing |
| Media3 | delegated to `MediaPlayer`, `VideoView` · code-read | `Host:1709`, `:1915`. Mute does nothing (A1's N9) | Partly. No good DASH, adaptive quality or caching | 1 | none | player 1.11.2: 8.2 MB; session 10.1 MB | Fix mute on `MediaPlayer`. Media3 only for streaming apps, as a plugin |
| Photo Picker | **defective** · code-read | `ACTION_GET_CONTENT`, a general file chooser (`Host:1818-1832`) | **Yes:** `ACTION_PICK_IMAGES` | 33, and 30 with the R extension 2 | **none** | none needed | Send the picker intent where it exists, else the present one. Drop the permission (finding 1) |
| Lifecycle, SavedState | missing | No `onSaveInstanceState` in the runner. Rust has its own lifecycle events | **Yes**, the activity callbacks | 1 | none | 4.3 MB and 6.4 MB | Save the encoded navigation state in the bundle. A7 owns it. The library solves a problem Kotlin apps have |
| Predictive back | partial · compiled | `OnBackAnimationCallback` with progress (`ScionActivity.java:83-133`) | **Yes**, in use | 34; plain callback 33 | manifest flag, set | none | A recorded run of the gesture |
| Room | delegated to `rusqlite` · headless | `sdk::sqlite`, versioned migrations (`platform/storage.rs`) | SQLite is bundled | — | none | 5.0 MB | Nothing. Room generates Kotlin at build time and gives a Rust app nothing |
| DataStore | delegated to `storage::kv` · headless | One JSON file, replaced in one step (`platform/storage.rs:1-6`) | Not needed | — | none | 6.8 MB | Nothing |
| Location | partial · code-read | Platform `LocationManager` (`Host:1485-1590`) | **Yes**, in use | 1 | fine and coarse | Play services 21.4.0: 6.3 MB | Finding 5. Fused location saves battery and works better indoors; an optional plugin, not a default |
| Maps | missing | Reachable through `platform_view` once the library can be added | **None** | 23 or so | API key in the manifest | 20.1.0: 2.4 MB, 21 files | Maven path, then a slot. Needs a phone with Google services. **Not the same as MapKit**; do not merge the two |
| Bluetooth LE | missing | Catalogue `ble` | **Yes** | 21 | `BLUETOOTH_SCAN` and `_CONNECT` from 31, location before | none | Runner class with callbacks. High event rate; see interop §2 |
| NFC | missing | Catalogue `nfc` | **Yes** | 9 | `NFC` | none | Reader mode on the activity |
| Sensors | missing | Only the DevTools shake detector (`ScionDevtools.java:73`) | **Yes** | 3 | none for most | none | Runner class. Batch the samples, do not send one call per reading |
| Health Connect | missing | Catalogue pins an alpha (`catalog.toml:3618`) | **Yes, from API 34:** part of the system. Older phones need a separate app | 34 | one permission per data type, a policy screen, and a Play declaration | 1.1.0: 10.6 MB, `minSdk` 26 | Platform API and "unsupported" below 34. **Do not merge with HealthKit** |
| ML Kit | missing | QR is decoded in Rust (`platform/qr.rs`) | **None** for text recognition | 21 or so | none | text, bundled: 27.3 MB; via Play services: 9.0 MB | A plugin when an app needs text. Its licence is Google's ML Kit terms, not open source |
| LiteRT | missing | nothing | None | 21 or so | none | 2.5.0: 15.0 MB, with native libraries | A plugin. Its `.so` files must pass the 16 KB check, including finding 4 |
| Home screen widgets | unsupported on both paths | nothing | **Yes:** `AppWidgetProvider` with `RemoteViews`. Glance would add 14.6 MB and all of Compose | 3 | none | none needed | A receiver class in the runner, one generated layout, and data written by Rust. **Unlike iOS, this needs no second build target** |
| Edge-to-edge | partial · emulator, incidentally | Transparent bars, insets sent to Rust (`Host:632-700`) | **Yes**, in use | — | none | none | Add the display cutout: only the system bars are read (`Host:686`) |
| 16 KB pages | partial · headless | Linker flag, ELF check, 16 KB zip alignment (`ship.rs:44`, `:62-157`, `:2822`) | — | 35 | none | none | Finding 4 |

"Or so" marks a figure I did not look up.

## Findings

Severity is my judgement. All are read from the code, and none was run.

1. **The photos module requests a permission Google Play restricts** (high, store policy). `photos` declares `READ_MEDIA_IMAGES`, and `media-library` declares that
   and the video one (`sdk_modules.rs:138`, `:155-156`). Google allows them only when a system picker cannot
   do the job, asks for a declaration, and has enforced it since 28 May 2025. Neither module needs them. The chooser grants access to what the user picks,
   and saving a new file to `MediaStore` has needed no permission since Android 10. The Rust documentation says as
   much ("Neither picker needs a library permission", `platform/sdk/photos.rs:3-4`), and a comment names the photo picker that the Java does not use (`sdk:1288`). **Fix:**
   remove both permissions and send `ACTION_PICK_IMAGES`.
   Separately, a failed call is reported as an empty choice, the same as a cancel (`sdk:1345`).

2. **Enabling the browser module puts an element in the wrong place** (high if confirmed). Its `<queries>` entry is stored as an activity
   (`sdk_modules.rs:310`, `:405`) and merged inside `<application>` (`plugin.rs:876-903`), with no `<queries>` around it. No code writes a
   `<queries>` element anywhere. Google says AAPT2 answers a misplaced element with "error: unknown element". So the Android
   build should fail at `aapt2 link` **[inferred]**. `apps/scion-go` turns this module on. **One packaging run settles it.**

3. **The Android push transport is never started** (high for push). The documentation says `register` fails "until a `RemotePushProvider` is
   installed" (`platform/sdk/push.rs:11-12`). `install_remote` stores the provider (`:133`), but `register` only ever asks the local backend (`:219-226`), and on Android that
   always returns an error (`sdk:404-411`). Nothing calls `RemotePushProvider::start`. An app that writes a correct FCM driver and installs it still gets the
   error. **Fix:** have `register` start the installed transport.

4. **The 16 KB check misses half of the current rule** (medium). Google now also requires the read-only relocation segment (RELRO) to end on a 16 KB boundary or fill
   its load segment. Otherwise the app crashes on a 16 KB phone. `verify_elf_16kb_alignment` reads only load alignment (`ship.rs:138-150`). **Scion's own libraries
   are fine:** I read the headers of nine release `.so` files already on this Mac, from three apps, and all nine
   comply. The gap matters for vendor libraries, and for a developer with NDK r27 or older, where Google also asks for
   `common-page-size=16384`, which Scion does not pass. Google blocks updates that fail from **1 February 2027**.

5. **Location and notifications never say "not asked yet"** (medium). Both return "denied" when the user was never
   asked (`Host:1493-1497`, `:1057-1064`). The general permission call gets it right (`Host:932-941`). An app that follows the
   returned value sends new users to Settings instead of showing the prompt.

6. **A delayed notification is lost if Android stops the app** (medium). `schedule_local` uses a timer inside the process (`Host:963-1021`). On iOS the system holds
   the schedule. The same call therefore means two different things, and the documentation does not say so. Google's guidance is
   `AlarmManager` for work "outside the lifetime of your application". **Fix:** an inexact alarm and a receiver, both platform APIs.

7. **The activity's launch mode conflicts with purchases** (medium). The manifest sets `singleTask` (`ship.rs:1525`). RevenueCat requires
   `standard` or `singleTop`, and says other values can cancel a purchase when the user leaves to approve it. Google's own billing guide, as far as I
   read it, does not mention this. Decide before billing work starts, because deep links depend on the current mode.

## Suggested order

1. Findings 1 to 3. They are small and need no new dependency.
2. The Maven path through Gradle, with Play Billing as the proof ([interop.md](interop.md) §3).
3. `JobScheduler`, exact scheduling of notifications, and a widget receiver: three small classes in the runner, no library.
4. Everything else when an app asks.

**Do not add androidx to the runner.** Every app would pay for it, and nothing here needs it by default.

## Sources and limits

**Read in the code:** every `file:line`. **Official pages, read 29 December 2026:**
[16 KB pages](https://developer.android.com/guide/practices/page-sizes) ·
[billing versions](https://developer.android.com/google/play/billing/deprecation-faq) ·
[photo and video permissions policy](https://support.google.com/googleplay/android-developer/answer/14115180) ·
[photo picker](https://developer.android.com/training/data-storage/shared/photo-picker) ·
[`MediaStore`](https://developer.android.com/reference/android/provider/MediaStore) ·
[AAPT2](https://developer.android.com/tools/aapt2) ·
[alarms](https://developer.android.com/develop/background-work/services/alarms) ·
[Health Connect](https://developer.android.com/health-and-fitness/guides/health-connect/develop/get-started) ·
[FCM](https://firebase.google.com/docs/cloud-messaging/android/client) ·
[Gradle repositories](https://docs.gradle.org/current/userguide/supported_repository_types.html) ·
[RevenueCat for Android](https://www.revenuecat.com/docs/getting-started/installation/android). Platform API levels come from the class reference. Versions, sizes and licences come from Google Maven and
Maven Central. **From general knowledge:** the comparisons of `JobScheduler` with WorkManager, Camera2 with CameraX, `MediaPlayer` with
Media3, and fused with platform location; the Bluetooth, NFC and boot permissions.

**Not assessed:** whether any Java body works (P2); APK growth after shrinking; behaviour on phones without Google services; vendor
libraries' 16 KB compliance.
