# Firebase Cloud Messaging: the contract Scion should offer

A13, 2026-12-29. Code read at `07f0bf1`; the commits since `32ec6c7` changed documents only. Nothing was built, run or sent, and no
Firebase project was touched. Companion documents: [play-billing-contract.md](play-billing-contract.md),
[gap-matrix.md](../../android-distribution/gap-matrix.md), and A11's
[apns-contract.md](../../apple-services/apns-contract.md) and [backend-contract.md](../../apple-services/backend-contract.md).

**Sources.** `file:line` is Scion at HEAD. **[Google]** is Google's documentation, listed at the end. **[measured]** was read out of
published archives ([data/](data/)). **[P2]** is P2's emulator evidence. **[general]** is general knowledge, not looked up. **[inferred]** is reasoning nothing here
confirmed. `platform/push.rs` is `crates/scion-platform/src/sdk/push.rs`, `Host` is `ScionHost.java`.

## Summary

- **The brief's model is out of date. Registration tokens are deprecated.** Since version 25.1.0, `getToken`, `deleteToken` and `onNewToken` are
  deprecated in favour of the **Firebase installation ID** and `register()` / `onRegistered()` **[Google]**. A contract designed around tokens would be built on the old API. The catalogue pins 24.1.0, which has only that.
- **Adding FCM today would break the release in two ways, and could crash phones in a third** (§2). The library brings a native `.so` that Scion's new 16 KB check refuses, a dex
  that SCION016 refuses, and native code for processors the app was not built for.
- **A tapped notification cannot reach a screen today**, not even one Scion posts itself. The activity ignores everything in the launch except a link (§4).
- **When the app has been killed, there is no Rust.** The library is loaded by the activity, so a message that arrives then must be handled entirely in Java (§3).
- **Google is replacing message priorities with a new format, `AndroidConfigV2`, still in preview.** Design for it. Do not depend on its library yet (§5).
- **`google-services.json` needs no Gradle plugin.** Google documents writing its values by hand, and Scion can do that (§6).

## 1. What each part of the library becomes

The library's minimum is API 24, the same as Scion's. It works only on phones with the Play Store app, or emulators with Google APIs **[Google]**.

| Capability | Java API | Rust | Events to Rust |
|---|---|---|---|
| Is it possible here | `GoogleApiAvailability` | `push::register()` returns `Unsupported` | none |
| Register | `FirebaseMessaging.register()` | `push::register()` → `Outcome<Registration>` | `Registered(Registration)`, repeatedly |
| Unregister | `unregister()` | `push::unregister()` | `Unregistered` |
| Topics | `subscribeToTopic`, `unsubscribeFromTopic` | `push::topic(name, on)` | none |
| Message, app running | `onMessageReceived` | — | `Message` |
| Messages dropped by Google | `onDeletedMessages` | — | `MessagesLost`: fetch everything again |
| Tap | the activity's intent | — | A11's `Response`, then the router |
| Automatic registration | `setAutoInitEnabled` | off until the app calls `register()` | none |

`Registration` carries `{ id, kind: InstallationId, sender_project }`. **It is not a constant.** It changes when the app is restored to a new phone, when it is reinstalled, when its data is cleared, or
after 270 days without use **[Google]**. So the rule is A11's: send it to the server at every launch, and never treat a stored copy as true.

Three requirements from Google shape the adapter:

1. The manifest needs `firebase_messaging_installation_id_enabled = true`.
2. **`register()` does not return the ID.** It arrives in `onRegistered()`, which may fire many times with the same value. A Rust `register()` that returns one must wait for the callback, with a deadline, and answer `Inconclusive` when it passes.
3. An app instance registers with **one** Firebase project. The older way of having several senders is gone.

## 2. What adding the library costs, and what it breaks

**[measured]** for `com.google.firebase:firebase-messaging:26.0.3` and everything it depends on:

