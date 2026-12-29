# Interoperability: reaching native code, and being embedded in it

A14, 2026-12-29. Code read at `431a793`; line numbers are for that commit. Nothing was built or run. Companion documents:
[apple.md](apple.md), [android.md](android.md).

## Summary

- **Scion already has a plugin system, and the brief does not mention it.** `scion-plugin` holds a 150-entry catalogue, a generator
  that writes Swift and Kotlin adapters, and pinned `.xcframework` and `.aar` files. **Extend it. Do not design a second one.**
- **No plugin that needs native code can run today.** The Rust half and the native half are both generated, and nothing joins them. That covers 111 of the
  150 entries.
- **Do not write a package manager.** Let Xcode resolve Swift packages and Gradle resolve Maven. Scion should only keep a list of exact
  versions, and it already has the field for it.
- **Embedding a Scion screen in an existing app has four defects.** Two are likely to stop a real adopter: on iOS a screen
  opens only once per process, and on Android the shipped library brings a second launcher icon with it.
- **None of the seven providers should be bundled.** Supabase, and PostHog for basic events, can work with no native SDK. Stripe can use its hosted page. The rest need
  their own SDK for what people buy them for.

## 1. What exists, and where it stops

```
app ─► generated Rust API ─► PluginClient (JSON) ─► ??? ─► generated Swift / Kotlin adapter ─► vendor SDK
                              scion_plugin::link            @_cdecl scion_plugin_<name>_invoke
```

| # | Gap | Evidence |
|---|---|---|
| 1 | **Nothing calls the adapter.** No Rust code declares or calls `scion_plugin_<name>_invoke`, and no Java code loads `<Name>Bridge`. The word "plugin" does not appear in `scion-ios`, `scion-android` or the Java runner. `link` is called only from tests and a built-in example | `client.rs:47`; guides that say the host does it: `docs/NATIVE_PLUGINS.md:75`, `plugin.rs:1405` |
| 2 | **An app cannot close the gap on iOS within the rules.** Calling a C function needs `unsafe`. `scion check` refuses that in an app. It allows one folder, `crates/scion-plugin/src/ffi/`, which does not exist, in a crate that forbids `unsafe` | `check.rs:941-944`; `scion-plugin/src/lib.rs:11` |
| 3 | **Maven coordinates are thrown away.** The generator writes `maven = [...]`. The parser has no case for it | `generator.rs:113`; `plugin.rs:319-331` |
| 4 | **Pinned archives work on one path only:** `--stage` with Xcode or Gradle. `scion dev` ignores them silently, so a developer sees the failure last. A12 found the same for plain `scion ship` | `gradle.rs:62`, `xcode.rs:97`; `android_package.rs:182` |
| 5 | **Two dialects of one protocol.** `plugin add` stubs know result, event and error. `plugin new` adds `done`. When a stream is stopped, the Swift version still sends `done` and the Kotlin version sends nothing, so a waiting Rust caller would never return | `ios_adapter.swift.tmpl:10-11`; `plugin.rs:1208`, `:1302` |
| 6 | **Calls block.** `PluginClient::call` waits for the answer. An adapter that has to show a sheet needs the main thread. Called from the main thread, the two wait for each other for ever **[inferred]** | `client.rs:22-26` |
| 7 | **The catalogue says "0 KB" for tier B.** 26 of the 59 tier B entries name Maven libraries. Play Billing's closure alone is 8.0 MB | `catalog.rs:37`; [data/maven-closures.txt](data/maven-closures.txt) |

A1 classed these entries as "delegated": the app writes the native side. I disagree for iOS, because of gap 2. **State: defective.**

## 2. A typed native extension contract

This extends `PluginClient`. It adds no macro, no code generator beyond the present one, and no language.

### Six outcomes instead of three error types

Today `SdkError`, `PlatformError` and `PluginError` overlap, there are two `PermissionStatus` enums, and `Unavailable(String)` is used for at least four different
situations. One type can carry the six states:

```rust
pub enum Outcome<T> {
    Passed(T),
    Failed(NativeError),        // it ran and failed; carries the vendor's code
    Unsupported(Unsupported),   // cannot exist here: OS too old, no hardware, other platform
    NotExecuted(NotExecuted),   // the user declined, or it was cancelled before it was sent
    Blocked(Blocked),           // something is missing: permission, entitlement, adapter, account
    Inconclusive(NativeError),  // it was sent and the result is unknown
}
```

