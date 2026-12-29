# Notifications on Apple platforms: the contract

A11, 2026-12-29. Code read at `a268201`. Nothing was built or run, and no Apple account, key or certificate was touched.
Companions: [backend-contract.md](backend-contract.md), [system-services.md](system-services.md), [verification.md](verification.md).

**Labels.** `file:line` is read at HEAD. **[Apple]** is Apple's documentation, listed at the end. **[general]** is from general
knowledge and was not looked up. **[inferred]** is reasoning that nothing here confirmed.

`push.rs` alone means `crates/scion-ios/src/sdk/push.rs`. `platform/push.rs` means `crates/scion-platform/src/sdk/push.rs`. `cli/`
is `crates/scion-cli/src/`.

## Summary

- **A tap that launches the app is outside Apple's contract today.** The notification delegate must be set before launch finishes
  **[Apple]**. Scion sets it when the first scene connects, which is later, and never reads the response the scene carries.
- **No notification reaches the router.** The router's own comment says notifications belong in `handle_deep_link`. Nothing sends them there.
- **The iOS twins of both known Android defects exist** (§2). `install_remote` is ignored on iOS too, and a registration failure is
  reported to an event nobody reads, after `register()` has returned `Ok`.
- **A12's push-entitlement finding is one of four places where the value goes wrong**, and it goes wrong in both directions. The
  contract removes the value from every declaration: it is derived from the signature, then read back (§4).
- **Nothing in notifications needs Swift.** Rich push needs an *extension target*, which is a different gate. The owner's Swift ruling
  decides widgets, Live Activities and App Intents, and nothing in this document.

## 1. What exists at HEAD

| Part | Class | Evidence |
|---|---|---|
| Ask for permission (alert, sound, badge) | partial | `sdk/notif.rs:63-72`; result arrives later and is only cached |
| Register, token as hex | partial | `push.rs:39-45`, `app.rs:1319-1336` |
| Local notification: title, body, delay, badge | partial | `push.rs:47-76` |
| Cancel one, cancel all, badge | partial | `push.rs:78-108`; complete, with a correct iOS 15 badge fallback, but no test and no run |
| Foreground arrival, tap | partial | `push.rs:139-168` |
| Actions, categories, text replies, attachments, threads, interruption level | missing | no reference in `scion-ios` |
| Background push | missing | no `didReceiveRemoteNotification` in `app.rs:1285-1350` |
| Service and content extensions | unsupported | one target, `cli/xcode.rs:501` |

Highest tier for every row is **code-read**. There is no committed run of any of them.

## 2. Defects

Severity is my judgement.

