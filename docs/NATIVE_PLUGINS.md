# Native plugins: reaching an iOS or Android SDK from a Scion app

An app is safe Rust. What only Swift, Objective-C, Java or Kotlin can do goes into a **plugin**: a small Rust
crate, and one native file per platform. The two meet in one table.

```
app ──► scion-plugin-<name>      ──► the bridge              ──► the adapter
        generated client,            scion_platform::            iOS:     ScionPlugin<Name>, Swift
        carries the table            plugin_bridge               Android: <Name>Plugin, Java or Kotlin
                                                                 carries the same table
```

**When the app starts, the bridge compares the two tables.** A method that one side lacks, that differs, or
that nobody has written yet is *unsupported* from then on, and is never called.

## Get one

```sh
scion plugin search battery
scion plugin add device-power                                  # from the catalog
scion plugin new payments --methods pay,refund --streams status  # your own
```

A plugin of your own has its adapters as sources in `native/ios/` and `native/android/`, ready to be filled in. A
catalog plugin whose adapters nobody has written has them as templates in `adapters/`: save them without `.tmpl` in
`native/` when you write them. `device-power` comes with both written.

The Android adapter is Java, because that is what a Scion build compiles. `--kotlin`, on both commands, writes it
in Kotlin; building that is then up to you.

**Look at its standing first.** `scion plugin info <slug>` and `scion plugin search` say how far each of the 150
entries is from a plugin that works, and nothing is assumed to work:

| Standing | Means | `scion plugin add` |
|---|---|---|
| `verified` | It ran against the real service, or on every phone it is for, and the evidence is named. **No entry is.** | adds it |
| `verified-android` | It ran on Android, and nothing of it has run on iOS. Only `device-power`, on an emulator | adds it, and says what iOS lacks |
| `partial` | An HTTP client tested against a mock that the same generator writes; and secure storage, which both hosts bring | adds it, and says so |
| `missing` | The contract is there, and nobody has written the native half | adds it, and says what is still to do |
| `defective` | The entry itself is wrong, and an adapter would inherit it: nothing to look at for a map or a video call, a push environment that the profile should decide, a Firebase key read as a secret, a library that needs a newer Android, a vendor's library that is not named | adds it, with each defect |
| `delegated` | The framework has it already as `sdk::*`. A second implementation would only stay without an adapter | **refuses**, and names the module |
| `unsupported` | It needs an iOS widget extension, which no Scion build makes | **refuses**, with the reason |

When one entry of a list is refused, nothing of the list is added.

**Where native files may be.** `scion check` lets Swift and Objective-C into `native/ios/`, and Kotlin and Java
into `native/android/`, of a crate whose `scion-plugin.toml` names that phone:

```toml
[plugin]
name = "scion-plugin-payments"
native = ["ios", "android"]
```

Both commands above write that line. A folder called `native` in an ordinary crate opens nothing, and neither
does a `scion-plugin.toml` without the line, such as the one of an HTTP plugin or the one `scion ai init`
writes into an app. A `Package.swift`, a Gradle file or an Xcode project stays refused everywhere.

## Write the adapter

Find the line in the table and give it work.

```swift
static let methods: [String: Work<ScionCall>] = [
    "keep_awake call on:bool -> nothing": .does { call in
        UIApplication.shared.isIdleTimerDisabled = call.args["on"] as? Bool ?? false
        call.pass()
    },
    "battery_state call -> level:float? charging:bool low_power:bool thermal:text": .missing("not written yet"),
]
```

```java
public final class DevicePowerPlugin extends ScionPlugin {
    public DevicePowerPlugin() {
        super("device-power");
        method("keep_awake call on:bool -> nothing", call -> {
            Activity activity = activity();
            if (activity == null) {
                call.blocked("no_activity", "there is no window to keep on");
                return;
            }
            // Set or clear FLAG_KEEP_SCREEN_ON.
            call.pass();
        });
        missing("battery_state call -> level:float? charging:bool low_power:bool thermal:text", "not written yet");
    }
}
```

The whole of it is in `crates/scion-plugin/src/adapters/DevicePowerPlugin.java.tmpl`, with the stream.

- **Do not edit a line of the table on one side.** Change it in the catalog and generate again.
- `call.args` is a dictionary in Swift and JSON text on Android, where `org.json` is part of the platform. An answer is a JSON value.
- Return at once and end the call later if you like, from any thread.
- `onStop` runs when the app no longer waits. Stop the work there. On Android it runs at once if the app went
  before you set it.
- A method that needs a newer system: `.missing("needs iOS 17")`, decided when the table is built.

## Build it, on iOS

Every build compiles the Swift, Objective-C and C under `native/ios/` of the app's plugins with the selected Xcode,
for the target it builds (a phone, the Simulator or Mac Catalyst), and Cargo links it into the app. There is no Xcode
project in this. A plugin whose sources did not change is not compiled again.

- **A mistake stops the build**, with the file and the line. So does a Mac without Xcode: there is no build that
  leaves an adapter out and calls itself a success.