| Today | Becomes |
|---|---|
| Permission denied | `Blocked(Permission)` |
| User closed the sheet | `NotExecuted(UserDeclined)`. An answer, not an error |
| `NotLinked` | `Blocked(AdapterMissing)`, and a store build should refuse it before a user ever sees it |
| `with_host` finds no activity (`sdk/mod.rs:143`) | `Blocked(NoHost)` |
| `with_host` hits a Java exception, now dropped by `.ok()` (`:150`) | `Failed`, with the class and message |
| Play purchase pending, StoreKit `.pending`, a timeout after sending | **`Inconclusive`** |

`Inconclusive` matters most for money. A purchase that is pending or timed out must not be retried or granted. A contract that can only say "ok" or
"error" makes one of those mistakes certain.

### What each part must carry

| Part | Requirement | Reason, or precedent in the code |
|---|---|---|
| **Call** | Returns a future awaited in `cx.spawn`. Has an id, a deadline and a cancel | `scion-ios/src/net.rs:1-6` already does this for HTTP |
| **Completion** | Exactly one terminal message per call, on every path including stop. Late messages are dropped by id | Gap 5. Biometrics does it already (`sdk/mod.rs:833-861`) |
| **Ownership** | The adapter gets an id, never a pointer to Rust memory | The generated bridge passes a raw context pointer into an async task. A message after Rust gives up would touch freed memory |
| **Events** | Each stream says what it is: *ordered*, *latest wins*, or *samples*. Bounded queue, with a count of drops | `docs/EVENT_DISPATCH.md` has these three kinds. A heart-rate sensor and a purchase must not share a rule |
| **Cold start** | Events that arrive before a listener are kept and replayed | `hook_bus.rs:44-61` does this for two events |
| **Permissions** | *Ask* is asynchronous and returns the user's answer. *Read* is separate. Values: granted, limited, denied, restricted, not asked | A1's N11, and [android.md](android.md) finding 5 |
| **Lifecycle** | Launch, foreground, background, activity replaced, link opened, notification opened, memory low | "Launch" does not exist today ([apple.md](apple.md) finding 6). "Activity replaced" does (`sdk/mod.rs:94-128`) |
| **Threading** | Each method states main or background. The host moves it there | Removes gap 6 |
| **Data** | JSON for calls. Raw bytes for audio, frames and Bluetooth | JSON needs base64 for bytes, a third larger, plus two copies |
| **Discovery** | `describe` returns a contract version, the methods, and which are supported on this OS | Lets `scion check` compare an adapter with its Rust side, as `p6_runner_calls.rs` does for the runner |

### The thinnest way to connect it

One generic bridge in each host crate, so an app and a plugin stay free of `unsafe`:

- **iOS:** the adapter becomes an Objective-C-visible class, `ScionPlugin<Name>`. `scion-ios` finds it by name through `objc2`. The generated
  project already passes `-ObjC` (`xcode.rs:466`), which keeps such classes in the binary. No C symbol per plugin.
- **Android:** `ScionHost` loads `dev.scion.plugin.<name>.<Name>Bridge` with the app's class loader and passes one runner class as the callback.
- **Then:** `scion_plugin::linked(slug)` asks the host. The app writes nothing.

**Proof it is done:** one plugin that runs on both platforms, with a test for each of the six outcomes. An adapter that is missing must
fail `scion ship`, not the user.

### The two existing escape hatches

| | iOS | Android |
|---|---|---|
| `.with_native_view` | runs (`mounter.rs:1424`) | **runs since `f2fc48e`** (`jni_bridge.rs:897-934`). The brief and `AGENTS.md` are out of date. The hook needs the `jni` crate |
| `cx.platform_view` | create, update, unmount (`embed.rs:39-48`) | the same three (`jni_bridge.rs:66-73`) |

Both are for views. A view cannot answer a question, so neither replaces the contract. A slot also has no way to send an event up; the contract's event stream should serve it.

## 3. Swift packages and Maven, without a package manager

**Rule: Scion declares and pins. The platform's tool resolves.**