| # | Sev. | Defect | Evidence |
|---|---|---|---|
| **P1** | high | **The delegate is set too late.** It is installed by `boot_state`, which runs from `scene:willConnectToSession:`. `didFinishLaunching` does nothing for push. **[Apple]** setting it after launch "might cause you to miss incoming notifications". The scene also carries the tap in `connectionOptions.notificationResponse`; Scion reads only `URLContexts`. Whether a real cold tap is lost is **inconclusive** without a run | `app.rs:1217` → `:1376` → `:1444` → `push.rs:118-126`; `app.rs:1230`, `:1286-1298` |
| **P2** | high | **A tap never reaches the router.** `RouterHost` subscribes to `OPEN_URL` only. `NOTIFICATION_RESPONSE` has no subscriber in the tree. `Router::gate` documents that notifications should go through `handle_deep_link` | `router_host.rs:875-889`; `push.rs:164`; `scion-router/src/lib.rs:1222-1225` |
| **P3** | high | **`register()` says `Ok` and the failure disappears.** The error goes to `REMOTE_REGISTRATION_FAILED`, which nothing reads. `sdk::push` has no error callback, and the `scion` crate does not re-export the hook bus. The app waits for a token that never comes | `app.rs:1344`; `push.rs:43-44` |
| **P4** | high | **`install_remote` is ignored on iOS as well.** `register` asks only the local provider. With APNs built in, a plain app does not notice; an app that installs an FCM transport on iOS does | `platform/push.rs:133`, `:219` |
| **P5** | high | **`aps-environment` is written by hand in eight places that disagree** (§4) | `cli/sdk_modules.rs:107`, `catalog.toml:1233` and six more |
| **P6** | medium | **`schedule_local` always returns `Ok`.** The completion handler is `None`, so "not allowed" (`UNError` 1) is dropped. This is the iOS form of Android's missing permission: nothing appears, and the call succeeded | `push.rs:74-75` |
| **P7** | medium | **Two switches, one silent.** With the Cargo feature `sdk-push` but no `push` under `[sdk] enabled`, the code compiles and the entitlement is not written. Same cause as the Android finding in `framework-08/android-runtime/README.md`. On iOS local notifications still work and only registration fails, so it is harder to notice | `cli/plugin.rs:643`, `cli/check.rs:601-603` |
| **P8** | medium | **The first status read is wrong.** `status()` returns the cache and refreshes it afterwards, so the first call says "not determined" for a user who has granted or refused. `Provisional` and `Ephemeral` are both reported as `Granted` | `sdk/notif.rs:32-47` |
| **P9** | medium | **Embedded in a host app, Scion takes the host's delegate.** `boot_embedded` runs the same install and calls `setDelegate` without looking. The host stops receiving its own notifications **[inferred from Apple's one-delegate property]**. Tokens go to the host's app delegate, so `on_token` never fires | `app.rs:1395-1402`, `push.rs:124` |
| **P10** | medium | **A background launch has nowhere to go.** Handlers are registered by the app's builder, which runs only when a scene connects. A silent push or a background task that starts the process finds no handler | `app.rs:1372-1376` |
| **P11** | medium | **Taps are lost, or replayed late.** With no `on_tap` handler the tap is dropped. The hook bus keeps *every* unhandled tap as "cold launch", without a limit, and gives them all to whoever subscribes first | `platform/push.rs:175-185`; `hook_bus.rs:63-71` |
| **P12** | low | Foreground behaviour is fixed: always banner, sound and badge, never kept in Notification Center (`List` is not set). The action identifier is never read, so a dismissal would look like a tap once categories exist | `push.rs:149-151`, `:156-167` |
| **P13** | low | Five catalogue plugins ask for the `remote-notification` background mode, and the host has no method that receives such a push | `catalog.toml:1232, 1257, 1283, 1339, 1394` |

**Checked and fine.** A deep link opened at cold launch is delivered: the subscription is made during the build, the URL is fired after it, and the
display link drains it (`app.rs:366`, `:529`). A link that arrives while the auth gate is closed waits and is applied when it opens
(`router_tests.rs:218-245`). So the router is the right destination and needs no second path.

## 3. Shape of the API

The module stays `scion::sdk::push`. It returns A14's `Outcome<T>` (`native-libraries/interop.md` §2) instead of `Result<(), PlatformError>`. **It is not a
plugin.** The catalogue's `apns` and `local-notifications` entries promise the same functions through an adapter nothing calls; they should be removed once this
exists.

```rust
// Asking. All three resolve with the real answer, never the cache.
push::authorize(Ask::ALERT | Ask::SOUND | Ask::BADGE)   -> Outcome<Authorization>
push::settings()                                        -> Outcome<Settings>
push::register()                                        -> Outcome<DeviceToken>

pub enum Authorization { NotAsked, Denied, Provisional, Ephemeral, Authorized }

pub struct DeviceToken {
    pub token: Redacted<String>,       // hex, any length
    pub environment: ApnsEnvironment,  // Development | Production, from the signature (§4)
    pub topic: String,                 // the bundle ID
}

// Local.
push::schedule(&Notification)  -> Outcome<()>
push::pending()                -> Outcome<Vec<NotificationId>>

// What the user did.
pub struct Response {
    pub id: NotificationId,
    pub action: Action,            // Open | Dismiss | Custom(String)
    pub text: Option<String>,      // a typed reply
    pub link: Option<String>,      // what the router is given
    pub payload_json: String,
}
```

