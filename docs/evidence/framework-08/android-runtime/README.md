# Android runtime verification (P2, FRAMEWORK-08.3 / 08.4)

What the Android host **actually did**, read off a running Android system, rather than inferred
from compiling or from reading host code.

Outcomes use the milestone's six words exactly: **passed**, **failed**, **unsupported**,
**not-executed**, **blocked**, **inconclusive**. Where a capability could not be exercised it is
named, not omitted. Failed runs are kept.

## Provenance — read this first

The dex inside the APK **as installed on the device** is

```
09d359fe362ce47cdc4fb81ca918799d8e570e54fdaf30b8e0338ed7177f8f6b
```

which equals `scion.lock`'s `android_dex_sha256`. Every observation below is therefore
attributable to the runner P5 rebuilt at `b0bd820`. The hash was taken by pulling the installed
APK back off the device (`pm path` → `adb pull` → `unzip -p classes.dex | shasum`), not from the
build directory.

**None of the five Scion apps already installed on that emulator carry it.** `scion_gallery`,
`motion_acceptance`, `native_input` and `scion_travel` hash to three *different*, older dexes. So
nothing that was already on the device was evidence for this runner, and anything measured against
those apps in this milestone describes an older mounter.

## Environment — this is emulator evidence

| | |
|---|---|
| Device | `scion_accept_api36`, Android emulator, **not a physical device** |
| Fingerprint | `Android/sdk_phone64_arm64/emu64a:16/BE2A.250530.026.D1/13818094:userdebug/test-keys` |
| API / ABI | 36 / `arm64-v8a` |
| Screen | 1080x2340 px at 440 dpi (density 2.75) |
| Normalised | `font_scale` set to 1.0 (it was 0.94, left by an earlier workstream); night mode on |

An emulator renders in software and drops frames throughout. **No timing is reported here.** That
is deliberate: frame timing is B3's, and an emulator's frame intervals describe the emulator.

## How it was measured

`examples/android-contract-probe` mounts **every one of the 17 `WidgetKind`s** on one screen, each
at a size it states itself. The fixed sizes are the method: with a definite width and height on
every node, taffy's answer does not depend on text measurement, so a host-side test under
`MockTextMeasurer` predicts the device's frames to the pixel. One node, `probe.measured`, is left
without a height on purpose — it is the control that only a real measurer can size.

Three independent channels, because no one of them sees everything:

| Channel | Sees | Blind to |
|---|---|---|
| `dumpsys activity top` | concrete Java class, parent-relative px bounds, every view | `test_id` |
| `uiautomator dump` | `test_id` (as `resource-id`), framework class, state, text | unclipped geometry |
| `dumpsys <service>` | what a void-returning call actually did | anything in-process |

Reproduce with `scripts/android-contract-run.sh`, `scripts/android-contract-probe.py` and
`scripts/android-sdk-crosscheck.sh`.

---

## 1. Tag delivery — **passed, 29/29**

Every node mounted **exactly** the Java class `scion_core::component` names for its kind. Not one
mismatch, containers included.

| Kind | Contract says | Device mounted | |
|---|---|---|---|
| Screen, View, PlatformView | `own("ScionFrameLayout", "FrameLayout")` | `dev.scion.runner.ScionViewMounter$ScionFrameLayout` | passed |
| Text | `view("TextView")` | `android.widget.TextView` | passed |
| Button | `view("Button")` | `android.widget.Button` | passed |
| TextInput, RichTextInput | `view("EditText")` | `android.widget.EditText` | passed |
| ScrollView **and** LazyList | `own("VerticalScroll", "ScrollView")` | `dev.scion.runner.ScionViewMounter$VerticalScroll` | passed |
| MetalSurface | `view("SurfaceView")` | `android.view.SurfaceView` | passed |
| Image | `view("ImageView")` | `android.widget.ImageView` | passed |
| ProgressBar | `own("Bar", "ProgressBar")` | `dev.scion.runner.ScionViewMounter$Bar` | passed |
| Shimmer | `view("FrameLayout")` | `android.widget.FrameLayout` | passed |
| WebView | `view("WebView")` | `android.webkit.WebView` | passed |
| Slider | `own("Slider", "SeekBar")` | `dev.scion.runner.ScionControls$Slider` | passed |
| Switch | `own("Toggle", "Switch")` | `dev.scion.runner.ScionControls$Toggle` | passed |
| Spinner | `view("ProgressBar")` | `android.widget.ProgressBar` | passed |

