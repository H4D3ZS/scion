# Android native platform coverage

Read-only source audit of `feat/scion-stability-04` at `6bed49e`. Nothing was built, run or put on a
device. Anything only a device could show is marked **UNVERIFIED**.

Paths are shortened as follows:

| Short | Path |
|---|---|
| `Mounter` | `templates/android-runner/src/dev/scion/runner/ScionViewMounter.java` |
| `Host`, `Activity`, `Controls`, `Surface`, `Symbol` | `ScionHost.java`, `ScionActivity.java`, `ScionControls.java`, `ScionSurface.java`, `ScionSymbol.java` in the same directory |
| `pack.rs`, `jni_bridge.rs` | `crates/scion-android/src/` |
| `components.rs`, `controls.rs`, `adaptive.rs`, `kit/` | `crates/scion-ui/src/` |

## Main findings

1. **The runner compiles against `android.jar` and nothing else.** AndroidX, Material Components,
   AppCompat, ConstraintLayout and Compose are not on its classpath or in its dex.
2. **The primitives are real platform widgets.** 16 of the 17 `WidgetKind`s mount an `android.*`
   view or a thin subclass of one. `Shimmer` is a `FrameLayout` with a home-made pulse.
3. **The composed kit is not native.** Dialogs, sheets, toasts, menus, pickers, tabs and app bars are
   drawn from `View` + `Text` + `Button` nodes. No `Dialog`, `Toast`, `PopupMenu` or `DatePicker`
   appears in the runner.
4. **`scion:glass` is silently ignored.** The tag never crosses JNI. A glass node is a plain
   `FrameLayout` with whatever background it was given, which for `tab_dock` is an opaque fill.
5. **`RenderEffect`, dynamic colour and `setLayerType` are unused.** AGSL, predictive back,
   edge-to-edge, window insets and outline clipping are already used.
6. **Four defects or doc mismatches turned up on the way** (section 7): carousel paging never turns
   on, `with_native_view` hooks never run, `chrome.rs` describes a translucent Android surface that
   does not exist, and the kit's `ToggleSwitch` bypasses the native switch.

## Classification

The classes are used this way:

- **NATIVE-BACKED**: the platform view or API does the work, including its drawing.
- **PARTIALLY-NATIVE**: a platform view or API is underneath, but Scion replaces its drawing or part
  of its behaviour.
- **CUSTOM**: Scion builds it itself, although every leaf is still an OS view.
- **MISSING-NATIVE-INTEGRATION**: the OS offers it, and Scion does nothing or drops the request.

### Primitives (`WidgetKind`)

| `WidgetKind` (`crates/scion-core/src/mutation.rs:14`) | Instantiated class | Evidence | Class |
|---|---|---|---|
| `Screen` | `ScionFrameLayout extends FrameLayout` | `Mounter:1229-1244`, class `Mounter:2629` | NATIVE-BACKED |
| `View` | `ScionFrameLayout` | `Mounter:1230-1235` | NATIVE-BACKED |
| `Text` | `android.widget.TextView` | `Mounter:1246` | NATIVE-BACKED |
| `Button` | `android.widget.Button`, with its background and state animator removed | `Mounter:1250`, `:1253`, `:1260` | PARTIALLY-NATIVE |
| `TextInput` | `android.widget.EditText`, single line | `Mounter:1265-1266` | NATIVE-BACKED |
| `ScrollView` | `VerticalScroll extends ScrollView`, or `HorizontalScroll extends HorizontalScrollView` | `Mounter:1275`, `:3221`, `:3196`, `:3266` | NATIVE-BACKED |
| `LazyList` | the same `VerticalScroll`; **not `RecyclerView`** | `Mounter:1273-1275` | PARTIALLY-NATIVE |
| `MetalSurface` | `android.view.SurfaceView` | `Mounter:1348` | NATIVE-BACKED |
| `Image` | `android.widget.ImageView` | `Mounter:1352` | NATIVE-BACKED |
| `ProgressBar` | `android.widget.ProgressBar`, horizontal style | `Mounter:1290-1292` | NATIVE-BACKED |
| `Shimmer` | `FrameLayout` with a grey foreground pulsed by `ObjectAnimator` | `Mounter:1297-1309` | CUSTOM |
| `WebView` | `android.webkit.WebView` | `Mounter:1314`, `:3377` | NATIVE-BACKED |
| `RichTextInput` | `EditText`, multi-line | `Mounter:1320-1325` | NATIVE-BACKED |
| `PlatformView` | `ScionFrameLayout` holding a view the app creates | `Mounter:1332`, `:3338-3355` | NATIVE-BACKED |
| `Slider` | `Slider extends SeekBar`, custom track and thumb | `Mounter:1336`, `Controls:150` | PARTIALLY-NATIVE |
| `Switch` | `Toggle extends android.widget.Switch`, custom track and thumb | `Mounter:1340`, `Controls:239` | PARTIALLY-NATIVE |
| `Spinner` | `ProgressBar`, circular style | `Mounter:1344`, `Controls:52` | NATIVE-BACKED |

