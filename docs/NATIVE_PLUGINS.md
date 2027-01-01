# Native plugins: reaching an iOS or Android SDK from a Scion app

> **31 December 2026.** A third independent reading confirmed that what Gradle and the Android SDK load is held to committed checksums, also for
> plugins with a Maven library or with Kotlin. What it found open concerns every app, and [SUPPLY_CHAIN.md](SUPPLY_CHAIN.md) says what that is.
> No Android half has run on a device yet.

An app is safe Rust. What only Swift, Objective-C, Java or Kotlin can do goes into a **plugin**: a small Rust crate
with one native file per phone. Both carry the same table of methods, and Scion compares the two when the app starts.
A method that one side lacks is *unsupported* from then on, and is never called.

```sh
scion plugin new greeter             # your own, with a method that works on both phones and a test
scion plugin new pay --methods "charge call main cents:int -> receipt:text; status stream -> state:text"
scion plugin search battery          # the catalogue: 151 entries
scion plugin add device-power        # one of them
```

## Write it

`scion plugin new` puts the crate into `plugins/` and registers it. You write in two files:

| File | Where a call comes in |
|---|---|
| `native/ios/<Name>Plugin.swift` | `"charge call cents:int -> receipt:text": .does { call in call.pass(["receipt": pay(call.int("cents"))]) }` |
| `native/android/<Name>Plugin.java` (or `.kt`) | `method("charge call cents:int -> receipt:text", call -> call.pass("{\"receipt\":\"..\"}"));` |

- **The line is the contract.** Change it on every side, or not at all. Types are `text`, `int`, `float`, `bool`,
  `bytes` and `json`, with `?` for one that may be absent and `[]` for a list. In the command and in the catalogue a
  line may also say `main` (call it on the main thread), `deadline=none` (a person answers; otherwise 60 seconds) and
  what a stream may lose: `ordered`, `latest` or `samples`.
- **Return at once and end the call later** if you like, from any thread. `onStop` runs when the app no longer waits:
  stop the work there. A call that the app stopped before it began never reaches you. A method that needs a newer system is `missing("needs iOS 17")`.
- `ScionBridge.swift` beside the Swift is Scion's half, and there is nothing to change in it.
- A **view** is one more line, `map view`; a **permission** is `camera permission NSCameraUsageDescription
  android.permission.CAMERA`. `crates/scion-plugin/src/adapters/` has twelve plugins to copy from.

**End every call once.** The first end counts.

| End | When |
|---|---|
| `pass` | It worked. For a stream: it is over |
| `fail` | It ran, and the answer was no |
| `unsupported` | This device or system cannot do it |
| `notExecuted` | It was never started, or the user declined |
| `blocked` | Something is missing first: a permission, an entitlement, an account |
| `inconclusive` | It was sent, and nothing says how it ended. **A purchase that is pending or timed out is this, never `fail`** |

**A file that your plugin makes for the app belongs into the folder `scion-taken` of the app's cache**, under a name that no other has: on
Android `new File(context().getCacheDir(), "scion-taken")`, on iOS the same folder in `.cachesDirectory`, each made if it is not there. A sign-out
deletes it. **What a plugin writes elsewhere stays for whoever uses the phone next**, and no part of Scion can tell it from a file of the app.
That goes for a plugin that somebody else wrote too: look where it writes. If the call is over when the file is written, delete it
(`call.onStop`): who asked for it may have signed out. `ImageEditorPlugin` is the example.

## Call it, and test it

```rust
let pay = PayPlugin::linked()?;                    // Err: this build has no adapter, or not for this system
cx.spawn(async move {
    match pay.charge(450).await {                  // dropping the call cancels it
        Ok(done) => show(&done.receipt),
        Err(failure) => log(&failure.text()),      // failure.outcome says which of the five
    }
});

let native = ScriptedNative::new().answers("charge", json!({ "receipt": "r1" }));
let (pay, native) = PayPlugin::scripted(native);   // a call that is not scripted ends as notExecuted
```

`PayPlugin::declare()` before `run_app` checks the table at the start. `cx.platform_view(plugin.map_view()?)` mounts a
view, `plugin.request_camera().await` asks for a permission and then reads what the system says.

## Build it

`scion dev`, `build`, `deploy` and `ship` compile the adapters themselves. **A build never leaves one out:** a mistake
stops it with file and line, and so does a missing tool, by name.

| What the plugin has | What it takes | Kept with the app |
|---|---|---|
| Swift, Objective-C, C | Xcode; no project | |
| Java | a JDK; no Gradle | |
| `swift_packages = ["https://github.com/a/b 1.2.0 Product"]` | a build with Xcode: `scion open ios`, or `scion ship --stage` with `[ios] team_id` | `Package.resolved` |
| `maven = ["group:name:1.2.0"]` | Gradle, once until something native changes | `verification-metadata.xml` |
| Kotlin | Gradle, the same way | |
| a pinned `aar_url` with `aar_sha256` | Gradle | |
| a pinned `xcframework_url` with `xcframework_sha256` | a build with Xcode | |