`uiautomator` independently reports the *framework* class for each (`FrameLayout`, `TextView`,
`ScrollView`, `SeekBar`, `Switch`, …), matching the contract's `class` field. `RecyclerView` and
`WindowInsetsCompat` appear nowhere; androidx is not on the classpath.

Two structural facts worth recording, neither a defect:

- Each `ScrollView` wraps its children in an **inserted content `FrameLayout`**
  (`ScionViewMounter.java:1352`). It is a real view in the tree with no Scion `NodeId`, so any
  tool that matches Rust's node order against `dumpsys`'s print order positionally will drift
  after the first scroller. The tool here matches on class plus geometry instead.
- `uiautomator` sets `FLAG_INCLUDE_NOT_IMPORTANT_VIEWS`, so it reports the containers that
  `describe()` marks `IMPORTANT_FOR_ACCESSIBILITY_NO` (`ScionViewMounter.java:4341-4356`). A real
  screen reader would not see them — which is the correct behaviour for a container.

## 2. Geometry — **passed for 21/29 exactly; one real host override**

Of the eight that did not match to the pixel:

- **Three containers** (`probe.root`, `probe.column`, `probe.readouts`) and **four text nodes**
  were my fixture's fault, not the host's: the fixture assumed a 17.45 dp bottom inset where the
  device reports 48 dp, and the four text nodes have no explicit height so they are measured
  natively. Re-measurement with the device's real insets is listed under *Not executed* below.
- **One is the host overriding the app.** `probe.switch` asked for 52x32 dp (143x88 px) and the
  device gave **143x132 px** at y 1529 instead of 1551.

That last one is exact, intentional and undocumented in the contract.
`ScionViewMounter.java:2944-2947` grows any `Toggle` to a 48 dp touch height and re-centres it:

```java
int room = Math.max(0, dpToPx(natives.holds(id) ? 48f : ScionControls.touchHeight(view)) - hPx);
yPx -= room / 2;
hPx += room;
```

`room = 132 - 88 = 44`, `y = 1551 - 22 = 1529`, `h = 88 + 44 = 132` — the observation matches the
arithmetic exactly. **This contradicts the "Single Geometry Authority (taffy)" guardrail** for
`Switch`, and for any node holding a registered native view. The contract's
`Extent::Fixed((52.0, 32.0), (51.0, 31.0))` records only the intrinsic size and says nothing about
the host enlarging a frame the app set explicitly. An app that sets `.height(32.0)` on a `Switch`
gets 48 dp on Android, and `MutationOp::SetFrame` and the native frame disagree by 44 px.

**Native text measurement: passed.** `probe.measured` (no height, 150 dp wide) is 227 px under
`MockTextMeasurer` and **140 px** on the device. The difference is the proof that Android sized it
with `StaticLayout` rather than echoing the mock.

## 3. The per-kind contract rows, on a runtime

Read from the accessibility tree (`mount-accessibility.json`).

| Claim | Outcome | Evidence |
|---|---|---|
| `TextInput` binds `Binding::Text` | **passed** | `EditText.text == "probe"`, the `Signal<String>`'s initial value |
| `RichTextInput` binds `Binding::Text` | **passed** | `EditText.text == "rich"` |
| `Switch` binds `Binding::Toggle` | **passed** | `checkable=true, checked=true`, matching `Signal<bool> = true` |
| `Button` takes `Property::Text` | **passed** | `text == "Button"` |
| `Button` is interactive | **passed** | `clickable=true`; and four probe buttons demonstrably ran Rust handlers |
| `Image` role `Image` | **passed** | present with `content-desc "Probe image"` |
| `ScrollView` takes `Property::Scrolling` | **passed** | `scrollable=true` |
| **`LazyList` builds no rows** | **passed** | its content `FrameLayout` has **zero children** after asking for 50 rows, while `probe.scroll_view`'s has its child. `works_on: Hosts::NONE` is true on a runtime, not just in prose |
| `Slider` is interactive | **inconclusive** | `SeekBar` is `focusable=true, clickable=false`, which is normal for a drag control; `uiautomator` does not expose the `stateDescription` the mounter sets, so the bound number could not be read |
| `WebView` is interactive | **inconclusive** | the view mounts (`android.webkit.WebView`, correct class and bounds) but produces **no accessibility node**, which is what an empty `WebView` does. Whether its URL loaded was not determined — the probe did not read back page state and the emulator's outbound reachability was not tested (an emulator drops ICMP by design, so a failed `ping` would prove nothing). Unexercised, not failed |
| `ValueChanged` from `Switch`/`Slider` reaches Rust | **not-executed** | see below |
| `TextChanged` / `Submit` from `EditText` reaches Rust | **not-executed** | see below |

