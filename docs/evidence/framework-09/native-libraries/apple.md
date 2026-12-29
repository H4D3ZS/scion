# Apple native libraries: what Scion has, and what each framework would take

A14, 2026-12-29. Code read at `431a793`; none of the source files cited here had changed by `d45e43c`. Nothing was
built or run. Companion documents: [android.md](android.md), [interop.md](interop.md).

## Summary

- **No `sdk::*` module is verified on iOS.** A1 found no committed result for any module on a phone, an emulator or
  a Simulator ([capability-matrix.md](../audit/capability-matrix.md) §7). Only the view and animation layers have Simulator runs, and those are
  from older commits.
- **Most missing frameworks need no Swift.** Of the 36 frameworks in the brief, 30 have an Objective-C API and
  a published `objc2-*` crate. Those can be added the way `sdk-location` was.
- **Five need Swift:** SwiftUI, WidgetKit, ActivityKit, App Intents and Foundation Models. StoreKit needs it too
  for anything current, because Apple marks the Objective-C purchase API "No longer supported". MetricKit
  joined them in iOS 27.
- **Widgets, Live Activities, the Dynamic Island and share extensions cannot be built today, even with a Swift
  adapter.** They live in an app extension, and the generated Xcode project has one target (`xcode.rs:475-501`).
- **The Swift adapter route already exists on paper and is not connected.** `scion plugin new` writes the Swift, but no
  Rust code calls it. See [interop.md](interop.md) §1. Every row below that says "adapter" waits on that.

## Reading the table

**State** is one of verified · partial · defective · missing · delegated · unsupported. **Tier** is the highest evidence on
record. `@commit` marks a historical run, which is not evidence for HEAD.

**Shape:**

| Code | Meaning |
|---|---|
| **O** | Objective-C or C API; direct `objc2` binding, no Swift |
| **A** | Swift-only; needs a small Swift adapter behind an `@_cdecl` function, built into an `.xcframework` |
| **X** | also needs an app-extension target, which no Scion build path makes |

**Cost.** System frameworks add nothing to the app's download; only the code that calls them does. The figure in the Cost
column is the published size of the binding crate, a rough guide to compile time. Every `objc2-*` framework crate is at
**0.3.2**, licensed Zlib, Apache-2.0 or MIT. Each class is a Cargo feature, so a module compiles only what it names. I
could not measure what any of them adds to a binary.

**One maintenance risk covers all of them:** 0.3.2 is dated 4 October 2025 and nothing newer has been published. The repository is
active (last push 10 December 2026), but iOS 27 symbols have no published binding. New APIs need `msg_send!`, which Scion
already uses in many modules.

**Min OS** is Apple's figure. Scion's floor is iOS 15.0 (`store_audit.rs:23`), so anything above it has to be checked at run
time, as `push.rs:96` does.

## A. Frameworks in the brief

`ios/` is `crates/scion-ios/src/`. `cli/` is `crates/scion-cli/src/`.