Three rules hold for every call:

1. **No registry lock while calling a provider or an app callback.** `biometrics.rs` already clones an `Arc` out first; `push.rs` holds the lock (`platform/push.rs:203-263`).
2. **Each call ends exactly once**, with a deadline. APNs calls neither delegate method while the phone is offline **[general]**, so `register()` needs one.
3. **Old names keep working** (`schedule_local`, `on_tap`, `on_token`) as wrappers, for one release.

### Where a launch lands

The brief points at `lifecycle.rs`. **`LifecycleEvent` is the wrong type to extend.** It is `Copy`, it crosses to Java and wasm as a number (`lifecycle.rs:26-46`),
and `dispatch_lifecycle` drops an event equal to the last one (`runtime.rs:319`). A launch has a payload and must never be dropped. The contract adds a sibling
type in the same file. A7 owns that file, so this is a proposal to A7:

```rust
pub enum LaunchReason {
    User,
    Link(String),
    Notification { id: String, action: String, link: Option<String>, payload_json: String },
    BackgroundPush { payload_json: String },
    BackgroundTask { identifier: String },
    BackgroundTransfer { session: String },
}
```

Handlers then live in one of two scopes:

| Scope | Set up in | May use | Receives |
|---|---|---|---|
| **Process** | `application:willFinishLaunchingWithOptions:`, once per process | storage, network. **No signals, no router: there may be no runtime** | background pushes, background tasks, actions that do not open the app |
| **Runtime** | the app's builder, once per scene | everything | taps, links |

`run_app` and `android_entry!` (which also writes the iOS entry point) take only a builder today (`scion-ui/src/lib.rs:206-237`). They need one more plain function beside it, `on_launch`. A14's finding 6
(no launch hook) and P1, P10 and background tasks are all fixed by this one change.

Once per process matters: a scene can disconnect and connect again in the same process, and `boot_state` then runs again (`app.rs:1370-1376`).

## 4. The push entitlement

### Where the value is decided today

| Path | Source of `aps-environment` | Result |
|---|---|---|
| A. `scion ship`, direct | The literal in the module or plugin. The profile is compared by key, not value (`cli/signing.rs:298-307`) | module only: **`development` in a store build** (A12, S3). With a push plugin: **`production` in a development build** |
| B. Xcode archive and export | Xcode, from the profile **[Apple]** | right |
| B again. **Re-signing a cached shell** | What `codesign -d` read from the first signature. **If that read fails, the literal, without a word** (`cli/release.rs:903-904`) | can put `development` back into a store build. A12 calls path B "not affected"; this case is |
| C. `scion deploy` | The profile's own dictionary (`scion-ios-deploy/src/signing.rs:180-206`) | right. **This is the pattern to copy** |

The literal is `development` in one SDK module and `production` in seven catalogue entries: `apns`, `fcm`, `onesignal`, `braze`, `clevertap`,
`live-activities`, `pushkit-voip`. The first value wins (`cli/plugin.rs:350-370`) and plugins are read before SDK modules (`:634-643`), so **adding a plugin silently changes which
APNs environment the app is signed for.** A host test pins the wrong literal: `sdk_modules.rs:710-716`. It has to be changed on purpose, with the fix.

### The rule: nobody writes the value

