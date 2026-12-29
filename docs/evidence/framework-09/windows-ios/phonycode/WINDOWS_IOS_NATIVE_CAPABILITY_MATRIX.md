# What an iOS app built from Windows could use

W21, 2026-12-29. Joint with A14: this adds the Windows question to the rows of [native-libraries/apple.md](../../native-libraries/apple.md) and does not repeat them. What Scion has of each framework, its crate, its
oldest iOS and its cost are there. Labels as in [audit.md](audit.md).

## Result

| Class | Rows |
|---|---|
| Windows-native build supported | **0** |
| requires authorized prebuilt bridge | **0** |
| requires remote macOS compilation | **35** |
| requires physical-device acceptance | **0**, as a class. See below |
| unsupported or unverified | **6** |

**No framework is "Windows-native build supported", and the reason is not technical.** Every iOS executable is linked against stub files from Apple's SDK, and Apple's terms bar that SDK from a non-Apple computer
([licence matrix](APPLE_SDK_AND_LICENSE_BOUNDARY_MATRIX.md), §1). It holds for UIKit as much as for WidgetKit. There is also no recorded Windows build of anything.

## How to read it

**The five classes answer two questions at once**: where can it be built, and what proves that it works? One class cannot hold both, so:

- **Class** is the first thing that stops a developer on Windows. One per row, as asked. A device is never the *first* obstacle, so no row has that class.
- **Proof** is the lowest evidence that would count, after it builds. *Phone* means nothing less will do.
- **If permitted** is a separate, hypothetical column: what would be left if Apple allowed the SDK on a PC. *Link only*: the binding is Rust. *Bridge*: Swift, built elsewhere, linked in. *No*: still needs Xcode.
  **It is an estimate from the shape of the API. No row was tried.**

**"A hello-world links" proves nothing about a framework.** Linking shows that a name is in a stub file. All 48 frameworks I looked up in the iOS 26.2 SDK have such a stub for `arm64-ios`, WidgetKit and ActivityKit among them, and neither
can be used from Scion today. A link says nothing of entitlements, purpose strings, a delegate that is called, or a system service that answers. The last column names what a link leaves open for each row.

**API** is counted in that SDK: Objective-C headers, and whether a Swift interface exists. SwiftUI, WidgetKit, ActivityKit and App Intents have one or two headers with next to nothing in them; their API is Swift, and the tables say so.

## A. The frameworks in the brief

| Framework | Class | API | If permitted | Proof | What a successful link would not show |
|---|---|---|---|---|---|
| UIKit | remote macOS | 441 headers | link only | Simulator, then phone | layout, input, accessibility, frame rate |
| Liquid Glass (`UIGlassEffect`) | remote macOS | in UIKit | link only, **with a trap** | phone or Simulator on iOS 26+ | that the new look is on at all. See note 1 |
| Core Animation | remote macOS | 30 headers | link only | phone, for timing | frame pacing |
| StoreKit 2 | remote macOS | Swift; the 27 headers are the old API | bridge | phone, sandbox account | a product list, a purchase, a refund. See note 2 |
| APNs (`UserNotifications`) | remote macOS | 17 headers | link only | **phone**, account, server | a device token. An ad-hoc build has no `aps-environment` |
| AuthenticationServices | remote macOS | 99 headers | link only | phone; passkeys need a domain | Apple sign-in, passkeys: entitlement and server file |
| Keychain (`Security`) | remote macOS | 18 headers | link only | phone | sharing between apps, biometric locks, loss of the item on reinstall |
| AVFoundation | remote macOS | 155 headers | link only | **phone**: the Simulator has no camera **[general knowledge]** | capture, interruptions, audio routes |
| MapKit | remote macOS | 88 headers | link only | Simulator, then phone | tiles, which come over the network |
| BackgroundTasks | remote macOS | 5 headers | link only | **phone**, over hours | that iOS ever starts the task. Scion has no launch hook to register one (A14, C6) |
| WidgetKit | **unsupported** | Swift | no | phone | everything. Note 3 |
| ActivityKit | **unsupported** | Swift | no | phone | everything. Note 3 |

## B. The rest of A14's list

