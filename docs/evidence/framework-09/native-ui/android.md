# Native Android UI and the runner

A3, 2026-12-29. Written without a build, then **built, tested and run on the emulator the same night** (§8). Rows that rest on older
evidence say so. Outcomes are passed, failed, unsupported, not executed, blocked and inconclusive. "Emulator" is API 36 on
`scion_accept_api36`; no Android phone is attached, so every row for a phone is *blocked*.

`[AOSP]` is the platform's source for API 36.1, read on this Mac. `[P2]` is the
[contract probe](../../framework-08/android-runtime/README.md). Java files are in `templates/android-runner/src/dev/scion/runner/`.

## Decisions

| Question | Decision |
|---|---|
| Who frames a switch | Taffy alone. The finger's room is a matter of touches (§2) |
| `LazyList` on Android | Not claimed, and not built (§3) |
| Where backup rules live | In the manifest Scion generates for an app. **Not in the library's** (§4) |
| Sheets, tab bars, toolbars, segmented controls | Scion draws them. `android.jar` has none that fits (§6) |

## 1. Background tasks

| Part | Where |
|---|---|
| `ScionJobService` | runs a task on a thread of its own, answers `jobFinished`, and `onStopJob` is `Expiry::expire` |
| Its Rust half | `crates/scion-android/src/background.rs`, behind the `background` feature |
| The launch hook | `android_entry!(build_app, launch = on_launch)`. It runs in `JNI_OnLoad` on Android, and in `scion_app_main` on iOS, where an app hosted by Xcode registered nothing before |

The manifest entry comes with the `background-tasks` module (`scion::sdk::background_tasks`, feature `sdk-background-tasks`):

```xml
<service android:name="dev.scion.runner.ScionJobService" android:permission="android.permission.BIND_JOB_SERVICE" android:exported="false" />
```

Without the entry, `request` answers `Refused` and names the module. On iOS the module adds `UIBackgroundModes`, and the app lists its
identifiers under `[sdk.usage]`. The platform index calls a host wired when it installs a scheduler, and not because the module exists.

- **Two job numbers for each task.** The documentation of `background` asks for the next run at the start of the handler. To schedule the number
  of a running job stops that job [AOSP, `JobScheduler.schedule`], so the documented example would have ended itself.
- **A process without an activity** gets what a handler is promised: the storage directory, `SecureStorage`, the network, and from `sdk::*` the
  modules `filesystem`, `sqlite`, `secure_store` and `background_tasks`, with the directories and files of the app. The other `sdk::*` modules need
  an activity. Most of their calls fail there and say so, a notification among them. **Some do not fail and answer something else**: §9 names them.
- **A restart of the phone forgets a request.** To keep it needs `RECEIVE_BOOT_COMPLETED`. An app asks again when it is opened.
- **A failed task is not repeated**, as on iOS.
- `TaskKind::Processing` waits until the phone is idle. Its time is Android's 10 minutes.

## 2. The switch: the host no longer changes frames

P2 asked for 143×88 px and got 143×132. `setFrame` grew every switch, and every container of a native picker, to 48 dp. The brief offered two
ways out: stop, or declare it in the contract row. **It stops**, and the 48 dp are not a layout rule either:

| Evidence | It says |
|---|---|
| The guardrail | taffy computes frames, and hosts set them |
| iOS, `mounter/control.rs:88` | `pointInside:` takes touches within 44 pt. The frame stays |
| Web, `shell.rs:142` | `::after { inset: -6px 0 }`. The box stays |
| [component-contracts.md](../../framework-08/contracts/component-contracts.md) | "A control smaller than that **grows its touch area**" |
| The contract row | One size serves Android and the web. 48 dp there would draw the web's switch as a 48 px pill, and move every row that has one |

Android was the only host that did it with the frame. The platform has a class for the other way, `TouchDelegate`, and `ScionTouchRoom` is one for
all the small controls of a container:

- A neighbour that takes a touch keeps it. Before, the grown switch covered it.
- TalkBack is told of the room from Android 10 on.
- **The room ends at the container's edge.** In a row that is 32 dp high there is none. That was so before, and it is so on iOS. `scion verify`
  exempts switches from its size check because "its host takes touches above and below it", which is not true in such a row.