| # | Invariant | On violation |
|---|---|---|
| **E1** | No module, plugin or `scion.toml` may contain a value for `aps-environment`. They say `needs = ["push"]`. A literal is a **parse error** that names the file | `scion check` fails |
| **E2** | The signer copies the value from the provisioning profile, on path A and on every re-sign, as path C does | — |
| **E3** | App needs push and the profile does not grant it: stop **before compiling**. A wildcard App ID cannot have push **[general]** | **blocked**, naming the profile |
| **E4** | After signing, read the entitlement back from the finished package. A distribution signature with push must say `production`; a development one, `development`. Any other pair goes in `missing`, which already stops `--upload`, and it must also fail `--stage production` | **failed** |
| **E5** | A cached shell whose entitlements cannot be read is not reused. The `unwrap_or_else` at `release.rs:904` goes | rebuild, or **blocked** |
| **E6** | The Cargo feature `sdk-push` and `[sdk] enabled = ["push"]` must agree, in both directions, also when `[sdk]` is empty | `scion check` fails (SCION021) |
| **E7** | The build writes the same value into `Info.plist` as `ScionApsEnvironment`. E4 compares it with the signature. The app reports it with each token | **failed** |

**Why this cannot be missed.** E1 leaves no wrong value to declare. E4 looks at the package that ships and not at what was intended, so it holds for paths that do not exist yet. E7
lets the server choose the APNs host without guessing, which it must not do: APNs answers a token sent to the wrong host with `BadDeviceToken` and disconnects providers that
collect those **[Apple]**.

On path B, Xcode changes the entitlement at export and not `Info.plist`. In the generated project, `ScionApsEnvironment` should therefore be a build setting: development for Debug,
production for Release. That matches the one export method Scion writes, `app-store-connect` (`cli/release.rs:1042`) **[inferred; not built]**. TestFlight uses `production` **[Apple]**.

Owners: E1, E2, E6 → A15. E3, E4, E5, E7 → A15 with the coordinator (`ship.rs`). All are host-testable with the profile fixture in `cli/signing.rs:356`.

## 5. The contract, part by part

Scion's floor is iOS 15.0. "Entitlement" means beyond a normal signature.

| Part | Apple API | Min iOS | Entitlement or key | Given to Rust |
|---|---|---|---|---|
| Authorization | `requestAuthorization(options:)`, `notificationSettings()` | 10 | none | `Authorization`, `Settings` |
| Provisional | `.provisional` | 12 | none | `Authorization::Provisional` |
| Time-sensitive | `interruptionLevel = .timeSensitive` | 15 | `com.apple.developer.usernotifications.time-sensitive` **[general]** | `Settings.time_sensitive` |
| Critical | `.criticalAlert` | 12 | `com.apple.developer.usernotifications.critical-alerts`, **granted by Apple on request** | `Settings.critical` |
| Registration | `registerForRemoteNotifications()` and two app-delegate methods | 8 | `aps-environment` | `DeviceToken`, or an error |
| Local, scheduled | `add(_:)` with an interval, calendar or region trigger | 10 | none; a region needs location permission **[general]** | `Outcome<()>` |
| Foreground arrival | `willPresent` | 10 | — | the message; the app returns how to show it |
| Tap, action, dismissal | `didReceive response` | 10 | — | `Response` |
| Categories, actions | `setNotificationCategories(_:)` | 10 | none | `Action::Custom(id)` |
| Badge | `setBadgeCount(_:)`; before 16, `applicationIconBadgeNumber` | 16 / 2 | badge permission | `Outcome<()>` |
| Local image, sound | `UNNotificationAttachment`, `UNNotificationSound` | 10 | none | `Outcome<()>` |
| Remote image, decryption | `UNNotificationServiceExtension` | 10 | **extension target** | receipt through an App Group |
| Custom notification view | `UNNotificationContentExtension` | 10 | **extension target** | — |
| Background push | `didReceiveRemoteNotification:fetchCompletionHandler:` | 7 | `UIBackgroundModes: remote-notification` | process-scope handler |

All of them are Objective-C and bound in `objc2-user-notifications` or `objc2-ui-kit` 0.3.2, both already in `Cargo.lock`.

### 5.1 Authorization