| | Swift Package Manager | Maven |
|---|---|---|
| Who resolves | Xcode | Gradle |
| What Scion writes | A package reference with an exact version in the project it already generates (`xcode.rs:385-513`) | `implementation("group:name:version")` in the build file it already generates (`gradle.rs:186-188`) |
| What Scion declares | A new `[ios] swift_packages` key | The `maven` key that exists and is ignored |
| Integrity | Xcode's `Package.resolved`, kept in the app's repository | Gradle's dependency verification file, kept in the app's repository |
| Adapter source | Compiled as one more source file in the project | Written in **Java**, so no Kotlin plugin is needed. The generator writes Kotlin today |
| Shrinking | the linker | turn on R8 with keep rules for `dev.scion.runner` |
| Needs | Xcode and a team | Gradle. Raise plugin 8.10.1 when a library asks |

**The development loop.** Running Gradle on every edit would undo the framework's main advantage. The release path already caches a built
native shell by fingerprint (`shell_cache.rs`). The same idea serves here: resolve once, keep the result, and swap in the new Rust library. Until that exists,
`scion dev` should **say** that the app uses native libraries it cannot include.

**What this costs in honesty:** "zero Gradle, zero Xcode" stays true for an app with no native library. It cannot be true for one that uses
Play Billing. The documentation should say so.

**CocoaPods is not an option.** Its central repository was due to stop accepting new versions on 2 December 2026, and Firebase stopped publishing there in October.

## 4. Embedding Scion in an existing app

What works by reading: screens by name, JSON properties in, events out, permissions and activity results forwarded, on both platforms.
**No host application has ever been built**, so nothing here is verified.

| Severity | Platform | Defect | Evidence |
|---|---|---|---|
| **High** | iOS | **A screen opens once per process.** A new controller does nothing if a runtime already runs, and nothing shuts the runtime down when a controller closes. Opening checkout, closing it and opening it again gives an empty view. The documentation says it "logs why"; it returns silently | `brownfield.rs:12-13`, `:184-187`; `app.rs:1388` |
| **High** | Android | **`ScionActivity.aar` carries the demo app's manifest.** Merged into a host, it adds a second launcher icon named "Hello Lippie" and asks for camera and microphone. Scion's own release code avoids the file for this reason | the manifest in the `.aar` is identical to `templates/android-runner/AndroidManifest.xml`; `gradle.rs:120` |
| **High** | both | **The panic firewall is off in release builds.** Scion's release profile, and every new app's, uses `panic = "abort"`, and `catch_unwind` cannot run then. The host process dies, and the crash callback, which is called only after a catch, never fires. The guide promises the opposite | `scaffold.rs:126`; `crash.rs:88-96`; the root `Cargo.toml:112` says the same of the OTA code; `website/.../brownfield.mdx`, section 3 |
| Medium | Android | **A host that shrinks its code breaks Scion.** Rust calls Java by name and the library has no keep rules. Names would be changed, and the errors are discarded **[inferred]** | the `.aar` holds two files, a manifest and `classes.jar` |
| Medium | Android | **The Compose advice cannot work.** The guide says to use `FragmentContainerView`, which is for androidx fragments. `ScionFragment` is the old platform kind | `brownfield.mdx:53`; `ScionFragment.java:3` |
| Medium | both | **There is nothing to install.** No command produces an embeddable library, and there is no C header for a Swift host. The only static library build is a script inside the generated Xcode project | `xcode.rs:177` |

### What an adopter needs

| | iOS | Android |
|---|---|---|
| Artefact | An `.xcframework` with a header and module map | An `.aar` with no activity, no permissions, keep rules, and the app's `.so` |
| Container | `ScionViewController`, with a shutdown when it closes | A plain view first. `ScionHost`'s constructor is already public (`ScionHost.java:154`), so it can sit in a Compose `AndroidView` with no androidx. An androidx fragment belongs in a separate small library |
| Lifecycle | done, by reading | done for fragments; a plain view needs the host to forward it |
| Theme and insets | from the window | from the view, by reading |
| Back | the host's | the host must ask `canHandleBack` |
| Process limit | one runtime at a time. Acceptable if stated and enforced with a message | same; a new one replaces the old |

**Fix order:** the panic setting (decide it: unwinding costs size, so measure it), the iOS shutdown, a clean `.aar`, then a `scion build --embed` command. Then build one real
host app on each platform. That is the only test that counts.

## 5. Third-party providers

**No recommendation here is to bundle anything.** Each is a plugin that an app adds.

