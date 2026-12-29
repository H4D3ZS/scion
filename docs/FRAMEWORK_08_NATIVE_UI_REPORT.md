# FRAMEWORK-08 — Native Platform UI Integration

Governing principle: **native-first, custom where necessary. Leverage the operating system instead
of reinventing capabilities it already provides.**

Status: **IN PROGRESS**. Every row below is read off the source it cites. Sections fill as each
priority closes; nothing here is a plan presented as a result.

Production readiness remains **NO-GO** until physical-device and distribution acceptance
(`docs/STABILITY_03_REPORT.md`, `docs/SIGNING_READINESS.md`).

Scope note: this supersedes the earlier "Liquid Glass / advanced materials" framing. Scion does
**not** recreate Liquid Glass, build a glass shader engine, or simulate system controls. It calls
the platform APIs.

---

## 1. P0 — Native UI audit

### 1.1 Method

The audit is split across six source-grounded passes, each written to its own file so the findings
stay traceable:

| Pass | File |
|---|---|
| iOS UIKit coverage | `docs/evidence/framework-08/audit/ios-native.md` |
| Android platform coverage | `docs/evidence/framework-08/audit/android-native.md` |
| Navigation ownership | `docs/evidence/framework-08/audit/navigation.md` |
| `scion-ui` component catalogue | `docs/evidence/framework-08/audit/components.md` |
| Framework crate boundaries | `docs/evidence/framework-08/audit/framework-boundaries.md` |
| Repository quality | `docs/evidence/framework-08/audit/repo-quality.md` |

Every component is classified as exactly one of **NATIVE-BACKED**, **PARTIALLY-NATIVE**,
**CUSTOM**, **MISSING-NATIVE-INTEGRATION**, or **UNVERIFIED** where the source does not settle it.

### 1.2 Where visual and structural decisions are made

One pipeline, three stages, and three channels into the hosts. Anything added must travel an
existing channel rather than open a fourth.

1. **`scion-core`** owns per-node state (`BackgroundStyle`, `src/node.rs:496`; `SurfaceStyle`,
   `src/surface.rs:249`) and emits it as `MutationOp` — 42 variants in `src/mutation.rs`.
2. **`scion-layout`** owns geometry only (taffy) plus the motion queue (`src/motion.rs`). It makes
   no colour decisions.
3. The hosts turn ops into native view state: `crates/scion-ios/src/mounter.rs`,
   `crates/scion-android/src/pack.rs` → `templates/android-runner/.../ScionViewMounter.java`,
   `crates/scion-web/src/dom.rs` + `src/surface.js`.

The three channels:

- **`MutationOp`** — the explicit wire.
- **Semantic `tag`s** — the hosts read `node.tag` straight off the arena (they are in-process with
  it), which is how `scion:glass` reaches `scion-ios` with no new core enum variant
  (`crates/scion-ui/src/chrome.rs:14` → `crates/scion-ios/src/mounter.rs:659`). This is the
  established seam for "mount this node as a different native class", and it is how native-backed
  components should be requested.
- **The motion channel** (`scion-core/src/motion_wire.rs`) — how shader and animation intent reach
  the hosts without a per-frame Rust tick.

### 1.3 Widget primitives: what already mounts a real OS view

Read from `create_view` in `crates/scion-ios/src/mounter.rs:1333-1440` and `createView` in
`templates/android-runner/src/dev/scion/runner/ScionViewMounter.java:1226-1365`.