- `authorize` waits for the user. The prompt appears once per install; later calls return the stored answer **[Apple]**.
- **A refusal is `Passed(Denied)`.** The question was asked and answered. What becomes `Blocked(Permission)` is a later `schedule`. This keeps "the user said no" apart from "the call broke".
- `Provisional` stays its own value. Such notifications arrive silently, in Notification Center only **[Apple]**. Reporting `Granted`, as today, makes an app believe it can interrupt.
- `Critical` without Apple's entitlement is `Blocked(Entitlement)`, decided from the signed app and not by trying.
- After a refusal the only way back is Settings: open `openNotificationSettingsURLString` (iOS 16), or the app's settings page before that.
- Guideline 4.5.4: push must not be required for the app to work, and marketing needs an opt-in **and** an opt-out inside the app. The API cannot enforce this; the docs and the scaffold must say it.

### 5.2 Registration and tokens

1. Register **at every launch** and send the result every time. Never store the token on the phone. Never assume its length **[both Apple]**.
2. Registration does not need permission: background pushes work without it, and alerts then arrive silently **[Apple]**. Do not chain the two.
3. A token can arrive without being asked for, for example after a restore **[Apple]**. `on_token` stays for that.
4. `register()` starts the transport from `install_remote` if there is one, and APNs otherwise. **Both platforms, same rule.** This closes P4 and the Android defect together.
5. On sign-out: tell the server first, then `unregisterForRemoteNotifications()`.

| What happens | Outcome |
|---|---|
| Token | `Passed(DeviceToken)` |
| Error, and the signed app has no `aps-environment` | `Blocked(Entitlement)` |
| Any other error | `Failed`, with Apple's code and text. Retry later |
| Nothing before the deadline | `Inconclusive`. A late token still fires `on_token` |
| Embedded, and the host does not forward tokens | `Blocked(NoHost)` |

### 5.3 Local notifications