Archive sizes for iOS are GitHub release downloads. They hold every platform and debug symbols, so they measure **build cost, not app size**. Android figures
are compressed dependency closures. Neither is what a user downloads, and I could not measure that.

| Provider | Licence | Native SDKs, latest | iOS archive | Android closure | Rust crate | Is the native SDK required? |
|---|---|---|---|---|---|---|
| **RevenueCat** | MIT | iOS 5.115.1 (24 Dec), Android 11.11.2 (28 Dec) | 217 MB, plus 79 MB for its UI | 16.4 MB, 57 files | none | **Yes** in practice. It wraps StoreKit and Play Billing |
| **Stripe** | MIT | iOS 27.2.0, Android 24.3.0 (19 Dec) | 103 MB | **53.2 MB, 160 files**, including Compose | `async-stripe` 1.0.0-rc.10. For servers: it needs the secret key. **Never put it in an app** | For the in-app sheet, yes. **For the hosted page, no** |
| **Firebase** | Apache-2.0; some Android parts under Google's SDK licence | iOS 13.3.0 (9 Dec); Messaging 26.0.3 | 369 MB for everything | Messaging 9.2, Analytics 13.7, Auth 12.0, Firestore 18.0 MB | `firebase-rs-sdk` 1.34.2, a third-party port, a year old, 133 recent downloads | **Messaging, Analytics, Crashlytics: yes.** Auth and Firestore have web APIs |
| **Supabase** | MIT | Swift 2.56.0 (23 Dec), Kotlin 3.9.0 (3 Nov) | source only | Auth 10.5 MB | No official one. `postgrest` 1.6.0 is from July 2023; others have few users | **No.** Plain HTTP and WebSocket |
| **Sentry** | MIT | Cocoa 9.38.0 (22 Dec), Android 8.69.1 (21 Dec) | 84 MB static | 2.7 MB core; 15.4 MB with native crashes | **Official**, `sentry` 0.49.6 (16 Nov). Its crash dumps cover Linux, macOS and Windows; elsewhere the feature "has no effect" | **For real crashes, yes.** For panics and handled errors, no |
| **PostHog** | MIT for the Android library and the Rust crate; GitHub shows none for the mobile repositories, so read the file | iOS 4.8.0, Android 4.7.0 (24 Dec) | source only | 7.2 MB, 29 files | **Official**, `posthog` 1.23.1 (23 Dec). "The Rust SDK runs on your server" | **For events and flags, no.** Its docs name neither replay nor autocapture in Rust |
| **OneSignal** | Modified MIT; read it | iOS 5.9.1, Android 5.11.2 (18 Dec) | about 60 MB in ten parts | 13.3 MB, 90 files | `onesignal-rust-api` 5.21.0 (14 Dec), the server API | **Yes**, and on iOS it needs an app extension |

All seven are actively maintained on both platforms: every mobile repository had commits within the last week, and none is archived.

### What each would mean in Scion

| Provider | Catalogue today | Verdict |
|---|---|---|
| RevenueCat | Tier B, "over native billing", with no RevenueCat SDK listed. **Wrong:** it should be tier C | Wait for the bridge and the Maven path. Resolve the launch-mode conflict first ([android.md](android.md) finding 7) |
| Stripe | Tier C, pins 21.2.1; three major versions behind | **Start with hosted Checkout in the browser.** No SDK and no card data in the app. It returns through a universal link, which Scion does not support on iOS, so use the custom scheme until A1's N8 is fixed |
| Firebase | Six entries, all tier C, all behind | Only Messaging has no alternative. It also needs finding 3 fixed. Do not take Analytics as a side effect |
| Supabase | Tier A, HTTP | **The best fit.** What is missing is ours: a web sign-in session ([apple.md](apple.md), order 1) |
| Sentry | Tier A, promises "crash reporting" over HTTP. **Overstated:** a crashed process cannot send, and release panics abort | Handled errors now. Native crashes through tier C. Fix the panic setting first, or panics are lost too |
| PostHog | Tier A, HTTP | Works for events. The queue exists. Do not promise replay |
| OneSignal | Tier B, with no OneSignal SDK listed. **Wrong:** tier C | **Unsupported on iOS** in full: images, receipts and badges need a notification extension and an App Group |

### Store rules

These change often, and some depend on a court case. Check them again before release.

