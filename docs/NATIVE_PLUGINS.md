# Native plugins: reaching an iOS or Android SDK from a Scion app

> **Plugins with a Maven library or with Kotlin are for development only, 30 December 2026.** An independent reading found that Gradle's checksum check can be off without Scion noticing, and that some builds with Gradle have none, so a changed library could
> get into an app unseen. It is being corrected. Swift, Objective-C, Java without a library, and Swift packages do not go through Gradle.

An app is safe Rust. What only Swift, Objective-C, Java or Kotlin can do goes into a **plugin**: a small Rust crate
with one native file per phone. Both carry the same table of methods, and Scion compares the two when the app starts.
A method that one side lacks is *unsupported* from then on, and is never called.

```sh
scion plugin new greeter             # your own, with a method that works on both phones and a test
scion plugin new pay --methods "charge call main cents:int -> receipt:text; status stream -> state:text"
scion plugin search battery          # the catalogue: 150 entries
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
  stop the work there. A method that needs a newer system is `missing("needs iOS 17")`.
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
| `maven = ["group:name:1.2.0"]`, or Kotlin | Gradle, once until something native changes | `verification-metadata.xml` |
| a pinned `aar_url` with `aar_sha256` | Gradle | |
| a pinned `xcframework_url` with `xcframework_sha256` | a build with Xcode | |

- Versions are exact. `scion plugin lock` has Xcode and Gradle resolve them and writes the two files on the right:
  commit them. A build takes what they pin or does not begin. An app without such a plugin never comes to Gradle.
- `[ios] frameworks` are linked weakly: say `if #available` before you use what is newer than iOS 15.
  `[ios.info_plist]`, `[ios.entitlements]`, `[android] permissions`, `activities`, `queries` and `min_sdk` go into the app.
- `scion dev` compiles adapters when it starts: start it again after you change one. After a hot reload the app's Rust
  runs in the interpreter, which has no bridge, and every plugin is *blocked*.
- `scion check` lets Swift and Objective-C into `native/ios/` and Kotlin and Java into `native/android/` of a crate whose
  `scion-plugin.toml` names that phone under `[plugin] native`, and nowhere else.

## The catalogue

`scion plugin info <slug>` says how far an entry is, and nothing is assumed to work.

| Standing | Means | `scion plugin add` |
|---|---|---|
| `verified` | It ran on every phone it is for, or against the real service, and the evidence is named | adds it |
| `verified-ios`, `verified-android` | It ran on that one, and on the other nothing of it has | adds it, and says so |
| `partial` | It is written, and not every call of it has run against the real thing | adds it, and says so |
| `missing` | The contract is there, and nobody has written the native half: templates are in `adapters/` | adds it, and says what to do |
| `defective` | The entry itself is wrong | adds it, with each defect |
| `delegated`, `unsupported` | The framework has it as `sdk::*`, or no build can make it | **refuses**, with the reason |

## What does not work yet

- An iOS adapter that uses a Swift package or a pinned `.xcframework` is not in a direct build, and one with a pinned
  `.xcframework` has to be compiled into it: the source beside it is taken for the archive's own.
- A plugin on Android does not get the answer of another activity, such as a picker, from the runner.
- Widgets and Live Activities need a widget extension, which no Scion build makes. A notification service extension is
  written with `scion open ios --new-extension notify` and built with Xcode; it holds no plugin's adapter.
- `scripts/package-android-apk.sh`, for the framework's own acceptance apps, compiles no adapter and says so.