| `WidgetKind` | iOS class | Android class | Class |
|---|---|---|---|
| `Screen`, `View` | `UIView` | `ScionFrameLayout` (`FrameLayout`) | NATIVE-BACKED |
| `Text` | `ScionTextView` — **not** `UILabel`; UIKit's own text stack (`NSAttributedString`/CoreText) rasterized off-thread into `layer.contents`, with a real `UILabel` hosted for rich text (`mounter/async_text.rs:1-24`) | `TextView` | PARTIALLY-NATIVE — native text stack and native accessibility element, stock view replaced for a measured reason |
| `Button` | `ScionButton` (`UIButton` subclass) | `android.widget.Button` | PARTIALLY-NATIVE — no `UIButton.Configuration`, styling is all Scion's |
| `TextInput` | `UITextField` (`UITextView` when multiline) | `EditText` | NATIVE-BACKED |
| `RichTextInput` | `UITextView` | `EditText` | NATIVE-BACKED |
| `ScrollView` | `ScionScrollView` (`UIScrollView`) | `VerticalScroll` / `HorizontalScroll` | NATIVE-BACKED |
| `LazyList` | `ScionScrollView` — **not** `UICollectionView` | `ScrollView` — **not** `RecyclerView` | PARTIALLY-NATIVE — virtualization is Rust-side (`scion-ui/src/virtualize.rs`); no native cell recycling |
| `Image` | `UIImageView` | `ImageView` | NATIVE-BACKED |
| `ProgressBar` | `UIProgressView` | `ProgressBar` | NATIVE-BACKED |
| `Slider` | `UISlider` (`mounter/control.rs:21`) | `SeekBar` (`ScionControls.slider`) | NATIVE-BACKED |
| `Switch` | `UISwitch` (`mounter/control.rs:21`) | `Switch` (`ScionControls.toggle`) | NATIVE-BACKED |
| `Spinner` | `UIActivityIndicatorView` (`mounter/control.rs:20`) | `ProgressBar` (indeterminate) | NATIVE-BACKED |
| `WebView` | `WKWebView` | `WebView` | NATIVE-BACKED |
| `MetalSurface` | `ScionMetalView` (`CAMetalLayer`) | `SurfaceView` | NATIVE-BACKED |
| `PlatformView` | `UIView` container | `ScionFrameLayout` | NATIVE-BACKED (escape hatch) |
| `Shimmer` | `ScionShimmerView` (`CAGradientLayer`) | `FrameLayout` + animator | CUSTOM (no native equivalent) |

Native *behaviours* already wired, not re-implemented: `UIRefreshControl` pull-to-refresh
(`mounter.rs:2785`), `secureTextEntry` (`mounter.rs:2366`), `UISheetPresentationController` with
detents and grabber (`mounter.rs:2211-2232`), keyboard / Dynamic Type / dark-mode observers
(`crates/scion-ios/src/observers.rs`), `UIScrollView` paging via the `scion:paged` tag
(`mounter.rs:1375`), directional scroll lock, RTL semantic content attribute.

**The gap is not in the primitives — it is in the chrome.** Every primitive that UIKit and the
Android framework offer as a plain widget is already a real OS view. What Scion draws itself is
everything *around* them: navigation bars, tab bars, toolbars, search, menus, pickers, alerts and
sheets. That is where P1–P3 apply.

### 1.4 Verified native API availability (iOS)

Checked directly against the pinned bindings at
`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/objc2-ui-kit-0.3.2/src/generated/`. objc2
emits `objc_msgSend`, so a bound symbol compiles against any SDK and must be **runtime**-gated. The
established gating pattern in this repo is a class lookup — `AnyClass::get(c"UIGlassEffect")`
(`crates/scion-ios/src/mounter.rs:755`).

**Finding (DEFECTIVE): the deployment floor is three different numbers.**
`crates/scion-cli/src/ship.rs:1026` and `templates/ios-shell.app/Info.plist:24` say **15.0**;
`crates/scion-cli/src/store_audit.rs:20` accepts anything **≥ 13.0**; the cross-build default in
`crates/scion-cli/src/ios_deploy.rs:986` is **16.0**. Nothing reconciles them, so the real floor a
shipped app gets depends on which path built it. Availability gating must therefore assume the
lowest (13.0) until this is unified.