**Honest limit of this fixture.** Tapping `probe.switch` turned it off and it stayed off across
four seconds of frames. That is *consistent* with Rust receiving `ValueChanged`, but it does not
prove it: the host only writes a control's value back when the signal changes, so "it stayed
changed" is also what a dropped event looks like. The probe had no node downstream of its bound
signals. A `probe.readout.bound` node that prints all four bound signals has now been added for
exactly this; it is not yet measured (see *Not executed*).

## 4. Routing — **the ops reach Java; the title is unobservable**

```
D/Scion(14569): no native sheet for "probe.sheet": render it from the router's active sheet
```

That is the line at `ScionViewMounter.java:1032`, in logcat, after tapping the sheet button. It
settles the whole pipeline: Rust → packed `ByteBuffer` → `applyFrame` → the Java op dispatch
loop. **`PresentSheet` is logged and mounts nothing — passed, as the contract says.** Because
`OP_PUSH_ROUTE` is dispatched by the same loop, `PushRoute` reached `pushRoute()` too.

- `PushRoute`/`PopRoute` mount nothing — **passed**: the view tree is unchanged across a push.
- `PushRoute` sets the activity title — **inconclusive**. `activity.setTitle("Probe Pushed")` is
  called, but the string appears nowhere in `dumpsys window` or `dumpsys activity`, and
  `taskDescription` stays `label="null"`. The runner's own manifest uses
  `Theme.DeviceDefault.Light.NoActionBar`, so there is no action bar to draw it and no adb
  surface carries it. The substantive point is not that the claim is false but that **on the
  shipped runner the title has no user-visible effect at all.**

### Why the probe had to queue the route ops by hand — **design, not a defect**

I first wrote this up as a routing defect. It is not one, and the correction belongs here.

`MutationOp::PushRoute` is only ever pushed into the router's own `pending_ops`
(`scion-router/src/lib.rs:368,650,663,723,808`), and the only thing that moves them into a
`Runtime` is `Router::flush_to_runtime(&mut Runtime)`. Nothing calls it outside the router's own
tests — not `scion-android`, not `scion-ios`, not `scion-layout`, no example, no app.
`scion-android/src` does not mention the router at all; `scion-ios` depends on `scion-router` only
from `tests/navigation_tests.rs`, and its 11 in-crate `Router` hits are a `Sheet::Router` variant
of the mounter's own sheet-tracking enum (`mounter/native.rs:392-495`), not the crate.

But that is **documented and deliberate**, not an oversight. `MAX_PENDING_OPS`
(`scion-router/src/lib.rs:610`) says in as many words: "Native ops kept for a host that may ask
for them. Most apps never do, and the oldest of theirs go." `docs.rs:243` tells app authors the
same thing — that these ops "carry no content: they do not present your screen", and that iOS
ignores the push and the pop. Routing is meant to happen inside Scion's own view tree, from
`router.select_current()`. **The device confirms exactly that design** (§4: push and pop mount
nothing; the sheet is logged and Rust draws it).

So the probe had to queue the ops itself, from the root builder, to exercise the Java path at all.
That is a property of my fixture, not a bug in routing.

The one thing here that is a genuine reach limit, and is narrow: in a *packaged* mobile app the
host owns the `Runtime` (`jni_bridge.rs` creates it in `nativeInit`), and `UiContext` exposes no
accessor for `&mut Runtime`, so an app that did want the native ops has no documented place to
call `flush_to_runtime` from. It is reachable from a dev-host or a test, which is where every
existing caller is.

## 5. Insets and the IME — **the mechanism passes, the magnitude fails**

Safe-area injection is **passed** and exact: with no keyboard the `Screen`'s content child is
`0,136-1080,2208`, i.e. 136 px of top inset (49.45 dp status bar) and 132 px of bottom (48 dp
navigation bar), both injected into `Style.padding` as documented.

The API 36 IME path **works** — the inset is real, non-zero, and reaches taffy:

| | content child (parent-relative) | bottom padding |
|---|---|---|
| keyboard hidden | `0,136-1080,2208` | 132 px |
| keyboard shown | `0,136-1080,1858` | 482 px |

But the amount is wrong. With `mInputShown=true` the system's own inset source is
`type=ime frame=[0,1428][1080,2340]` — **912 px** — while the host padded by only **482 px**. The
content's bottom edge is at y 1858 and the keyboard's top edge at y 1428, so **430 px (156 dp) of
the screen sits behind the keyboard** while typing.

- **Reproducible**, not an animation artifact: dismissed and re-shown with an 8 s settle, the
  content child returned to `0,136-1080,1858` both times.
- `ScionHost.java:692` computes `keyboardHeightDp = ime.bottom / density` from the insets
  delivered to `rootView`. That yields 482 px here against the display's 912 px.
- **Cause: inconclusive.** Candidates are `windowSoftInputMode="adjustResize"` interacting with
  the edge-to-edge window on API 35+, and the second listener
  (`ScionHost.java:192-199`) re-notifying the viewport from a layout change without re-reading
  insets. I did not isolate it and am not guessing.

### A second, separate defect found while checking the above: a component's keyboard padding goes stale

App code *can* read the keyboard height — `cx.viewport()` (`runtime.rs:2580`) returns the whole
`Viewport`, and the probe's readout showing `kb=0.0` is a correct build-time snapshot. **But
reading it does not make the node react to it.**

`Runtime::set_viewport` re-dirties a node only when `node.is_viewport_responsive()`
(`runtime.rs:877`), and that is true only for a node with explicit `responsive_rules`, a
`fluid_font_size`/`fluid_padding`/`fluid_gap`, or an `AdaptiveStack` (`node.rs:815-821`). Calling
`cx.viewport()` in a builder marks nothing. `set_viewport` does set `layout_dirty`, but a layout
pass re-resolves the *existing* node's style — it does not re-run the builder closure — so a
padding literal computed from `keyboard_height` keeps whatever value it had when the node was
built.

Scion's own chat composer has exactly this shape. `scion-ui/src/composer.rs:44` computes
`bottom_pad = vp.keyboard_height.max(...)` and applies it at `:171` as a plain `bottom:` padding;
the file contains **zero** responsive rules, fluid values or adaptive stacks. So its keyboard
avoidance never activates on the keyboard opening — only incidentally, when some signal the
composer reads changes and rebuilds it anyway (typing does that, the first keyboard open does
not).

This is distinct from the `Screen`-level avoidance above, which runs inside the layout engine
(`node.rs:141`, `avoid_keyboard(KeyboardBehavior::PadBottom)`) and does work. The defect is in
reading `keyboard_height` from component code, which is the documented accessor and which
`scion-ui` itself uses.

**Verified by reading only** — I did not build a device case for it, because the fix is not mine
and the two call sites are unambiguous.

## 6. Secure storage on the real Keystore — **passed**

P5 changed Android `set`/`delete` to `commit()` and tested on a desktop JVM with a stand-in
Keystore. On the device, with the real AES-256-GCM key in the Android Keystore over a private
`SharedPreferences` file:

- in-process: `set=Ok(()) get=Ok(Some("kept-across-restart"))`
- **across a real process restart**: `am force-stop`, relaunch (pid **14569 → 16111**), and the
  value read at build time was `store: read kept-across-restart`.

The carried limitation is confirmed and **not** fixed here: `delete` cannot report a failed write
because its JNI signature returns `void`.

## 7. `.with_native_view` on Android — **passed**

The last audit called this iOS-only. It is not, in this tree: `jni_bridge.rs:897` calls
`run_native_view_hooks`, which hands each hooked node a `Global<JObject<'static>>` at
`jni_bridge.rs:926`. The probe's hook on its `platform_view` reported **`hooks=1`** — observed
firing on a runtime, which is the tier above the three workstreams who found the call site by reading.

The live doc is already right: `AGENTS.md:124` (and `CLAUDE.md`, which is a symlink to it) says
"At fe66e23 scion-android never called the hooks; since `f2fc48e` it does", corrected at
`4c84e0f`. The stale "never calls the hooks" wording is the snapshot quoted in my brief, not the
file. What is added here is the tier above the host tests that commit cites: **observed firing on
a device**. The current call site is `jni_bridge.rs:897`, slightly off the `:911` the doc cites.