- Each plugin is a Swift module of its own (`DevicePowerAdapter`), so two plugins may name their files alike.
- `ScionBridge.swift` beside the adapter is Scion's half of it, and there is nothing to change in it.
- Objective-C is seen by Swift through `<anything>-Bridging-Header.h`, and sees Swift through
  `#import "<Name>Adapter-Swift.h"`.
- `[ios] frameworks` of `scion-plugin.toml` are linked weakly, so one may be newer than iOS 15. Say `if #available`
  before you use it. What Swift imports is linked by itself.
- **A Swift package** is declared with one exact version, `swift_packages = ["https://github.com/stripe/stripe-ios
  24.1.2 StripePaymentSheet"]`, and Xcode resolves it. `scion plugin lock` has it do so and keeps `Package.resolved`
  in the app: commit it. A build takes what that file pins or does not begin. Such an app is built with Xcode, by
  `scion open ios` or `scion ship --stage` with `[ios] team_id`; a direct build refuses it by name.
- `[ios.info_plist]` and `[ios.entitlements]` go into the app's property list and signature.

## Build it, on Android

`scion dev` and `scion ship` compile every `.java` file under `native/android/` of the app's plugins with `javac`
and `d8`, against the Android platform and the Scion runner, and package them as the app's second dex. It takes a
JDK and no Gradle. `scion ship --stage` hands the same classes to its Gradle project.

- **What it cannot compile, it refuses by name:** Kotlin, and an adapter whose `scion-plugin.toml` names a Maven
  library (`maven`) or a pinned archive (`aar_url`). Build such an adapter into an `.aar` with its library and pin
  that, without Java beside it: `scion ship --stage` links it, and every other build says that it leaves it out.
- A plugin without an Android adapter does not stop the build. The build names it.
- `scion dev` compiles adapters when it starts. Start it again after you change one.
- After a hot reload the app's Rust runs in the interpreter, which has no bridge, so every plugin is *blocked*
  (`no_host`). `scion dev --once` runs the app as it ships.
- `scripts/package-android-apk.sh`, for the framework's own acceptance apps, compiles no adapter and says so.

## End every call once

| End | When |
|---|---|
| `pass` | It worked. For a stream: it is over |
| `fail` | It ran, and the answer was no |
| `unsupported` | This device or system cannot do it |
| `notExecuted` | It was never started, or the user declined |
| `blocked` | Something is missing first: a permission, an entitlement, an account |
| `inconclusive` | It was sent, and nothing says how it ended |

**A purchase that is pending or timed out is `inconclusive`.** The app must not repeat it by itself, and must not
say that it failed. The first end counts, and later ones are dropped. A call with no answer in 60 seconds is
`inconclusive` too, unless its catalog line says `deadline=none`.

## Call it

```rust
let power = DevicePowerPlugin::linked()?;        // Err: this build has no adapter, or not for this system
cx.spawn(async move {
    match power.keep_awake(true).await {
        Ok(()) => {}
        Err(failure) => log(&failure.text()),    // failure.outcome says which of the five
    }
});
```

- Call `DevicePowerPlugin::declare()` before `run_app` to have the table checked at the start.
- Dropping a call cancels it. A stream ends when it is dropped, so give it to the screen: `cx.own(events)`.
- **Types.** An entry whose catalog lines have types (`level:float?`) gets the client above. The others take and
  return JSON and **block**: call those from `Effect::task`. On the main thread they refuse.
- **Permissions:** `plugin.camera_access()` reads, `plugin.request_camera()` asks, waits, and then reads. So the
  two always agree. A permission that the Android manifest lacks is `blocked`, not `Denied`.
- **Views:** `cx.platform_view(plugin.map_view()?)`.

## Test it

```rust
let native = ScriptedNative::new().answers("keep_awake", Value::Null);
let (power, native) = DevicePowerPlugin::scripted(native);
```

A call that the test did not script ends as `notExecuted`. It never passes. `.without("keep_awake")` takes the
method away, and `.with_table_of(include_str!("../native/ios/..."))` checks your adapter's table against the
client's.

## Names

The adapter is found by its name, so nothing is registered: `ScionPluginDevicePower` for the Objective-C
runtime, and `dev.scion.plugin.device_power.DevicePowerPlugin` on Android. No Scion
build shrinks Java code. A host app of yours that does must keep `dev.scion.plugin.**`. A host app of yours that links an iOS adapter as a static library needs the linker flag `-ObjC`.

## What does not work yet

- **One adapter in this repository has a body:** `device-power`. `secure-storage` needs none, because both hosts bring
  it. Every other native plugin is *blocked* until you write its adapter.
- An Android adapter that needs a library, or that is in Kotlin, has to be built outside Scion.
- Widgets and Live Activities need a widget extension, which no Scion build makes. The one kind of app extension there
  is, is a notification service: `scion open ios --new-extension notify` writes it, and it is built with Xcode only
  (`scion open ios`; `scion ship --stage post-dev` or `production` with `[ios] team_id` and no certificate file).
  `scion ship` without Xcode refuses the app, and `scion dev` and `scion deploy` leave the extension out and say so. It
  holds the Swift or Objective-C of its own directory and nothing else: no Rust, and no plugin's adapter.
