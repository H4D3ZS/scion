# The 150 catalogue entries against the bridge

A14-bridge, 2026-12-29. The catalogue is the one on `wip/a14-bridge` at `4549633`, after the corrections in §3.
Nothing was built or run when this was written; the generator and the catalogue's own tests have run since
(see [design.md](design.md), *Built*), and no entry has run against its service or SDK. The table and every count come from [data/audit.py](data/audit.py), which reads the
catalogue; the judgements are in that file by slug. The design is in [design.md](design.md).

## 0. Since this audit: the judgements are in the catalogue

Step 5b of the integration map moved what `data/audit.py` knew by slug into `crates/scion-plugin/catalog.toml`
itself, as the lines `delegated_to`, `unsupported`, `defects` and `note`, and into `PluginEntry::standing()`.
`scion plugin info`, `search` and `add` say it, and a test holds the counts. Three numbers below changed on the
way, each by a decision:

| | Audit | Catalogue now | Why |
|---|---|---|---|
| defective | 27 | **26** | The four wrong tiers are corrected. RevenueCat and OneSignal name the vendor's library, with the coordinates A14 resolved. RevenueCat had no other defect and is *missing* now. OneSignal still sets `aps-environment`. Adapty and Qonversion no longer name Play Billing as if it were theirs, and are defective for a new reason: nobody looked up their coordinates |
| delegated | 14 | **13** | `universal-links` is not marked. The router receives a universal link when it arrives, but nothing else writes the associated-domains entitlement into a build, and refusing the entry would take away the one way to get it. It is *missing*, with a note that says both |
| missing | 67 | **69** | RevenueCat and `universal-links`, from the two rows above |

`verified` 0, `partial` 40 and `unsupported` 2 are as they were: 0 + 40 + 26 + 69 + 13 + 2 = 150.

**One more change, with the Android step (`885b32f`):** the framework has background tasks itself now
(`sdk::background_tasks`, with a job service in the runner), so `background-tasks` is *delegated*. And with the motion step (`9852e03`) `lottie` and `rive` have a view
and calls with types, so they are no longer defective and are *missing* their adapters like the rest. The
catalogue now: 0 verified, 40 partial, 24 defective, 70 missing, 14 delegated, 2 unsupported. The test and
the README carry those numbers.
**The 14 delegated and 2 unsupported entries, which the first summary to the owner left unclassified, have an
explicit disposition now**: 13 delegated and both unsupported are refused by `scion plugin add` with the reason,
and the fourteenth is the one explained above. The notes of §5 are `note` lines of their entries.

## 1. Summary

- **None of the 150 is verified.** No entry has been run against its service or its SDK, on any device.
- **None of the 111 native entries has an adapter.** `secure-storage` needs none: both hosts have its native half.
- Before this work all 111 failed the same way, with "not linked". Now each has one table in Rust, Swift and Kotlin,
  and says which method is missing. That is honest. It is not a working plugin.
- **Fourteen entries repeat something the framework has.** Use the `sdk::*` module, and do not write a second one.

| State | Entries | Means |
|---|---|---|
| verified | 0 | ran against the real thing, with evidence |
| partial | 40 | 39 HTTP clients, tested only against a mock that the same generator writes; and `secure-storage` |
| defective | 27 | the entry itself is wrong, by a code in §2. An adapter would inherit the mistake |
| missing | 67 | the contract is there and nobody has written the native half |
| delegated | 14 | a module of the framework does it |
| unsupported | 2 | needs an iOS app extension, which no Scion build makes |

## 2. What the codes mean

| Code | Entries | Finding |
|---|---|---|
| **V** | 13 | **Maps, animations, video calls and PDF pages have nothing to look at.** The entries offer calls such as `set_camera` and no native view. The contract can now declare one; the entries do not yet |
| **E** | 7 | A literal `aps-environment`. It must come from the profile, and adding such a plugin silently decides a store build (A11). Removing it is right only once the signer writes it |
| **K** | 6 | `FIREBASE_API_KEY` as a secret read at run time. It is no secret, and Firebase starts on Android before Rust could hand it over (A13) |
| **T** | 4 | Vendor SDKs listed as operating-system frameworks, with "0 KB". On Android three of them name Play Billing and not the vendor's library |
| **S** | 1 | The library needs Android 8, Scion supports 7 |
| P | 13 | A placeholder such as `example.com` that must be replaced. `scion plugin add` says so, so it is no defect |