- Versions are exact. `scion plugin lock` has Xcode and Gradle resolve them, says who publishes each new library and since
  when, and writes the two files on the right: commit them. A build takes what they pin or does not begin.
- **Gradle runs only for the last three rows of Android, and loads nothing without a SHA-256.** Scion brings the list
  for the Android Gradle plugin and Kotlin on macOS, Linux and Windows; your file has what your libraries bring, and
  nothing else may be in it: a trust rule or a switched-off check is refused by name. Gradle itself is 9.4.1, compared
  with its release before it starts, and has a home of its own: scripts and properties in `~/.gradle` are not read. It
  installs nothing of the Android SDK. Other apps are packaged without it, for a store as well.
- What is held to a checksum, and what is not, is in [SUPPLY_CHAIN.md](SUPPLY_CHAIN.md). A plugin is a crate: when its
  `Cargo.toml` asks for one more, every build is refused until `scion lock` has shown it to you.
- `[plugins.<name>.ios.info_plist]` and the like in `scion.toml` stand in the place of the plugin's own table, so that
  an app can leave something out. Each build names what is left out; `without = ["CAMERA"]` under `[plugins.<name>]`
  says that it is meant.
- A plugin is named in `scion.toml`, which `scion plugin new` and `add` do. One that is only a dependency in `Cargo.toml` is refused.
- An unknown key in `scion-plugin.toml`, a source that no build takes (`.metal`, `.s`, `.cpp` on Android) and a half
  that `native` does not name are errors. A finished package without a plugin's class does not ship.
- `[ios] frameworks` are linked weakly: say `if #available` before you use what is newer than iOS 15.
  `[ios.info_plist]`, `[ios.entitlements]`, `[android] permissions`, `activities`, `queries` and `min_sdk` go into the app.
- `scion dev` compiles adapters when it starts: start it again after you change one. After a hot reload the app's Rust
  runs in the interpreter, which has no bridge, and every plugin is *blocked*.
- `scion check` lets Swift, Objective-C and Objective-C++ into `native/ios/` and Kotlin and Java into `native/android/` of a crate whose
  `scion-plugin.toml` names that phone under `[plugin] native`, and nowhere else.

## Material 3 Expressive

`plugins/material-expressive` has Google's own controls for Android: a connected group of buttons, a switch, a slider, tabs, a wave of progress,
a loading shape and a sheet of choices. `scion plugin add material-expressive` names it in the app. Run `scion plugin lock` once, and call `Expressive::new(accent)`.
Each function answers `Err` where there is no such control, so that the app shows its own there. It brings androidx and Gradle with it, and an
app without it has neither. It has been compiled, and has not run on a device.

## The catalogue

`scion plugin info <slug>` says how far an entry is, and nothing is assumed to work.

| Standing | Means | `scion plugin add` |
|---|---|---|
| `verified` | It ran on a phone of every kind it is for, or against the real service, and the evidence is named. No entry has this yet | adds it |
| `ran` | Every call of it ran for every phone it is for, on a Mac, the iOS Simulator or the Android emulator, which are named with the evidence | adds it, and says so |
| `ran-ios`, `ran-android` | The same for that one, and not every call of the other half has run, or none | adds it, and says so |
| `partial` | It is written, and not every call of it has run against the real thing | adds it, and says so |
| `missing` | The contract is there, and nobody has written the native half: templates are in `adapters/` | adds it, and says what to do |
| `defective` | The entry itself is wrong | adds it, with each defect |
| `delegated`, `unsupported` | The framework has it as `sdk::*`, or no build can make it | **refuses**, with the reason |

## What does not work yet

- An iOS adapter that uses a Swift package or a pinned `.xcframework` is not in a direct build, and one with a pinned
  `.xcframework` has to be compiled into it: the source beside it is taken for the archive's own.
- A plugin on Android does not get the answer of another activity, such as a picker, from the runner.
- **Without a screen**, in an app that a push, a task or a transfer has started, a plugin works as far as it needs no activity. On Android
  `activity()` is `null` there: answer `call.blocked("no_activity", ..)`, as the adapters in `crates/scion-plugin/src/adapters/` do, and as the
  runner does when it is to ask for a permission. Your adapter may be made on any thread, so give a `Handler` the main looper by name.
  Whether the library of a vendor works there is for you to try.
- An app extension (a widget, a Live Activity, the share sheet, a notification service) is written with `scion open ios
  --new-extension <name> --kind <kind>` and built with Xcode ([NOTIFICATIONS.md](NOTIFICATIONS.md)). It holds no plugin's
  adapter.
- `scripts/package-android-apk.sh`, for the framework's own acceptance apps, compiles no adapter and says so.