| Framework | State · tier | In Scion today | Shape, crate | Min OS | Entitlement or key | Cost | What it would take |
|---|---|---|---|---|---|---|---|
| UIKit | verified · simulator @`61ed51c` | The mounter (`ios/mounter.rs`); 16 widget kinds (`scion-core/src/mutation.rs:18`) | O `objc2-ui-kit` | 2.0 | none | 539 KB crate, in use | Nothing here. Text-field keyboard types are A1's gap |
| SwiftUI | missing | No reference. A hosted view would enter through `platform_view` (`ios/embed.rs:78`) | A | 13.0 | none | adapter only | One adapter that returns a `UIHostingController`'s view for a slot. Not a general SwiftUI bridge |
| Core Animation | verified · simulator @`109da4b` | The motion engine drives layers | O `objc2-quartz-core` | 2.0 | none | 29 KB, in use | Nothing |
| Foundation | verified · simulator @`61ed51c`, for what those runs used | `scion::net` over `NSURLSession` (`ios/net.rs:117`), default session only | O `objc2-foundation` | 2.0 | none | 337 KB, in use | Background transfers need a background session and an app-delegate callback; neither exists |
| StoreKit 2 | missing | Catalogue entry only (`plugins/catalog.toml:76`) | **A**. `objc2-store-kit` binds only the old API, which Apple deprecated in iOS 18 | 15.0 | In-App Purchase on the App ID | adapter only | Adapter over `Product`, `Transaction.updates` and `AppStore`. A10 owns the design |
| UserNotifications | partial · code-read | Permission, local scheduling, tap, APNs token (`ios/sdk/push.rs:30-108`, `ios/app.rs:1319`) | O `objc2-user-notifications` | 10.0 | `aps-environment` | 12 KB, in use | Categories and actions are plain `objc2`. Images in a push need a service extension (X) |
| AuthenticationServices | missing | No call anywhere, yet every Xcode-built app links it (`cli/xcode.rs:32`) | O `objc2-authentication-services` | 12.0 web session, 13.0 Apple sign-in, 15.0 passkeys | per feature | 59 KB | An `sdk` module with two delegates. **Highest-value O row:** guideline 4.8 needs it, and so does OAuth |
| Security | partial · code-read | Keychain get, set, delete (`ios/secure_storage.rs:69-139`) | O, hand-declared; `objc2-security` exists | 2.0 | none; access groups need `keychain-access-groups` | in use | Add biometric access control. Fix finding 5 |
| LocalAuthentication | partial · code-read | Face ID and Touch ID prompt (`ios/sdk/biometrics.rs`) | O, by `msg_send!`; crate exists | 8.0 | `NSFaceIDUsageDescription` | 19 KB if adopted | See finding 4: a passed prompt protects no secret |
| BackgroundTasks | missing | No call, and no hook to register one from (finding 6) | O `objc2-background-tasks` | 13.0 | `UIBackgroundModes`, `BGTaskSchedulerPermittedIdentifiers` | 11 KB | A launch-time registration point, then the module |
| AVFoundation | partial · code-read | Camera, QR, record, play (`ios/sdk/camera.rs`, `audio.rs`, `video.rs`) | O, by `msg_send!`; crate exists | 2.2 | camera and microphone strings | 490 KB if adopted | Several players at once, audio-session control, interruption handling |
| AVKit | missing | Declared for `video` (`cli/sdk_modules.rs:180`) and never used: playback is an `AVPlayerLayer` with no controls (`ios/sdk/video.rs:78`) | O `objc2-av-kit` | 8.0 | background audio mode for Picture in Picture | 17 KB | Offer `AVPlayerViewController` as a slot; native controls, captions and PiP come with it |
| PhotosUI | partial · code-read | `PHPickerViewController` (`ios/sdk/photos.rs`) | O | 14.0 | none for the picker | in use | Remove the library permission string the module declares (`cli/sdk_modules.rs:129-133`); the picker does not need it |
| MapKit | missing | Reachable through `platform_view` | O `objc2-map-kit` | 3.0 | none | 39 KB | A map slot with regions, pins and an event callback |
| CoreLocation | partial · code-read | One fix, and a watch (`ios/sdk/location.rs`) | O `objc2-core-location` | 2.0 | two purpose strings | 17 KB, in use | Background updates and region monitoring |
| CoreBluetooth | missing | Catalogue `ble` | O `objc2-core-bluetooth` | 5.0 | `NSBluetoothAlwaysUsageDescription` | 26 KB | Central role, two delegates. Heavy event traffic; see interop §2 |
| CoreNFC | missing | Catalogue `nfc` | O `objc2-core-nfc` | 11.0 | `com.apple.developer.nfc.readersession.formats`, `NFCReaderUsageDescription` | 24 KB | Reader session and delegate. Cannot be tested without a phone |
| CoreMotion | missing | Catalogue `compass-motion` | O `objc2-core-motion` | 4.0 | `NSMotionUsageDescription` | 17 KB | Small module |
| CoreHaptics | missing | Declared for `haptics` (`cli/sdk_modules.rs:272`) and never used; the module uses UIKit's feedback generators | O `objc2-core-haptics` | 13.0 | none | 16 KB | Correct the declaration now. Add patterns only when an app needs them |
| CloudKit | missing | None. The crate is in `Cargo.lock` only through `objc2-ui-kit` | O `objc2-cloud-kit`; `CKSyncEngine` in Swift | 8.0 | iCloud and container | 67 KB | Module over `CKContainer`. Apple platforms only, and it should say so |
| HealthKit | missing | Catalogue `healthkit` | O `objc2-health-kit` | 8.0 | `com.apple.developer.healthkit`, two strings | 102 KB | Module. **Do not merge it with Health Connect**; the types and permission models differ |
| EventKit | missing | Catalogue `calendar` | O `objc2-event-kit` | 4.0; full access call 17.0 | `NSCalendarsFullAccessUsageDescription` | 28 KB | Module with two permission paths, before and after iOS 17 |
| Contacts | missing | Catalogue `contacts` | O `objc2-contacts`, `-contacts-ui` | 9.0 | string for the store, none for the picker | 29 KB | Start with the picker, which needs no permission |
| Vision | missing | QR uses AVFoundation, not Vision | O `objc2-vision`; the new request types are Swift-only from 18.0 | 13.0 for text | none | 68 KB | Text recognition on an image path |
| CoreML | missing | Catalogue `coreml` | O `objc2-core-ml` | 11.0 | none | 35 KB plus the model | Model loading and typed inputs. App-specific, so a plugin and not a module |
| Speech | missing, and says so | `voice` links Speech, then every start returns "not implemented" (`ios/platform_bridges.rs:171`) | O `objc2-speech`; `SpeechAnalyzer` is Swift-only, 26.0 | 10.0 | speech and microphone strings | 19 KB | Implement `start`, or stop linking the framework |
| WebKit | partial · compiled | `WKWebView` with a URL policy (`ios/embed.rs:170`) | O, by `msg_send!`: the crate binds `WKWebView` for macOS only (`ios/embed.rs:4`) | 8.0 | none | in use | JavaScript messages and file upload |
| PDFKit | missing | Catalogue `pdf-kit` | O `objc2-pdf-kit` | 11.0 | none | 25 KB | A slot that returns a `PDFView` |
| PassKit | missing | Catalogue entries for Stripe and Adyen name it | O `objc2-pass-kit` | 10.0 | `com.apple.developer.in-app-payments` | 37 KB | Apple Pay sheet. For physical goods; see interop §5 |
| WidgetKit | unsupported | Catalogue `home-widgets` promises "widget timelines" (`plugins/catalog.toml:3818`) | **A + X** | 14.0 | App Group | extension bundle | An extension target first, then SwiftUI views written in Swift |
| ActivityKit | unsupported | Catalogue `live-activities` (`:1467`) | **A + X** | 16.1 | `NSSupportsLiveActivities` | extension bundle | As above. Start, update and end are an adapter; the UI is the extension |
| App Intents | unsupported | None | **A**, plus Xcode's metadata step over Swift source **[inferred]** | 16.0 | none | adapter | The intents must be Swift types in the app target. An `.xcframework` may not be enough; test first |
| MetricKit | missing | None | O for `MXMetricManager` (`objc2-metric-kit`), **deprecated in 27.3**; `MetricManager` is Swift-only, 27.0 | 13.0 | none | 20 KB | Use the old API with a subscriber now, and plan an adapter |
| ARKit | missing | Catalogue `ar-view` | O `objc2-ar-kit`; RealityKit is Swift | 11.0 | camera string | 45 KB | A slot. No reason to do it before an app asks |
| Metal | partial · compiled | Shaders and `MetalSurface` (`ios/mounter/shader.rs`, `surface.rs`). A1: no artefact shows anything drawn into a `MetalSurface` | O `objc2-metal` | 8.0 | none | 222 KB, in use | A recorded run; no new binding |
| Foundation Models | **defective** · code-read | Binding exists; every path returns an error (`crates/scion-ai/src/ffi/apple_fm.rs:71`) | **A** | 26.0 | none on device | adapter | Finding 2 |