- The frame that TalkBack outlines is 32 dp high now, and was 48.

## 3. `LazyList`

**The contract does not claim otherwise**, so nothing had to be withdrawn: the row says `works_on: Hosts::NONE`, and P2 confirmed it on a
runtime. `cx.lazy_list` is deprecated, and SCION011 refuses it.

I did not build rows. No host calls `build_lazy_item`, `virtual_list` already reuses cells in Rust on every host, and a second mechanism on one
platform would be one more thing to keep equal. The kind itself stays, because its position is a number on every wire. What changed: the runner's
unused pool of row views is deleted, and an empty list says in logcat why it is empty.

## 4. Backup

`SecureStorage` encrypts with a key that stays on the phone. Its file was backed up, so on a new phone every value fails to decrypt (A13, C1).

- `res/xml/scion_backup.xml` (Android 11 and older) and `scion_extraction.xml` (12 and later, for the cloud **and** for a transfer) leave out
  `scion_secure` and `scion_permissions`. Everything else is backed up as before.
- `scion ship`, `scion dev`, the Gradle project and `package-android-apk.sh` all put them in.
- **The brief asked for them in `library-manifest.xml`, and they are not there.** They are attributes of `<application>`. The merger would give
  them to a host app that has none, and fail the build of one that has its own. The `.aar` also has no resources for them to name. A15's test
  forbids any attribute there for the same reason. The comment in that file tells a host what to add.

**For A9: a file in `getNoBackupFilesDir()` needs no rule.** The platform leaves that directory out of every backup, for a host app too
[AOSP, `BackupAgent.getExtraExcludeDirsIfAny`]. `SharedPreferences` cannot live there, so it changes the format.

`CAMERA` and `RECORD_AUDIO` are gone from the reference app's manifest. P2 found them in apps that use neither.

## 5. Calls that failed without a word

| Call | Before | Now |
|---|---|---|
| `haptics::impact` and the others | the exception was dropped | one line in logcat with the reason. `haptics::check()` tells an app beforehand |
| `network::status()` without the permission | `is_connected: false` | `NetworkStatus::UNREPORTED`, a connected link, as without a backend; and a line in logcat. `network::try_status()` gives the reason |
| `network::status()` with it | four calls, each reading the network again | one, so that its parts belong together |
| `is_constrained` | read whether the network was *congested* | Data Saver, which is what its documentation says |
| `push::schedule_local`, not allowed | `Ok(())` and nothing posted [P2-finish] | `PermissionDenied` |
| A document or photo pick that failed | `Ok(vec![])`, which is a cancel | `Err`, with the state in its text (§9) |
| 28 calls whose signature returns nothing | the exception was dropped | one line in logcat with the reason. §9 lists them |

"Offline" was the worse wrong answer: an app that believes it does not even try.

## 6. Native UI, piece by piece

