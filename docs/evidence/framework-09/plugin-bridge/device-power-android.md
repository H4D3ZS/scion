# `device-power` on Android: calls that crossed the bridge

Step 5c, 2026-12-30. The first plugin of the catalogue with a native half that has a body, in an app that a Scion build
made, on the Android **emulator** (Android 16, API 36, arm64). It ran on no phone. **Nothing of it has run on iOS**,
where no Scion build compiles an adapter and every native plugin is *blocked*.

| Asked | Outcome |
|---|---|
| `battery_state`, `keep_awake`, `watch_power_state`, adapter as it is | **passed** |
| The same app, `battery_state` taken out of the adapter's table | that method **unsupported**, nothing crossed for it; the other two passed |
| The same app without the adapter | **blocked** |
| Android 7 to 15, a phone, an `.aab`, a Gradle build | not executed |
| iOS | blocked |

## The packages

`scripts/plugin-probe-apks.sh` makes them from `examples/plugin-probe`, whose plugin crate is what `scion plugin add
device-power` writes (held by a test). `scion ship` makes the first three.

| Package | SHA-256, on the device as built | Second dex |
|---|---|---|
| `whole` | `b3b610ca…1c94` | 8,800 bytes, the adapter |
| `gap` | `5375999a…43dc` | 8,252 bytes, the adapter without one line |
| `absent` | `cf4c2d37…824f` | none |
| `script`, by `scripts/package-android-apk.sh` | `25a7b9d9…2db5` | none, and the script says so |

**In the first three the app's library (`9ace4362…7244`) and the runner are the same, byte for byte**; the script checks
it. The runner is the one `scion.lock` pins (`94099dec…0ccd`). What differs in what they say comes from the second dex.

## What the app said, and what the emulator said

The app's lines are in logcat under `PluginProbe`; the emulator's are `dumpsys battery`, `settings get global low_power`
and `dumpsys thermalservice`.

| When | The emulator | The app |
|---|---|---|
| Start | level 100 of 100, status 2 (charging), low power 0, thermal 0 | `battery_state: passed level=1.00 charging=true low_power=false thermal=nominal`, and the same as event 1 of the stream |
| Unplugged, level 37 | status 3, level 37 | events 2 to 4, the last `level=0.37 charging=false low_power=false thermal=nominal` |
| Battery saver on | low power 1 | event 5: `low_power=true` |
| Thermal status 3 (severe) | thermal 3 | event 6: `thermal=serious` |
| "Read again" | the same | `battery_state: passed level=0.37 charging=false low_power=true thermal=serious` |

`keep_awake(true)` put `KEEP_SCREEN_ON` on the app's window, and `keep_awake(false)` took it off (`dumpsys window`). While
it watched, the app had one receiver for battery changes; after "Stop watching" it had none, and a change to 21 % reached
nobody.

## The two negatives

`gap`. The bridge says it at the start, and the app when it asks. `the native half of … has no …` is what Rust says from the
comparison; had the call crossed, Java would have said `the adapter has no battery_state`.

```
E/Scion      plugin `device-power`, method `battery_state`: unsupported (method_missing): the native half of `device-power` has no `battery_state`
I/PluginProbe battery_state: unsupported (method_missing): the native half of `device-power` has no `battery_state`
I/PluginProbe keep_awake: passed on=true
I/PluginProbe watch_power_state: passed event 1 level=1.00 charging=true low_power=false thermal=nominal
```

`absent` and `script`:

```
E/Scion      plugin `device-power`: blocked (adapter_missing): the native half of `device-power` is not in this build
I/PluginProbe linked: blocked (adapter_missing): the native half of `device-power` is not in this build
```

No line of any of the four is in the crash log.

## What the first body found

- **A stream that ends before it begins left its receiver behind.** A screen can open and close before the main thread
  comes to its call. The adapter then started its work for a call that was over, and `onStop` kept the way to stop it for
  nobody. The runner runs it at once now. Found by reading, planted in `plugin_jvm_tests.rs`, not provoked on the device.
- **A task of a keyed child waited for the next touch.** In the first session "Read again" was answered when the *next*
  button was pressed, and `keep_awake(false)` never. `cx.spawn` in a child that is built during a flush asked nobody for
  the flush that starts it. It does now, on every platform; planted in `runtime_completeness_tests.rs`.

## Where the adapter lives

In `scion-plugin`, as `src/adapters/DevicePowerPlugin.java.tmpl`, and the generator writes it into the crate as
`native/android/DevicePowerPlugin.java`. So the app that ran has what every app gets from `scion plugin add`, and not a
copy that somebody wrote beside a test. The probe is an app of its own because the contract probe mounts every widget at
sizes that a script checks, and is packaged by the script that compiles no adapters.

## Limits

- `thermal` has the words of `sdk::device::ThermalState`, read the same way. Below Android 10 it is `unknown`: written, not run.
- `keep_awake` belongs to the window of the activity that is up.
- An app of safe Rust has no call for the system's log. The probe runs `/system/bin/log`.

Logs, packages and the screen: `~/.scion/evidence/framework-09-2026-12/step5c/` (`session.txt`, `build.txt`;
`session-1-before-the-spawn-fix.txt` is the first session).