### Composed components

| Component | How it is built today | Evidence | Class |
|---|---|---|---|
| Alert dialog | `cx.overlay` with text and button nodes | `components.rs:2003` | CUSTOM |
| Bottom sheet | `cx.overlay` with a drawn grabber and header | `components.rs:1800`, `:1849-1909` | CUSTOM |
| Action sheet | `cx.overlay` | `controls.rs:68` | CUSTOM |
| Router sheet op (`PresentSheet`) | logged and dropped | `Mounter:954-963` | MISSING-NATIVE-INTEGRATION |
| Toast / snackbar | `toast_host`, a styled row | `components.rs:1617` | CUSTOM |
| Popover / dropdown menu | `cx.overlay`, placed by `fitAnchor` | `kit/popover.rs:29`, `Mounter:2061` | CUSTOM |
| Date, time and calendar pickers | rows and chips | `controls.rs:637`, `:748`, `:900` | CUSTOM |
| Select picker, radio group | expanding rows | `controls.rs:401`, `:337` | CUSTOM |
| Toggle switch (kit) | nested views; does **not** use the native `Switch` kind | `components.rs:2382-2436` | CUSTOM |
| Checkbox (kit) | view with a check symbol | `components.rs:2467-2512` | CUSTOM |
| Segmented control | stack with a sliding thumb | `components.rs:2093-2115` | CUSTOM |
| Bottom navigation | `tab_dock`, and the Material 3 styled `navigation_bar` | `components.rs:707`, `kit/navigation_bar.rs:17` | CUSTOM |
| Navigation rail | `nav_rail` | `adaptive.rs:95` | CUSTOM |
| App bar / large title | `app_bar`, `large_title_*` | `components.rs:550`, `:609`, `:630`, `:658` | CUSTOM |
| System symbols | vector paths drawn by `ScionSymbol` | `Symbol:17-21` | CUSTOM |

### Behaviours

| Behaviour | Evidence | Class |
|---|---|---|
| Window insets and edge-to-edge | `Host:186`, `:627-676` | NATIVE-BACKED |
| Predictive back (dispatcher and progress) | `Activity:83-113` | PARTIALLY-NATIVE |
| Touch ripple | `Mounter:1827` | NATIVE-BACKED |
| Press ring / bloom | `PressDrawable`, `Mounter:1838` | CUSTOM |
| Node shadows | blurred bitmap mask in `ScionSurface`, not `elevation` (`Surface:27`, `:206-240`) | CUSTOM |
| Rounded clipping | `Mounter:3573-3581` | NATIVE-BACKED |
| Haptics | `performHapticFeedback`, `Mounter:763`, `:1374` | NATIVE-BACKED |
| Live shader backgrounds | AGSL `RuntimeShader`, `Mounter:2302-2304` | NATIVE-BACKED |
| Share, open URL, document picker, biometrics, notifications | `Host:1306-1313`, `:1323`, `:1596`, `:1444`, `:974` | NATIVE-BACKED |
| Pull to refresh | logged and dropped, `Mounter:1004-1009` | MISSING-NATIVE-INTEGRATION |
| Dynamic colour (Material You) | no reference anywhere | MISSING-NATIVE-INTEGRATION |
| Glass / translucency | no handling, section 5 | MISSING-NATIVE-INTEGRATION |

