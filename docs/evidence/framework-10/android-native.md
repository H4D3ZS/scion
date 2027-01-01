# Android's own controls

1 January 2027, from `95a265fe`. Outcomes are passed, failed, unsupported, not executed, blocked and inconclusive. §1 to §3 are the audit,
made before anything was changed. Its tier is **code read**: the runner's Java, `crates/scion-android`, `crates/scion-ui`, and the class list and
resources of the SDK platforms 36, 36.1 and 37.0. Nothing in it ran on a device.

## 1. Control by control

"Mounted" means a class of the platform. "Drawn" means a tree of Scion's views.

| Control | iOS | Android, before | What the platform has (API 24, no androidx) | Proposal |
|---|---|---|---|---|
| Alert | `UIAlertController` | mounted, `AlertDialog`. A third choice is left out, with a line in logcat | the same | none |
| Action sheet | `UIAlertController` | mounted, `AlertDialog.setItems` | the same | none |
| Menu, context menu | `UIButton.menu`, `UIContextMenuInteraction` | mounted, `PopupMenu` | the same | none |
| Select | `UIButton.menu` | mounted, `Spinner` | the same | reading direction (§2, 5) |
| Date, time, calendar | `UIDatePicker` | mounted, `DatePickerDialog`, `TimePickerDialog`, `CalendarView` | the same | reading direction (§2, 5) |
| Switch, slider | `UISwitch`, `UISlider` | mounted, `Switch` and `SeekBar`; thumb and track are Scion's drawables | the same | none |
| Spinner | `UIActivityIndicatorView` | mounted, `ProgressBar` | the same | none |
| Progress bar | `UIProgressView`, as high as asked | mounted, `ProgressBar`, but always 4 dp high | layers whose height can be set, API 23 | **build** (§2, 4) |
| Search field | `UISearchTextField` | drawn around a real `EditText` | `android.widget.SearchView`, API 11 | **build** |
| Text field: keyboard, autofill, capitals, correction | honoured | **ignored**, and the component's row says so | `InputType`, and autofill hints from API 26 | **build** |
| Sheet | `UISheetPresentationController` | drawn; `PresentSheet` is logged | **nothing**: no public class in any of the three platforms. `BottomSheetDialog` is in Material Components | stays drawn. Back has to close it (§2, 2) |
| Segmented control | `UISegmentedControl` | drawn | nothing. A `RadioGroup` would have to be drawn over | stays drawn |
| Stepper | `UIStepper` | drawn | `NumberPicker`, which is a wheel | stays drawn; to be decided |
| Tab bar, badges, search tab | `UITabBar` | drawn | `TabWidget`, deprecated in API 30, for tabs at the top | stays drawn |
| Title bar, collapsing title | `UINavigationController` | drawn | `android.widget.Toolbar`, API 21, which does not collapse | to be decided: `NativeAppBar::page` takes a host with a bar for one that collapses it |
| Toolbar | `UIToolbar` | drawn | `ActionMenuView` and `Toolbar`, API 21 | to be decided: the row is 44 points high, and their buttons are 48 |
| Pull to refresh | `UIRefreshControl` | ignored, with a line in logcat | nothing public | unsupported |
| Push, pop | ignored: the router's host moves the screens | nothing mounted; the whole window slides, and Java keeps a stack (§2, 1) | | **correct** the stack. The slide stays: see §6 |

## 2. Faults found by reading

1. **Java keeps a second back stack, and it is wrong**, in an app that calls `Router::flush_to_runtime`. `PushRoute` adds to it and `PopRoute`
   takes away, and Rust is never told. Back then slides the window, the page stays, and the press is gone: once for each pushed route, and once
   more after a `Replace` at the root. *Corrected on 2 January: this said so of every app. A `RouterHost` never sends these ops, and no app,
   example, template or plugin in this repository calls `flush_to_runtime`. It was a fault that nothing of ours shows.*
2. **Back does not know of a sheet, dialog, menu or palette that Scion draws.** With one open it pops the page beneath, or ends the app.
3. **What a text field is for is dropped.** An e-mail field gets the letter keyboard, and no code from a message is offered.
4. **A progress bar is 4 dp high in a frame of any height**: `progress_bar_height_material`, a constant in the theme's drawable.
5. **From right to left, three things run the wrong way.** The root is pinned left to right for its frames, and only text and sliders opt back in. A
   progress bar fills from the left, and a select and a calendar are laid out left to right.