Separately, `cx.platform_view` logged `W/Scion: no platform view registered for slot 'probe.slot'`
— the documented cross-platform route reports an unregistered slot rather than failing silently.
That is the right shape, and the contrast with §8 is the point.

---

## 8. The 37 silently-failing `sdk::*` calls — **the headline**

P6 proved every Android backend's name and signature exists on both sides but could not prove a
Java body does what its name says. Seven were exercised on the device. They fall into three
groups, and the grouping is the finding.

### Worked, and confirmed from outside the process

| Call | Outcome | Independent witness |
|---|---|---|
| `clipboard::set_string` + `get_string` | **passed** | round-trip through Android's `ClipboardManager`: `clip=roundtrip` |
| `device::info` | **passed** | `Android/unknown/Android SDK built for arm64`, `os=16`, `loc=en-US`, all matching `getprop`; `is_physical_device=false` correctly identifies the emulator |
| `device::battery` | **passed** | `batt=1.00`, agreeing with `dumpsys battery` |
| `system_ui::set_keep_awake(true)` | **passed** | `fl=KEEP_SCREEN_ON` on the probe's **own** window in `dumpsys window` |
| `push::permission_status` | **passed** | returns `Denied`, which is the truth — see below |

### Failed, silently

| Call | Outcome | Evidence |
|---|---|---|
| `haptics::impact(Heavy)` | **failed, reported as success** | Rust reported `haptic=sent`; `dumpsys vibrator_manager` "Recent vibrations" is **empty** before and after. `scionVibrate` (`ScionHost.java:1075-1104`) calls `vibrator.vibrate(...)` with **no try/catch**, so the missing-permission `SecurityException` is dropped by `let _ = with_host(..)` |
| `network::status()` | **failed, with a confidently wrong value** | returned `is_connected: false, kind: None`. `dumpsys connectivity` reports `Active default network: 111`, and that network's own capability string is `INTERNET&NOT_RESTRICTED&TRUSTED&NOT_VPN&VALIDATED&…` — so the answer `scionNetworkConnected()` is written to compute is **`true`**, and `VALIDATED` means Android itself has confirmed reachability. `ScionHost.java:1253` calls `getActiveNetwork()`, which needs `ACCESS_NETWORK_STATE`; without it the capabilities come back `null` and the backend reports a plausible `false` rather than "cannot tell" |

`network::status` is the worse of the two. `haptics::impact` returns `()` and so can only be
silent; `network::status` returns a value and returns the **wrong** one, which no caller can
distinguish from a real answer.

### Why: the permission comes from `scion.toml`, not from the Cargo feature

The probe, as installed, declares `INTERNET`, `CAMERA`, `RECORD_AUDIO` and nothing else
(`dumpsys package`, and `aapt2 dump permissions`). It has no `VIBRATE`, no `POST_NOTIFICATIONS`,
no `ACCESS_NETWORK_STATE` — which is why both calls above failed.

`scion ship` *does* declare them, and correctly. `sdk_modules.rs:480 sdk_manifests` turns each
enabled module into a synthetic `PluginManifest` carrying `android_permissions` as
`AndroidPluginConfig.permissions` (`:404`); `plugin.rs:643` folds those into
`discover_app_plugins`; `merge_android_manifest` (`plugin.rs:874,889-896`) emits each as a
`<uses-permission>` **before `<application>`**, which is the right place. I checked the whole path
and it is sound.

**But it is gated on `scion.toml`'s `[sdk] enabled` list, not on the Cargo feature.**
`enabled_modules` (`:459`) reads only `sdk.enabled`. So an app has **two independent switches**:

| Switch | What it does | If it is the only one set |
|---|---|---|
| Cargo feature `sdk-haptics` | compiles the Rust backend, so the call exists and returns | the call reaches Java, hits the undeclared permission, and **fails silently** |
| `scion.toml` `[sdk] enabled = ["haptics"]` | declares the permission in the manifest | the permission is granted and the call has no backend |

`scion sdk add` sets both and the supported route stays consistent. A hand-edited `Cargo.toml`
does not — which is exactly what `examples/android-contract-probe/Cargo.toml` has, and it is how
the two failures above were produced. **The defect is not the missing merge; it is that the
disagreement is undetectable at runtime.** `sdk::haptics::impact` returns `()` and
`sdk::network::status` returns a confident wrong value, so neither an app nor a test can tell a
feature-without-declaration build from a working one.