## 1. Widget details

**`KIND_LAZY_LIST` is a plain `ScrollView`.** It shares its `case` with `KIND_SCROLL_VIEW`
(`Mounter:1273-1274`). `WidgetKind`'s own documentation says `RecyclerView` is not used
(`mutation.rs:28-30`): Scion mounts and reuses rows itself. The Java template pool
(`Mounter:4247-4259`) only keeps tagged `FrameLayout`s in a map and never attaches them.
The architecture diagram in `CLAUDE.md` still says `RecyclerView`, which is out of date.

**`KIND_BUTTON` is `android.widget.Button`, not a Material button.** `Mounter:1251-1260` removes
all-caps, the background, padding, minimum sizes and the `StateListAnimator`. What remains is
the platform's text, click, focus and accessibility behaviour. A bare `Button` node therefore has no
pressed state unless `touch_feedback` is applied (`crates/scion-ui/src/physics.rs:111`).

**Slider and Switch keep the platform's input and accessibility and replace its drawing.** The reason
given is that a manufacturer's drawing takes neither the app's colours nor the layout's size
(`Controls:27-29`). With no colour set, the accent is `android.R.attr.colorControlActivated`
(`Controls:124`). Whether that resolves to the wallpaper colour on API 31+ depends on the
device's `DeviceDefault` theme: **UNVERIFIED**.

## 2. Classpath: the critical constraint

**Compile time.** The only classpath entry is the platform jar:

```
scripts/build-android-runner.sh:25  PLATFORM_JAR="$(ls -1 "$ANDROID_SDK"/platforms/android-*/android.jar | sort -V | tail -n 1)"
scripts/build-android-runner.sh:40  "$JAVAC" --release 11 \
scripts/build-android-runner.sh:41      -classpath "$PLATFORM_JAR" \
scripts/build-android-runner.sh:66  "$D8" --min-api 24 --lib "$PLATFORM_JAR" ... classes.jar
```

**Run time.** `d8` receives only the runner's own `classes.jar`. The committed `classes.dex` matches
the hash in `scion.lock`, and its type descriptors contain no `androidx`, `com.google`,
`android.support` or `kotlin` class. No runner source file imports one either. The code says so
itself: "Pull to refresh needs androidx, which this runner does not bundle" (`Mounter:1005`).

| Library | Available to the runner |
|---|---|
| AndroidX (any artifact) | **No** |
| `com.google.android.material` | **No** |
| AppCompat | **No** |
| ConstraintLayout | **No** |
| Jetpack Compose | **No** |

(`android.jar` for API 36 holds two `androidx.annotation` marker classes, `RecentlyNonNull` and
`RecentlyNullable`. They are not a usable AndroidX.)

**Third-party code can enter an app, but not the runner.** A plugin may pin an `.aar`, and
`scion ship --stage` then generates a Gradle project that links it
(`crates/scion-cli/src/gradle.rs:62`, dependencies at the end of `build_file`). That project sets
`android.useAndroidX=true` but declares no AndroidX or Material dependency. Without Gradle, a plugin
that needs an `.aar` is refused (`crates/scion-cli/src/release.rs:631-637`). The direct APK path
packages only the runner's single `classes.dex` (`crates/scion-cli/src/android_package.rs:126`) and
links resources only from the platform jar and the app's own `res`
(`android_package.rs:79-95`).

Material Components also needs its own resources and a `Theme.MaterialComponents` or
`Theme.Material3` theme. The app theme's parent is
`@android:style/Theme.DeviceDefault.Light.NoActionBar` (`crates/scion-cli/src/app_icon.rs:169`), so
adopting it would mean resource merging, a theme change and multi-library dexing, not one more jar.

### Requested Material components

None is reachable without adding dependencies. "In `android.jar`" was checked against the installed
API 36 jar where a class is named, except those marked †, which are from general platform knowledge.