## 3. Corrected here

| Entry | Was | Is |
|---|---|---|
| `storekit2` | Five untyped calls, and **no way to finish a transaction** | Typed. `finish_transaction` and `unfinished_transactions`; a purchase waits without a deadline |
| `play-billing` | No `consume`: a consumable could be sold once | `consume_purchase` |
| `lemon-squeezy` | Unlocked software with licence keys on iOS, against guideline 3.1.1 | Android and web |
| `secure-storage` | **`set_item`, `get_item`, `delete_item`. The built-in client has `set`, `get`, `delete`, and no host linked it.** Asked for Face ID and never used it | The client's names, built in, no permission |
| `device-attestation` | Development phones wrote into Apple's production fraud metrics | No environment |
| `background-tasks` | Shipped `com.example.app.refresh` as a task identifier | The app adds its own |
| `device-power` | Asked for `WAKE_LOCK`, which keeping the screen on does not need | Typed, no permission |
| every mock | An unscripted purchase answered `{"ok": true}` | *Not executed*, with the code `unscripted` |
| all 52 of tier C | No adapter template at all: a vendor's SDK knows nothing of Scion | As tier B |

**Left for a decision:** the four wrong tiers. A test states the tiers "exactly as the catalog was specified", and generated
documents print them. RevenueCat and OneSignal have verified coordinates
([interop.md](../native-libraries/interop.md) §5); Adapty and Qonversion do not.

## 4. What the 111 need

| On iOS | Entries | |
|---|---|---|
| Vendor SDK, with a Swift adapter | 52 | Xcode resolves the package. No Scion build does that yet |
| Objective-C or C API of the system | 46 | A Swift adapter works. So would `objc2` in the framework, with no Swift at all |
| Swift-only API of the system | 4 | `storekit2`, `apple-fm`, `device-translate`, `ar-view` for RealityKit. **Only a Swift adapter will do** |
| Swift, and an app extension | 2 | `live-activities`, `home-widgets` |
| A C library, linked from Rust | 3 | `llama-cpp`, `whisper-cpp`, `sqlite-vec`. The bridge is the wrong tool for these |
| Nothing | 2 | `sqlite-local`, `secure-storage` |
| Not on iOS | 2 | `play-billing`, `health-connect` |

| On Android | Entries | |
|---|---|---|
| Vendor library | 37 | Maven, so Gradle |
| Google library: Play, Firebase, ML Kit | 26 | Maven. One of them also takes androidx |
| Platform API only | 21 | Nothing to add to the app |
| androidx | 13 | Seven, marked `*`, could use the platform instead on newer versions |
| A C library | 3 | As on iOS |
| Not on Android | 11 | |

## 5. The native entries

iOS: **O** Objective-C or C, **A** Swift only, **X** extension, **C** a C library. `*` the platform has its own API from some
version on. Codes as in §2.

