# Apple system services: state at HEAD and what each would take

A11, 2026-12-29. Code read at `a268201`; nothing was built or run. Companions: [apns-contract.md](apns-contract.md),
[verification.md](verification.md). It builds on A14's [apple.md](../native-libraries/apple.md) and A12's
[signing-audit.md](../apple-distribution/signing-audit.md) and does not repeat them.

**Labels.** `file:line` is read at HEAD. **[Apple]**: Apple's documentation, listed at the end. **[general]**: general knowledge, not looked up.
**[inferred]**: reasoning nothing here confirmed. `ios/` is `crates/scion-ios/src/`, `cli/` is `crates/scion-cli/src/`, `catalog` is `crates/scion-plugin/catalog.toml`.

## Summary

- **Of 16 services, 11 need only Rust**, 2 need an extension target but no Swift, 2 need both, and App Intents needs Swift in the app target.
- **The Swift ruling decides four things:** WidgetKit, ActivityKit, the Dynamic Island and App Intents. **The extension target decides more, and is the better thing to settle first.**
- **Start with AuthenticationServices.** I agree with A14. Sign-in with Apple and web sign-in need no new build path. Passkeys wait for A12's S4.
- **Background tasks cannot be added the way other modules were.** Registered from `boot_state` they would be too late, and a reconnecting scene would register twice, for which iOS kills the app.
- **Two new traps in the catalogue:** `device-attestation` points development phones at Apple's production fraud metrics, and `background-tasks` ships a placeholder identifier.

## 1. The table

**Gate:** **R** Rust through `objc2` · **X** an app-extension target, which no build path makes · **S** Swift.

| Service | Class | At HEAD | Gate | Min iOS | Entitlement or key |
|---|---|---|---|---|---|
| Web sign-in (`ASWebAuthenticationSession`) | missing | A trait and a debug mock, documented as "interface only" (`scion-platform/src/lib.rs:175-234`) | R | 12 | none |
| Sign in with Apple | missing | Catalogue `apple-auth`, whose adapter nothing calls | R | 13 | `com.apple.developer.applesignin` |
| Passkeys | missing | Catalogue `passkeys`, with a placeholder domain (`catalog:510`) | R | 15 | `webcredentials:` associated domain |
| App Attest | missing | Catalogue `device-attestation` (`catalog:3972`) | R | 14 | `…devicecheck.appattest-environment`, optional |
| DeviceCheck | missing | nothing | R | 11 | none |
| Keychain | **partial**, one defect | get, set, delete (`ios/secure_storage.rs`) | R | 2 | none; sharing needs a group |
| LocalAuthentication | **partial**, one defect | prompt and availability (`ios/sdk/biometrics.rs`) | R | 8 | `NSFaceIDUsageDescription` |
| `BGAppRefreshTask`, `BGProcessingTask` | missing | Catalogue only. No launch hook | R | 13 | `fetch`, `processing`, permitted identifiers |
| `BGContinuedProcessingTask` | missing | nothing | R, but no binding | 26 | permitted identifiers |
| Background `URLSession` | missing | Only the default session (`ios/net.rs:117`) | R | 7 | none |
| App Groups | **partial** | The entitlement and its privacy reason are written (`cli/store_audit.rs:56`, `:96`). No API opens the container | R; useful with X | 7 | `com.apple.security.application-groups` |
| Share extension | unsupported | `sdk::share` sends only | X | 8 | App Group |
| Notification extensions | unsupported | [apns-contract](apns-contract.md) §5.8 | X | 10 | App Group for receipts |
| WidgetKit | unsupported | Catalogue `home-widgets` promises it (`catalog:3818`) | X + S | 14 | App Group |
| ActivityKit, Dynamic Island | unsupported | Catalogue `live-activities` promises it (`catalog:1467`) | X + S | 16.1 | `NSSupportsLiveActivities` |
| App Intents, Shortcuts | unsupported | nothing | S | 16 | none |

No row is `verified` and none is `delegated`. The highest tier is **code-read**. Bindings `objc2-authentication-services`, `-device-check`, `-background-tasks`, `-security` and `-local-authentication` are published at 0.3.2 (4 October 2025).
`objc2-widget-kit`, `-activity-kit` and `-app-intents` **do not exist** on crates.io. Checked 29 December 2026.

All APIs below return A14's `Outcome`.

## 2. AuthenticationServices