| | Amount |
|---|---|
| Archives | 74, of 9.2 MB: 37 androidx, 11 Kotlin, 5 Play services |
| Method references | 52,596. With Billing, 63,168; the limit of one dex is 65,536 |
| Manifest | 4 permissions beside `INTERNET`, **including `POST_NOTIFICATIONS`**, one activity, 4 services, 2 receivers and a provider that runs before the app's own code. `ComponentDiscoveryService` is declared in four archives, each with its own metadata, and all of it must end up in one entry |
| Resources | 332 files |
| Native libraries | one, for four processors |

The Gradle path and its six changes are in [play-billing-contract.md](play-billing-contract.md) §2. FCM needs all six. It also needs these:

### F1. Scion's 16 KB check refuses the native library (high)

FCM depends on Firebase Installations, which moved to DataStore. The version it asks for, 1.1.7, contains `libdatastore_shared_counter.so`. Its load segments are aligned. Its RELRO
segment ends at `0x6000`, which is not a 16 KB boundary and is not the end of its load segment. `verify_elf_16kb_alignment` therefore returns an error (`ship.rs:170-179`), and
the package audit makes every such error fatal (`release_audit.rs:146`). **So `scion ship` would refuse any app with FCM.** I ran the same rule over the file, and checked the numbers with `llvm-readelf`
([data/relro-datastore.txt](data/relro-datastore.txt)).

**The library is probably safe on a real phone.** Google's stated danger is writable data that shares the last 16 KB page with RELRO. Here, that page ends at `0x8000`, and the next writable data starts at `0x9428`. A check for that
exact overlap agrees with all four of Google's published examples and passes this library. But Google's written formula asks for equality, which is what `228e91a` implements, and **I cannot tell which one Play applies**.

**Fix: raise the dependency, do not relax the check.** DataStore 1.2.1 and 1.3.0 both end on a boundary and pass both rules **[measured]**. The FCM catalogue entry should list `androidx.datastore:datastore-preferences` 1.2.1 or later beside the library. The resolution
is A14's approximation; one real Gradle run should confirm which version wins.

### F2. The app would be offered to phones it cannot run on (high, inferred)

That library ships for arm64, 32-bit ARM, x86 and x86_64. The generated Gradle project copies all of them, because it sets no `abiFilters` (`gradle.rs:167-188`). Scion builds only `arm64-v8a` unless told otherwise (`ship.rs:2577-2581`). The bundle
would then say it supports four processors while the app's own library exists for one. A phone or Chromebook with another processor would install it and crash at the first `loadLibrary`.

**Fix:** write `ndk { abiFilters += ... }` with exactly the ABIs that were compiled, and add a check that **every `lib/<abi>/` folder in the package holds the app's own library**. The audit now asks only that it exists somewhere (`release_audit.rs:167`).
This is right for any vendor library, not only FCM.

### F3. SCION016 refuses the dex

Same cause and same fix as Billing: `has_vendor_code` looks only at `aar_url` (`release.rs:1139`).

### What the androidx ruling decides

As for Billing: 37 of the 74 archives are androidx, so a ruling of "no androidx in any app" makes FCM `Unsupported`. The Java this contract adds to the runner needs none of it.

## 3. Which code runs, by message and by state

Two message types: a **notification** message, which Google's code displays, and a **data** message, which the app handles.

| App state | Notification message | Data message | Both together |
|---|---|---|---|
| **On screen** | `onMessageReceived`. Nothing is shown unless the app shows it | `onMessageReceived` | `onMessageReceived` |
| **In the background** | Shown by the system. **No app code runs** | `onMessageReceived` | Shown; the data is in the intent when tapped |
| **Killed** | Shown. No app code runs | A new process starts, and `onMessageReceived` runs in it | as above |
| **Force-stopped by the user** | Nothing arrives until the app is opened **[general]** | same | same |

