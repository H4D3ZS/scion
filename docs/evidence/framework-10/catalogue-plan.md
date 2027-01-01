# The 150 entries of the catalogue, and what would settle each

1 January 2027. `scion plugin info <slug>` has the standing of an entry; this page says what stands between it and the next one, and where that can
be done. It is a plan. Beyond what the catalogue and the evidence say, it rests on what is generally known of each library and service: nothing
was looked up, loaded or tried for it, and a row can turn out wrong when somebody begins.

**What the words mean.** *ran* takes every call of a native half, on a simulator, an emulator or a Mac; *ran-ios* and *ran-android* are one half
of two. *verified* takes a phone of each kind, or for an HTTP client the real service. So an emulator verifies nothing.

**What the emulator is worth, in this order:**

1. **What was written has run** on 1 January: `image-editor`, `pdf-kit` and `calendar` are *ran*. `contacts` waits for one call, `text-to-speech` for an
   image with a speech engine, and `secure-storage` for a device: its section in the example is written.
2. **Two changes of the runner that open more than any plugin does.** It hears the answer of another activity and does not hand it to a plugin:
   `contacts`, `screen-capture`, `doc-scanner` and most kits for payment, identity and sign-in wait for that. And it is a plain `Activity`, where many
   of those kits want a `ComponentActivity`. A look at the first is worth the time while the emulator is there.
3. **Six halves over Android itself** (group 3), then **the libraries that ask for no account** (group 4): 23 entries, one after another. They are
   written and tested without a device, so the emulator can stay closed until several wait for it. By what apps need: `universal-links`, `network-info`, `oidc-appauth`, `background-audio`, `lottie`, `maplibre`.
4. **The image with Google Play is another swap.** It pays when an account exists as well: `passkeys`, `google-auth`, `play-billing`, `fcm`.

**What needs no device at all:** the 39 HTTP clients, of the 50 entries that are *partial*. Six of them run against a small program on this Mac.

**What the owner alone can decide:** accounts for tests, a Google account on a device, Apple Intelligence on this Mac, and the phones.

## 1. The emulator alone, with what is written today: 2

The image of `versions.env` is enough: no Play, no account, no line of native code. `image-editor`, `pdf-kit` and `calendar` were here and ran on 1 January.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `contacts` | ran-ios | every call ran but one. `pick_contact` is `unsupported` there until the runner hands the answer of another activity to a plugin, so either that comes or the entry says that the call is for iOS | ran, once that is decided |
| `secure-storage` | partial | the section in `examples/plugin-tour` to run on a device of each kind. It sets, reads, deletes, and reads again at the next start. Both hosts have the code, and the store itself passed on the emulator before (`framework-08/android-runtime`), not through this plugin. The iOS half needs a Simulator build that is signed with a keychain entitlement | ran |

## 2. A Mac or the iOS Simulator, with what is written today: 5

No emulator and no phone. The Simulator was taken off this Mac on 1 January, because only one platform's is installed at a time: until it is back, what
needs it here is *not executed*, and a Mac settles the rest.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `storekit2` | partial | Apple's StoreKit answered under Catalyst with a test store (`commerce.md`). Somebody has to compare that run with the seven calls and write `ran_on` | ran |
| `live-activities` | partial | it ran on the Simulator (`push-background-extensions.md`): start, update, end, running and tokens have to be ticked off one by one there. A token that a server can use needs a phone | ran |
| `home-widgets` | partial | the same: a widget was placed and drew what the app wrote. `reload` and `installed` have to be ticked off | ran |
| `app-tracking` | partial | one more pass on the Simulator with "Allow". The identifier itself is all zeros there and real on a phone | ran |
| `apple-fm` | partial | an answer of the model: this Mac with Apple Intelligence turned on, which is the owner's switch, or an iPhone that has it | ran |

## 3. The emulator, after a Java half over Android itself: 6