| API | Bound in 0.3.2 | Used today | Runtime gate to use |
|---|---|---|---|
| `UIGlassEffect` + `effectWithStyle:` | yes | yes (`mounter.rs:1604`) | class lookup |
| `UIGlassEffectStyle` | yes — **only** `Regular = 0`, `Clear = 1` | yes | — |
| `UIGlassEffect.setInteractive:` | yes | yes, hard-coded `true` (`mounter.rs:1605`) | — |
| `UIGlassEffect.setTintColor:` | yes | yes, node fill at 65% (`mounter.rs:2428`) | — |
| `UIGlassContainerEffect` + `spacing` | yes | **no** | class lookup |
| `UIButtonConfiguration.glassButtonConfiguration` | yes | **no** | `respondsToSelector:` |
| `…prominentGlassButtonConfiguration` | yes | **no** | `respondsToSelector:` |
| `…tintedGlassButtonConfiguration` | yes | **no** | `respondsToSelector:` |
| `…clearGlassButtonConfiguration` | yes | **no** | `respondsToSelector:` |
| `…prominentClearGlassButtonConfiguration` | yes | **no** | `respondsToSelector:` |
| `UIScrollEdgeElementContainerInteraction` | yes | **no** | class lookup |
| `UICornerConfiguration` / `UICornerRadius` | yes | yes | class lookup |
| `UIBlurEffect` + 4 system materials | yes | yes (`mounter.rs:1612-1617`) | always available |
| `UINavigationController` | yes | yes — **host/shell only** (`mounter.rs:562`, `app.rs:1129`) | — |
| `UISheetPresentationControllerDetent` | yes | yes | class lookup |

Explicitly out of scope until the bindings catch up: any `UIGlassEffectStyle` beyond
regular/clear, and any `UIVisualEffectView` morphing API.

### 1.5 Proven defect in the existing glass path

`create_glass_view` (`crates/scion-ios/src/mounter.rs:1595-1629`) selects
`UIGlassEffectStyle::Clear` for `GlassBlur::Clear` and `Regular` for everything else. `GlassBlur`
declares four materials (`crates/scion-ui/src/chrome.rs:26-35`), so **`Thin` and `Thick` collapse
into `Regular` on iOS 26 while remaining distinct on iOS 16–25** (`SystemThinMaterial` /
`SystemThickMaterial`). Fidelity degrades as the OS gets newer. `UIGlassEffectStyle` genuinely has
only two cases, so closing this means differentiating by tint and shape, not by a third style.

Secondary: glass is unconditionally `interactive` — correct for a dock, wrong for a static header.

### 1.6 Supporting evidence — the box model is already complete

Recorded because P1–P3 must not re-implement any of it. All of this lands on all three hosts
through `SetBackground` and `SetSurface`:

| Capability | core | iOS | Android | Web |
|---|---|---|---|---|
| Fill with alpha | `BackgroundStyle.fill` (`0xRRGGBBAA`) | yes | yes | yes |
| Node opacity | `SetVisibility { opacity }` | yes | yes | yes |
| Corner radius, per-corner set | `Corners` bit set | `CALayer` corner mask; `UICornerConfiguration` only for uniform/capsule glass | `PathDrawable` | `cornerCss` |
| Continuous ("squircle") corners | no core flag | yes (`UICornerRadius`) | no | no |
| Border | `BackgroundStyle.border*` | yes | yes | yes |
| Drop shadow | `Shadow{colour,x,y,blur,spread}` | yes | `ScionSurface` | `box-shadow` |
| Linear gradient (angle, n stops) | `GradientShape::Linear` | yes | `LinearGradient` | `linear-gradient` |
| Radial gradient (centre, reach) | `GradientShape::Radial` | yes | `RadialGradient` | `radial-gradient` |
| Live GPU shader | `Shader`, 4 presets | Metal | AGSL API 33+, 2-stop wash below | no |
| Native blur / glass | tag only | yes (see 1.5) | **ignored** | **ignored** |
| Reduce Motion | `HostIngress::set_reduce_motion` | yes | yes | yes |
| Reduce Transparency | **absent everywhere** | no | no | no |

The `scion:glass*` tag is honoured by `scion-ios` alone. Grepped across the whole tree, the only
non-iOS references are its declaration in `scion-ui/src/chrome.rs` and one negative assertion in
`crates/scion-layout/src/traits.rs:339`. On Android and web a glass-tagged node mounts as an
ordinary container and shows whatever fill it set — and `tab_dock` sets
`.background(theme.surface_elevated)`, fully opaque (`crates/scion-ui/src/components.rs:788`).
**That one line is the opaque navigation the brief calls out.**