The one gate that could catch it opts out in precisely that case. SCION021
(`check.rs:595 check_sdk_consistency`) validates that every enabled module name is real and that no
`[sdk.usage]` key is dead, but it never compares `sdk.enabled` against the app's Cargo features —
and when `[sdk]` is empty it returns `Skip::NothingToCheck` (`:602-604`) and reports nothing at
all. An app with all seven `sdk-*` features on and no `[sdk]` block, which is the probe, passes
`scion check` silently and then fails silently on the device.

**Correcting myself twice here.** I first told the coordinator the gap was
`scripts/package-android-apk.sh` not merging permissions the way `scion ship` does; I then
"corrected" that to `scion ship` never merging them at all, having grepped for
`android_permissions` consumers and missed that `sdk_manifests` is where the field is read. The
first statement was right about `scion ship` and the second was wrong. The accurate version is
the table above.

### A14's inference: **confirmed, and it is a hard build failure**

`sdk-browser` is the one module with a non-empty `android_queries` (`sdk_modules.rs:310`), and its
value is a bare `<intent>…</intent>` with no enclosing `<queries>`. `manifests_for:405` maps
`android_queries` onto `AndroidPluginConfig.activities`, and `merge_android_manifest`
(`plugin.rs:897-904`) inserts those immediately **before `</application>`** — i.e. inside
`<application>`, where `<intent>` is not a valid element. A `<queries>` block is only ever valid as
a direct child of `<manifest>`, and none is emitted.

Verified against the real toolchain rather than inferred — `aapt2 link` on the two manifests:

```
as-shipped (<intent> inside <application>):
  exit=1
  error: unexpected element <intent> found in <manifest><application>.
correct (<intent> inside <queries>, child of <manifest>):
  exit=0
```

So enabling `sdk-browser` in `scion.toml` **breaks Android packaging outright**. That is more
severe than A14 proposed and the opposite of what I reported earlier: I had concluded the field
was inert because my grep for `android_queries` found no consumer, missing the same
`manifests_for` mapping. No test covers the `activities` placement (`plugin_tests.rs` has no
`<intent>` or `queries` case), which is why it survives.

- `CAMERA` and `RECORD_AUDIO` reaching an app that uses neither is **confirmed** from `aapt2 dump
  permissions` on the probe — they come from the template manifest. A3's to fix.

---

## Not executed, and why

Named rather than omitted, per the 08.4 directive.

| | Why |
|---|---|
| Exact geometry re-measurement with the device's real insets | The fixture assumed a 17.45 dp bottom inset; the device reports 48 dp. Needs one `cargo test -p android-contract-probe` to regenerate, held behind P9's gate window. 21/29 already match exactly and the three container mismatches are arithmetically accounted for (85 px = the inset difference) |
| `ValueChanged` / `TextChanged` / `Submit` round-trips to Rust | The probe had no node downstream of its bound signals. `probe.readout.bound` has been added for this and needs one packaging run |
| The **granted**-permission path for haptics, push and network | `SCION_APK_PERMISSIONS` was added to `scripts/package-android-apk.sh` for exactly this: repackage with the three permissions and re-run, so the permission is the only variable. Held behind the same window |
| Camera, photos, media-library, location, biometrics, document-picker | **unsupported** on this emulator, or need hardware/user interaction |
| `sdk::push::schedule_local` posting a visible notification | **blocked** by the missing `POST_NOTIFICATIONS`; `permission_status()` correctly reports `Denied` first |
| Anything on a physical device | No physical Android hardware was available. All of the above is **emulator** evidence |
| Frame timing or any performance number | Out of scope by instruction; B3 owns it and an emulator cannot support it |

## Corrections to the brief and to the docs

| Claim | Correction |
|---|---|
| `ScionViewMounter.java:1244-1286` is the widget mapping | It is at **1301-1445** |
| `ScionViewMounter.java:4261-4288` is route handling | `setAccessibility` is at **4272**, `pushRoute` at **4537**; `PresentSheet`'s log is at **1032** |
| Temurin 21 is at `/Library/Java/JavaVirtualMachines/temurin-21*` | It is at **`~/Library/Java/JavaVirtualMachines/jdk-21.0.13+9-x64`**. `/Library/...` holds only Zulu 26, which does SIGBUS on `java -version` as described |
| `scion-android` never calls `Runtime::invoke_native_view_hooks` (CLAUDE.md) | Stale: `jni_bridge.rs:897,926`. Observed firing |
| "`FrameLayout` for containers … `ScrollView`" | The contract is more precise than the brief and the device matches the contract: the mounter's own `ScionFrameLayout`, `VerticalScroll`, `Bar`, `Slider`, `Toggle` subclasses |