| Entry | Tier | State | iOS | Android | Found | Note |
|---|---|---|---|---|---|---|
| `revenuecat` | B | defective | vendor | google | T |  |
| `stripe` | C | missing | vendor | vendor | P | Hosted checkout needs no plugin (A10) |
| `storekit2` | B | missing | A | - |  | Typed; finish and unfinished added |
| `play-billing` | B | missing | - | google |  | consume added. Needs types and A13's contract |
| `adapty` | B | defective | vendor | google | T |  |
| `superwall` | C | missing | vendor | vendor |  |  |
| `qonversion` | B | defective | vendor | google | T |  |
| `paypal-braintree` | C | missing | vendor | vendor |  |  |
| `adyen` | C | missing | vendor | vendor | P |  |
| `square-inapp` | C | missing | vendor | vendor | P |  |
| `razorpay` | C | missing | vendor | vendor |  |  |
| `plaid` | C | missing | vendor | vendor |  |  |
| `apple-auth` | B | missing | O | androidx |  |  |
| `google-auth` | B | missing | O | androidx+google |  |  |
| `passkeys` | B | missing | O | androidx* | P |  |
| `auth0` | B | missing | O | androidx |  |  |
| `firebase-auth` | C | defective | vendor | google | K |  |
| `oidc-appauth` | B | missing | O | androidx |  |  |
| `facebook-login` | C | missing | vendor | vendor | P |  |
| `oauth-social` | B | missing | O | androidx |  |  |
| `kyc-persona` | C | missing | vendor | vendor |  |  |
| `firestore` | C | defective | vendor | google | K |  |
| `firebase-rtdb` | C | defective | vendor | google | K |  |
| `powersync` | C | missing | vendor | vendor |  |  |
| `sqlite-local` | B | delegated | none | platform |  | `sdk::sqlite` |
| `sqlcipher` | C | missing | vendor | vendor |  |  |
| `aws-amplify` | C | missing | vendor | vendor |  |  |
| `apns` | B | delegated | O | - | E | `sdk::push` |
| `fcm` | C | defective | vendor | google | K E | Needs a newer DataStore for 16 KB pages, and a service class (A13) |
| `onesignal` | B | defective | vendor | vendor | T E |  |
| `braze` | C | defective | vendor | vendor | E |  |
| `clevertap` | C | defective | vendor | vendor | E |  |
| `local-notifications` | B | delegated | O | androidx* |  | `sdk::push` |
| `live-activities` | B | unsupported | A+X | - | E |  |
| `crashlytics` | C | defective | vendor | google | K |  |
| `bugsnag` | C | missing | vendor | vendor |  |  |
| `datadog-rum` | C | missing | vendor | vendor |  |  |
| `newrelic-mobile` | C | missing | vendor | vendor |  |  |
| `firebase-analytics` | C | defective | vendor | google | K |  |
| `apple-mapkit` | B | defective | O | - | V |  |
| `google-maps` | C | defective | vendor | google | V |  |
| `mapbox` | C | defective | vendor | vendor | P V |  |
| `maplibre` | C | defective | vendor | vendor | V |  |
| `geolocation` | B | delegated | O | platform |  | `sdk::location` |
| `geofencing` | B | missing | O | google |  |  |
| `radar` | C | missing | vendor | vendor |  |  |
| `hypertrack` | C | missing | vendor | vendor | P |  |
| `turn-by-turn` | C | defective | vendor | vendor | P V |  |
| `compass-motion` | B | missing | O | platform |  |  |
| `camera` | B | delegated | O | androidx* |  | `sdk::camera` |
| `qr-scanner` | B | delegated | O | google |  | `sdk::camera` |
| `photo-picker` | B | delegated | O | androidx* |  | `sdk::photos` |
| `image-editor` | B | missing | O | platform |  |  |
| `video-player` | B | delegated | O | androidx |  | `sdk::video` |
| `audio-io` | B | delegated | O | platform |  | `sdk::audio` |
| `background-audio` | B | missing | O | androidx |  |  |
| `lottie` | C | defective | vendor | vendor | V |  |
| `rive` | C | defective | vendor | vendor | V |  |
| `pdf-kit` | B | defective | O | platform | V |  |
| `doc-scanner` | B | missing | O | google |  |  |
| `screen-capture` | B | missing | O | platform |  |  |
| `ar-view` | B | defective | A | google | V |  |
| `ffmpeg-lite` | C | missing | vendor | vendor |  | Upstream is retired |
| `llama-cpp` | C | missing | C | C |  |  |
| `apple-fm` | B | missing | A | - |  |  |
| `coreml` | B | missing | O | - |  |  |
| `litert` | C | missing | vendor | google |  |  |
| `onnx-runtime` | C | missing | vendor | vendor |  |  |
| `mediapipe` | C | missing | vendor | google |  |  |
| `vision-ocr` | B | missing | O | - |  |  |
| `mlkit-ocr` | C | missing | vendor | google |  |  |
| `speech-to-text` | B | missing | O | platform |  | The `voice` feature links Speech and refuses to start |
| `text-to-speech` | B | missing | O | platform |  |  |
| `whisper-cpp` | C | missing | C | C |  |  |
| `face-liveness` | B | missing | O | google |  |  |
| `device-translate` | B | missing | A | google |  |  |
| `sqlite-vec` | C | missing | C | C |  |  |
| `livekit` | C | defective | vendor | vendor | V |  |
| `daily-webrtc` | C | defective | vendor | vendor | V |  |
| `agora` | C | defective | vendor | vendor | V |  |
| `twilio-rtc` | C | defective | vendor | vendor | V |  |
| `callkit` | B | missing | O | - |  |  |
| `pushkit-voip` | B | defective | O | - | E |  |
| `universal-links` | B | delegated | O | platform | P | `the router` |
| `branch` | C | missing | vendor | vendor | P |  |
| `appsflyer` | C | missing | vendor | vendor |  |  |
| `adjust` | C | missing | vendor | vendor |  |  |
| `singular` | C | missing | vendor | vendor |  |  |
| `rating-prompt` | B | missing | O | google |  |  |
| `app-update` | B | missing | O | google |  | iOS has no such API |
| `share-sheet` | B | delegated | O | platform |  | `sdk::share` |
| `biometrics` | B | delegated | O | androidx* |  | `sdk::biometrics` |
| `secure-storage` | B | partial | none | platform |  | Method names were wrong; now the built-in client |
| `ble` | B | missing | O | platform |  |  |
| `nfc` | B | missing | O | platform |  |  |
| `healthkit` | B | missing | O | - |  |  |
| `health-connect` | C | defective | - | androidx* | S | An alpha, and its library needs minSdk 26; Scion has 24 |
| `contacts` | B | missing | O | platform |  |  |
| `calendar` | B | missing | O | platform |  |  |
| `file-picker` | B | delegated | O | platform |  | `sdk::document_picker` |
| `haptics` | B | delegated | O | platform |  | `sdk::haptics` |
| `network-info` | B | missing | O | platform |  | sdk::network has the status, not the Wi-Fi name |
| `device-power` | B | missing | O | platform |  | Typed; the end-to-end proof |
| `background-tasks` | B | missing | O | androidx* |  | The placeholder identifier is removed. iOS has scion_core::background |
| `home-widgets` | B | unsupported | A+X | platform | P | Android needs no second target, only a receiver |
| `admob` | C | missing | vendor | google | P |  |
| `applovin-max` | C | missing | vendor | vendor |  |  |
| `unity-levelplay` | C | missing | vendor | vendor |  |  |
| `app-tracking` | B | missing | O | - |  |  |
| `gdpr-consent` | C | missing | vendor | google | P |  |
| `device-attestation` | B | missing | O | google |  | The production value is removed |

## 6. The HTTP entries

All 39 are **partial**, for one reason: each is tested against a mock that repeats the catalogue, so a wrong path in the
catalogue passes. None has been sent to its service. `sentry` is also overstated: it reports handled errors, not crashes.

paymongo, xendit, lemon-squeezy, paystack, clerk, supabase-auth, cognito, stytch, twilio-verify, supabase, appwrite, pocketbase, convex, electricsql, graphql-client, socketio, pusher-ably, expo-push, customerio, knock-novu, sentry, posthog, mixpanel, amplitude, segment, rudderstack, statsig, launchdarkly, growthbook, remote-config, opentelemetry, places-autocomplete, what3words, mux-video, cloudflare-stream, cloudinary, tus-upload, stream-chat, sendbird.

## 7. Limits

- Versions were not checked here. A14 looked up two families: Stripe and Firebase are behind.
- **From general knowledge, not looked up:** that Translation is Swift-only, that FFmpegKit is retired, that iOS has no in-app
  update API, that the three C libraries are best linked directly, and that keeping the screen on needs no `WAKE_LOCK`.
- The operations of the untyped entries are the catalogue's. I did not compare them with each SDK, and expect more gaps like
  `finish` and `consume` where nobody has looked.