| Framework | Class | API | If permitted | Proof |
|---|---|---|---|---|
| Foundation | remote macOS | 128 headers | link only | Simulator |
| SwiftUI | remote macOS | Swift | bridge | Simulator, then phone |
| LocalAuthentication | remote macOS | 21 headers | link only | **phone**, for the real sensor |
| AVKit | remote macOS | 17 headers | link only | phone |
| Photos, PhotosUI | remote macOS | 32 and 5 headers | link only | Simulator, then phone |
| CoreLocation | remote macOS | 28 headers | link only | **phone**, for background use |
| CoreBluetooth | remote macOS | 19 headers | link only | **phone** and an accessory |
| CoreNFC | remote macOS | 17 headers | link only | **phone** and a tag |
| CoreMotion | remote macOS | 35 headers | link only | **phone** |
| CoreHaptics | remote macOS | 8 headers | link only | **phone** |
| CloudKit | remote macOS | 54 headers; `CKSyncEngine` in Swift | link only, in part | phone, account |
| HealthKit | remote macOS | 94 headers | link only | **phone**, entitlement |
| EventKit | remote macOS | 19 headers | link only | Simulator, then phone |
| Contacts, ContactsUI | remote macOS | 31 and 4 headers | link only | Simulator, then phone |
| Vision | remote macOS | 53 headers; newer requests in Swift | link only, in part | phone |
| Core ML | remote macOS | 72 headers | link only | **phone**, for speed. Models are compiled by an Xcode tool **[general knowledge]** |
| Speech | remote macOS | 12 headers; `SpeechAnalyzer` in Swift | link only, in part | **phone** |
| WebKit | remote macOS | 61 headers | link only | Simulator, then phone |
| PDFKit | remote macOS | 20 headers | link only | Simulator |
| PassKit | remote macOS | 67 headers | link only | **phone**, merchant account |
| MetricKit | remote macOS | 36 headers; its replacement in iOS 27 is Swift | link only, old API | **phone**, after a day of use |
| ARKit | remote macOS | 47 headers | link only | **phone** |
| Metal | remote macOS | 96 headers | link only | **phone**. Shader files need Apple's compiler; source compiled at run time does not |
| DeviceCheck, App Attest | remote macOS | 4 headers | link only | **phone** and a server |
| App Intents | **unsupported** | Swift | no: Xcode extracts metadata from the source **[inferred, A14]** | phone |
| Foundation Models | **unverified** | Swift, no header | bridge | **phone** that supports it. Scion's binding only returns an error (A14, finding 2) |
| Share and notification extensions | **unsupported** | no Swift needed | no. Note 3 | phone |
| Home Screen quick actions | remote macOS | in UIKit | link only | Simulator, then phone |
| Other Swift-only frameworks (VisionKit in part, Translation, TipKit, SwiftData, Charts, CryptoKit) | **unverified** | Swift | bridge | not assessed |

Dynamic Island is ActivityKit's row. Passkeys are AuthenticationServices'. Siri and Shortcuts are App Intents'.

## Notes

**1. Liquid Glass depends on a number in the binary.** **[Apple]** The new design is the default "for apps linking against the latest SDKs". A linker writes the SDK version into the file, and `rustc` without clang writes the
deployment target there instead: 15.0 for Scion. Such an app would build, run and pass every Scion check, and probably keep the old look **[inferred]**. `audit_macho` does not read that number (audit, D6). So on any
non-Xcode path, *reading the SDK version back* is part of the build. With SDK 27, the switch that keeps the old design is ignored **[Apple]**.

**2. StoreKit 2 and the pending ruling.** The class is *remote macOS*, not *prebuilt bridge*, because a bridge would not help: the final link stays on a Mac, and that Mac can compile the Swift as well. A10's question,
whether one framework crate may carry Swift, is still the right question, and this is one more reason to answer yes. An archive built in advance (route C) saves time, and opens no new host.

**3. Extensions fail on a Mac too.** Widgets, Live Activities and share extensions need a second target with its own identifier, profile and entitlements. No Scion build path makes one (A12; `cli/xcode.rs:475-501`). Windows is not the obstacle.
xtool documents widget extensions without an Xcode project [project], so it is possible in principle; it was not checked here.

**4. Swift interfaces are tied to a compiler.** The SDK's StoreKit interface was written by Swift 6.2, for `arm64e` only. A Swift from swift.org may or may not accept it. That matters only if Swift is ever compiled outside Xcode.

## What Windows can do today without a Mac

| Task | State | Basis |
|---|---|---|
| Edit, `scion check`, headless tests, `scion verify` | not executed on Windows | `docs/BUILD_TOOLCHAIN.md:25`: "Not tested" |
| Android build | not executed on Windows | same |
| `cargo check` for `aarch64-apple-ios` | should work without an SDK **[Rust]**, for apps without C crates | contract §4 |
| A static library for iOS | the same | contract §5, B |
| Read and audit an `.ipa` | needs an `unzip` program today | audit, D8 |
| Install on an iPhone, logs | code exists; not executed on Windows | W22 |

## Not assessed

- Any row on Windows, on a phone or in a Simulator. **Every row is a reading of documents and of an SDK's file list.**
- The *If permitted* column in practice.
- SDK 27. Xcode 26.3 is what is installed. A14 read Apple's site for iOS 27 changes.

## Sources

Header and stub counts: iOS 26.2 SDK (23C57) in Xcode 26.3 on this Mac. A14's document for shapes, crates and entitlements. **[Apple]** [Adopting Liquid Glass](https://developer.apple.com/documentation/technologyoverviews/adopting-liquid-glass),
[`UIDesignRequiresCompatibility`](https://developer.apple.com/documentation/bundleresources/information-property-list/uidesignrequirescompatibility). **[Rust]** `link.rs` at 1.98.1. **[project]** xtool, `Appex.md`.