6. **A text field without a background has the theme's underline.** `mounter/entry.rs` says that it has none on Android.

## 3. Statements compared with the code

| Statement | Found |
|---|---|
| `PushRoute` and `PopRoute` mount nothing and play a slide | true, and incomplete: they keep the stack of §2, 1 |
| `PresentSheet` is only logged, and Rust draws the sheet | true |
| The classes of the eight native components are in API 24 | true |
| `android.jar` has no equivalent of a toolbar (component contracts, 5.12) | **false**: `Toolbar` and `ActionMenuView`, API 21 |
| `SearchView` is out of reach of Scion's text, focus and placeholder ops (component contracts, 5.7) | **false**: its field is an `EditText` among its children, and those ops can be given to it |
| The platform has a bottom sheet | **false** |

## 4. What was built

The runner's Java here is newer than `classes.dex`. **Nothing of this is in an Android package before the runner is rebuilt**, and the packager
refuses until then. No line below was seen on an emulator or a phone: "host test" runs Rust, or the runner's own Java on a desktop JVM, and
"source" means that a test reads the Java.

| What | Shown by | Tier | Outcome |
|---|---|---|---|
| The runner compiles against android-37.0, and `d8` takes it | `javac --release 11`, `d8 --min-api 24`, in a temporary directory | compiled | passed |
| **Back is for the layer in front of the page**, also one that a tap outside leaves open. `requires_answer()` keeps one open. Which layer that is, and that its own tap comes first, is the work of `417ba06a` and `8ca1b4eb`, which landed first and is better than what this package had: that is not in it any more | `overlay_tests.rs`; the tests of those two | host test | see below |
| A back gesture that begins, or is given up, closes nothing | `overlay_tests.rs` | host test | see below |
| Java has no stack of routes: Back is the layer's, then the router's, then ends the activity | `java_keeps_no_routes_of_its_own` | source | see below |
| **Every keyboard, content, capital and correction** has its `InputType` and its autofill hint | `entry_tests.rs` | host test | passed |
| **No secret is corrected, suggested or learnt**, whatever the app asks: by content, by mask, by `.private()`, and once shown | `entry_tests.rs` | host test | passed |
| Android saves no field's text by itself | `android_saves_no_fields_text_by_itself` | source | passed |
| `SearchView` for a field tagged as search; its clear button is heard as typing is | `a_search_field_is_the_platforms_and_keeps_rusts_text` | source | passed |
| A progress bar is as high as its frame | `a_progress_bar_fills_its_frame_from_where_reading_starts` | source | passed |
| From right to left: a progress bar, a select and a calendar | the same | source | **not executed**: somebody has to see it |
| A recording ends with its activity: the next host could not reach it | `a_recording_ends_with_its_activity` | source | passed |
| A sound ends with its activity. In an app that asks for `FOREGROUND_SERVICE_MEDIA_PLAYBACK` it goes on, and the next activity can stop it | `a_sound_ends_with_its_host_or_the_next_one_can_stop_it` | host test | passed |
| The camera lets go when its preview leaves the screen, as at a sign-out: the surface's end closes it | read, `ScionCamera.createPreview` | code read | not executed |
| No underline of the theme's under a field | `a_text_field_has_no_line_of_the_themes` | source | passed |

Faults were planted, one at a time: a handler that closes on any payload, correction always on, a secret known by its mask alone, a field
without `setSaveEnabled(false)`, a recorder left running, players that belong to one host again, and a sound that begins after all were ended.
Each was found by the test named for it.

**The wider tests**, 2 January, on `e2321c1d`, one job under the lock:

| What | Outcome |
|---|---|
| The lint of `scion-android` for Android, and of `scion-core`, `scion-android` and the plugin for this computer | passed |
| The tests of `scion-core`, `scion-android`, `scion-layout`, `scion-ui`, `scion-web`, `scion-router` and the plugin; six test files of `scion-cli` | passed |
| The tests of `scion-plugin` | **failed** there, as `material-expressive` had no entry in the catalogue, and once more on `faffbd5e`, for a count made of the others. On `8cb873e7`: **passed**, and with them the lint of both plugin crates and three test files of `scion-cli` on `faffbd5e` |
| The whole gate | not executed |

