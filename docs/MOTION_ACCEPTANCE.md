# Motion acceptance: 18 scenarios on a real screen

`examples/motion-acceptance` runs the same 18 scenarios on iOS, Android and Web. It starts by itself
after launch, prints one line of JSON per scenario, and passes a scenario only on what the native
views showed. Which runs have actually happened is recorded in `docs/MOTION_PARITY.md`; saved
reports are in `benchmarks/motion/`.

| | |
| --- | --- |
| Scenarios and assertions | `examples/motion-acceptance/src/scenarios.rs`, one copy for every platform |
| Readback and injection | `scion_core::motion_probe`, filled in by `scion-ios`, `scion-android` and the web shell |
| Switch | cargo feature `acceptance`, works in `--release`; nothing else turns it on |
| Collector | `benchmarks/motion/collect.py` |

## What a pass means

- **`view-readback`**: `UIView`/`CALayer`, `android.view.View` or computed-style values were read once
  per displayed frame and compared with what the scenario expects. The engine's own values must
  agree with them too. The engine-against-view check fails when it compared nothing. Scenario 3
  compares nothing, because a leaving row is no longer in the tree.
- **`injected-at-recognizer-boundary`**: the gesture samples were queued where the OS recognizer
  queues its own. This covers everything from the queue to the view. It says nothing about the
  recognizer: use the [manual checklist](#manual-touch-checklist) for that.
- **`preference-injected-at-setter`**: scenario 13 writes the reduced-motion preference where the OS
  listener writes it. The OS setting itself is on the manual checklist.
- Scenarios 10 and 14 also use engine and host commands: 10 stops a channel (`StopChannel`), 14 sets
  the window size (`Viewport`). Scenario 10 stops a channel in the engine. A gesture cancelled by the
  OS is only on the manual checklist.
- Scenarios also check that what they judge really happened: a drag moved the card, a remount replaced
  the tree.
- `not_run`: something outside the app did not happen, for example nobody sent it to the background.

The first line holds the clock and the method behind every number. A dash or `null` means the
platform does not provide it.

## iPhone

Two builds are worth measuring. `ios-deploy` is opt-level 2 with debug assertions on. `--release`
is the real AOT profile. Quote performance from `--release` only.

```sh
export UDID=<device udid>                 # scion device list
export SCION_IOS_P12=<cert.p12> SCION_IOS_P12_PASSWORD=<password> SCION_IOS_PROFILE=<app.mobileprovision>
export APP_ID=<bundle id the profile covers>

# Cold start, release. Drop --release for the ios-deploy profile.
scion deploy --ios --package motion-acceptance --features acceptance --release \
  --bundle-id "$APP_ID" --udid "$UDID" \
  --launch --logs --timeout 300 --stop-on '"event":"done"' \
  --env SCION_ACCEPTANCE_LAUNCH=cold 2>&1 | tee run-cold.log

python3 benchmarks/motion/collect.py run-cold.log --out benchmarks/motion/iphone-xr-release-cold.json
```

Keep the screen on and unlocked, and Low Power Mode off: it caps the display at 30 Hz.

**Cold and warm (scenario 1).** The app measures process start to first frame but cannot know what
iOS had cached, so the label comes from you. Cold: restart the phone, unlock it, wait a minute, run
the command. Warm: run the command again with `SCION_ACCEPTANCE_LAUNCH=warm` straight after. A deploy
reinstalls the app, so compare warm runs with each other rather than with an ordinary relaunch.

**Background and foreground (scenario 12).** It runs last. The app prints
`{"event":"awaiting_background","seconds":60}` and waits. From a second terminal:

```sh
xcrun devicectl device process launch --device "$UDID" com.apple.Preferences
sleep 5
xcrun devicectl device process launch --device "$UDID" "$APP_ID"   # no --terminate-existing
```

Or press Home and tap the icon again. If the second command starts a new process instead of
bringing the app back, the log holds a second `start` event: do it by hand. Without any transition
the scenario is `not_run`, which the collector accepts only with `--allow-not-run`.
Scenario 12 also fails if no throw was under way when the app left.

### In the Simulator

It checks behaviour, not performance. Build for `aarch64-apple-ios-sim`, put the binary into a copy of
`templates/ios-shell.app` with a matching `CFBundleExecutable` and bundle id, sign it with
`codesign -s - -f`, then install and launch it. When it prints `awaiting_background`, go to the home
screen for a few seconds and open the app again. The report is also written to
`tmp/scion-accept.log` in the app's container, because a console that detaches loses the rest:

```sh
cargo build -p motion-acceptance --bin motion-acceptance --features acceptance --release \
  --target aarch64-apple-ios-sim
xcrun simctl install booted MotionAcceptance.app
xcrun simctl launch booted com.scion.motion-acceptance
cp "$(xcrun simctl get_app_container booted com.scion.motion-acceptance data)/tmp/scion-accept.log" run.log
```

## Android

```sh
SCION_APK_RELEASE=1 SCION_APK_FEATURES=acceptance \
  scripts/package-android-apk.sh motion-acceptance motion_acceptance
adb install -r target/android/motion-acceptance.apk
adb logcat -c
adb shell am start -W -n com.scion.motion_acceptance/dev.scion.runner.ScionActivity
# When it prints awaiting_background:
adb shell input keyevent KEYCODE_HOME; sleep 5
adb shell am start -n com.scion.motion_acceptance/dev.scion.runner.ScionActivity
adb logcat -d -v raw -s ScionAccept | python3 benchmarks/motion/collect.py - --out benchmarks/motion/android.json
```

Turn battery saver off and leave the animator duration scale at 1. Logcat cuts long entries, so the
app splits them and the collector joins them.

### Dropped frames on the emulator

Scenarios 17 and 18 drop about 200 and 400 frames there. A system trace of scenario 17 (API 36, arm64
emulator with software rendering, 8 GB M1 host) puts the time outside Scion:

| Part of a frame | Median | 95th percentile |
|---|---:|---:|
| Scion's frame callback: Rust motion, JNI, view updates | 0.13 ms | 1.59 ms |
| Android measure and layout | 0.02 ms | 0.44 ms |
| Recording the drawing | 0.01 ms | 0.02 ms |
| Waiting for the render thread | 21.9 ms | 42.5 ms |
| Render thread: issuing the drawing | 14.8 ms | 29.2 ms |
| Render thread: swapping buffers | 21.0 ms | 37.6 ms |

The parts overlap, so they do not add up. The app did not collect garbage during the trace. Scrolling
Android's own Settings on the same emulator is slower still: 119.5 ms for a median frame against
85.3 ms. These numbers are for finding causes on an emulator. They say nothing about a phone.

## Web

```sh
scion web build motion-acceptance dist-acceptance --release --dev-bridge --features acceptance
python3 -m http.server 8123 --bind 127.0.0.1 --directory dist-acceptance
```

Open `http://127.0.0.1:8123/` in a visible window. The lines go to the console,
`window.scionAcceptance` and `<pre id="scion-acceptance">`. Save any of them to a file and give that to
the collector. The probe is in the dev bridge, so it needs `--dev-bridge` as well as the feature.

For scenario 12, switch to another tab for a few seconds when the page asks: that is reported as
`"transition":"os"`. A browser driven by automation often keeps every page visible and pins
`document.hidden`; there, load the page in a same-origin iframe, whose document is not pinned, redefine
`hidden` on that document and dispatch `visibilitychange` in it. That is reported as
`"transition":"synthetic"`: it proves the lifecycle handling but not that the browser stops the frames.

## Real input: the second layer

The scenarios above drive the app from inside, so they cannot see a touch that never reaches it. Three
defects passed all 18: a page that would not scroll under a finger, text that ignored a new system text
size, and sizes that were wrong after a display size change. `examples/native-input` is a plain app with
no script in it. `benchmarks/native-input/drive.py` touches it and changes the system's settings from
outside, and judges what its native views report: scroll offsets, frames, visibility and text sizes, read
back from the OS views twice a second.

```sh
# Android. JDK 17+, ANDROID_HOME and the NDK linker as for any Scion APK.
SCION_APK_RELEASE=1 SCION_APK_FEATURES=acceptance scripts/package-android-apk.sh native-input native_input
python3 benchmarks/native-input/drive.py --out android.json android \
  --serial emulator-5554 --apk target/android/native-input.apk

# iOS Simulator. The command in quotes is what touches it.
benchmarks/native-input/ios-app.sh
python3 benchmarks/native-input/drive.py --out ios.json ios --udid "$UDID" \
  --app target/ios-sim/NativeInput.app --agent-device "agent-device --platform ios --udid $UDID"

# Web, in headless Chrome.
scion web build native-input dist-native-input --release --dev-bridge --features acceptance
python3 benchmarks/native-input/drive.py --out web.json web --dist dist-native-input
```

`--only <words>`, before the platform, runs the scenarios whose name contains them. The exit code is 0
when nothing failed and at least one scenario passed with native input. The driver changes the text
size, display size, window size, dark mode and rotation of the device, and puts each back when it ends,
also after an error. Do not touch the device while it runs.

What to expect of a correct build. All three columns are from runs of 2026-12-25 against the current native
code: an API 36 emulator gave 21 pass, 0 fail and 1 not_run (the fold); an iOS 26.3 Simulator 19 pass, 0 fail
and 3 not_run (display size, window size, fold); headless Chrome 159 14 pass, 0 fail and 7 not_run with
native input, plus the synthetic one. The first runs found three defects the scripted scenarios could not
see: iOS kept the old appearance when dark mode changed while a flush was running (knowledge entry 0028),
Android aborted when a scroll from code reached a scroll handler inside the flush (0029), and iOS did not
tell the handler about a scroll from code at all (0030).

| Scenario | A pass means | Android | iOS | Web |
| --- | --- | --- | --- | --- |
| a long page scrolls | the native offset follows a drag up and down | pass | pass | pass |
| what scrolls out of a page is not drawn over what is above it | the pixels above the page stay the same | pass | pass | pass |
| a drag that starts on a button, a card, a text input (3) | the page scrolls, no tap is counted | pass | pass | pass |
| a tap fires, before and after a drag | one tap each, and none for the drag | pass | pass | pass |
| a scroll from code reaches the scroll handler | `scroll_to` moves the page, and the handler is told from inside that flush | pass | pass | not_run |
| a page scrolls around a host-first native view | a drag beside the view scrolls the page | pass | pass | not_run |
| a host-first native view keeps the drags that start on it | the view scrolls, the page does not | pass | pass | not_run |
| a vertical scroller inside the page scrolls first | the inner one moves, the page does not | pass | pass | pass |
| a horizontal scroller takes horizontal drags … | sideways moves it, up moves the page | pass | pass | pass |
| every text fits the box layout gave it | the height the OS needs is the height reserved | pass | pass | pass |
| a hidden text is not visible until it is shown | what the OS shows, not what the model says | pass | pass | pass |
| the layout has the shape its width asks for | width class, columns, halves, a 72 point box | pass | pass | pass |
| text follows the system text size, up to the largest | every text grows and still fits | pass | pass | not_run |
| sizes stay right when the display size changes | the same points in the new pixels | pass | not_run | not_run |
| the layout follows the window from narrow to wide | as above, at each window size | pass | not_run | pass |
| the layout follows a fold | as above; needs `--fold-states` | not_run | not_run | not_run |
| the layout follows a rotation | as above, wider than high | pass | pass | not_run |
| dark mode comes and goes without a trace | the app is told, and text still fits | pass | pass | pass |
| many changes in a row leave nothing behind | nine mixed changes, three times over | pass | pass | pass |
| the app is where it was after a visit to the home screen | taps and offset survive | pass | pass | pass, `synthetic` |

After each change of a setting the driver puts it back, and then the app must report exactly what it did
at first and the screenshot must equal the first one within three seconds, pixel for pixel. Only the rows of the status bar are
left out (the top safe area), because its clock moves on.

How to read a report:

- Every result says whether its input was `native` or `synthetic`. Native is `adb shell input`, a touch
  by `agent-device`, or a trusted DevTools input event. The summary counts the two apart. On the web a
  script says that the page is hidden, so that scenario is synthetic: it proves nothing about the browser.
- `not_run` comes with the reason, and is never a pass.
- A drag is judged by ratio, not by pixel: 0.7 to 1.3 of the finger's way, and 0.6 to 2.0 on iOS, where a
  page glides on after the finger lifts. The system also keeps the first few points of a drag to itself.
- An emulator, a simulator and headless Chrome have no finger. For the feel, use the checklist below.

### Seeing it catch the old defects

`with-fault.sh` puts an old defect back into the sources, runs a build, and restores the sources. Then run
the driver as above.

```sh
SCION_APK_RELEASE=1 SCION_APK_FEATURES=acceptance benchmarks/native-input/with-fault.sh density \
  scripts/package-android-apk.sh native-input native_input
benchmarks/native-input/with-fault.sh touch benchmarks/native-input/ios-app.sh
```

| Fault | Android must fail | iOS must fail |
| --- | --- | --- |
| `touch` | a host-first native view keeps the drags that start on it | a drag from a button; a drag from a text input; a page scrolls around a host-first native view |
| `font-scale` | text follows the system text size | text follows the system text size |
| `density` | sizes stay right when the display size changes | (Android only) |
| `nested` | a vertical scroller inside the page scrolls first | (Android only) |
| `stale-viewport` (a trait change during a flush is dropped) | — | dark mode comes and goes without a trace |
| `scroll-callback` (a scroll from code tells no handler) | — | a scroll from code reaches the scroll handler |
| `nested-borrow` (the host state is borrowed again inside a flush) | a scroll from code reaches the scroll handler: the app dies | the same |
| `dropped-event` (an event left during a flush is lost) | a scroll from code reaches the scroll handler | the same |
| `jni-export` (the lifecycle entry point gated out of the library) | the build itself: `package-android-apk.sh` refuses the library, and `scion ship` reports SCION024 | — |

Build again without the fault afterwards: the artifact on disk still has it. `python3 -m unittest discover
-s benchmarks/native-input` runs the same scenarios against a simulated app, with and without these
defects, and checks that the patches still apply. A change to the patched code can make a patch stale; put
the defect back by hand and save `git diff` over it.

## Manual touch checklist

Do this on the device after the `done` line, in the same launch. It covers what injection cannot.

1. Drag **drag x** slowly. It stays under the finger, resists past the edge, and does not jump when
   the drag starts.
2. Let go short of halfway, then past halfway. It lands on the nearest detent both times.
3. Flick it. It leaves at the finger's speed, with no pause or step at release.
4. Catch it in mid-flight. It stops under the finger, without a jump, and follows again.
5. Drag **drag x and y** diagonally. Both axes follow.
6. Start a drag on a card and move vertically. Note whether the page scrolls or the card moves; it
   must be one of them, not both.
7. Scroll the page slowly, then fling it. The header follows the scroll position the whole way,
   including overscroll at the top.
8. Rest a finger on a card, then add a second one. Nothing jumps.
9. Start a drag and pull down Control Centre or take a call. The card settles; it is not stuck.
10. Turn on Reduce Motion in Settings and come back without restarting. A flick now lands at once.
    Turn it off again: motion returns.
11. Rotate the device or resize the window during an animation. Nothing is left in the wrong place.

In the gallery, with real touches:

12. Scroll Feed and Lab with a finger that starts on text, on a card and on a button. The page
    scrolls each time, and a tap still works.
13. In Lab, Native, drag the lower spinner. The page stays put. Drag the upper one: it scrolls.
14. Change the text size in Settings and come back without restarting, then change it back. Text and
    layout change together, and the page ends as it began.
15. Android: do the same with Display size. Avatars stay round and no letter is missing.

## Production builds contain none of this

The probe, the injection and the report exist only behind the feature, in every platform crate. To
check a build, look for its names; a build with the feature is the control that proves the search
works:

```sh
strings -a <binary or .wasm> | grep -cE 'SCION-ACCEPT|ScionAccept|ScionMotionProbe|scion_probe_'
```

The iOS rule SCION016 is unchanged and applies to `--release` builds with the feature as well.