| Piece | Class | Evidence and gap |
|---|---|---|
| The 17 `WidgetKind`s mount the class their row names | verified | emulator [P2]: 29 of 29 nodes |
| Frames equal taffy's | verified | emulator: every row with a size of its own is exact, the switch too (§8) |
| Slider, switch | partial | Real `SeekBar` and `Switch`, with Scion's drawing of thumb and track. Not Material 3 Expressive |
| Alert, action sheet, menu, context menu | verified, apart from the context menu | `AlertDialog`, `PopupMenu`. Emulator ([A1's matrix](../audit/capability-matrix.md)); the context menu in host tests only |
| Select, date, time, calendar | verified, apart from the date picker | `Spinner`, `DatePickerDialog`, `TimePickerDialog`, `CalendarView`. As above |
| Sheet | delegated | `android.jar` has no sheet that can be dragged. Scion draws it; `PresentSheet` is logged |
| Tab bar, navigation bar, toolbar | delegated | Drawn by `scion_ui`. `Toolbar` was rejected: it places its own children |
| Search | delegated | `EditText` with the keyboard's Search key. `SearchView` was rejected: it hides its field |
| Segmented control, stepper | delegated | The platform has no such control |
| Pull to refresh | unsupported | Needs androidx, so it is for a plugin |
| **Forms: keyboard type, autofill, capitalisation, correction** | **missing on Android** | iOS and the web read it from the text traits since `9d55f85`; the Android host does not, and the contract row says so. Before that there was no API: An e-mail field gets the letter keyboard, and the documentation of `otp_pin_input` promises a numeric one. See below |
| Password shown with the eye | partial: unit test only, no field was watched on a device | It became plain text, so the keyboard could suggest and learn it. It stays a password now, and says so to autofill |
| Predictive back | partial | Progress and cancelling, from Android 14. It always moves the same way, whichever edge the gesture began at |
| Back in an embedded `ScionFragment` | delegated | The host app asks `ScionHost.canHandleBack` and `backPressed` |
| Edge to edge | verified on API 36 | emulator [P2]: insets to the pixel. No cutout mode is set, so in landscape on Android 9 to 14 its side should stay black (by reading; *blocked*, there is one emulator) |
| Keyboard inset | verified | emulator: `kb=331.6` dp is the 912 px the window announced (§8) |
| Keyboard followed frame by frame | missing | `WindowInsetsAnimation` is not used |
| Material You colours | missing | `system_accent1_*` from Android 12. The theme takes a fixed seed. It needs a call in the theme's crate, which is A6's |
| 16 KB pages | passed | Read from the probe's existing `.so` and `.apk`: every `LOAD` segment is aligned to 0x4000, and `zipalign -c -P 16` succeeds. Never run on a 16 KB system: *not executed* |

**What a field is for.** Proposed here, and built for iOS and the web in `9d55f85`, whose names count. What Android has to do with each:

| `input=` | Android `inputType` | Autofill hint | iOS |
|---|---|---|---|
| `email` | `TYPE_TEXT_VARIATION_EMAIL_ADDRESS` | `emailAddress` | `.emailAddress` |
| `phone` | `TYPE_CLASS_PHONE` | `phone` | `.phonePad` |
| `number`, `decimal` | `TYPE_CLASS_NUMBER`, with `FLAG_DECIMAL` | none | `.numberPad`, `.decimalPad` |
| `url` | `TYPE_TEXT_VARIATION_URI` | none | `.URL` |
| `code` | `TYPE_CLASS_NUMBER` | `smsOTPCode` | `.oneTimeCode` |
| `new-password` | password | `newPassword` | `.newPassword` |

## 7. Found in other people's files, not changed

| For | What |
|---|---|
| A2 | `scion-ios/src/sdk/network.rs` answers "offline" until the monitor's first report. `UNREPORTED` is there for that |
| A17 | The exemption of switches in `verify.rs` (§2) |
| A15 | `otp_pin_input`'s documentation (§6) |

## 8. Outcomes

The emulator is `scion_accept_api36`; logs are in `~/.scion/evidence/framework-09-2026-12/step6-a3/`. The app is `android-contract-probe`,
packaged twice: with nothing declared, and by `scion dev` from its `scion.toml`.

| What | Tier | Outcome |
|---|---|---|
| Rust and Java compile; the runner rebuilt and pinned (`classes.dex` 278,216 to 283,832 bytes) | compile | passed |
| `runner_jvm_tests.rs`: a task runs, ends once and asks for its next run; a finger beside a switch | desktop JVM | passed |
| `runner_contract_tests.rs`: frames, network bits, refusals, natives, the shown password | unit test | passed |
| `the_secure_store_is_left_out_of_every_backup` | unit test | passed |
| The 20 frames that do not depend on text are taffy's to the pixel or the one it rounds to; `probe.switch` is 143×88 at its own place | emulator | passed |
| A tap 3 px above and one 16 px below turns it; 26 px below and 11 px beside do not; the slider above it keeps its touches | emulator | passed |
| A task with the process killed: started by `cmd jobscheduler run`, it had storage, `SecureStorage` and the network, asked for its next run, and `jobFinished` was called | emulator | passed |
| `SecureStorage` from a thread that Rust started. It failed (`class not found`), so it failed in every background `Effect`; the class is looked up once now, when the backend is installed | emulator | failed, then passed |
| A task whose time was ended by `cmd jobscheduler timeout` is told so | emulator | passed |
| `bmgr` backup and a new install: files and other preferences return, `scion_secure` does not, and `Vault::recall` answers `LeftBehind` | emulator | passed |
| The same without the rules: no error, and `LeftBehind`. That the secure file did come back there was not seen, because that package cannot be debugged | emulator | passed |
| The same with the local transport set to a device transfer | emulator | inconclusive: the same result, but nothing showed that the platform took the transfer's rules |
| Haptics, network, notifications and a task request, undeclared: each says why. Declared and allowed: each works | emulator | passed |
| `kb=` with the keyboard open: 331.6 dp, and the window announced 912 px | emulator | passed |
| Motion acceptance on this runner | emulator | passed, 18 of 18, and nothing in the crash log |
| A task the system starts by itself, in its own time; a phone that restarts; `TaskKind::Processing` | emulator | not executed |
| What TalkBack says of the switch's room | emulator | not executed |
| Start-up time | emulator | not executed |
| Background tasks on iOS | device | blocked: the Simulator runs none |
| Anything on a phone | device | blocked |

**Two traps for the next run.** `agent-device` selects an input method of its own that shows nothing, so `kb=` reads 0 until LatinIME is
selected again. And while it holds the accessibility connection, `uiautomator dump` is killed: take the tree from `dumpsys activity top`.

**Found on the way: an app of a workspace was packaged without its `[sdk]` modules.** `scion dev` and `scion ship --package` read the list in
the `scion.toml` at the root of the workspace alone, while SCION021 accepts the app's own. The probe passed the check and its package asked for
no permission at all. Both files count now.

**The gate's Android lint does not compile the `background` feature**, nor any `sdk-*`. With them on it found a function that has to be `unsafe`.

## 9. After the review of C3: a task's directories, and failures told as a cancel

Findings F4 and F6 of [the acceptance review](../acceptance/c3-acceptance.md), 2026-12-30. Both are confirmed by reading and by host tests that
failed first. **Nothing in this section has run on the emulator or on a phone**: the procedure for the emulator is at its end.

### The directories

A process that the job service started had no provider for `sdk::filesystem`, so `app_support_dir()` was `files` there and `no_backup` in the app.
`sdk::sqlite::open` created a second, empty database and answered `Ok`. Now `nativeInit` and `nativeRun` both hand their `Context` to
`crates/scion-android/src/sdk/dirs.rs`, and that one function asks it for each directory:

| Directory | `Context` method | It was, in the app | It was, in a task |
|---|---|---|---|
| `documents_dir` | `getFilesDir` | the same | `files/Documents` |
| `cache_dir` | `getCacheDir` | the same | `files/Caches` |
| `temp_dir` | `getCacheDir` | the same | `/data/local/tmp`, Rust's own default |
| `app_support_dir`, and every `sdk::sqlite` database | `getNoBackupFilesDir` | the same | `files` |

- **No stored data moves.** The app's paths are what they were. `storage::kv`, `storage::open_db` and the file of `SecureStorage` were in one place in
  both processes and are untouched (`stored_data_stays_where_it_is`, by reading the two sources).
- **What tasks wrote to the wrong place stays there**: `files/<name>.db`, `files/Documents` and `files/Caches` of an app that shipped with C3 or
  before. Nothing merges it, because nothing can say which rows win.
- **A directory that cannot be told** is a path under which nothing exists or can be made, `/dev/null/no directory: <why>`. `sdk::filesystem` and
  `sdk::sqlite` fail on it with the reason. Before, the answer was the temporary directory, or an empty path. The launch function of `android_entry!`
  runs before there is a `Context`, so it gets that answer. A handler runs later and does not.
- **An app with `sdk-sqlite` and without `sdk-filesystem` keeps its databases in `files`**, in the app and in a task alike: `scion-android` compiles no
  provider for it (iOS does, `scion-ios/Cargo.toml:30`). That is where its data is, so it was left. Two things follow. Its databases are backed up. And
  **turning on the `filesystem` module later makes the app open new, empty databases** in `no_backup`. To end that, somebody has to decide on a move.

### What else answers differently in a task

By reading, for a process that has had no activity. Not changed: each of these asks `ScionHost`, which exists only with an activity, or has nothing to
act on without one.

| Module | In such a process |
|---|---|
| `permissions` | `status` and `request` say `NotDetermined`, also for what is granted |
| `push` | `permission_status` and `request_permission` say `NotDetermined`; `cancel_local`, `cancel_all` and `set_badge` do nothing |
| `location` | `permission_status` says `NotDetermined`; `request_permission` does nothing; `watch_position` gives a subscription that never reports |
| `clipboard` | `get_string` is `None`, `set_string` and `clear` do nothing. A debug build keeps a text of its own instead, which no other app sees |
| `device` | `info` describes a made-up device (`brand: "unknown"`, `model: "host"`, `en-US`, `UTC`); `battery` and `thermal_state` say unknown |
| `network` | `status` is `UNREPORTED`; `on_change` reports that once and never again. `try_status` fails and says why |
| `biometrics` | `availability` says there is none |
| `browser` | `open` fails. A debug build answers `Ok` and opens nothing |
| `haptics`, `system_ui`, and the controls of `audio`, `video` and `camera` | do nothing; `get_brightness` is -1, `is_recording` false, positions and durations 0. `haptics::check` fails and says why |

The rest fails: `push::schedule_local`, `location::current_position`, `biometrics::authenticate`, `share`, both pickers, taking a photo or a video,
`media_library`, playing and recording sound, `video::load`, and every plugin (*blocked*).

### Failures

A pick is a cancel only when the picker says `RESULT_CANCELED`. Everything else that brings nothing is an error, and the text begins with its state
where that is known:

| What happened | `Err` |
|---|---|
| No activity, or a destroyed one | `Unavailable("blocked: there is no activity")` |
| Java threw before the picker was shown: no app has one, for example | `Failed("not executed: <exception>")`, which is the plugin bridge's rule |
| The activity was made anew before the answer came, or the answer cannot be read | `Failed("inconclusive: ...")` |
| Something was chosen and none of it could be read | `Failed(<why, for each>)` |

**When some of several items cannot be read, the others arrive as `Ok`** and each missing one is a line in logcat. The callback has a place for items
or for an error, not for both. The smallest change that could carry it is a list of failures beside the items, which changes `PhotosPickCallback` and
`PickCallback`; both are frozen.

These calls return nothing, or a value without a place for a failure. A call into Java that failed was dropped, and is one line in logcat now:

| Module | Calls | What a report would take |
|---|---|---|
| `clipboard` | `set_string`, `clear` | a `Result` |
| `push` | `cancel_local`, `cancel_all`, `set_badge`; making the notification channel at start | a `Result`; the channel could be part of `schedule_local`'s |
| `permissions`, `push` | `request`, `request_permission` | a status for "could not ask": today it is the one that `status` gives |
| `system_ui` | `set_status_bar`, `set_orientation`, `set_keep_awake`, `set_brightness` | a `Result` |
| `network` | `on_change`, and the end of it | a `Result<Subscription, _>`. `try_status` tells beforehand |
| `location` | `request_permission`, `watch_position`, and the end of it | a `Result`, and an error for the callback of `watch_position` |
| `audio` | `pause`, `resume`, `stop`, `set_volume` | a `Result` |
| `camera` | `toggle_torch`, `switch_camera`, `set_zoom` | a `Result` |
| `video` | `play`, `pause`, `seek`, `set_muted` | a `Result` |

`haptics` had its line already, except when there was no answer at all. It has one for that too.

**iOS**, by reading, and compiled only. `photos.rs` had the same defect: when no chosen item could be copied, the answer was an empty `Ok`. It is `Failed`
now. `filesystem.rs` answered the temporary directory when iOS named none, and fails now. The document picker has neither. Left as they are: when some of
several photos cannot be copied, the others arrive and nothing names the missing ones; a second pick
on iOS replaces the first, whose callback never runs; a document that cannot be copied to the cache comes with the path of the system's inbox and no word
about it; and an iOS process started for a `BGTask` has no provider for the directories or the Keychain before a scene connects
(`app.rs`, `boot_state`), which fails there and does not write elsewhere.

### To run on the emulator

*Not executed.* The method is that of `step6-a3/final/session-3.txt`. The app is `android-contract-probe`, which now opens a database called
`probe-shelf`: each start of the app adds an `app` row and each run of the task `probe.refresh` a `task` row, and both keep in `files/scion-kv.json`
what they counted and which directories they were told. The number of that task's job is 1555789114, or 1555789115 when it asked for its next run itself.

```sh
# 0. AD is the agent-device command that device_open returned, W the tree under test. No other build may run.
. ~/.scion-gate/aenv.sh; cd "$W"; A=$ANDROID_HOME/platform-tools/adb; P=com.scion.android_contract_probe
OUT=~/.scion/evidence/framework-09-2026-12/c4-android; mkdir -p "$OUT"
kv() { $A shell run-as $P cat files/scion-kv.json | python3 -c 'import json,sys
for k, v in sorted(json.load(sys.stdin).items()): print(k, "=", v)'; }

# 1. Build and install. With the emulator up, the command installs the app and starts it.
$A uninstall $P
~/.scion-gate/gate c4-probe cargo run -q -p scion-cli --bin scion -- dev --once --platform android --package android-contract-probe
APK=$(sed -n 's/.*apk: //p' ~/.scion-gate/logs/c4-probe.log | tail -1); cp "$APK" "$OUT/probe.apk"
unzip -p "$OUT/probe.apk" classes.dex | shasum -a 256; grep android_dex scion.lock     # the same digest, or stop
$A logcat -b crash -c; $AD open $P --relaunch; sleep 3
kv | tee "$OUT/1-app.txt"

# 2. Ask for the task, and kill the process.
$AD press 'text="task"'; sleep 2; $AD home; sleep 2; $A shell am kill $P; sleep 1
echo "process: [$($A shell pidof $P)]" | tee "$OUT/2-killed.txt"

# 3. The system runs the task in a new process that has no activity.
$A shell cmd jobscheduler run -f $P 1555789114; sleep 10
echo "process: [$($A shell pidof $P)]" | tee "$OUT/3-task.txt"; kv | tee -a "$OUT/3-task.txt"

# 4. Kill that process too, and open the app.
$A shell am kill $P; sleep 1; echo "process: [$($A shell pidof $P)]" | tee "$OUT/4-app.txt"
$AD open $P; sleep 3; kv | tee -a "$OUT/4-app.txt"
$A shell run-as $P find . -name 'probe-shelf*' | tee "$OUT/4-files.txt"
$A logcat -d -b crash | grep -c $P

# 5. A cancel. The button opens the document picker and the photo picker, one over the other.
$AD press 'text="pick"'; sleep 3; $AD back; sleep 2; $AD back; sleep 2; kv | grep pick | tee "$OUT/5-cancel.txt"

# 6. A failure: no app has a document picker. Go back from the photo picker if one opened.
D=$($A shell cmd package resolve-activity --brief -a android.intent.action.OPEN_DOCUMENT -c android.intent.category.OPENABLE -t '*/*' | tail -1 | cut -d/ -f1)
echo "$D"; $A shell pm disable-user --user 0 $D
$AD open $P --relaunch; sleep 3; $AD press 'text="pick"'; sleep 3; $AD back; sleep 2; kv | grep pick | tee "$OUT/6-no-picker.txt"
$A shell pm enable $D
```

| Step | *Passed* is | *Failed* is |
|---|---|---|
| 1 | `probe.app.rows = app=<n> task=0`, and in `probe.app.places` `documents` ends in `/files`, `cache` and `temp` in `/cache`, `support` in `/no_backup` | `ERR`, or another directory |
| 2 | `process: []` | A number. Then steps 3 and 4 prove nothing: *inconclusive* |
| 3 | A process number, `probe.task.runs = 1`, **`probe.task.rows = app=<n> task=1` with the `n` of step 1**, and `probe.task.places` equal to `probe.app.places` | `app=0 task=1`: another database, which is F4. `ERR`, or places that differ |
| 4 | `process: []`, then **`probe.app.rows = app=<more than n> task=1`**. `probe-shelf.db`, with or without `-wal` and `-shm`, under `./no_backup` alone. 0 lines in the crash log | `task=0`, or a `probe-shelf` under `./files` |
| 5 | `probe.pick.documents = Ok([])` and `probe.pick.photos = Ok([])` | `Err` |
| 6 | `probe.pick.documents = Err(Failed("not executed: ...ActivityNotFoundException...` | `Ok([])`, which is F6. If `pm` refuses to disable the package, or nothing is written, it is *inconclusive* |

If step 3 has no `probe.task.*` at all, look at `logcat -s Scion`: the task did not run, and the step is *not executed*.