| Material component | Reachable | Platform-only equivalent |
|---|---|---|
| `BottomNavigationView` | No | No close match. `android.widget.TabHost` exists but is a dated top-tab pattern. Keep `navigation_bar`. |
| `MaterialToolbar` | No | `android.widget.Toolbar` |
| `CollapsingToolbarLayout` | No | None. Keep the scroll-driven Scion bar. |
| `MaterialAlertDialogBuilder` | No | `android.app.AlertDialog.Builder` |
| `MaterialDatePicker` | No | `android.app.DatePickerDialog`, `android.widget.DatePicker`, `CalendarView`; `TimePickerDialog` for time |
| `Snackbar` | No | `android.widget.Toast`, which has no action button |
| `NavigationRailView` | No | None. Keep `nav_rail`. |
| `MaterialButtonToggleGroup` | No | `android.widget.RadioGroup` with restyled `RadioButton`† |
| `BottomSheetBehavior` | No | None. A bottom-gravity `android.app.Dialog`† gives a window, not drag or detents. |

## 3. Modern platform capabilities

| Capability | Min API | State | Evidence |
|---|---|---|---|
| `RenderEffect.createBlurEffect` / `setRenderEffect` | 31 | **Unused** | no match in the runner or its dex |
| `RuntimeShader` (AGSL) | 33 | **Used** | `Mounter:2302-2304`, fallback to `LinearGradient` below 33 at `Mounter:2378`; dev hot swap at `:2180` |
| Dynamic colour `system_accent*` | 31 | **Unused** | no match; `Theme::material3` takes a fixed seed (`presets.rs:165`) |
| `setOnApplyWindowInsetsListener` | 20 | **Used** | `Host:186`; typed insets on 30+ at `Host:680-687` |
| `WindowInsetsCompat` | AndroidX | **Unused** and unreachable | section 2 |
| `WindowInsetsAnimation` | 30 | **Unused** | no match |
| `OnBackInvokedCallback` | 33 | **Used** | `Activity:105-107`, registered at `Activity:126` |
| `OnBackAnimationCallback` (progress) | 34 | **Used** | `Activity:83-101`, drawn by `Mounter:2021` |
| `setClipToOutline` | 21 | **Used** | `Mounter:1540`, `:1749`, `:2039`, `:3579` |
| `ViewOutlineProvider` | 21 | **Used** | `Mounter:1741`, `:2033`; `ScionSurface` supplies its own at `Surface:320` |
| `setElevation` | 21 | **Used, narrowly** | overlays only, `Mounter:1015`; the other uses are dev tools (`:2226`, `ScionDevtools.java:301`) |
| `setLayerType` | 11 | **Unused** | no match |
| `setStatusBarColor` / edge-to-edge | 21 / 30 | **Used** | `Host:636-637`, `setDecorFitsSystemWindows(false)` at `Host:645` |
| Window blur (`setBackgroundBlurRadius`) | 31 | **Unused** | no match |
| `RippleDrawable` | 21 | **Used** | `Mounter:1827` |
| Per-view frame-rate votes | 35 | **Used** | `Mounter:480-496`, `Host:421-425` |

Details that matter when planning:

- **Keyboard height is zero below API 30.** `Host:693` sets `keyboardHeightDp = 0f` there. Below 30,
  the system bottom inset may include the keyboard, but the behaviour is **UNVERIFIED**.
- **Keyboard movement is not tracked frame by frame**, because `WindowInsetsAnimation` is unused.
- **`setStatusBarColor` has no effect for apps that target 35+ on Android 15+.** This is platform
  behaviour, not from this repo. The calls are harmless because the requested colour is transparent.
- **Predictive back animates one bound screen.** Scion applies its own scale, shift and
  corner radius (`Mounter:2021-2040`); it does not use a system cross-activity animation.

## 4. API levels

| Setting | Value | Evidence |
|---|---|---|
| `minSdkVersion` | **24** | `templates/android-runner/AndroidManifest.xml:7`, `crates/scion-cli/src/ship.rs:1200`, `store_audit.rs:16` |
| `targetSdkVersion` | **36** | the same manifest lines, `store_audit.rs:18` |
| `compileSdk` (Gradle path) | **36** | `crates/scion-cli/src/gradle.rs:169` |
| `d8 --min-api` | **24** | `scripts/build-android-runner.sh:66` |
| NDK linker API | **24** | `crates/scion-cli/src/paths.rs:135`, `:145` |
| Runner's own compile platform | highest installed, not pinned | `scripts/build-android-runner.sh:25` |

