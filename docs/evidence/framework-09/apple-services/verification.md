# How each part can be verified, and what a planted fault looks like

A11, 2026-12-29. Code read at `a268201`. **Nothing here was executed.** It says what to run, where, and what must fail. Companions: [apns-contract.md](apns-contract.md) (P1 to P13, E1 to
E7), [backend-contract.md](backend-contract.md), [system-services.md](system-services.md). **[Apple]**, **[general]** and **[inferred]** mean what they mean there.

## Summary

- **The decisions can all be tested on this Mac without iOS.** Which entitlement, which route, which state: 16 of the 24 planted faults below need only a host, and seven more start there.
- **What iOS does with them cannot.** There is no Simulator here and no phone, so every such row is **blocked**, and none may be reported as passed.
- **The brief is too strict on one point.** A Simulator on Apple silicon receives **real** pushes from Apple's development servers since Xcode 14 and iOS 16 **[Apple]**. Three of our own documents say "never the Simulator". It still cannot do production
  push, background tasks or App Attest.
- **A push test on a desk can pass for the wrong reason**, in five ways listed in §4.

## 1. Where each part can be tested

| Part | Host | Simulator, iOS 16+, Apple silicon | Phone |
|---|---|---|---|
| Entitlement derived, read back, compared (E1 to E7) | **yes, completely** | — | proof that Apple accepts it |
| Outcome mapping, deadlines, one completion per call | **yes** | — | — |
| Tap → link → gate → route, claimed once | **yes**, from the response onward | yes, end to end | yes |
| Cold launch from a tap (P1) | order of our own calls only | **yes** | yes |
| Permission prompt, provisional | no | yes | yes |
| Local notification shown, cancelled, repeated | no | yes | yes |
| Token from Apple | no | yes, development only **[Apple]** | yes, both |
| Remote alert | no | yes, through the development server; or `simctl push`, which skips Apple | yes |
| Notification service extension | its text logic | yes with a real push; **not** with `simctl push` **[Apple]** | yes |
| Background push | the 30 s timer and handler | partly | **yes; only here is throttling real** |
| `BGTaskScheduler` | table against handlers | **no [Apple]** | yes |
| Production push, TestFlight | no | no | **yes, from a store-signed build** |
| Critical alerts | the refusal | no entitlement | needs Apple's grant |
| Web sign-in, Sign in with Apple | mapping | yes, with an account **[general]** | yes |
| Passkeys | server checks | partly **[general]** | yes |
| App Attest, DeviceCheck | server checks | no **[general]** | yes |
| Keychain locked before first unlock | mapping | no | yes: restart, do not unlock |
| Face ID protecting an item | mapping | prompt only | yes |
| Backend: retry, dedupe, tokens | **yes**, against a fake APNs | — | one real run |
| Widgets, Live Activities, intents | — | after the ruling | after the ruling |

**On this Mac today:** host column **not executed** (no builds in this pass). The other two **blocked**: no Simulator, and creating one is forbidden here; no phone; no account.
`scion deploy` also knows a `vphone` target (`crates/scion-ios-deploy/src/phonycode.rs:641-666`). Whether a virtual phone can get a token from Apple is **not assessed**, and an ad-hoc build carries no push entitlement. It is not a substitute for a phone here.

**Documents to correct (A15):** `ai/SKILL.md:921`, `skills/scion/references/native-capabilities.md:92` and `website/src/content/docs/guides/sdk-reference.mdx:190`. True statement: *ad-hoc builds get no token; a Simulator on
Apple silicon with iOS 16 or later can get a development token.* Whether that needs a provisioned signature I did not find in Apple's text.

## 2. Making it testable on a host

`ios/navigation.rs` and `ios/hook_bus.rs` already hold their decisions in plain Rust, tested without UIKit. Do the same here:

| Unit, no Objective-C | Input → output |
|---|---|
| `push::entitlement` (cli) | profile, module list → value, or a refusal |
| `push::decide` | settings, error code, deadline → `Outcome` |
| `push::inbox` | responses from two sources → each one once, newest kept, old ones dropped |
| `push::route` | payload → link, or none |
| `launch::table` | `scion.toml` identifiers, declared handlers → match, or the missing names |

The part in `scion-ios` then only converts Objective-C values. **What no host test proves is that iOS calls it, and when.** P1 is exactly that kind of fault. A source check, "the delegate is set in `willFinishLaunching`", can stop it coming back, and is not evidence that a tap arrives.

Backend: a small HTTP/2 server that answers with a scripted status, and can close the connection after reading the request.

## 3. Planted faults

Each is put in on purpose, seen to fail, then removed. **A check that stays green with its fault in place is not a check.** "Today" is what HEAD would do by reading.