| Sale | Apple | Google Play |
|---|---|---|
| **Digital goods, subscriptions, unlocks** | In-app purchase required (3.1.1). Links to other payment are allowed in the **United States** storefront without an entitlement, and elsewhere only with one, where offered | Play Billing required. In the **US**, Google will not require it (since 29 Oct 2025), but its programmes ask developers to enrol, report and pay service fees |
| **Physical goods and services used outside the app** | In-app purchase **must not** be used (3.1.3(e)). Apple Pay or cards | Play Billing should not be used |
| **So Stripe is** | for physical goods everywhere. For digital goods, a hosted page in the US only, by Stripe's own guide | for physical goods everywhere. For digital goods, in the app in the US only, under the programme |

**RevenueCat does not avoid these rules.** It uses the store's own payment. **Do not put StoreKit, Play Billing and Stripe behind one `purchase()`.** They differ in who is the seller, what a refund does,
whether a purchase can be pending, and when it must be acknowledged: Google refunds one that is not acknowledged within three days. Share
the entitlement check on the server, not the purchase call.

Also relevant: an app with a third-party sign-in must offer a private alternative such as Sign in with Apple (4.8), and one that creates accounts must let users
delete them in the app (5.1.1(v)). Apple lists the Firebase modules (Auth, Core, Crashlytics, Firestore, Messaging and others) and OneSignal as SDKs that must come with a privacy manifest, and with a signature when used
as binaries. The other five are not on that list. **[inferred]** Repackaging one inside our own `.xcframework` still counts: Apple says so of "SDKs that repackage those on the list".

## 6. Where the brief was wrong

1. **`.with_native_view` runs on Android** since 28 December. A1 found this too.
2. **"What a typed contract would have to carry"** assumes none exists. One does, half built (§1).
3. **"Every site writes `let _ = with_host(..)`"** is true of 29 sites. Others read the result. All lose the reason, because `with_host` itself ends in `.ok()`.
4. **"The zero-Xcode build"** is one path of three. A12 describes them. Swift packages and extensions belong on the Xcode path.

## 7. Sources and limits

**Read in the code:** every `file:line`. In this document `client.rs`, `catalog.rs`, `generator.rs` and the templates are in `crates/scion-plugin/src/`; `plugin.rs`, `check.rs`, `gradle.rs`,
`xcode.rs`, `scaffold.rs`, `android_package.rs` and `shell_cache.rs` in `crates/scion-cli/src/`; `sdk/mod.rs` and `jni_bridge.rs` in `crates/scion-android/src/`; `brownfield.rs`, `app.rs`, `embed.rs`, `mounter.rs` and
`hook_bus.rs` in `crates/scion-ios/src/`; `crash.rs` in `crates/scion-core/src/`.

**Official pages, read 29 December 2026:**
[App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/) ·
[Apple's third-party SDK list](https://developer.apple.com/support/third-party-SDK-requirements/) ·
[Play payments policy](https://support.google.com/googleplay/android-developer/answer/9858738) ·
[Play in the US](https://support.google.com/googleplay/android-developer/answer/15582165) ·
[Play Billing integration](https://developer.android.com/google/play/billing/integrate) ·
[Stripe for digital goods](https://docs.stripe.com/mobile/digital-goods) and its [Checkout guide](https://docs.stripe.com/mobile/digital-goods/checkout) ·
[Firebase and CocoaPods](https://firebase.google.com/docs/ios/cocoapods-deprecation) ·
[CocoaPods' plan](https://blog.cocoapods.org/CocoaPods-Specs-Repo/) ·
[Sentry Rust crash reporting](https://docs.sentry.io/platforms/rust/native-crash-reporting) ·
[PostHog Rust](https://posthog.com/docs/libraries/rust) ·
[Supabase client libraries](https://supabase.com/docs/guides/api/rest/client-libs) ·
[OneSignal for iOS](https://documentation.onesignal.com/docs/ios-sdk-setup) ·
[RevenueCat for iOS](https://www.revenuecat.com/docs/getting-started/installation/ios).
Versions, dates and licences come from GitHub, crates.io and Maven Central on the same day.

**From general knowledge, not looked up:** that Firebase Auth and Firestore have web APIs; how each store
handles refunds.

**Not assessed:** whether any adapter compiles; what any SDK adds to an app's download; the text of the OneSignal and PostHog licences; whether CocoaPods made its December change on
time; providers' prices and data-protection terms; regional billing programmes outside the US.