One module, `sdk::sign_in`, with one delegate and one presentation anchor (the scene's window, which `app.rs` already keeps). It replaces the catalogue's `apple-auth` and `passkeys` on iOS, so there is one implementation and not two. The framework is already
linked into every Xcode-built app for no caller (`cli/xcode.rs:32`).

| Call | Result | Notes |
|---|---|---|
| `web(url, callback_scheme, ephemeral)` | callback URL | Only the calling app's session gets the callback, even if another app claims the scheme **[Apple]**. So it is safer than the custom-scheme route through `OPEN_URL`. PKCE and `state` remain the app's job |
| `apple(scopes, nonce)` | user ID, identity token, code, and name and email **the first time only [general]** | Save the name and email at once, before any network call can fail |
| `apple_state(user_id)` | authorised, revoked, not found | Check at launch **[Apple]** |
| `passkey_register`, `passkey_assert` | credential for the server | The server makes and checks the challenge. An associated domain is required, or the request returns an error **[Apple]** |

| Situation | Outcome |
|---|---|
| User closes the sheet | `NotExecuted(UserDeclined)`. Never show it as an error |
| Entitlement or associated domain missing | `Blocked(Entitlement)`, found by `scion check` and not by the user |
| No passkey on this phone | `Passed(NoCredential)`: offer registration |
| Signed in, server not reached | `Inconclusive` |

- **Never trust the client's word.** The server verifies Apple's token, its audience, and the nonce.
- **The button.** Apple's own `ASAuthorizationAppleIDButton` should be mounted through `cx.platform_view`. That keeps the "native view" rule and the button's required look.
- **Server events.** Apple sends `consent-revoked` and `account-deleted` to the server **[Apple]**. A server that ignores them keeps accounts it should have closed.
- **Guideline 4.8:** an app that offers a third-party login must also offer one that limits data and hides the email. 5.1.1(v): accounts can be deleted inside the app.
- **Passkeys wait for S4.** `[links] hosts` writes nothing on iOS (`cli/links.rs:85-88`). The same fix should write `applinks:` and `webcredentials:`. Universal links also need `scene:continueUserActivity:`, which is missing from the scene delegate (`ios/app.rs:1207-1272`).

## 3. App Attest and DeviceCheck

- Check `isSupported` first, and let the server cope with "no" **[Apple]**. That is `Unsupported`, not `Failed`.
- The key ID must be stored, because it cannot be asked for again. Keys do not survive a reinstall, a restore or a new phone **[Apple]**. **Keychain items do survive a reinstall [general]**, so a stored key ID can outlive its key. Treat "invalid key" as "make a new one", once.
- `serverUnavailable`: retry later with the **same** key. Any other error: throw the key away **[Apple]**. Two different outcomes, `Inconclusive` and `Failed`.
- **No repeat of the push trap in shipped apps.** After TestFlight or App Store distribution the entitlement is ignored and production is used **[Apple]**. The trap is the other way round: `catalog:3980` sets `production`, so *development* phones would write to the real fraud metrics, which cannot be reset. **Remove that value.** Without it, development uses the sandbox **[Apple]**.
- It is evidence, not proof: Apple says it cannot detect a compromised system. It is no reason to put secrets in the app.

## 4. Keychain

`SecureStorage` stores one generic password per key, readable after first unlock, on this phone only (`ios/secure_storage.rs:36-40`, `:77`). That is a sound default, and the right one for background work.

| Gap | Class | Detail |
|---|---|---|
| Duplicate on add reports success | **defective** | A14's finding 5, `:96`. The new value is lost |
| **"Locked" looks like any error** | partial | Before the first unlock after a restart, reads fail. The code returns `System("OSStatus …")` (`:128`). An app woken by a push would probably sign the user out. Needs its own answer: `Blocked(DeviceLocked)` |
| No protection by Face ID | missing | Needs `SecAccessControl` with `userPresence` or `biometryCurrentSet`. See §5 |
| Accessibility cannot be chosen | missing | Offer `WhenPasscodeSet` and `WhenUnlocked` for the most sensitive items |
| No access group | missing | An extension cannot read the app's items. An App Group name can serve as the group **[Apple]** |
| Items survive deleting the app | missing, undocumented | **[general]** A new install finds the old session. Document it, and offer a first-run clean |
| `sdk::secure_store` holds text only | partial | `scion-platform/src/sdk/secure_store.rs` |

**API:** keep `set`, `get`, `delete`. Add `set_with(key, value, Protection)`, where `Protection` names the choice in words, not in Apple's constants.

## 5. LocalAuthentication

- A14's finding 4 stands: a passed prompt releases nothing, so patched code can skip it. **The answer is one feature with §4, not two:** store with `Protection::UserPresence`, and let the Keychain ask. Keep `authenticate` for "confirm it is you" screens and document that it protects no data.
- **It reports the wrong method.** With passcode fallback allowed, *every* success is returned as `AuthenticatedWithFallback`, also when Face ID succeeded (`ios/sdk/biometrics.rs:69-73`). `defective`, low. LocalAuthentication does not say which was used **[general]**, so the honest value is "authenticated, method unknown".
- "Not enrolled", "locked out" and "no passcode" all become `Failed(text)` (`:86-90`). They are `Blocked`, each with a different thing for the user to do.
- Optic ID is reported as "no sensor" (`:44-48`). Each prompt leaks its context and block (`:98-100`): small, and easy to fix with an owned slot.

## 6. Background work

### Restrictions that shape the API

| Limit | Source |
|---|---|
| iOS decides when, and whether. A date is the earliest, not a promise | [Apple] |
| Refresh: up to 30 s. Processing: minutes, only while the phone is idle, ended when the user picks it up | [Apple] |
| **1** refresh and **10** processing requests may wait | [Apple] |
| Every identifier must be listed in `Info.plist`, and every listed one needs a handler, before launch finishes | [Apple] |
| **Registering an identifier twice kills the app** | [Apple] |
| The Simulator does not run them | [Apple] |
| `submit(_:)` is deprecated in iOS 27.0 for `submitTaskRequest(_:completionHandler:)`, which must not be called on the main thread | [Apple] |
| The user can turn background refresh off for the app | [Apple] |

### Contract

- Handlers are declared in the launch function ([apns-contract](apns-contract.md) §3), in **process scope**: storage and network, no signals. Not in `install_all`: it runs after launch has finished and again for each new scene (`ios/app.rs:1370-1376`, `:1444`), which breaks both rules above.
- One table in `scion.toml`, `[background] refresh = ["id"]`, `processing = ["id"]`, writes the modes and the identifiers. The host compares it with the handlers at launch and in debug builds stops with the missing name.
- The host owns the expiry handler and completes the task exactly once: `Failed` when expired.
- `schedule` returns `Passed` when *accepted*. That the task will run is `Inconclusive` until it does, and the names must say so: `request_refresh`, not `run_every`.
- Use the new submit call when the system has it and the old one before, as `sdk/push.rs:96` does for badges. The 0.3.2 binding predates iOS 27.
- **Catalogue:** `background-tasks` writes `com.example.app.refresh` into the app's `Info.plist` (`catalog:3800`) with no handler behind it. Remove the entry's plist keys now.

**Background transfers** are a different tool: iOS moves the file, and relaunches the app when done. They need a session with a fixed identifier, uploads from a file, a delegate, and
`application:handleEventsForBackgroundURLSession:` in the app delegate (missing). On relaunch the session must be made again with the same name **[Apple]**. State to keep on disk: which transfer belongs to what. A9 owns the network crate; the launch side is the same function.

**Finishing a save** when the user leaves needs `beginBackgroundTask`. It is missing. The state snapshot does not need it: it is written inside the background callback (`runtime.rs:328-331`).

## 7. App Groups and extensions

**An API without an extension has no user.** Add `filesystem::shared_dir(group)` over `containerURL(forSecurityApplicationGroupIdentifier:)` with the first extension, not before. On iOS it returns nothing for a group the app was not signed for **[Apple]**: `Blocked(Entitlement)`. A12's S3 applies, since the signer compares keys, not values: a wrong group name passes today.

**Extension target (A12, S11).** One design serves all of them. From this side it must also provide:

1. Its own bundle ID under the app's, its own profile and entitlements, and the shared group.
2. Its own privacy manifest and the same E4 read-back for each nested bundle.
3. **A small Rust library, not the app.** No runtime, layout engine or mounter. Memory limits are far below an app's **[Apple]**. An extension that links `scion-ios` would be the first thing iOS kills **[inferred]**.
4. A refusal on path A before compiling: `Unsupported`.

| Extension | Swift? | Reason |
|---|---|---|
| Notification service | no | Principal class by name; base class bound in `objc2-user-notifications` |
| Notification content | no | A `UIViewController`; protocol in `objc2-user-notifications-ui` |
| Share | no | A `UIViewController` **[general]** |
| Widget, Live Activity | **yes** | "You build widgets using SwiftUI" **[Apple]** |

"No Swift" here means the class can be written with `objc2`. **Nobody has linked an extension from Rust in this project [inferred].** The first one should be the notification service extension: it has no interface, and it is the one apps ask for.

## 8. WidgetKit, ActivityKit and App Intents

All three are Swift types with no Objective-C face. They are designed here only as far as the ruling allows.

**If Swift is allowed in `ios/<extension>/`:**

- **Widgets.** Rust writes a small JSON file into the App Group and asks for a reload; Swift reads and draws it. The widget never calls Rust. A widget that people look at often gets about 40 to 70 refreshes a day, entries at least 5 minutes apart **[Apple]**, so `reload` is a request.
- **Live Activities.** Start, update and end are Swift calls behind A14's adapter bridge, plus the widget extension. Limits: 8 hours active and at most 12 on the Lock Screen, 4 KB of data, no network **[Apple]**. The state type exists twice, in Swift and in what Rust and the server send. Generate one from the other or test that they match: Apple requires the push's content to match the Swift type. **The Dynamic Island is not separate work;** all presentations are required.
- **App Intents.** Apple's compiler generates the information Siri reads, at build time **[Apple]**. A14 asked whether an `.xcframework` is enough. Apple's answer for frameworks is `AppIntentsPackage` (iOS 17), and it needs a matching type **in the app itself [Apple]**. So an adapter alone is not enough, and the app target must hold Swift. An intent should do one thing: produce a `link` and give it to the router.

**If not:** all three are **unsupported on iOS**, permanently and in writing. Remove `home-widgets` and `live-activities` from the catalogue on iOS. What remains without Swift: Home Screen quick actions, `NSUserActivity` suggestions, and the older SiriKit classes in `objc2-intents`.

**Either way, today:** both catalogue entries promise what no build can deliver. Mark them now; it does not depend on the ruling. My recommendation is A12's: allow Swift in that one directory. A widget cannot be Rust, and a small exact exception is more honest than a catalogue that says otherwise.

## 9. Order

| # | Work | Waits on |
|---|---|---|
| 1 | Catalogue corrections: attestation value, background identifiers, widgets and activities marked unsupported | nothing |
| 2 | Keychain: retry on duplicate, `DeviceLocked` | nothing |
| 3 | `sdk::sign_in`: web, then Apple | nothing for the code; an account to prove it |
| 4 | `Protection` in the Keychain, joined with Face ID | 2 |
| 5 | Launch function, then background tasks and transfers | A7 |
| 6 | Associated domains (S4), universal links, passkeys | A15 |
| 7 | App Attest | a server that checks it |
| 8 | Extension target; notification service extension first | A15 |
| 9 | Widgets, activities, intents | **the owner's ruling**, and 8 |

## 10. Not assessed

- Whether any of this works on a phone. Everything here is reading.
- Which Apple error codes separate "entitlement missing" from "domain not verified" in AuthenticationServices. Collect them from a real run.
- PushKit and CallKit. A VoIP app needs both; Apple does not allow one without the other. The catalogue has `pushkit-voip`. Out of scope unless an app asks.
- Whether Xcode's privacy report accepts a Rust-only extension.

## Sources

Apple, read 29 December 2026:
[web sign-in](https://developer.apple.com/documentation/authenticationservices/aswebauthenticationsession) ·
[Sign in with Apple](https://developer.apple.com/documentation/authenticationservices/implementing-user-authentication-with-sign-in-with-apple) ·
[account changes](https://developer.apple.com/documentation/signinwithapple/processing-changes-for-sign-in-with-apple-accounts) ·
[passkeys](https://developer.apple.com/documentation/authenticationservices/supporting-passkeys) ·
[associated domains](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.associated-domains) ·
[App Attest](https://developer.apple.com/documentation/devicecheck/establishing-your-app-s-integrity), its [preparation](https://developer.apple.com/documentation/devicecheck/preparing-to-use-the-app-attest-service) and [entitlement](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.devicecheck.appattest-environment) ·
[DCDevice](https://developer.apple.com/documentation/devicecheck/dcdevice) ·
[Keychain accessibility](https://developer.apple.com/documentation/security/restricting-keychain-item-accessibility) and [sharing](https://developer.apple.com/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps) ·
[Face ID with the Keychain](https://developer.apple.com/documentation/localauthentication/accessing-keychain-items-with-face-id-or-touch-id) ·
[background strategies](https://developer.apple.com/documentation/backgroundtasks/choosing-background-strategies-for-your-app) ·
[register](https://developer.apple.com/documentation/backgroundtasks/bgtaskscheduler/register(fortaskwithidentifier:using:launchhandler:)) ·
[submit](https://developer.apple.com/documentation/backgroundtasks/bgtaskscheduler/submit(_:)) and its [replacement](https://developer.apple.com/documentation/backgroundtasks/bgtaskscheduler/submittaskrequest(_:completionhandler:)) ·
[`unavailable`](https://developer.apple.com/documentation/backgroundtasks/bgtaskscheduler/error/code/unavailable) ·
[background downloads](https://developer.apple.com/documentation/foundation/downloading-files-in-the-background) ·
[app groups](https://developer.apple.com/documentation/xcode/configuring-app-groups) ·
[widgets](https://developer.apple.com/documentation/widgetkit/creating-a-widget-extension) and their [budget](https://developer.apple.com/documentation/widgetkit/keeping-a-widget-up-to-date) ·
[Live Activities](https://developer.apple.com/documentation/activitykit/displaying-live-data-with-live-activities) ·
[App Intents](https://developer.apple.com/documentation/appintents) and [AppIntentsPackage](https://developer.apple.com/documentation/appintents/appintentspackage) ·
[extension limits](https://developer.apple.com/library/archive/documentation/General/Conceptual/ExtensibilityPG/ExtensionCreation.html) ·
[review guidelines](https://developer.apple.com/app-store/review/guidelines/).