**What sends `Swipe` on Android**, by reading: `handleBackPress` alone, once Back is committed. From Android 14 on the gesture's start and its
end without a commit go to the same handler as `Pan`, for the route's screen only. With an overlay open neither is sent.

**Saving.** `SearchView` has an id of the platform's on its field, so its text would have gone into the activity's saved state. The field, the
view around it and Scion's root are all told not to save. Whether that id also brings the field into autofill is *inconclusive*, so a
private field that is no password is taken out of autofill by name.

**What it costs the runner.** `classes.dex` built in a temporary directory from the sources of `d85b0cc7`, which this stands on, has 358,232
bytes, the size of the one in the repository. With these sources it has 362,812: **4,580 bytes more**, for every app.

## 5. Material 3 Expressive

`plugins/material-expressive` has Google's own controls out of `com.google.android.material` 1.14.0: a connected group of buttons, a switch, a
slider, a bar of tabs, a progress bar with a wave, the loading shape, and a sheet of choices.

| What | Tier | Outcome |
|---|---|---|
| An app that does not ask for it: **0 bytes** in the runner, no path in it, no library. The runner finds a plugin by its class name as before, and a test holds that no source of it names Material or androidx | host test | passed |
| A change reaches the app's signal, and a control that the app overruled is told again | host test | passed |
| A slider is never given a value or a range for which the library ends the app | host test | passed |
| The adapter compiles over the real library and nine more archives, all held to their SHA-256, and every resource it names is in the library's list | compiled | passed |
| Packaged by Gradle; its size in an app that asks for it | | not executed |
| How any of it looks or feels | | not executed |

**Unsupported, and why:**

- **A Material sheet that holds a tree of Scion's.** Only the runner's mounter can move a view of Scion's into another window, and a hook for that
  would be paid for by every app. The sheet here has a title and choices. `BottomSheet` goes on being drawn.
- **`mount_native` does not change over by itself.** The app calls the plugin's functions.
- Badges on the tabs. Before Android 12 the palette is Material's own and not the app's accent.

## 6. Gaps that are known

| Gap | Closed by |
|---|---|
| Title bar and toolbar are drawn although the platform has `Toolbar`. Deliberate: `NativeAppBar::page` takes a host with a bar for one that collapses it, which no class of the platform does | a decision about `scion-ui` |
| The window slides on a push and a pop, in an app that calls `flush_to_runtime`. That was feared here to come on top of the router's own transition. It does not: a `RouterHost` does not send these ops, and the two are never in one app that follows the documentation | nothing to close: it is what `flush_to_runtime` says it does |
| A guest of `scion dev`'s hot reload gets the plain keyboard, as it gets no native component | |
| A progress bar of unknown length keeps the height of the theme's drawing | |
| A sign-out does not stop a microphone recording while its activity is open | a rule in `scion-platform`, which calls the recorder's own stop. Not on this branch yet |
| A sign-out does not stop a sound yet. The runner can: `ScionSounds.endAll` ends every one, without an activity and from any thread, and a sound that is being prepared meanwhile does not begin | the rule in `scion-platform` that calls it. Decided, not on this branch |
| **Video recording is not there on Android.** `scionCameraStartRecording` answers false, and iOS has it | nobody yet |

## 7. To run on the emulator

*Not executed.* After the rebuild, in this order:

1. Back with a sheet, a menu, a dialog and the photo viewer open; with two open; the photo, which has to fly back into its card; a drawn dialog that wants an answer, which has to stay; on a second screen.
2. The back gesture, begun and given up, with a sheet open and without.
3. Each keyboard. A password typed, the app sent to the background, and **the saved state searched for it**.
4. A search field: does the keyboard open by itself when its screen does, is large type cut, does the clear button empty the signal.
5. In Arabic: the bar fills from the right, the week begins on the right, the select opens from the right.
6. A progress bar 4, 8 and 16 points high.
7. A push and a pop: one motion and not two.
8. A recording, and then the activity closed: the microphone's light goes out. A sign-out with a camera preview open: the camera's does.
9. A sound that loops, and then the activity closed: silence. The same with the permission for background playback: it goes on, and the app opened again stops it.
