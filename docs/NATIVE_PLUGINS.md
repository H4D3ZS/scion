# Native plugins: wrapping an iOS / Android SDK for a Scion app

A Scion app is 100% Safe Rust and ships no Swift or Kotlin of its own. Vendor SDKs (Stripe,
Maps, Biometrics, Push, BLE, ...) are reached through **plugins**: a small Rust crate with a typed
API, and native adapters written in idiomatic Swift (`async throws`) and Kotlin (`suspend fun`)
that live in their own framework / library module. The contract between them is one JSON object
per call over a single entry point, so nobody hand-writes C FFI.

```
app crate ──► scion-plugin-<name> (Rust API, generated) ──► PluginClient (JSON) ──► native adapter
                                                                             iOS:  <Name>Adapter (async throws) + @_cdecl bridge (generated)
                                                                             Android: <Name>Adapter (suspend fun / Flow) + JNI bridge object (generated)
```

## 1. Scaffold

```sh
scion plugin new payments --methods pay,refund --streams status --ios-frameworks PassKit
```

creates `plugins/scion-plugin-payments/`:

| File | Role |
| --- | --- |
| `src/lib.rs` | `Payments::linked()?.pay(&json!({..}))`, `refund`, `status(&args, |event| ..)`; `MockPlugin` for tests |
| `ios/PaymentsPlugin.swift` | `PaymentsAdapter` with `func pay(_ args:) async throws -> [String: Any]` ... and the complete `scion_plugin_payments_invoke` bridge |
| `android/PaymentsPlugin.kt` | `PaymentsAdapter` with `suspend fun pay(args: JSONObject): JSONObject` ... and the complete `PaymentsBridge.invoke` |
| `scion-plugin.toml` | manifest keys, permissions, and where the pinned `.xcframework` / `.aar` come from |
| `tests/roundtrip.rs` | the generated API against the mock |

and registers the crate in the app's `Cargo.toml` and `scion.toml`.

## 2. Write the adapters

Fill in the method bodies; everything else is generated.

```swift
// ios/PaymentsPlugin.swift
public func pay(_ args: [String: Any]) async throws -> [String: Any] {
    let amount = args["amount_cents"] as? Int ?? 0
    let result = try await vendor.charge(amountCents: amount)      // the SDK's own async API
    return ["receipt": result.id]
}
```

```kotlin
// android/PaymentsPlugin.kt
suspend fun pay(args: JSONObject): JSONObject {
    val receipt = vendor.charge(args.optLong("amount_cents"))      // the SDK's suspend API
    return JSONObject().put("receipt", receipt.id)
}
```

Throw `ScionPluginError(code:message:)` / `ScionPluginException(code, message)` to report an
error; it reaches Rust as `PluginError::Native { code, message }`. Streams yield events through an
`AsyncThrowingStream` / `Flow`; the Rust side receives each one until it returns
`StreamControl::Stop`.

## 3. Package and pin

- **iOS**: put the Swift file in a framework target together with the SDK, build for device and
  simulator, `xcodebuild -create-xcframework ... -output Payments.xcframework`, host it over https,
  and set `xcframework_url` + `xcframework_sha256` in `scion-plugin.toml`.
- **Android**: put the Kotlin file in a library module (`kotlinx-coroutines`, `org.json`), build the
  `.aar`, host it, and set `aar_url` + `aar_sha256`.

`scion ship` downloads the pinned archives, verifies the digests, and merges the manifest keys
(`Info.plist`, entitlements, `AndroidManifest.xml` permissions) into the app.

## 4. Call it from the app

```rust
use scion_plugin_payments::*;

let payments = Payments::linked()?;                       // the host registered the adapter
let receipt = payments.pay(&json!({ "amount_cents": 1999 }))?;
```

Calls block, so run them in `Effect::task` (or a `cx.spawn` future that awaits a task) and write
the result into a signal. In tests, `MockPlugin::new().with_response("pay", json!({..})).build()`
gives the same API without a device.

## The reference plugin: `secure-storage`

`scion_plugin::SecureStorageClient` is the built-in plugin on this exact contract: methods `set`
(`{"key", "value_base64"}`), `get` (`{"key"}` -> `{"value_base64"}`) and `delete`. Its native side is
the iOS Keychain (`scion-ios`, `Security.framework`, items readable after first unlock on this
device only) and the Android Keystore (`ScionSecureStorage` in the runner: an AES-256-GCM key in
`AndroidKeyStore`, records in a private `SharedPreferences` file). The platform hosts install the
backend at boot; `scion_platform::secure::open()` returns it, a release build without a backend
gets an error instead of a mock, and `MockSecureStorage` exists in debug builds only.

## Why not UniFFI / raw FFI

UniFFI generates bindings for calling *Rust from Swift / Kotlin*. A vendor-SDK plugin calls the
other way (Rust asks the SDK to do something), and a JSON object per call keeps one entry point
per plugin, one `PluginClient` seam for the catalog's 150 plugins and the built-ins, and no
generated header to keep in sync. The generated bridges are the only `@_cdecl` / JNI code, and
they are complete.