(The first two rows are from Google's table for the present format.)

### The killed state is the hard one

In a process started for a message there is no activity. `System.loadLibrary` is called from `ScionActivity.onCreate` (`ScionActivity.java:65`, `:239-255`), so **no Rust is loaded, no runtime exists and no signal can be set**. The service must do its work alone:

```
ScionMessagingService (Java, in the plugin)
  ├─ runtime present?  ─► hand the message to Rust on the main thread
  └─ no runtime        ─► data message: build and post the notification from the payload
                          store the payload (last 20, by message id, 7 days)
                          Rust receives them at the next launch, marked `delivered_while_closed`
```

- **The time limit is a few seconds**, and Google's sample assumes 10 **[Google]**. Longer work belongs in a job. `JobScheduler` is a platform API and needs no library (A14).
- **Running app Rust in this state is `Unsupported` in the first version.** A11 proposes a "process scope" for it. Android needs the same: a library load without an activity, and code that may use storage and network but no signals. It is one design for both platforms, and A7 owns the file.
- A stored payload can hold personal data. It goes in the app's private files and must be left out of backups ([credential-and-identity.md](../../android-distribution/credential-and-identity.md) §1).

## 4. Taps and cold launch

**Today no notification tap carries anything:**

| Path | What happens | Evidence |
|---|---|---|
| Scion's own local notification | The tap opens the app with no payload. `LocalNotification` has no field for a destination | `Host:998-1002`; `platform/push.rs:36-47` |
| FCM notification, app killed | The data is in the launcher intent's extras. The activity delivers an intent only if it is `ACTION_VIEW` **and** has a data URI, so it is dropped | `ScionActivity.java:72-78` |
| FCM notification, app running | `onNewIntent` reads only the data URI, finds none, and sends an empty string, which the router ignores | `Host:871-872`; `router_host.rs:893` |
| `push::on_tap` | Documented as covering the cold launch. Nothing on Android calls it. A tap that comes before the handler is registered is lost, on both platforms | `platform/push.rs:11-12`, `:148`, `:175-185` |

**The link path does work.** An intent with `ACTION_VIEW` and a URI is delivered at a cold launch, kept until a handler exists, and routed through the auth gate
(`hook_bus.rs:52-67`, `router_host.rs:892-900`). So the smallest correct design is to **turn every tap into a link**:

1. The payload names its destination in one key, **`link`**. This is A11's key, so one server payload serves both platforms.
2. The runner's activity reads `link` from the extras, in `onCreate` and in `onNewIntent`, and passes it on exactly as it does a URI. It also reads `google.message_id`, to claim each tap once.
3. A notification that Scion or the plugin posts uses `ACTION_VIEW` with the link as its data, an explicit component, and `FLAG_IMMUTABLE`.
4. The restrictions A11 sets apply here too: **a link only navigates**. The activity is exported, so any app on the phone can send the same intent.
5. Do not start the activity from the service. Android 12 and later forbid that for a notification **[Google]**.

## 5. `AndroidConfigV2`

Google now offers two message kinds in place of high and normal priority: **`remote_notification`**, delivered at once and displayed by Google's own code, and **`background_sync`**, which may wait **[Google]**.

| | |
|---|---|
| Status | **Preview.** The client library is `26.1.0-eap01`, handed out as a zip file and not on Google's Maven |
| Older clients | Google translates a V2 message for them, so **a server can use it now** |
| Change for the app | A shown notification runs no app code **in the foreground either**, unless the server sets `mutable_content`. The app then has 20 seconds to change or suppress it |

**What the contract should do now:** never promise that `Message` fires for a visible notification. Document that an app that must know something fetches it on resume. Do not pin the preview library. Look again when it is on Maven.

## 6. `google-services.json`

The file holds identifiers, not secrets. Google says so, and says the API key in it is safe to ship when it is restricted to Firebase **[Google]**. At build time a Gradle plugin turns it into string resources. **For builds that cannot use that plugin, Google says the resources can be defined by hand.** So:

- `scion.toml` names the file: `[android] google_services = "google-services.json"`.
- Scion picks the client entry whose `package_name` equals the application ID, and writes `google_app_id`, `project_id`, `google_api_key` and `gcm_defaultSenderId` to `res/values/`. `write_android_resources` already writes there (`app_icon.rs:134`).
- **No matching entry is an error**, as in Google's plugin. A staging build pointing at the production project is the likely mistake, so the build report names the project ID.
- Scion warns if the key's file also holds a private key: that is a **service account** file, which must never be near an app.

**The catalogue has this wrong.** It lists `FIREBASE_API_KEY` as a secret, loaded from the Keystore at run time (`catalog.toml:1261`). It is not a secret, and Firebase starts from a provider **before** any Rust code could load it.

## 7. Permission and channels

**`POST_NOTIFICATIONS` (API 33).** It has to be declared and then granted. P2 showed what happens when it is not declared: `permission_status()` says `Denied`, and the notification cannot appear **[P2]**. The FCM library declares it in its own manifest, so a Gradle build merges it. That hides the
gap for FCM apps and leaves it for everybody else. The fix belongs in SCION021 ([gap-matrix.md](../../android-distribution/gap-matrix.md) §3).

| Situation | Today | Contract |
|---|---|---|
| Not declared in the manifest | `Denied` | `Blocked(PermissionNotDeclared)`: a developer's mistake, not the user's answer |
| Never asked | `Denied` (`Host:1059-1060`) | `NotAsked` |
| Asked | Returns the status **from before the answer** (`sdk/mod.rs:278-284`) | Resolves with the real answer |
| User swiped the dialog away | cannot be told apart | `NotAsked` again: Android leaves the state unchanged **[Google]** |
| Below API 33 | read from the system setting | same |

**Channels.** The runner creates one, `scion_default`, named "Notifications" in English for every language (`Host:903`, `:952-961`). After a channel exists, only the user can change how it behaves **[Google]**, so a bad first choice is permanent. The app must declare its channels once, at start:

```rust
push::channels(&[
    Channel::new("orders", "Order updates").importance(Importance::High),
    Channel::new("news", "News").importance(Importance::Low),
]);
```

A message for a channel that does not exist goes to the FCM library's own default, so Scion must set `default_notification_channel_id` to one that the app declared. Names must be translatable.

**The icon.** Scion uses Android's stock "info" picture (`Host:993`). FCM uses the app icon drawn in white, usually a white square **[Google, and general]**. Scion should generate a one-colour icon and set `default_notification_icon`.

**Local notifications that wait.** They live in a timer inside the process and are lost with it (A14, finding 6). A11's contract reports `Unsupported(SurvivesTermination)` until this changes. The change: `AlarmManager.setWindow` and a receiver in the runner, both platform APIs. No exact-alarm permission is
needed. Alarms do not survive a restart of the phone **[general]**, so it also takes a boot receiver, or an honest note in the documentation.

## 8. The six states

| Outcome | When |
|---|---|
| `Passed` | An ID arrived in `onRegistered`. A message was handed over. **Never "delivered to the user"**: only the server can learn that, through Firebase's reports |
| `Failed` | Registration failed. Google asks for increasing waits between attempts |
| `Unsupported` | No Google services; a phone that cannot be repaired; app Rust in a killed process |
| `NotExecuted` | The user refused the permission. Auto-registration is off and the app has not asked |
| `Blocked` | Permission not declared; adapter missing; no matching client in `google-services.json`; no host |
| `Inconclusive` | `register()` returned and no callback came before the deadline. A server's "sent" with no report |

## 9. The server

**Only the HTTP v1 API, only from trusted machines.** `POST https://fcm.googleapis.com/v1/projects/<id>/messages:send`, authorised by a short-lived token from a service account **[Google]**. An app that could send could send to every user.

| Rule | Reason |
|---|---|
| Use the machine's own identity where there is one. A downloaded key file is the fallback | A key file is the thing that leaks |
| Address `fid`, and accept `token` during the change | Both work together. Google calls the whole token API deprecated, and Instance ID stops **as early as 29 September 2027** |
| On `UNREGISTERED` (404), delete the row. On `INVALID_ARGUMENT` (400), only if the payload is certainly correct | A mistake in the payload gives the same 400 |
| Remove registrations not seen for a month, or watch them. Android's expire after 270 days | Google's own threshold for "stale" |
| 4,096 bytes at most. Put an ID in the message and fetch the content | Google's servers can read the payload, unless the app encrypts it |

The device table is A11's `PUT /v1/push/devices/{installation_id}`, with `"platform": "android"` and the FCM ID as the address. `installation_id` stays A11's own random value, because the FCM one changes.

## 10. Defects to fix that do not need FCM

| # | Sev. | Defect | Fix |
|---|---|---|---|
| D1 | high | `install_remote` stores a transport that nothing starts (`platform/push.rs:133`, `:219-226`). A14's finding 3, and A11's P4 on iOS | `register()` starts it. **Release the registry lock first**: `register` calls the backend while holding it, and a transport that reports its ID at once would wait on the same lock for ever |
| D2 | high | Notification taps carry nothing (§4) | The `link` key, in the runner |
| D3 | medium | One fixed channel, one fixed icon (§7) | Channels from Rust, a generated icon |
| D4 | medium | "Never asked" is reported as `Denied`, and asking returns the old answer (§7) | As `scionPermissionStatus` already does (`Host:932-941`) |

## 11. How to test it

| Test | Needs | State now |
|---|---|---|
| Link extraction, claim once, channel declarations, `google-services.json` selection | Host tests | not executed |
| `RegistrationRace`: a transport that answers inside `start()` | Host test. Fails today if D1 is fixed without moving the lock | not executed |
| Tap on a **local** notification: killed, background, foreground | The emulator alone. No Firebase needed | not executed |
| FCM on screen, in the background, killed | An emulator image **with Google APIs**, and a Firebase project | **blocked**: no project. `scion_accept_api36`'s image is `sdk_phone64_arm64`, and whether it has Google services is not known |
| Force-stop, restore to a new phone, a phone without Google | A real phone | blocked: no phone |
| Delivery time, or behaviour while the phone sleeps | A real phone | blocked. An emulator must not be used for this |

## Sources and limits

**Google, read 29 December 2026:** [get started](https://firebase.google.com/docs/cloud-messaging/android/get-started) ·
[receiving](https://firebase.google.com/docs/cloud-messaging/android/receive) ·
[tokens to installation IDs](https://firebase.google.com/docs/cloud-messaging/migrate/tokens-to-fids) ·
[registration management](https://firebase.google.com/docs/cloud-messaging/manage-tokens) ·
[`AndroidConfigV2`](https://firebase.google.com/docs/cloud-messaging/send/v2-api) ·
[priority](https://firebase.google.com/docs/cloud-messaging/android-message-priority) ·
[message types](https://firebase.google.com/docs/cloud-messaging/customize-messages/set-message-type) ·
[HTTP v1](https://firebase.google.com/docs/cloud-messaging/send/v1-api) ·
[server](https://firebase.google.com/docs/cloud-messaging/server-environment) ·
[release notes](https://firebase.google.com/support/release-notes/android) ·
[`google-services.json`](https://developers.google.com/android/guides/google-services-plugin) ·
[API keys](https://firebase.google.com/docs/projects/api-keys) ·
[notification permission](https://developer.android.com/develop/ui/views/notifications/notification-permission) ·
[channels](https://developer.android.com/develop/ui/views/notifications/channels) ·
[Android 12 changes](https://developer.android.com/google/play/requirements/target-sdk) ·
[16 KB pages](https://developer.android.com/guide/practices/page-sizes).

**Not assessed:** real delivery of any message; the size added to an app; whether Play accepts the DataStore 1.1.7 library; phones without Google services; Firebase's data-protection terms.
