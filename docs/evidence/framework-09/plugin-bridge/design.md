# The bridge between the two halves of a plugin

A14-bridge, 2026-12-29. A14-bridge wrote this without a compiler. **It is built, run and on the branch now**
(step 5a of the integration map, by the coordinator; see [Built](#built)). The audit of the catalogue is in
[catalog-audit.md](catalog-audit.md).

## Built

About 4,800 lines that had never met a compiler needed **one change to build**: a `match` in the generator
that did not name the four new kinds of operation. Everything else below is what running it showed.

| Check | Result |
|---|---|
| `plugin_bridge_tests.rs`, the planted faults of §10 | 15 passed on their first run, 16 with the one added here |
| The three generated tables of all 111 native entries are one table | passed |
| All 150 generated crates compile, and 19 representatives run their round trips, `device-power` over the bridge among them | passed |
| A plugin written in Java on a desktop JVM (Temurin 21), and that Java has what Rust calls | 2 passed |
| clippy `-D warnings`: the workspace, `scion-ios` for the Simulator and for a phone, `scion-android` for `aarch64-linux-android`, the wasm crates | clean |
| The gate's workspace test step on this tree | 2,407 executed, 2,406 passed; the one failure is the generated project documents, regenerated last |
| **On the Android emulator** (Android 16, arm64, density 440): the motion acceptance app built from the branch head after this commit, release, with the runner that was pinned here (the APK's `classes.dex` is the pinned file, byte for byte) | It starts with the bridge installed and finishes its run: **18 scenarios passed, 0 failed, 0 not run**, among them background and foreground, which the host now also forwards to plugins. No line about the app in the crash log. **No plugin call was made**: there is no adapter to call |

| **One plugin call on a device** (step 5c, 2026-12-30): `device-power` with a body in Java, compiled into the app by `scion ship`, on the Android emulator, and the same app without one method and without the adapter | [device-power-android.md](device-power-android.md) |

What running it changed:

- **`PluginError` can no longer be printed, and `?` keeps its state.** §5 named the trap and left it open:
  `scion_core::Failure` takes anything printable with `?` and calls it *failed*, and what failed may be sent
  again. A payment over HTTP whose answer was lost (a 504) arrived as one the service refused. Now both
  `NativeFailure` and `PluginError` turn into a `Failure` of the same state, and neither is `Display`. It
  cost two lines in tests: nothing else had printed one. `PluginError::text()` is for a log.
- **`is_transient` is the queue's own.** It said "sending again may succeed" for the same 504. It is right
  for the offline queue of telemetry, which delivers at least once, and wrong as advice to a caller. It is
  no longer public; a caller asks `outcome()`.
- **`scion plugin add` says what is still missing.** It ended with "link a native adapter". It now says
  that no Scion build compiles an adapter yet and that until one is in the app every method is *blocked*,
  for both native tiers, as `docs/NATIVE_PLUGINS.md` does.
- Both patches of §9 are applied, and the runner is built and pinned again with the two classes.

**What this was not, before step 5c.** No adapter had a body, and no build put one into an app (§11). On a phone every
native plugin was still *blocked*. The bridge is the part that will say so correctly, and that will carry a
call once there is something to call. Nothing of 5a ran on a device: the JNI calls and the Objective-C
lookup have been compiled for their targets, and on the emulator the host installed the bridge at start without a fault; no call had
crossed it on a device. Nothing has run on iOS to this day.

## 1. What it is

```
app ─► generated client ─► scion_platform::plugin_bridge ─► PluginHost ─► adapter ─► SDK
       CONTRACT (the table)   discovery, calls, events        scion-ios: class ScionPlugin<Name>
                                                              scion-android: ScionPlugins.java ─► <Name>Plugin
```

It extends `scion-plugin`; there is no second system. The bridge itself is in `scion-platform`, because both hosts depend on that crate
and neither depends on `scion-plugin`.

**One idea carries it: the native table is also what dispatches the calls.** An adapter describes itself with the keys of the dictionary
it looks methods up in. It cannot promise a method it does not have.

| Part | File (on the branch) |
|---|---|
| Contract, discovery, permissions, lifecycle | `crates/scion-platform/src/plugin_bridge.rs` |
| Calls, streams, deadlines | `crates/scion-platform/src/plugin_bridge/call.rs` |
| iOS host | `crates/scion-ios/src/embed/plugins.rs` |
| Android host | `crates/scion-android/src/plugins.rs`, `ScionPlugin.java`, `ScionPlugins.java` |
| Catalogue types | `crates/scion-plugin/src/catalog.rs` |
| The three generated tables | `generator.rs` and its templates |
| A native half for tests | `crates/scion-plugin/src/scripted.rs` |

## 2. The contract in the catalogue

The `operations` list has always been lines of words. They got more words, and no new key:

```toml
operations = [
  "battery_state call main -> level:float? charging:bool low_power:bool thermal:text",
  "purchase call main deadline=none product:text quantity:int? -> verified:bool jws:text transaction:json",
  "watch_power_state stream main latest -> level:float? charging:bool",
  "camera permission NSCameraUsageDescription android.permission.CAMERA",
  "map view",
  "background hook",
]
```

- `scion-cli` builds these structs by hand, so new fields would have broken it while others are building. New enum cases do not.
- **The thread, the deadline and what a stream may lose are not part of the table.** They are the app's side alone. Changing one must not
  make adapters that are already out there unsupported.
- A line without types still works, and gets the old client: JSON in and out, blocking. 109 of the 111 are like that. I typed two and
  did not guess the rest: a signature should be written from the SDK's documentation.

## 3. The wire

| Direction | Message |
|---|---|
| Rust to native | a number, the method's name, a JSON object |
| Native to Rust | the number and one of `{"event": v}`, `{"passed": v}`, `{"failed": {"code", "message"}}`, and the same for `unsupported`, `not_executed`, `blocked`, `inconclusive` |

- **A number, never a pointer.** The old bridge gave Swift a raw context pointer and kept it in an async task. A late message would have
  touched freed memory.
- **Exactly one end.** The first counts. Later ones find no number, are dropped and counted.
- Anything that is none of these messages ends the call as *inconclusive*: the adapter did something, and nobody can say what.
- There were two dialects, one from `plugin add` and one from `plugin new`. There is one now, with the patch in §9.

## 4. Discovery

When the app starts, for each plugin that called `declare()`; for the others at first use:

1. The host looks for the adapter by its name. None: everything is **blocked** (`adapter_missing`).
2. The adapter describes itself: contract version, its lines, permissions, hooks, views, and what it lacks with a reason.
3. Each line of the app's table is compared, as text.

| Found | Result for that method |
|---|---|
| the same line | usable |
| no such line | **unsupported**, `method_missing` |
| another line | **unsupported**, `signature_mismatch`, with both |
| listed as lacking | **unsupported**, `not_implemented`, with the adapter's reason |
| a line the app does not know | nothing: the adapter is newer |
| another contract version, or no half for this platform | everything **unsupported** |

Nothing crosses for a method that is not usable. A debug build writes each gap to the log.

## 5. The six states

`Ok(value)` is *passed*. A `NativeFailure` has the other five, a code and a text.

| State | Who says it | Examples |
|---|---|---|
| failed | the adapter; the bridge for `overflow` | the store refused |
| unsupported | discovery; the adapter | §4 |
| not executed | the adapter; the bridge when nothing was handed over | the user closed the sheet; `not_sent` |
| blocked | discovery; the adapter | no adapter; a permission the manifest lacks; no activity |
| inconclusive | the adapter; the bridge | a pending purchase; no answer in time; an exception half way; an answer that cannot be read |

- **An exception in an adapter is inconclusive, not failed.** It got far enough to throw, and what it did before is not known.
- **`NativeFailure` is not `Display`, on purpose.** A6's `scion_core::Failure` takes any printable error and calls it *failed*. A purchase that is
  inconclusive would become a failed one through a `?`. When A6 lands, `scion-platform` needs one `impl From<NativeFailure> for Failure` that keeps the
  state. **`PluginError` is printable and has this trap today;** `PluginError::outcome()` has the state, for who asks before converting.

## 6. Calls, events, permissions, lifecycle, views

| Topic | Rule |
|---|---|
| Deadline | 60 s on the runtime's clock, then *inconclusive*, and the adapter is told. `deadline=none` for what a person answers |
| Cancel | Dropping the call. `stopper().stop()` asks and goes on waiting for the adapter's word |
| Ownership | A call lives in its task and a stream in `cx.own`. Both end with the screen, through A7's scopes |
| Streams | `ordered` ends with an error when 1,024 wait, so a gap is never silent. `latest` keeps one. `samples` drops the oldest and counts |
| Permissions | A request asks, waits, **and then reads the status from the system**, so asking and reading cannot disagree |
| … on Android | The runner does it for every plugin, and keeps what was asked in the store that `ScionHost` uses |
| … not in the manifest | *Blocked*. Android refuses these without a word and reports "denied", which P2 found |
| Lifecycle | The hosts forward A7's events and `LaunchReason` to plugins that declare the hook (§9) |
| Views | Registered at discovery as `<plugin>/<view>` for `cx.platform_view`. A view that is lacking is an error, not an empty rectangle |
| Main thread | The host moves a `main` call there. Waiting on it is refused: the old `call` would have waited for itself |

## 7. What it costs an app

An app without plugins pays for the bridge code and two Java classes, and **nothing else**. How much that is has not been measured.

Android libraries, from [A14's resolution](../native-libraries/data/maven-closures.txt): compressed downloads of the newest versions with everything they pull
in, an upper bound and **not** what an APK grows by. The catalogue pins older versions.

| Plugins | Library | MB |
|---|---|---|
| `device-attestation` | Play Integrity | 2.0 |
| `google-maps` | Maps | 2.4 |
| `photo-picker` | androidx.activity | 6.1 |
| `geofencing` | Play location | 6.3 |
| `apple-auth`, `auth0`, `oidc-appauth`, `oauth-social` | androidx.browser | 6.4 |
| `biometrics`, `background-tasks` | androidx.biometric, WorkManager | 7.7 |
| `play-billing` | Play Billing | 8.0 |
| `video-player`, `background-audio` | Media3 player, with session | 8.2, 10.1 |
| `camera` | CameraX, without its view | 8.7 |
| `crashlytics`, `fcm` | Firebase | 9.1, 9.2 |
| `health-connect` | Health Connect client | 10.6 |
| `google-auth`, `passkeys` | Credential Manager with Play | 10.8 |
| `firebase-auth`, `firebase-analytics`, `firestore` | Firebase | 12.0, 13.7, 18.0 |
| `litert` | LiteRT | 15.0 |
| `mlkit-ocr` | ML Kit text, bundled | 27.3 |
| `stripe` | Stripe with its payment sheet | 53.2 |

They share most of their base: the Kotlin library and `androidx.core` are in nearly all. Not measured: every other vendor library, and everything on iOS, where the
system frameworks add nothing.

## 8. Where native files may be

**For the change to SCION004 and SCION005.** A directory is authorized when its crate has a `scion-plugin.toml` beside its `Cargo.toml`:

| Path in that crate | May hold |
|---|---|
| `native/ios/` | `.swift`, `.h`, `.m` |
| `native/android/` | `.kt`, `.java` |
| `native/ios/extensions/<name>/` | the same, for a generated extension target. Nothing makes one yet |

Everything else stays refused, also there: `Package.swift`, `build.gradle`, Xcode projects. The marker matters: a folder called `native` in an ordinary crate
must not open the door. StoreKit's adapter fits the first row, if `storekit2` becomes a crate of this repository.

## 9. Patches for files I do not own

| Patch | Does | Fits |
|---|---|---|
| [host-wiring.patch](patches/host-wiring.patch) | Installs the bridge in both hosts, forwards lifecycle and launches, adds the two classes to the runner's build | The checkout with A7's work in it. It needs `LaunchReason` |
| [plugin-new.patch](patches/plugin-new.patch) | `scion plugin new` uses the one generator and writes to `native/`. Drops 180 lines, and one test that relied on an unscripted call passing | The checkout with A15's work in it |

**Until the first is applied nothing on a phone reaches the bridge**, and every plugin answers `no_host`. The runner has to be built and pinned again
after it. Without the second, `scion-cli` has **one failing test**, `add_wires_three_tiers_into_an_app_that_compiles` in `plugin_tests.rs`: it calls `set_camera` on a mock and expects an
unscripted call to pass.

## 10. Tests

All executed on the host (see [Built](#built)); none on a device.

| Test | Plants |
|---|---|
| `plugin_bridge_tests.rs` | A method taken out of the native table; a changed line; no adapter; the six ends; a double answer; silence; a stop that comes too late; a closed screen; overflow; a system that contradicts the adapter about a permission |
| `generator_tests.rs`: `the_three_generated_tables_are_the_same` | All 111: Rust, Swift and Kotlin have one table |
| … generated `tests/roundtrip.rs` of `device-power` | **The end-to-end proof.** Rust, generated client, a native half with the table read out of the generated Swift and Kotlin sources, event back. Then the same with a method removed: *unsupported*, and nothing crossed |
| `plugin_jvm_tests.rs` | A plugin in Java on a desktop JVM: exceptions, stops, permissions, views. And that Java has what Rust calls |
| `catalog_tests.rs`: `corrected_entries_stay_corrected` | Each defect of the audit that was fixed |

`device-power` was chosen because it has a call, a stream and both platforms, and needs no library, permission or account. `haptics` is smaller and has no stream.

## 11. What stays blocked

*As it was before step 5c. Since then an Android adapter in Java without a library is compiled into the app, and
`device-power` has run on the emulator ([device-power-android.md](device-power-android.md)). Every line about iOS stands.*

| What | Outcome | Needs |
|---|---|---|
| Everything here, on a device | not executed | an emulator session for Android; a phone for iOS |
| The two adapters of `device-power` with bodies | not executed: not written | nothing; a device to try them |
| An adapter inside an app | **unsupported** | a build path. `xcode.rs` and `gradle.rs` have to compile `native/` and resolve packages; the manifest parser still drops `maven`. A12, A15 |
| `scion dev` with an adapter | **unsupported** | the same, and it should say so. Compiling Swift into a static archive is A10's route A |
| Finding the class, threads and blocks on iOS | blocked | a phone, or a simulator, which this Mac may not have |
| The same on Android, and the permission question | not executed | the emulator is enough |
| Purchases, push, sign-in | blocked | accounts |
| Widgets, Live Activities | unsupported | an extension target |
| Kotlin adapters compile | blocked here | no Kotlin compiler on this Mac |

## 12. Open

- **Kotlin or Java?** *Closed by step 5c: the generator writes Java, and Kotlin with `--kotlin`.* A13 and A14 want Java: no Kotlin plugin in Gradle. I kept Kotlin, as the brief says, without coroutines. `ScionPlugin` is Java and takes either. *Ruled by the coordinator: Java is the default and Kotlin is asked for. It is step 5b, not done here.*
- **A deadline leaves its timer behind** until it runs out, up to a minute. It wakes nobody. A6 fixed the same for queries.
- **Two plugins with one permission** each ask for themselves. Android shows one question at a time.
- **An old `.aar`** built from the previous template no longer works. None is known to exist.