## P2-finish (2026-12-29, emulator tier)

The runs P2 listed under *Not executed*, done on the same emulator (`scion_accept_api36`, API 36)
and written up afterwards from the files in [`p2-finish/`](p2-finish/). Where this section and the
text above disagree, this one is later. Outcomes: passed, failed, unsupported, not executed,
blocked, inconclusive. Nothing here is device acceptance, and no timing is reported.

**Provenance.** The three `sdk-*` runs each pulled the installed APK back and hashed it. All three
carry the dex `09d359fe…8f6b`, equal to `scion.lock`, and the same `.so` (`8b484ebb…900b`). The
undeclared APK is `c0f4fae5…cde5`; the declared and granted runs used one APK, `418a21be…9e7d`. So
between undeclared and declared, only the packaging differs. `mount.log` and `events.log` record no
hash. They started within 90 seconds of `sdk-granted` and show the new `probe.readout.bound` node,
so they are the same build by inference, not by a recorded hash.

### 1. The permission ladder

"Rust said" is the probe's readout. "The system did" is `dumpsys`, before and after the tap.

| Call | Stage | Rust said | The system did | Outcome |
|---|---|---|---|---|
| `haptics::impact(Heavy)` | undeclared | returned `()` | no new entry in the vibrator log | **failed**, silently |
| | declared | returned `()` | one new 35 ms entry for the probe, `finished` | **passed** |
| | granted | returned `()` | one more such entry | **passed** |
| `push::schedule_local` | undeclared | `Ok(())` | no posted notification | **failed**, reported as success |
| | declared, not granted | `Ok(())` | no posted notification | **failed**, reported as success |
| | granted | `Ok(())` | `NotificationRecord` id 4242, title `Scion probe` | **passed** |
| `network::status().is_connected` | undeclared | `false` | default network 112 is active | **failed**, wrong value |
| | declared | `true` | default network 112 is active | **passed** |
| | granted | `true` | default network 112 is active | **passed** |
| `network::status().kind` | declared, granted | `Wifi` | transport not recorded | **inconclusive** |

P2's finding is **confirmed** for all three calls, with three refinements:

- **Declaring is not enough for notifications.** `POST_NOTIFICATIONS` is a runtime permission, so
  the declared APK still had `granted=false`, and `schedule_local` still returned `Ok(())` with
  nothing posted. `permission_status()` told the truth each time (`Denied`, `Denied`, `Granted`),
  so an app can ask first, but the `Ok(())` alone means only that the Java call returned.
- **Only `schedule_local` reports success as such.** `haptics::impact` returns `()`; `haptic=sent`
  in the readout is a string the probe writes itself. `network::status` returns a wrong value.
- **For haptics and network, "granted" adds nothing to "declared".** `VIBRATE` and
  `ACCESS_NETWORK_STATE` were already `granted=true` on install, and `pm grant VIBRATE` was refused
  as "not a changeable permission type" (`sdk-granted.log`).

Limits. The vibrator log starts with two entries at 14:51 and 14:52, left by `first-run/`; the
outcomes above count only what each tap added. The notification was read from `dumpsys`, not seen
on screen. `kind` was `Wifi` here but `Cellular` in `first-run/sdk-declared.log`, both under
network id 112, and no file says which was right. None of these logs contains the
`SecurityException` that §8 names as the haptics mechanism, so that part still rests on reading
the code.

`first-run/` is kept. Its undeclared and granted runs lost the readouts because `uiautomator`
returned no tree, and one attempt died on a broken Python `pyexpat`. What the system did in it
agrees with the table.

### 2. Bound-signal round trips

Each action was injected with `adb shell input`, then the signals were read back from
`probe.readout.bound` (`events.log`, `events-report.json`).