Nothing to download, no account. The iOS half is unwritten too, and the Simulator or a Mac settles most of each.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `network-info` | missing | both halves; the emulator has a Wi-Fi network with a name. The name on iOS needs a phone and an entitlement | ran-android |
| `universal-links` | missing | both halves; a link is sent with `am start` and `simctl openurl`. Whether the domain vouches for the app needs a domain | ran, without the proof of the domain |
| `screen-capture` | missing | both halves; the recording asks the user through another activity, see below | ran-android |
| `compass-motion` | missing | both halves; the emulator has virtual sensors for heading and motion. Steps need a phone, and the Simulator has no motion at all | stays missing or partial until a phone |
| `oidc-appauth` | missing | both halves, and a small identity server on this Mac; the image needs a browser | ran |
| `oauth-social` | missing | as `oidc-appauth`, with one of its servers in the place of a social network | ran |

## 4. The emulator, after a Java or Kotlin half over a library from Maven: 17

No account. Each library is a download that has to be locked first (`scion plugin lock`), and the sizes have to be asked for.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `health-connect` | missing | a Kotlin half and an activity that says why; Android only. Health Connect is a part of Android 14 and later | ran |
| `background-audio` | missing | both halves, with media3; sound and controls of the lock screen | ran |
| `lottie` | missing | both halves and an animation file | ran |
| `rive` | missing | both halves and a file. Read the note first: its events are about to be removed | ran |
| `maplibre` | missing | both halves; its demonstration map needs a network and no key | ran |
| `sqlcipher` | missing | both halves | ran |
| `litert` | missing | both halves and a small model | ran |
| `onnx-runtime` | missing | both halves and a small model | ran |
| `mediapipe` | missing | both halves and a model; pictures that are files. A live camera needs a phone | ran |
| `mlkit-ocr` | missing | both halves, with the version of the library that brings its model along. `watch_live_text` needs a camera | ran-android at most |
| `device-translate` | missing | both halves; the models are loaded at the first use. Apple's Translation does not work in the Simulator, a Mac or a phone is needed | ran-android, then ran |
| `face-liveness` | missing | both halves; the virtual camera shows no living face, so the challenge needs a phone | stays until a phone |
| `firebase-auth` | missing | both halves; Firebase's own local suite stands in for the project. `verify_phone_number` needs a phone | ran, but for that call |
| `firestore` | missing | both halves, against the local suite | ran |
| `firebase-rtdb` | missing | both halves, against the local suite | ran |
| `livekit` | missing | both halves, against its server on this Mac; the emulator has a virtual camera, the Simulator has none | ran-android |
| `powersync` | missing | both halves, and its service with a database on this Mac: containers, a lot for 8 GB | ran |

## 5. The emulator with Google Play, after a half over Google's services: 10

Another image: about as large as the first, and one more thing to swap. Still no account, except where it says so.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `text-to-speech` | ran-ios | written. The image without Play has no speech engine, and it said so; the one with Play brings Google's | ran |
| `geofencing` | missing | both halves; the place is moved with `adb emu geo fix` and `simctl location`. Android itself can do this without Google, and then it belongs to the group above | ran |
| `doc-scanner` | missing | both halves; it opens another activity, see below. The iOS scanner needs a camera, so a phone | ran-android |
| `speech-to-text` | missing | both halves; the recogniser is Google's app. The Simulator recognises files | ran |
| `ar-view` | missing | both halves; Google's AR runs in the emulator's virtual room. ARKit needs a phone | ran-android |
| `admob` | missing | both halves; Google gives out identifiers for test advertisements | ran |
| `gdpr-consent` | missing | both halves, and a form in an AdMob account | ran, with an account |
| `google-maps` | missing | both halves, and a key of a Google Cloud account with a card | ran, with an account |
| `google-auth` | missing | both halves, a Google account on the device and a client ID | ran, with an account |
| `passkeys` | partial | written. A Google account on the device, and a domain that names the app; on iOS a team and the same domain | ran, with an account and a domain |

## 6. A device, and a store account: 10