aapt2 gets no SDK version flags. It reads them from the manifest (`android_package.rs:77-94`).

**The runner build and the packager choose the platform differently.** The script version-sorts
directory names, so on this Mac it picks `android-37.0`. `find_android_platform_jar` parses the
suffix as an integer, so `37.0` and `36.1` count as 0 and it picks `android-36`
(`crates/scion-cli/src/paths.rs:103-109`). This has no visible effect today. It does mean the runner could compile against
an API that the Gradle path does not know.

| Available on | Capability |
|---|---|
| Every supported device (24+) | outlines, elevation, ripple, layers, insets listener, `AlertDialog`, `DatePickerDialog`, `Toast`, `PopupMenu` |
| 30+ | typed insets including IME, `WindowInsetsController`, `WindowInsetsAnimation` |
| 31+ | `RenderEffect`, window blur, `system_accent*` and `system_neutral*` |
| 33+ | AGSL, `OnBackInvokedCallback` |
| 34+ | predictive back progress |

Everything from 30 upward needs an `SDK_INT` check and a fallback. The runner already follows that
pattern.

## 5. Glass on Android

**`scion:glass` is silently ignored.** The chain, end to end:

1. `.glass()` calls `self.tag(GLASS_DOCK_TAG)` (`crates/scion-ui/src/chrome.rs:66-67`).
2. `tag()` stores the string on the Rust node only (`crates/scion-core/src/runtime.rs:3199-3203`).
3. No `MutationOp` carries `node.tag`. `SetAccessibility` carries `test_id`, a different field
   (`runtime.rs:1894-1901`, packed at `pack.rs:754-775`).
4. A case-insensitive search for `glass` finds nothing in the Java runner or `crates/scion-android`.

iOS differs because its mounter reads `node.tag` directly from the runtime
(`crates/scion-ios/src/mounter.rs:1334`). Android's mounter only sees the wire.

**What the user sees.** A glass node is an ordinary `ScionFrameLayout` with the background, radius,
border and shadow its author set. There is no blur, added translucency, elevation or hairline.

| Case | Result on Android |
|---|---|
| `tab_dock` | opaque bar: `.background(theme.surface_elevated)` (`components.rs:788-789`), and the default light and dark themes define that colour with alpha `FF` (`theme.rs:123`, `:172`) |
| `.glass()` with no background | fully transparent: no `SetBackground` is sent for a default background (`runtime.rs:1937`) |
| `.glass()` with a translucent colour | plain alpha tint; content behind shows through sharp |
| `Clear`, `Thin`, `Thick` | identical to `Regular` |

**Constraint on a fix.** `View.setRenderEffect` blurs the view it is set on, including its children.
It does not blur what is behind it. The platform's behind-blur APIs work on whole windows, not on a
view inside one. Setting a blur effect on a dock would blur its own icons.

Given the rule against imitating Liquid Glass, the fitting Android meaning for this tag is a Material
tonal surface: opaque or nearly opaque, with a tonal container colour. That needs no blur, new
dependency or API gate. It can be chosen on the Rust side, or the tag's meaning can be added to the
wire.

## 6. Clipping and positioning constraints

**Parents do not clip.** `setClipChildren(false)` is set on the root (`Host:167-168`), every
`Screen` and `View` (`Mounter:1232-1233`), and scroll content (`Mounter:1278`, `:3207`). Shadows need
this, because `ScionSurface` draws them outside the view's bounds.

**So each view that can overflow clips itself:**

- Scroll views set `clipBounds` to their own size in `keepInside` (`Mounter:3261-3263`).
- `keepImageInsideItsFrame` (`Mounter:3780-3786`) sets `clipBounds` to the frame for `CENTER_CROP`
  images and clears it for other modes. Without it, a cropped picture paints over its neighbour. It
  runs on each frame change (`Mounter:2798`) and scale-type change (`Mounter:3697`).
- Rounded nodes use `clipToOutline`, **unless they cast a shadow** (`Mounter:3573-3581`). A node
  cannot have both.

**Every child is placed by `FrameLayout.LayoutParams`**, with exact pixel width and height,
`TOP | START` gravity, and `leftMargin` / `topMargin` from taffy (`Mounter:2809-2832`). The root is
pinned left-to-right, so `START` is always the left edge (`Host:184`).