| Event | Action | Signal in Rust | Outcome |
|---|---|---|---|
| `Switch` `ValueChanged` | tap, tap again | `true` → `false` → `true` | **passed** |
| `Slider` `ValueChanged` | drag from 50% to 90% of its width | `50.0` → `95.8` | **passed** |
| `TextInput` `TextChanged` | type `42` | `"probe"` → `"probe42"` | **passed** |
| `TextInput` `Submit` | Enter | submits `0` → `1` | **passed** |
| `RichTextInput` `TextChanged` | type `99` | `"rich"` → `"rich99"` | **passed** |
| Text composed by an on-screen keyboard | none sent | | **not executed** |
| `RichTextInput` `Submit` | no handler in the probe | | **not executed** |

No action changed a signal it was not aimed at. This closes the two *not-executed* rows of §3, and
the `Slider` *inconclusive* row as far as its events go. Whether 95.8 is the right value for that
drag was not checked.

### 3. Geometry with the real insets — **29/29 classes, 24/29 sizes, 17/29 frames exact**

`expected.txt` was regenerated with 136 px at the top and 132 px at the bottom. It now has **30**
nodes, because `probe.readout.bound` was added after P2's run. Both runs below are scored the same
way, on parent-relative frames, with the scrollers' inserted content views left out.

| Measure | P2's run, old insets | This run, same 29 nodes | This run, all 30 |
|---|---|---|---|
| Java class | 29/29 | 29/29 | 30/30 |
| Width and height | **21/29** | **24/29** | 24/30 |
| Whole frame, within 1 px | 16/29 | 19/29 | 19/30 |
| Whole frame, exact | 14/29 | **17/29** | 17/30 |

**P2's "21/29 exactly" is the width-and-height row.** It does not count position; on whole frames
that run was 14/29 exact. Like for like, the change is 21 → 24. The first column was recomputed
from the committed `mount-view-tree.json` and `expected.txt`, because P2's own `mount-report.json`
matched nodes one place out after the first scroller and says 5 passed.

| Nodes | Difference | Outcome |
|---|---|---|
| `probe.root`, `probe.column`, `probe.readouts` | none; the 85 px was the fixture's inset | **passed** |
| 16 other nodes | at most 1 px | **passed** |
| `probe.switch` | y −22, height +44: the 48 dp touch height of §2 | **failed** |
| `probe.readout.viewport`, `.sdk`, `.store`, `.bound`, `probe.measured` | height −35, −2, −2, −4, −87: no stated height, so Android's text measurer and the mock differ | **failed** against the fixture |
| The five `probe.btn.*` | size exact, y −129: they sit below those five texts, whose heights are 130 px less in total | **failed** against the fixture |

So the inset explanation holds, and the only host override is still the `Switch`. The other ten
cannot match a mock text measurer, so they show nothing wrong in the host. The accessibility
channel passes 12 of 30; it reports clipped bounds, and gives no node for `probe.web_view`
(**inconclusive**, as in §3).

### 4. What `webview-paints-outside.png` shows

A 323x700 screenshot, clock 2:53. The whole screen is light grey, although the probe sets dark
backgrounds (`0x12161A`, `0x1B2026`).

- **Not visible:** every node that comes before the `WebView` in the left column, from `probe.text`
  to `probe.shimmer`. The view tree of the later mount run lists them all at their usual frames.
- **Visible in the `WebView`'s own frame:** the lower part of a grey icon, cut off at the frame's
  top edge, and the words "This domain is for".
- **Visible after it:** the `rich` field, the slider, the switch, a sliver of the spinner, and the
  right-hand column, whose light text is barely readable on the grey.

| Question | Outcome |
|---|---|
| The probe's backgrounds and the rows before the `WebView` are visible | **failed** in this image |
| The `WebView` rendered page content | **passed**: page text is on screen. §3 had the load as *inconclusive* |
| The `WebView` is what covers the rest, as the file name says | **inconclusive**: one image, no run without the `WebView`, and no log of how it was taken |

### Still open

| | Outcome |
|---|---|
| The cause of the grey screen in §4 | **inconclusive** |
| `network::status().kind` against the system's transport | **inconclusive** |
| The IME inset shortfall of §5 | **inconclusive**; not part of these runs |
| Anything on a physical device | **not executed** |

The `sdk-*` stage driver that wrote these logs is not in the repository. The pieces are:
`SCION_APK_PERMISSIONS` in `scripts/package-android-apk.sh` for packaging, and `--do` in
`scripts/android-contract-probe.py` for the taps.