The store itself is what has to answer, and it does so only for an app that it knows.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `play-billing` | partial | written. A Play Console account, an internal test and a tester; the emulator with Play will do | ran, then verified on a phone |
| `revenuecat` | partial | written. An account there, and products in both stores | ran, then verified on a phone |
| `rating-prompt` | partial | written. The question ran on the Simulator. Google's answers only an app that came from Play, and `open_store_page` needs an App Store, so a phone | ran |
| `app-update` | missing | both halves, and an app in an internal test on Play. iOS has no such thing | ran-android |
| `device-attestation` | missing | both halves; Play Integrity needs an app that Play knows, App Attest a phone and a team | verified only |
| `adapty` | missing | both halves, an account, products in the stores | ran, with an account |
| `superwall` | missing | as `adapty` | ran, with an account |
| `qonversion` | missing | as `adapty` | ran, with an account |
| `apple-auth` | missing | both halves; a team with the capability, an Apple account on the device, and a service ID with a domain for Android | ran, with an account |
| `fcm` | partial | written, for Android. A Firebase project and an image with Play. The entry is for iOS too, where Apple's service does it: it should say Android only, or it can never be more than ran-android | ran-android |

## 7. A phone, whatever else there is: 5

No emulator and no Simulator has what these are about.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `callkit` | missing | the iOS half; the Simulator has no telephone | verified |
| `pushkit-voip` | missing | the iOS half, a team and a push certificate | verified |
| `ble` | missing | both halves and something that speaks Bluetooth | verified |
| `nfc` | missing | both halves, a tag, and for iOS a team | verified |
| `hypertrack` | missing | both halves, an account, and somebody who walks | verified |

## 8. A Mac or the Simulator, after an iOS half: 2

iOS only.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `coreml` | missing | the iOS half and a small model; a Mac settles it | ran |
| `healthkit` | missing | the iOS half; the Simulator has a health store of its own. The entitlement for a phone needs a team | ran |

## 9. An account for tests at the vendor, then the emulator and the Simulator: 30

The adapter is unwritten on both sides. What the free tier of each gives was not looked up.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `stripe` | missing | test mode; it wants a `ComponentActivity`, see below | ran, with an account |
| `paypal-braintree` | missing | sandbox | ran, with an account |
| `adyen` | missing | test account | ran, with an account |
| `square-inapp` | missing | sandbox | ran, with an account |
| `razorpay` | missing | test mode | ran, with an account |
| `plaid` | missing | sandbox | ran, with an account |
| `kyc-persona` | missing | sandbox | ran, with an account |
| `auth0` | missing | a tenant; the browser as in `oidc-appauth` | ran, with an account |
| `facebook-login` | missing | an app and a test user | ran, with an account |
| `aws-amplify` | missing | a project | ran, with an account |
| `onesignal` | missing | a project, and the image with Play for a push | ran, with an account |
| `braze` | missing | a project | ran, with an account |
| `clevertap` | missing | a project | ran, with an account |
| `crashlytics` | missing | a Firebase project; the report has to be seen there | ran, with an account |
| `bugsnag` | missing | a project | ran, with an account |
| `datadog-rum` | missing | a project | ran, with an account |
| `newrelic-mobile` | missing | a project | ran, with an account |
| `firebase-analytics` | missing | a Firebase project, and the image with Play | ran, with an account |
| `mapbox` | missing | a token, also to load the library | ran, with an account |
| `turn-by-turn` | missing | as `mapbox`; the route is driven with false places | ran, with an account |
| `radar` | missing | a key | ran, with an account |
| `daily-webrtc` | missing | an account; the camera as in `livekit` | ran, with an account |
| `agora` | missing | an account; the camera as in `livekit` | ran, with an account |
| `twilio-rtc` | missing | an account; an incoming call needs a phone | ran, with an account |
| `branch` | missing | a project | ran, with an account |
| `appsflyer` | missing | a project | ran, with an account |
| `adjust` | missing | a project | ran, with an account |
| `singular` | missing | a project | ran, with an account |
| `applovin-max` | missing | an account and an advertising unit | ran, with an account |
| `unity-levelplay` | missing | an account and an advertising unit | ran, with an account |

## 10. No library to take: somebody has to build and pin one first: 4

The entry names no library for Android. A `.aar` and an `.xcframework` with their checksums come first, then the halves; after that the emulator and a Mac settle them without an account.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `llama-cpp` | missing | a build for both phones and a small model; 8 GB of memory is little for it | ran |
| `whisper-cpp` | missing | a build for both phones and a small model | ran |
| `sqlite-vec` | missing | a build for both phones. `sdk::sqlite` could load it instead, and then this is no plugin | ran |
| `ffmpeg-lite` | missing | the project is retired. Take the entry out, or name another one | none |