| # | Fault | Where | Must produce | Today |
|---|---|---|---|---|
| F1 | Store profile, `push` module on | host | signed value `production` | signs `development`, says nothing |
| F2 | Development profile, `push` and `fcm` | host | `development` | signs `production` |
| F3 | A plugin manifest that contains `aps-environment` | host | parse error naming the file | accepted |
| F4 | Profile without push, app with push | host | **blocked** before compiling | a warning in the notes |
| F5 | Finished package edited to `development`, distribution certificate | host | E4 **failed**; upload and `--stage production` refuse | passes the audit |
| F6 | Cached shell whose entitlements cannot be read | host, stand-in `codesign` | not reused | the literal is used |
| F7 | Feature `sdk-push` on, `[sdk]` empty | host | `scion check` **failed** | skipped: "nothing to check" |
| F8 | **Denied authorization**, then `schedule` | host, scripted error 1; then phone | `authorize` → `Passed(Denied)`; `schedule` → `Blocked(Permission)` | `Ok(())` |
| F9 | User granted earlier; the first call after start is `settings()` | host, delayed reply | the true value | `NotDetermined` |
| F10 | **Unregistered app**: no push entitlement, `register()` | host mapping; then phone | `Blocked(Entitlement)` | `Ok(())`, then silence |
| F11 | Offline, `register()` | host clock; then phone in flight mode | `Inconclusive` at the deadline, then a late token | waits for ever |
| F12 | `install_remote` with a recording transport, then `register()` | host | the transport's `start` ran once | never called |
| F13 | **Push tapped while terminated**, no `on_tap` in the app | host from the inbox; then Simulator or phone | the linked screen is on top, home below it | nothing routes |
| F14 | The same tap from the delegate and from the scene | host | one navigation | not applicable yet |
| F15 | Tap while signed out | host | login shown; after sign-in, the linked screen | the router part works; a tap never gets there |
| F16 | A link no route knows | host | `Failed(NoRoute)` on `on_unrouted` | `false`, thrown away |
| F17 | Scion embedded; the host has its own delegate | host for the decision; then a host app | the host keeps its delegate | replaced |
| F18 | Background push handler that never finishes | host clock; then phone | completion called at 25 s, `Inconclusive` | no handler exists |
| F19 | An identifier listed without a handler, and the reverse | host | named at launch | not applicable yet |
| F20 | Scene disconnects and reconnects | Simulator or phone | nothing registered twice | the delegate is replaced by a new one |
| F21 | APNs answers `410` with a time **before** the last report | host | token kept | no server in the tree |
| F22 | APNs answers `BadDeviceToken` for 1,000 devices | host | no token deleted; sending stopped; one alert | " |
| F23 | Connection cut after the request was read | host | `Inconclusive`; the retry keeps `apns-id` and collapse ID | " |
| F24 | Keychain read before first unlock, in a background launch | host, scripted code; then phone | `Blocked(DeviceLocked)`; the user stays signed in | an error with a number |

**Host only (16):** F1 to F7, F9, F12, F14 to F16, F19, F21 to F23. **Host first, then iOS (7):** F8, F10, F11, F13, F17, F18, F24. **iOS only (1):** F20.

## 4. How a push test passes for the wrong reason

| Trap | Guard |
|---|---|
| `simctl push` or a dropped `.apns` file never touches Apple. It proves the payload is read, nothing about tokens or entitlements | Name the method in the result. "Simulated push" and "sandbox push" are two rows |
| Background limits are off when the app runs from Xcode **[Apple]** | Install, unplug, wait. Report sent and received counts |
| "Terminated" by swiping the app away is a force-quit; iOS then stops background launches **[Apple]** | Two separate cases. For the ordinary one, let iOS end the process, or use a build that exits itself |
| The app was only in the background, so the tap was warm | Record the process ID before and after. It must differ |
| The sandbox works, so production is assumed | A development build cannot test it. TestFlight uses production **[Apple]**: that is the first honest proof of §4 of the APNs contract |
| `200` from APNs is taken as "received" | The state is `Inconclusive` until the receipt with the same `nid` arrives |

## 5. The device run, when there is one

One phone, one Apple team, one topic-specific development key and one production key held by the owner, a server the owner controls. **The owner makes the keys and the App ID.** Results go into the evidence directory without tokens, key IDs or team IDs.

1. Development build. Ask; refuse; `schedule` (F8). Reset by reinstalling.
2. Allow. `register`. Record environment and token length, not the token.
3. Alert, in the foreground, background, and after the system has ended the process (F13). Then with a tap on an action.
4. Remove push from the profile, install again (F10). Flight mode (F11).
5. Restart, do not unlock, send a background push (F24).
6. Background pushes over a day, unplugged. Report counts, not a rate.
7. **TestFlight build.** Read the entitlement from the installed package's source `.ipa` (E4), then steps 2 and 3 with the production key.
8. Send the TestFlight token to the development host on purpose, once. Expect `BadDeviceToken`, and see that the server deletes nothing (F22).

Each step ends in one of the six words. Steps 1 to 6 passing do not make step 7 pass.

## 6. State of this workstream

| | State |
|---|---|
| Contracts written against HEAD and Apple's documentation | done |
| Host tests in §3 | **not executed**: they need the implementation |
| Everything on a Simulator | **blocked**: none exists here |
| Everything on a phone, with APNs, or with an account | **blocked** |
| Extension targets | **unsupported** at HEAD |
| Widgets, Live Activities, App Intents | **unsupported** at HEAD; the owner's ruling decides whether that changes |
| P1, a lost cold tap | **inconclusive**: Apple's text says it may be lost |

## Sources

[Xcode 14 release notes](https://developer.apple.com/documentation/xcode-release-notes/xcode-14-release-notes) (sandbox pushes in the Simulator) ·
[Xcode 11.4 release notes](https://developer.apple.com/documentation/xcode-release-notes/xcode-11_4-release-notes) (simulated pushes; no service extension) ·
[`BGTaskScheduler` unavailable](https://developer.apple.com/documentation/backgroundtasks/bgtaskscheduler/error/code/unavailable) ·
[troubleshooting](https://developer.apple.com/documentation/usernotifications/troubleshooting-push-notifications) ·
[didReceiveRemoteNotification](https://developer.apple.com/documentation/uikit/uiapplicationdelegate/application(_:didreceiveremotenotification:fetchcompletionhandler:)) ·
[Push Notifications Console](https://developer.apple.com/documentation/usernotifications/testing-notifications-using-the-push-notification-console) ·
[`aps-environment`](https://developer.apple.com/documentation/bundleresources/entitlements/aps-environment).
Read 29 December 2026.