## B. Capabilities in the brief

| Capability | State | Today | Shape | Min OS | Needs | What it would take |
|---|---|---|---|---|---|---|
| Home and Lock Screen widgets | unsupported | nothing | A + X | 14.0 | App Group, extension profile | An extension target in `xcode.rs`; then Swift views |
| Live Activities | unsupported | nothing | A + X | 16.1 | `NSSupportsLiveActivities` | Shares the widget extension |
| Dynamic Island | unsupported | nothing | A + X | 16.1 | same | Not separate: it is one presentation of a Live Activity |
| Shortcuts and Siri | unsupported | nothing | A | 16.0 | none | App Intents. The older `NSUserActivity` route is O, through `objc2-intents` |
| Home Screen quick actions | missing | no delegate method in `ios/app.rs:1199-1345` | O | 9.0 | plist key | One delegate method and one hook event |
| Share extension | unsupported | `sdk::share` sends only | X, no Swift required | 8.0 | App Group | The extension target. Its process gets little memory, so the UI should be small |
| App Groups | partial · code-read | The entitlement merges and the privacy reason follows (`cli/store_audit.rs:96`). No API reads the shared container | O | 8.0 | entitlement | A path from `containerURL`. Useless until an extension exists |
| Passkeys | missing | Catalogue `passkeys` | O | 15.0 | `webcredentials:` domain, and a file on the server | Part of the AuthenticationServices module |
| App Attest | missing | Catalogue `device-attestation` | O `objc2-device-check` (8 KB) | 14.0 | App Attest entitlement | Module, plus a server that checks the assertion |
| DeviceCheck | missing | nothing | O, same crate | 11.0 | none | One call for a token. The server does the rest |
| Universal links | defective | A1's N8 and A12's S4 cover it | O | 8.0 | associated domains | Not repeated here |