## 11. HTTP clients whose server runs on this Mac: 13

No device settles these, and none is needed: they are Rust over HTTP, and a test on this Mac with the real service moves them from *partial* to *verified* at once. The vendor publishes the server. Whether its own server on this Mac counts as "the real service" is the first thing to decide; I would say yes, with its version in the evidence.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `pocketbase` | partial | one program | verified |
| `tus-upload` | partial | one program (tusd) | verified |
| `opentelemetry` | partial | one program (the collector) | verified |
| `convex` | partial | one program | verified |
| `socketio` | partial | a few lines of Node | verified |
| `graphql-client` | partial | any server of the kind | verified |
| `electricsql` | partial | a container and Postgres | verified |
| `supabase` | partial | a dozen containers, too much beside a build on 8 GB | verified |
| `supabase-auth` | partial | as `supabase` | verified |
| `appwrite` | partial | as `supabase` | verified |
| `growthbook` | partial | a container and MongoDB | verified |
| `rudderstack` | partial | containers | verified |
| `sentry` | partial | containers, more than this Mac has; a free account is easier | verified |

## 12. HTTP clients that need an account: 26

No device settles these, and none is needed: they are Rust over HTTP, and a test on this Mac with the real service moves them from *partial* to *verified* at once. A key for tests, kept out of the repository. The ones with "own server" take a token that your server makes, so that has to exist as well.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `paymongo` | partial | test key | verified |
| `xendit` | partial | test key | verified |
| `lemon-squeezy` | partial | test store and a licence key | verified |
| `paystack` | partial | test key, own server | verified |
| `clerk` | partial | development instance | verified |
| `cognito` | partial | a user pool | verified |
| `stytch` | partial | test project | verified |
| `twilio-verify` | partial | account, own server; it sends messages, which cost | verified |
| `pusher-ably` | partial | key | verified |
| `expo-push` | partial | own server, and a phone that receives | verified |
| `customerio` | partial | workspace | verified |
| `knock-novu` | partial | project | verified |
| `posthog` | partial | project | verified |
| `mixpanel` | partial | project | verified |
| `amplitude` | partial | project | verified |
| `segment` | partial | workspace | verified |
| `statsig` | partial | project | verified |
| `launchdarkly` | partial | project | verified |
| `remote-config` | partial | a Firebase project | verified |
| `places-autocomplete` | partial | key, with a card | verified |
| `what3words` | partial | key | verified |
| `mux-video` | partial | account, own server | verified |
| `cloudflare-stream` | partial | account, own server | verified |
| `cloudinary` | partial | account | verified |
| `stream-chat` | partial | app | verified |
| `sendbird` | partial | app | verified |

## 13. Already ran for every phone they are for: 6

A phone is all that is left, and it makes them *verified*.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `device-power` | ran | a phone of each kind | verified |
| `calendar` | ran | a phone of each kind | verified |
| `pdf-kit` | ran | a phone of each kind | verified |
| `image-editor` | ran | a phone of each kind | verified |
| `vision-ocr` | ran | an iPhone | verified |
| `apple-mapkit` | ran | an iPhone | verified |

## 14. The framework has them: 14

`scion plugin add` refuses these, and nothing will move them. What the module has run on is in its own evidence.

| Entry | Now | What it takes | Then |
|---|---|---|---|
| `sqlite-local` | delegated | `sdk::sqlite` | delegated |
| `apns` | delegated | `sdk::push` | delegated |
| `local-notifications` | delegated | `sdk::push` | delegated |
| `geolocation` | delegated | `sdk::location` | delegated |
| `camera` | delegated | `sdk::camera` | delegated |
| `qr-scanner` | delegated | `sdk::camera` | delegated |
| `photo-picker` | delegated | `sdk::photos` | delegated |
| `video-player` | delegated | `sdk::video` | delegated |
| `audio-io` | delegated | `sdk::audio` | delegated |
| `share-sheet` | delegated | `sdk::share` | delegated |
| `biometrics` | delegated | `sdk::biometrics` | delegated |
| `file-picker` | delegated | `sdk::document_picker` | delegated |
| `haptics` | delegated | `sdk::haptics` | delegated |
| `background-tasks` | delegated | `sdk::background_tasks` | delegated |