### 1.7 Confirmed defects (iOS, Android, navigation passes)

Each proven from source at `6bed49e`; on-screen behaviour is marked UNVERIFIED until device
capture. Detail and citations in the three audit files.

**iOS**
1. Glass with any corner radius > 0 mounts as a **capsule**, because the shape is chosen while the
   view's height is still 0, and stays wrong until the background or density changes.
2. Per-corner radii are **ignored** on Liquid Glass.
3. Below iOS 26 the node's colour is ignored on glass, and the hairline has no dark variant.
4. `Thin` and `Thick` collapse into `Regular` on iOS 26 (see 1.5).
5. Native sheet dismissal by swipe is **not detected** — the mounter still believes the sheet is
   open. All detents below `0.85` collapse to `medium`.
6. `BottomSheet::mount` is a Rust overlay although its doc comment says native.
7. Text fields never set keyboard type, autocorrection or autofill content type.
8. `tintedGlassButtonConfiguration` is bound in objc2 but **absent from the iOS 26.2 SDK header** —
   it must be `respondsToSelector:`-gated, not assumed.

**Android**
9. The runner compiles against **`android.jar` only**. AndroidX, Material Components, AppCompat,
   ConstraintLayout and Compose are **not on the classpath**, so no `BottomNavigationView`,
   `MaterialToolbar`, `MaterialAlertDialogBuilder`, `MaterialDatePicker`, `Snackbar`,
   `NavigationRailView` or `BottomSheetBehavior` is reachable without adding a dependency.
   Platform equivalents (`android.app.AlertDialog`, `android.widget.Toast`,
   `android.app.DatePickerDialog`, `TabHost`) are.
10. `scion:glass` **never crosses JNI** — the tag is not in the wire at all, which is why Android
    ignores it. `RenderEffect` alone would not fix this: it blurs a view's own content, not what is
    behind it.
11. `with_native_view` hooks **never run on Android**, although `scion-core`'s documentation says
    they do.
12. `chrome.rs` promises a translucent Android surface that does not exist.
13. `Carousel` paging never turns on: Rust sets a tag, the Android side checks the test id.
14. `RenderEffect`, dynamic colour and `setLayerType` are unused. API floor is 24, target 36 —
    `RenderEffect` and dynamic colour need 31+, AGSL and `OnBackInvokedCallback` 33+, back-gesture
    progress 34+.

**Navigation — classified CUSTOM overall**
15. One Rust store, `RouterState` (`crates/scion-router/src/lib.rs:308`), owns tabs, back stacks,
    modals and the gate. `mount_with_tabs` builds only Rust-described containers.
16. `UINavigationController` is a **shell**: one root, hidden bar, used only to present sheets. The
    iOS mounter deliberately ignores `PushRoute`/`PopRoute` (`mounter.rs:1242-1247`), and
    `RouterHost` never flushes route ops outside tests and state restoration.
17. The iOS tab dock *is* a real `UIVisualEffectView`, but it sits over a flat opaque fill, so
    **there is nothing behind it to blur**.
18. Android keeps a **second back stack** in the runner that fills on restore; afterwards, back at
    a root screen is swallowed without telling the router.
19. Under `TransitionStyle::Ios` — which both Labs force — a modal route gets no back handling, so
    back would leave the app. Neither Lab presents a modal route today, so this is latent.
20. Pushing a screen from inside a modal brings the tab dock back.
21. `UITabBarController`, `UINavigationBar` appearance/large titles, `UIToolbar`,
    `UISearchController` and `UIContextMenuInteraction` have **zero matches** in the tree. Android
    predictive back and edge-to-edge insets are both in use.
22. Several comments and CLI docs still claim iOS pushes a view controller. They are wrong.

**Cross-cutting**
23. `ToggleSwitch` bypasses the native switch *and* reports itself to TalkBack as a button.

### 1.8 Bench and accessibility starting points