What this means for swapping in native containers:

| Candidate | Fits? | Why |
|---|---|---|
| Leaf widgets (`DatePicker`, `CalendarView`, `RadioButton`) | Yes | They accept an exact frame. They must be measured for taffy, and may clip if the frame is too small. |
| Separate windows (`AlertDialog`, `DatePickerDialog`, `PopupMenu`, `Toast`) | Yes | They live outside the arena, so taffy is not involved. They need a result event, and `scion verify` would not see them as nodes. |
| `android.widget.Toolbar` with Scion children | Poorly | It lays out its own children, which breaks taffy as the single geometry authority. |
| `RecyclerView`, `CoordinatorLayout`, `BottomSheetBehavior` | No | They are missing from the classpath, and they own child positions. |

`setFrame` also checks for `FrameLayout.LayoutParams` by type (`Mounter:2810`). A child mounted in
another kind of parent would have its params replaced with `FrameLayout` ones.

## 7. Defects and doc mismatches found on the way

Found by reading source; none was reproduced on a device.

1. **Carousel paging never turns on.** `Carousel` marks its scroller with `.tag(PAGED_TAG)`
   (`components.rs:2257`). Android turns paging on when the **test id** is `scion:paged`
   (`Mounter:4014-4016`), and tags are not sent. `HorizontalScroll.paged` should therefore stay false
   and the snap code (`Mounter:3277-3318`) should not run. This is the same root cause as glass.
2. **`with_native_view` hooks never run on Android.** The core documents that they receive a
   `JObject` there (`runtime.rs:1420-1422`), but only the iOS mounter calls
   `invoke_native_view_hooks` (`crates/scion-ios/src/mounter.rs:1458-1460`). The working escape hatch
   on Android is `register_platform_view` (`jni_bridge.rs:83`).
3. **`chrome.rs` describes behaviour that does not exist.** It promises "a translucent elevated M3
   surface on Android" (`chrome.rs:6`, `:19-20`). A comment in the gallery repeats it
   (`examples/scion-gallery/src/lib.rs:875`).
4. **The kit's `ToggleSwitch` bypasses the native switch** and reports the `Button` role
   (`components.rs:2428`), so TalkBack is told it is a button. `cx.switch` mounts the real one
   (`runtime.rs:2915`).

## 8. What is reachable without new dependencies

Everything here is in `android.jar`. None of it replaces the host or adds a runtime.

**Small, on all supported devices (API 24+)**

- Point the kit's `ToggleSwitch` at the native `Switch` kind. No Java change is needed.
- Carry the few tags the mounter must act on. This fixes paging and gives glass a place to be handled.
- Give glass-tagged nodes a tonal Material surface.
- Correct the `chrome.rs` and `with_native_view` documentation.

**Medium: needs a new op or host call, plus a result event**

- `AlertDialog` for system-style confirmations.
- `DatePickerDialog` and `TimePickerDialog`.
- `PopupMenu` for overflow menus.
- `Toast` for messages with no action. Keep `toast_host` where an action is needed.

These dialogs would take the app theme, whose parent is `DeviceDefault.Light` (`app_icon.rs:169`).
Their look varies by manufacturer, and a dark-mode variant would probably need a theme change:
**UNVERIFIED**.

**Gated, with a fallback**

- Dynamic colour on 31+: read a `system_accent1_*` colour and pass it as the seed to
  `Theme::material3`. Below 31, keep the app's seed.
- `WindowInsetsAnimation` on 30+, to follow the keyboard frame by frame.
- `RenderEffect` on 31+, only to blur a view's own content, such as a screen behind a scrim.

**Keep custom, because the platform has no equivalent**

- Bottom navigation, navigation rail, collapsing title, segmented control, and a draggable sheet with
  detents. The native versions exist only in Material Components.

**Not recommended**

- Adding Material Components for these alone. It would bring resource merging, a theme change and
  more dex into a build that is one precompiled `classes.dex`, and its containers would compete with
  taffy for geometry. This audit found no component that makes it necessary.
- Backdrop blur that imitates Liquid Glass, which the directive rules out.