## C. Findings

Severity is my judgement. All are read from the code.

1. **The Swift adapter seam is not connected** (high). [interop.md](interop.md) §1.
2. **Foundation Models cannot work and is on by default** (high). A1's N1 says no backend answers. In addition, `scion ai init`
   names an archive at `cdn.scion.dev` with the digest `<sha256:ScionAppleFM>` (`cli/ai.rs:73-74`), and no Swift source for it is in
   the repository. The file it writes has no `[plugin]` section, and the manifest parser rejects a file without
   `[plugin].name` (`cli/plugin.rs:291`). So `scion ai init` in an app should break every later command that reads plugins
   **[inferred; not run]**. `ai_tests.rs` checks the text, not that it parses.
3. **Two SDK modules declare frameworks they never use:** AVKit for `video` and CoreHaptics for `haptics`. AuthenticationServices is
   linked into every Xcode-built app for no caller, and the comment above it says otherwise (`cli/xcode.rs:29-32`). This is the "unused dependency" the
   directive names.
4. **Biometrics is a yes or no, not a lock** (medium). `authenticate` returns success and releases no key. Neither the Keychain items
   nor the Android key require it. An app that hides a token behind `sdk::biometrics` has a gate that patched code can skip. The answer is a Keychain
   item with an access-control flag.
5. **A Keychain write can report success without writing** (low). If the item appears between the update and the add, `SecItemAdd`
   returns "duplicate" and the code returns `Ok` (`ios/secure_storage.rs:96`). The new value is lost. Retry the update instead.
6. **There is no launch hook** (medium). `didFinishLaunching` fires nothing (`ios/app.rs:1286-1298`), and the hook bus has five events, none of them launch
   (`ios/hook_bus.rs:15-23`). `BGTaskScheduler` handlers must be registered before launch ends, and several vendor SDKs want to start there.
7. **Video leaks a player per mount** (low). `create_video_view` makes an `AVPlayer` with `new` and overwrites the previous
   pointer (`ios/sdk/video.rs:191-194`). Nothing releases it.

## D. Suggested order

1. **AuthenticationServices.** No Swift, no extension, no new build path. Unlocks OAuth, Apple sign-in and passkeys.
2. **Connect the adapter seam**, with StoreKit 2 as the proof. It is the one Swift-only framework a commercial app cannot avoid.
3. **An extension target** in the generated project. A12 found that the signer handles nested bundles and that entitlements,
   profile and project target are what is missing. It unlocks widgets, Live Activities, share and rich push together.
4. The remaining O rows, **only when an app needs one**. They are cheap, so there is no reason to build ahead.

## Sources and limits

**Read in the code:** every `file:line`. **Official:** minimum versions, language and deprecation come from the data behind
[developer.apple.com/documentation](https://developer.apple.com/documentation), read for each symbol on 29 December 2026, for example
[SKPaymentQueue](https://developer.apple.com/documentation/storekit/skpaymentqueue),
[MXMetricManager](https://developer.apple.com/documentation/metrickit/mxmetricmanager) and
[ActivityKit](https://developer.apple.com/documentation/activitykit). Crate versions and sizes come from crates.io. **From general
knowledge, not looked up:** the entitlement and `Info.plist` names, that `BGTaskScheduler` registration must finish during launch, and the memory limits of a share
extension. **Marked [inferred]:** reasoning nothing here confirmed.

**Not assessed:** whether any module works on a phone or a Simulator; binary growth; whether App Intents metadata survives in an
`.xcframework`; `VisionKit` and `Translation`, which have no `objc2` crate and are Swift-only for the parts I checked.