- `crates/scion-ui/src/bench.rs` already has a `GlassShaderScroll` scenario
  (`"glass_shader_scroll"`) that scrolls cards under glass — P7's harness starts from it, not from
  a blank file.
- **Reduce Transparency does not exist anywhere in the tree.** Reduce Motion is plumbed through
  `HostIngress` and honoured by all three hosts; transparency has no equivalent. Since the hosts
  already decide whether to mount an effect view, this belongs in the hosts, not in `Viewport` —
  no core API change, no break to the frozen API surface.

---

## 2. P0 — The component catalogue

Source: `docs/evidence/framework-08/audit/components.md` — 148 rows, each with `file:line`, the
native views it mounts, its iOS and Android equivalents and one classification. Every cited location
was machine-checked against its definition.

| Class | Rows |
|---|---:|
| CUSTOM | 65 |
| MISSING-NATIVE-INTEGRATION | 33 |
| NATIVE-BACKED | 26 |
| PARTIALLY-NATIVE | 24 |

### 2.1 Confirmed duplication of native capability

- **Two switches — real.** `toggle_switch` draws its own track and thumb and never uses the native
  `cx.switch`. It is also announced to assistive technology as a plain **button with no on/off
  state**, so the duplication costs accessibility as well as fidelity.
- **`ProgressBar` — half real.** `mount` uses the native bar; `mount_reactive` draws a second one.
- **Sheets, alerts, menus and pickers — real.** All are Scion-drawn. **No UIKit or Android dialog,
  menu or picker class appears anywhere in the repository.**
- **`bottom_sheet`** draws its own overlay. Only the router emits `PresentSheet`: iOS shows a real
  sheet for it, Android only **logs** it.
- **Not duplicates:** `sticky_bar`, `command_palette`.

### 2.2 Defects found while cataloguing

24. **Tags never reach Android.** Carousels do not snap to pages, accordion bodies are not clipped,
    and `tab_dock` has no glass — all one root cause, the tag never crossing JNI (see finding 10).
25. **`cx.lazy_list` renders no rows at all**: no iOS or Android host code calls its row builder.
    `virtual_list` is what actually works.
26. **`Button` the struct and `button()` the function differ**: the function mounts a native button,
    the struct mounts a tappable stack.
27. The native progress bar **ignores the accent colour** on both platforms.

### 2.3 Verdicts

**Keep custom** (no native equivalent exists, or total styling control is the point): charts,
skeletons, progress ring, avatars, one-time-code input, cards, toasts, and the recycled lists.

**Gain a native-backed alternative beside the existing custom one** — 16 entries ordered by value
against effort in the audit file. `toggle_switch` is first because it needs only a wrapper over the
`cx.switch` primitive that already exists.

---

## 3. What P0 concludes

1. **The primitives are already native.** Every plain widget UIKit and the Android framework offer is
   a real OS view. No new drawing primitive is needed, and the complete box model (fill with alpha,
   per-corner radii, borders, shadows, linear and radial gradients) already lands on all three hosts.
2. **The gap is the chrome, not the controls.** Navigation bars, tab bars, toolbars, search, menus,
   pickers, alerts and sheets are all Scion-drawn. That is where native-first work pays.
3. **Android's blocker is the wire, not the renderer.** `scion:glass` never crosses JNI, so no
   Android-side rendering work could honour it. `RenderEffect` would not fix it either — it blurs a
   view's own content, not what is behind it. Material Components are not even on the classpath
   (`android.jar` only), and the audit recommends against adding them.
4. **The tag channel is already the native-request seam** and it is broken on one host. Fixing tag
   delivery to Android repairs four separate symptoms at once (findings 10, 13, 24).
5. **Navigation is wholly Rust-owned** and has four latent state-desync defects already in the code
   (findings 15–20). Putting `UITabBarController`/`UINavigationController` underneath it is the
   largest and riskiest item in this milestone, and the audit names the double-ownership hazards.
6. **Accessibility is a precondition, not a polish step.** Reduce Transparency does not exist
   anywhere in the tree, and the most-used custom control misreports itself to screen readers.