- Identifiers become strings, because remote ones are. `u32` converts.
- Triggers: `Now`, `After`, `Calendar`, `Region`, each with `repeats`. A repeating interval under 60 seconds is refused before Apple is asked **[Apple's limit]**.
- iOS keeps at most 64 pending requests per app and drops the rest without an error **[general]**. `schedule` counts `pending()` first and returns `Failed(TooMany)`.
- iOS holds the schedule itself. Android's runs in the process and dies with it (A14). The same call must not mean two things: until A13 fixes that, the Android result is `Unsupported(SurvivesTermination)` for a delay, not `Passed`.

### 5.4 Arrival, by app state

| State | What iOS calls | What Scion does |
|---|---|---|
| **Foreground** | `willPresent` | Ask the app's `on_present` for `Silent`, `List`, `Banner` or `BannerWithSound`. It must answer at once. Default: today's, plus `List` |
| **Background, tap** | `didReceive response` | Runtime scope → router |
| **Background, action** | `didReceive response`, app not shown | Process scope. The phone may be locked **[Apple]** |
| **Terminated, tap** | The scene carries `notificationResponse`; the delegate, if set in time, may be called too | Cold-launch routing, below. Both sources feed one place that takes each response once |
| **Terminated, background push** | Launched into the background, no scene | Process scope |
| **Force-quit by the user** | Not launched for a background push until the app is opened or the phone restarts **[Apple]** | `Unsupported`; say so in the docs |

The completion handler is called after the work, not before. Today it is called at once (`push.rs:166`), which is right only because the work is one synchronous callback.

### 5.5 Cold launch into a route

One path, through the router:

```
UNNotificationResponse ─┐
scene notificationResponse ─┴► claim once ► LaunchReason ► "link" ► Router::handle_deep_link ► gate ► route
OS URL (exists today) ──────────────────────────────────► same call
```

1. The payload names its destination with **one top-level key, `link`**, a URL the app's `Route::parse_deep_link` already understands. No second route table. An app can replace the extraction with a plain function.
2. The delegate is set in `willFinishLaunching`. It stores the response; the scene's copy is read before `boot_state`. **Claim once**, by request identifier, delivery date and action, so two sources do not open two screens.
3. `RouterHost` subscribes to both events where it subscribes to one now (`router_host.rs:875`). The switch `connect_deep_links(false)` turns off both.
4. **Order:** restored navigation, then the gate, then the link. That is today's order for links, since the link is applied by the first flush after the build.
5. A link no route matches must not vanish. `handle_deep_link` returns `false` and `wire_deep_links` throws that away (`router_host.rs:885`). It becomes an `on_unrouted` event, `Failed(NoRoute)`.
6. **A link only navigates.** It never pays, deletes or signs in. Anyone who can make the phone open a URL can send the same string.
7. Kept taps: the newest one, for a few minutes, and only from launch. Not an unlimited list (P11).

### 5.6 Categories and actions

- Declared once, in the launch function, as a complete set: `setNotificationCategories` **replaces** everything registered before **[Apple]**. Two plugins that both call it erase each other, so only the host calls it, with the union.
- Action identifiers are unique across all categories **[Apple]**. A duplicate is refused at registration.
- iOS shows up to ten actions, and only two when space is short **[Apple]**. The first two should be the ones that matter.
- An action without `foreground` runs with no interface: process scope. With `foreground`, it is a tap and goes to the router.
- `Dismiss` arrives only for categories that ask for it.

### 5.7 Background pushes

They are a hint, never a delivery. The API name should say so: `on_background_hint`.

- Low priority. Apple says not to send more than two or three an hour, holds only the newest, and discards it if the app is killed. The phone has a daily power budget, and the limit is off when run from Xcode, so **a test on a desk proves less than it seems [all Apple]**.
- 30 seconds, then the app is terminated **[Apple]**. The host arms its own timer at 25 seconds, calls the completion with "failed", and records `Inconclusive`.
- The background mode is opt-in: `[push] background = true`. Guideline 2.5.4 allows background modes only for their purpose, so the module must not add it to every app.
- Until P10 is fixed, **unsupported**, and the five plugins must stop asking for the mode.

### 5.8 Rich notifications

A **local** notification can carry an image today's app process has on disk: no extension. A **remote** one needs a service extension: a second bundle with its own ID, profile and
`Info.plist`. No Scion path builds one (A12, "Where the zero-Xcode line is").

**No Swift is required.** Apple loads the class that `NSExtensionPrincipalClass` names, and `objc2-user-notifications` binds the base class. A Rust service
extension is possible in principle **[inferred; nobody has tried]**. It must be tiny: extensions have much lower memory limits **[Apple]**.

It runs only when the payload has `mutable-content: 1` and an alert **[Apple]**. If it fails or is too slow, the user sees the original text. **So the original text must always be safe to
show.** Never send "decrypting…" as the only content.

A service extension is also the only way to know that an alert was *delivered* while the app was not running (backend-contract §6).

### 5.9 The delegate

One object, owned by the process, alive for its whole life. It must: call every completion handler exactly once, on the main thread, including after a panic; hold no lock while calling the app; and never touch a runtime that may not exist.

**Embedded** (P9): never call `setDelegate` when one is set. The host forwards instead: `scion::brownfield::{device_token, registration_failed, notification_response, will_present}`. Until the host calls the first one, push is `Blocked(NoHost)`.

## 6. What waits on the owner's Swift ruling

| | If Swift is allowed in one directory | If not |
|---|---|---|
| §3 to §5.7, all of it | same | same |
| Service extension | Swift or Rust, in the extension target | Rust only |
| Content extension | Swift or Rust | Rust only |
| Live Activity pushes (`apns-push-type: liveactivity`) | possible | **unsupported**; remove the catalogue entry |

Both columns need the extension target (A12, S11). Allowing Swift also means changing `SCION004` and `SCION005`, which refuse any `.swift` file today (`cli/check.rs:313-320`, `:756-775`).

## 7. Order of work

| # | Change | Closes | Owner | Test |
|---|---|---|---|---|
| 1 | §4, E1 to E6 | P5, P7 | A15, coordinator | host |
| 2 | Launch function, `LaunchReason`, delegate in `willFinishLaunching` | P1, P10 | A7, A2 | host for the logic; run **blocked** |
| 3 | Notification link through `RouterHost`, claim once, `on_unrouted` | P2, P11 | A2, router owner | host |
| 4 | `Outcome` from every call; `register` starts the transport | P3, P4, P6, P8 | A2, A13 | host |
| 5 | Embedded mode forwards | P9 | A2 | host for the decision |
| 6 | Categories, actions, presentation choice | P12 | A2 | host for the decision |
| 7 | Background hints | P13 | A2 | device |
| 8 | Extension target, then rich push | — | A15, owner | device |

Items 1 and 3 are the smallest and remove the two worst surprises.

## 8. Not assessed

- Whether a cold tap is really lost at HEAD (P1). Apple's text says it may be. Needs one run on a phone or a Simulator.
- What App Store Connect says to a `development` entitlement. A12 left it open and it still is.
- Whether a Rust service extension links and loads. Needs the extension target.
- Push inside an over-the-air wasm guest. The guest has no push interface that I found; I did not look further.
- iOS 27 changes to notifications. 0.3.2 of the bindings predates them.

## Sources

Apple, read 29 December 2026:
[UNUserNotificationCenterDelegate](https://developer.apple.com/documentation/usernotifications/unusernotificationcenterdelegate) ·
[notificationResponse](https://developer.apple.com/documentation/uikit/uiscene/connectionoptions/notificationresponse) ·
[launch sequence](https://developer.apple.com/documentation/uikit/about-the-app-launch-sequence) ·
[asking permission](https://developer.apple.com/documentation/usernotifications/asking-permission-to-use-notifications) ·
[registering with APNs](https://developer.apple.com/documentation/usernotifications/registering-your-app-with-apns) ·
[didRegister](https://developer.apple.com/documentation/uikit/uiapplicationdelegate/application(_:didregisterforremotenotificationswithdevicetoken:)) ·
[`aps-environment`](https://developer.apple.com/documentation/bundleresources/entitlements/aps-environment) ·
[critical alerts](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.usernotifications.critical-alerts) ·
[scheduling](https://developer.apple.com/documentation/usernotifications/scheduling-a-notification-locally-from-your-app) ·
[interval trigger](https://developer.apple.com/documentation/usernotifications/untimeintervalnotificationtrigger/init(timeinterval:repeats:)) ·
[handling responses](https://developer.apple.com/documentation/usernotifications/handling-notifications-and-notification-related-actions) ·
[actionable types](https://developer.apple.com/documentation/usernotifications/declaring-your-actionable-notification-types) ·
[setNotificationCategories](https://developer.apple.com/documentation/usernotifications/unusernotificationcenter/setnotificationcategories(_:)) ·
[UNNotificationCategory](https://developer.apple.com/documentation/usernotifications/unnotificationcategory) ·
[background updates](https://developer.apple.com/documentation/usernotifications/pushing-background-updates-to-your-app) ·
[didReceiveRemoteNotification](https://developer.apple.com/documentation/uikit/uiapplicationdelegate/application(_:didreceiveremotenotification:fetchcompletionhandler:)) ·
[troubleshooting](https://developer.apple.com/documentation/usernotifications/troubleshooting-push-notifications) ·
[service extension](https://developer.apple.com/documentation/usernotifications/unnotificationserviceextension) ·
[content extension](https://developer.apple.com/documentation/usernotificationsui/unnotificationcontentextension) ·
[extension programming guide](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/ExtensionCreation.html) ·
[review guidelines](https://developer.apple.com/app-store/review/guidelines/).

The entitlement names for time-sensitive notifications could not be confirmed: Apple's page for it returns 404. Error codes come from the generated bindings in `objc2-user-notifications` 0.3.2.
