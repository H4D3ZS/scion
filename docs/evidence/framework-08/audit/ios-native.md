# iOS native UIKit coverage audit

- Commit `6bed49e`, branch `feat/scion-stability-04`. Source reading only: nothing was built, run or looked at on a device.
- Paths with no directory are under `crates/scion-ios/src/`. `ui/` is `crates/scion-ui/src/`, `core/` is `crates/scion-core/src/`.
- `gen/` is `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/objc2-ui-kit-0.3.2/src/generated/`.
- `SDK/` is `UIKit.framework/Headers/` in the installed iPhoneOS 26.2 SDK, used only for availability and documented contracts.

**Classes used in the tables**

| Class | Meaning here |
|---|---|
| NATIVE-BACKED | A stock UIKit/WebKit class, or a thin subclass of one, does the work |
| PARTIALLY-NATIVE | A UIKit object is mounted, but Scion replaces or leaves out part of what it provides |
| CUSTOM | Scion builds the component or behaviour itself |
| MISSING-NATIVE-INTEGRATION | The OS provides it, and Scion neither uses it nor replaces it |

## 1. Classification

### 1.1 Widget kinds

| `WidgetKind` | UIKit class created | Class | Source |
|---|---|---|---|
| Screen | `UIView` | NATIVE-BACKED | `mounter.rs:1345` |
| View | `UIView` | NATIVE-BACKED | `mounter.rs:1345` |
| View with a glass tag | `UIVisualEffectView` | PARTIALLY-NATIVE (section 6) | `mounter.rs:1339` |
| View that is an overlay | `ScionOverlayView: UIView` | CUSTOM (not a UIKit presentation) | `mounter.rs:1342` |
| Text | `ScionTextView: UIView`; rich text hosts a `UILabel` | PARTIALLY-NATIVE | `mounter.rs:1348` |
| Button | `ScionButton: UIButton` | PARTIALLY-NATIVE | `mounter.rs:1350` |
| TextInput, single line | `UITextField` | PARTIALLY-NATIVE (keyboard traits missing) | `mounter.rs:1365` |
| TextInput, multiline | `UITextView` | PARTIALLY-NATIVE (placeholder is Scion's) | `mounter/textview.rs:93` |
| RichTextInput | `UITextView` | NATIVE-BACKED | `mounter.rs:1422` |
| ScrollView | `ScionScrollView: UIScrollView` | NATIVE-BACKED | `mounter.rs:1376` |
| LazyList | `ScionScrollView: UIScrollView` | PARTIALLY-NATIVE (native scroll, custom recycling) | `mounter.rs:1375` |
| MetalSurface | `ScionMetalView: UIView` on `CAMetalLayer` | NATIVE-BACKED | `mounter.rs:1401` |
| Image | `UIImageView` | NATIVE-BACKED | `mounter.rs:1403` |
| ProgressBar | `UIProgressView` | PARTIALLY-NATIVE (indeterminate is a still bar at 0.5) | `mounter.rs:1409`, `mounter.rs:2739` |
| Shimmer | `ScionShimmerView: UIView` on `CAGradientLayer` | CUSTOM | `mounter.rs:1415` |
| WebView | `WKWebView` | NATIVE-BACKED | `embed.rs:177` |
| PlatformView | clipping `UIView` around the host's view | NATIVE-BACKED | `mounter.rs:1433` |
| Slider | `ScionSlider: UISlider` | NATIVE-BACKED | `mounter/control.rs:204` |
| Switch | `ScionSwitch: UISwitch` | NATIVE-BACKED | `mounter/control.rs:212` |
| Spinner | `UIActivityIndicatorView` | NATIVE-BACKED | `mounter/control.rs:218` |

### 1.2 Stock classes named in the brief

A search of `crates/`, `examples/` and `templates/` finds **no use** of any class below. The only mentions of `UICollectionView` are comments.

| Stock class | Bound in 0.3.2 | What Scion has instead | Class |
|---|---|---|---|
| `UINavigationBar` (titles, large titles, scroll-edge appearance) | bound, unused | `app_bar` `ui/components.rs:550`, `large_title_bar` `ui/components.rs:609`; the real bar is hidden at `app.rs:1328` | CUSTOM |
| `UITabBar`, `UITabBarController` | bound, unused | `tab_dock` `ui/components.rs:707`, `navigation_bar` `ui/kit/navigation_bar.rs:17` | CUSTOM |
| `UIToolbar` | bound, unused | no toolbar; nearest is `sticky_bar` `ui/components.rs:1110` | MISSING-NATIVE-INTEGRATION |
| `UISearchBar`, `UISearchController` | bound, unused | `SearchBar` `ui/components.rs:308` | CUSTOM |
| `UISegmentedControl` | bound, unused | `SegmentedControl` `ui/components.rs:2079` | CUSTOM |
| `UIStepper` | bound, unused | `stepper` `ui/components.rs:794` | CUSTOM |
| `UIDatePicker` | bound, unused | `date_picker_row` `ui/controls.rs:637`, `time_picker` `ui/controls.rs:748`, `calendar_picker` `ui/controls.rs:900` | CUSTOM |
| `UIPickerView` | bound, unused | `select_picker` `ui/controls.rs:401` (inline list, not a wheel) | CUSTOM |
| `UIAlertController` | bound, unused | `AlertDialog` `ui/components.rs:1928`, `action_sheet` `ui/controls.rs:60` | CUSTOM |
| `UIMenu` | bound, unused | `dropdown_menu` `ui/kit/popover.rs:98` | CUSTOM |
| `UIContextMenuInteraction` | bound, unused | none; long press only sends an event, `mounter.rs:2674` | MISSING-NATIVE-INTEGRATION |
| `UICollectionView` (for LazyList) | bound, unused | Scion's recycler, `ui/virtualize.rs:139` | CUSTOM |
| `UIPageControl` | bound, unused | dots drawn by `Carousel`, `ui/components.rs:2298` | CUSTOM |
| `UIScrollEdgeElementContainerInteraction` | bound, unused | none | MISSING-NATIVE-INTEGRATION |
| `UIGlassContainerEffect` | bound, unused | none | MISSING-NATIVE-INTEGRATION |
| `UIButton.Configuration` glass styles | bound, unused | none | MISSING-NATIVE-INTEGRATION |

### 1.3 Behaviours

| Behaviour | Class | Source |
|---|---|---|
| Pull to refresh | NATIVE-BACKED | `mounter/motion.rs:197`, `mounter.rs:2786` |
| Password masking | NATIVE-BACKED | `mounter.rs:2377` |
| Return key type, submit | NATIVE-BACKED | `mounter.rs:2759`, `mounter.rs:2584` |
| Keyboard type, autocorrection, content type (autofill) | MISSING-NATIVE-INTEGRATION | no setter anywhere in `crates/scion-ios/src` |
| Keyboard avoidance | PARTIALLY-NATIVE | `observers.rs:37`, `app.rs:918` |
| Scroll physics, bounce, paging | NATIVE-BACKED | `mounter.rs:1380`, `mounter.rs:1388` |
| Router sheet with detents | PARTIALLY-NATIVE | `mounter.rs:2214` |
| `BottomSheet::mount` | CUSTOM | `ui/components.rs:1800` |
| `UINavigationController` | PARTIALLY-NATIVE (hosts the root and presents sheets; bar hidden, never pushed) | `app.rs:1327`, `mounter.rs:2261` |
| Push/pop transitions and edge back | CUSTOM | `mounter.rs:1245`, `mounter/feedback.rs:424` |
| Row swipe actions | CUSTOM | `mounter/motion.rs:645` |
| Popover placement | CUSTOM | `mounter/feedback.rs:788` |
| Button press feedback | CUSTOM | `mounter.rs:201` |
| Haptics | NATIVE-BACKED | `mounter.rs:237` |
| Dynamic Type | PARTIALLY-NATIVE | `common.rs:57` |
| Dark mode, Reduce Motion | NATIVE-BACKED | `observers.rs:197`, `observers.rs:74` |
| Reduce Transparency | MISSING-NATIVE-INTEGRATION | no reference in `crates/scion-ios/src` |
| VoiceOver traits, modal, escape | NATIVE-BACKED | `mounter/control.rs:330`, `mounter/backdrop.rs:100` |
| Blur and Liquid Glass | PARTIALLY-NATIVE | `mounter.rs:1595` |

## 2. Subclasses used instead of stock classes

| Subclass | Reason given in the source | Source |
|---|---|---|
| `ScionTextView: UIView` | A `UILabel` lays out and redraws on the main thread. The doc comment reports 16-23 ms of a 16.7 ms frame on an A12 for a 20-50 label theme switch | `mounter/async_text.rs:58` |
| `ScionButton: UIButton` | Restyling `titleLabel` cost about 0.4 ms per visible button on an A12, so the title is a `ScionTextView` | `mounter/button.rs:34` |
| `ScionScrollView: UIScrollView` | Lets a drag that starts on a button or text field scroll, and leaves touches to a host-first platform view | `embed.rs:119` |
| `ScionSlider: UISlider` | VoiceOver moves a slider by a tenth of its range, which a larger step would snap back from | `mounter/control.rs:36` |
| `ScionSwitch: UISwitch` | A switch is lower than a finger, so its touch area is grown to 44 pt | `mounter/control.rs:79` |
| `ScionOverlayView: UIView` | `accessibilityPerformEscape`, so the VoiceOver scrub dismisses | `mounter/backdrop.rs:89` |
| `ScionMetalView: UIView` | `layerClass` returns `CAMetalLayer` | `mounter.rs:64` |
| `ScionShimmerView: UIView` | `layerClass` returns `CAGradientLayer`, with a repeating sweep | `mounter.rs:88` |
| `ScionNavigationController: UINavigationController` | Leaves the status bar to the root controller | `app.rs:1128` |

Details that affect fidelity:

- **Text.** Plain text is drawn into an image (`mounter/async_text.rs:207`) that becomes `layer.contents` (`mounter/async_text.rs:616`). Only rich text uses a real `UILabel` (`mounter/async_text.rs:440`). The comment at `core/mutation.rs:19`, which says `UILabel`, is out of date.
- **Button.** It is created with `initWithFrame:`, a custom-type button (`mounter/button.rs:74`). `UIButtonConfiguration` is never set.
- **TextInput.** The field has the `RoundedRect` border and a 10 pt spacer as its left view (`mounter.rs:1366`, `mounter.rs:1371`).
- **Shimmer.** Its greys are fixed at 0.85 and 0.95 white, with no dark variant (`mounter.rs:124`).

## 3. Behaviours in detail

### 3.1 Wired to the OS

| Behaviour | How | Source |
|---|---|---|
| Pull to refresh | `UIRefreshControl`, `ValueChanged` | `mounter/motion.rs:202` |
| Secure entry | KVC `secureTextEntry`, because the setter is forwarded dynamically | `mounter.rs:2371` |
| Return key | raw `objc_msgSend`, for the same reason | `mounter.rs:2780` |
| Keyboard frame | `UIKeyboardWillChangeFrameNotification` | `observers.rs:99` |
| Text size | `UIContentSizeCategoryDidChangeNotification` | `observers.rs:105` |
| Low Power Mode, Reduce Motion, memory warning | notifications | `observers.rs:111`, `observers.rs:117`, `observers.rs:123` |
| Traits, safe area, rotation | `UIViewController` overrides | `app.rs:1052`, `app.rs:1043`, `app.rs:1014` |
| Sheet | `UISheetPresentationController`, medium/large detents, grabber | `mounter.rs:2220` |
| Long press, tap | `UILongPressGestureRecognizer`, `UITapGestureRecognizer` | `mounter.rs:2686`, `mounter.rs:2617` |
| SF Symbols | `systemImageNamed:withConfiguration:` | `mounter.rs:2158` |
| Transitions on an op | `UIViewPropertyAnimator` | `mounter.rs:1945` |
| Share sheet (feature-gated) | `UIActivityViewController` | `sdk/share.rs:23` |
| Document picker (feature-gated) | `UIDocumentPickerViewController` | `sdk/document_picker.rs:119` |
| Photo picker (feature-gated) | `PHPickerViewController` | `sdk/photos.rs:199` |
| In-app browser (feature-gated) | `SFSafariViewController` | `platform_bridges.rs:107` |

### 3.2 Native wiring with proven gaps

- **Sheet detents collapse.** Every fraction at or above 0.85 becomes large and everything else medium (`mounter.rs:2229`), so `[0.4, 0.6]` gives two medium detents. `customDetentWithIdentifier:resolver:` is bound (`gen/UISheetPresentationController.rs:84`). It needs iOS 16 (`SDK/UISheetPresentationController.h:63`), above the 15.0 ship floor.
- **A swiped-away sheet is not noticed.** No presentation-controller delegate exists in `crates/scion-ios/src`. `sheet_host` is cleared only by `dismiss_sheet` (`mounter.rs:2270`), and while it is set the hosted node ignores new frames (`mounter.rs:1896`).
- **The sheet id is ignored.** The op's `sheet_id` is discarded (`mounter.rs:1249`), and the first node tagged `scion:sheet` is hosted (`mounter.rs:1650`).
- **The native sheet is opt-in.** The op reaches the host only through `flush_to_runtime` (`crates/scion-router/src/lib.rs:1313`), which nothing in `ui/` calls. `BottomSheet::mount` uses an overlay and a Rust-driven pan (`ui/components.rs:1800`, `ui/components.rs:1814`), although its doc comment says "Native detented bottom sheet" (`ui/components.rs:1723`).
- **Keyboard animation is not matched.** Only the end frame is read (`observers.rs:44`), never the duration or curve. The height becomes layout padding (`crates/scion-layout/src/style.rs:437`).
- **No interactive keyboard dismissal.** `keyboardDismissMode` is never set.
- **Text scale is a table.** Category names map to fixed multipliers (`common.rs:57`) and `UIFontMetrics` is not used.

### 3.3 Re-implemented in Rust

| Behaviour | Implementation | Source |
|---|---|---|
| Push/pop | `PushRoute`/`PopRoute` are logged as unsupported; `RouterHost` animates views | `mounter.rs:1246`, `ui/router_host.rs:220` |
| Edge back | `UIScreenEdgePanGestureRecognizer` on the left edge only, including in RTL | `mounter/feedback.rs:506` |
| Card dismissal | pan controller with its own thresholds | `mounter/feedback.rs:639` |
| Rubber band | pan controller | `mounter/feedback.rs:304` |
| Press state | scale and fade | `mounter.rs:201` |
| Ripple, bloom, compress | touch observer and layers | `mounter/feedback.rs:128` |
| Collapsing title | opacity from `scroll_y` | `ui/components.rs:643` |
| Parallax header | transform in the scroll delegate | `mounter.rs:484` |
| Swipe row | `ScionSwipeController` | `mounter/motion.rs:698` |
| Lists | fixed pool over `UIScrollView`; the reason for not using `UICollectionView` is stated | `ui/virtualize.rs:18` |
| Labelled toggle | `ToggleSwitch` draws a track and thumb although `cx.switch` mounts a `UISwitch` | `ui/components.rs:2399`, `core/runtime.rs:2915` |

`UpdateListItem` fills `list_slots` with plain views that are never added to a superview (`mounter.rs:1236`), so that native pool has no visible effect.

## 4. Binding check for `objc2-ui-kit` 0.3.2

- `Cargo.toml:50` asks for `0.3.2`, and `Cargo.lock:1995` resolves to it.
- **Nothing in the brief is unbound.** Every class below is bound and unused.
- The features are in the crate's default set, and `crates/scion-ios` does not turn defaults off (`crates/scion-ios/Cargo.toml:62`).

| Symbol path | Binding | Minimum iOS (SDK header) |
|---|---|---|
| `objc2_ui_kit::UINavigationBar` | `gen/UINavigationBar.rs:45` | 2.0 |
| `UINavigationBar::setPrefersLargeTitles` | `gen/UINavigationBar.rs:211` | 11.0 |
| `UINavigationBar::setScrollEdgeAppearance` | `gen/UINavigationBar.rs:431` | 13.0 |
| `objc2_ui_kit::UINavigationBarAppearance` | `gen/UINavigationBarAppearance.rs:16` | 13.0 |
| `objc2_ui_kit::UINavigationItem` | `gen/UINavigationItem.rs:184` | 2.0 |
| `objc2_ui_kit::UITabBar` | `gen/UITabBar.rs:43` | 2.0 |
| `objc2_ui_kit::UITabBarController` | `gen/UITabBarController.rs:82` | 2.0 |
| `UITabBarController::setTabs` | `gen/UITabBarController.rs:236` | 18.0 |
| `UITabBarController::setTabBarMinimizeBehavior` | `gen/UITabBarController.rs:266` | 26.0 |
| `UITabBarController::setBottomAccessory` | `gen/UITabBarController.rs:306` | 26.0 |
| `objc2_ui_kit::UIToolbar` | `gen/UIToolbar.rs:21` | 2.0 |
| `objc2_ui_kit::UISearchBar` | `gen/UISearchBar.rs:82` | 2.0 |
| `objc2_ui_kit::UISearchController` | `gen/UISearchController.rs:131` | 8.0 |
| `objc2_ui_kit::UISegmentedControl` | `gen/UISegmentedControl.rs:79` | 2.0 |
| `objc2_ui_kit::UIStepper` | `gen/UIStepper.rs:21` | 5.0 |
| `objc2_ui_kit::UIDatePicker` | `gen/UIDatePicker.rs:82` | 2.0 (inline style 14.0) |
| `objc2_ui_kit::UIPickerView` | `gen/UIPickerView.rs:21` | 2.0 |
| `objc2_ui_kit::UIAlertController` | `gen/UIAlertController.rs:142` | 8.0 |
| `objc2_ui_kit::UIAlertAction` | `gen/UIAlertController.rs:77` | 8.0 |
| `objc2_ui_kit::UIContextMenuInteraction` | `gen/UIContextMenuInteraction.rs:59` | 13.0 |
| `objc2_ui_kit::UIMenu` | `gen/UIMenu.rs:75` | 13.0 |
| `UIButton::setMenu` | `gen/UIButton.rs:464` | 14.0 |
| `objc2_ui_kit::UICollectionView` | `gen/UICollectionView.rs:931` | 6.0 |
| `objc2_ui_kit::UIPageControl` | `gen/UIPageControl.rs:105` | 2.0 |
| `objc2_ui_kit::UIScrollEdgeElementContainerInteraction` | `gen/UIScrollEdgeElementContainerInteraction.rs:24` | 26.0 |
| `UIScrollView::topEdgeEffect` | `gen/UIScrollView.rs:610` | 26.0 |
| `objc2_ui_kit::UIGlassContainerEffect` | `gen/UIGlassEffect.rs:134` | 26.0 |
| `objc2_ui_kit::UIButtonConfiguration` | `gen/UIButtonConfiguration.rs:172` | 15.0 |
| `UIButtonConfiguration::glassButtonConfiguration` | `gen/UIButtonConfiguration.rs:231` | 26.0 |
| `UIButtonConfiguration::prominentGlassButtonConfiguration` | `gen/UIButtonConfiguration.rs:235` | 26.0 |
| `UIButtonConfiguration::clearGlassButtonConfiguration` | `gen/UIButtonConfiguration.rs:243` | 26.0 |
| `UIButtonConfiguration::prominentClearGlassButtonConfiguration` | `gen/UIButtonConfiguration.rs:247` | 26.0 |
| `UIButtonConfiguration::tintedGlassButtonConfiguration` | `gen/UIButtonConfiguration.rs:239` | **not in the 26.2 header** |

**`tintedGlassButtonConfiguration` is a trap.** The crate binds it, but `SDK/UIButtonConfiguration.h:88` to line 91 declare only the other four. Whether any iOS version answers the selector is UNVERIFIED.

## 5. Deployment floor and availability checks

The floor is not one number:

| Where | Value | Source |
|---|---|---|
| `scion ship` | 15.0 | `crates/scion-cli/src/ship.rs:1026` |
| App shell template | 15.0 | `templates/ios-shell.app/Info.plist:24` |
| Store audit, oldest accepted | 13.0 | `crates/scion-cli/src/store_audit.rs:20` |
| Cross-build and device deploy default | 16.0 | `crates/scion-ios-deploy/src/phonycode.rs:25` |

Patterns already in the tree:

| Need | Pattern | Source |
|---|---|---|
| New class | `AnyClass::get(c"UIGlassEffect").is_some()`, then the typed binding | `mounter.rs:755` |
| New class, untyped | `AnyClass::get(c"...")` with `if let Some(cls)`, then `msg_send!` | `sdk/system_ui.rs:53` |
| New method on an old class | `view.respondsToSelector(sel!(...))` | `mounter/control.rs:358` |
| New exported constant | copy the value; linking the symbol would stop launch on older systems | `mounter/control.rs:31` |

- One check covers `UIGlassEffect`, `UICornerConfiguration` and `UICornerRadius`, since the last two are used only on that path (`mounter.rs:2408`). The first two are both iOS 26.0 (`SDK/UIGlassEffect.h:24`, `SDK/UICornerConfiguration.h:16`).
- A glass button style is a new method on an iOS 15 class, so it needs the selector form, asked of the class.
- `objc2`'s `available!` macro is not used in `crates/scion-ios/src`.

## 6. The glass path

### 6.1 End to end

1. `GlassBlur::tag` turns a material into a string tag (`ui/chrome.rs:37`), and `.glass()` / `.glass_blur()` store it on the node (`ui/chrome.rs:66`, `ui/chrome.rs:71`).
2. `create_view` reads the tag, for `WidgetKind::View` only (`mounter.rs:1333`). `glass_material` parses it (`mounter.rs:671`).
3. `create_glass_view` (`mounter.rs:1595`) builds one of two views:
   - **iOS 26:** `UIGlassEffect`, always interactive, recorded in `liquid_glass` (`mounter.rs:1604`).
   - **Earlier:** `UIBlurEffect` with one of four system materials, plus a hairline layer in `glass_hairlines` (`mounter.rs:1611`).
4. `glass_content` keeps the effect view's `contentView`, and `attach_child` mounts children there (`mounter.rs:1817`).
5. `set_background` takes a separate branch for glass (`mounter.rs:2406`). On iOS 26 it sets the corner configuration and a new tinted effect. Earlier it only rounds and clips.
6. `apply_cg_frame` resizes the hairline (`mounter.rs:1920`).

### 6.2 Defects proven from the source

| # | Systems | Defect | Evidence |
|---|---|---|---|
| G1 | 26 | **Any rounded glass mounts as a capsule** | below |
| G2 | 26 | Capsule or fixed radius is not decided again when the frame changes | only call is `mounter.rs:2419`; `fit_corners` skips glass, `mounter/surface.rs:170` |
| G3 | 26 | Per-corner choices are dropped | `mounter/surface.rs:71` |
| G4 | 26 | `Thin`, `Thick` and `Regular` are identical. Documented at `ui/chrome.rs:17` | `mounter.rs:1599` |
| G5 | 26 | Glass is always interactive, even with no handler | `mounter.rs:1605`, `mounter.rs:2424` |
| G6 | 26 | Every `SetBackground` builds a new effect; the unchanged-value check sits below the early return | `mounter.rs:2423`, `mounter.rs:2447` |
| G7 | before 26 | The node's background colour is ignored, so the same node is tinted on 26 and untinted before | `mounter.rs:2432` |
| G8 | before 26 | The hairline is one fixed colour, `0x3C3C4359`, with no dark variant | `mounter.rs:1621` |
| G9 | before 26 | The hairline is 0.5 pt, which is 1.5 pixels at 3x, though the comment calls it crisp | `mounter.rs:1619`, `mounter.rs:1923` |
| G10 | before 26 | An animated resize leaves the hairline at its old width. `animate_frame` records the frame without resizing it, so a later identical frame is skipped too | `mounter.rs:1939`, `mounter.rs:1901` |
| G11 | all | Border, gradient and shadow are ignored on glass | `mounter.rs:2440`, `mounter/surface.rs:70` |
| G12 | all | Opacity goes straight onto the effect view. The SDK header says to avoid alpha below 1 there and on its superviews | `mounter.rs:2483`, `mounter/motion.rs:850`, `SDK/UIVisualEffectView.h:20` |
| G13 | all | Motion colour and radius bypass the glass branch and write to the view and its layer | `mounter/motion.rs:855`, `mounter/motion.rs:860` |
| G14 | all | A node has one tag, so glass cannot be combined with `scion:sheet`, `scion:clip` or another tag | `core/runtime.rs:3201` |
| G15 | all | The material is read only at creation, and no `MutationOp` changes it | `mounter.rs:1334` |
| G16 | 26 | Sibling glass is never grouped, so elements cannot merge | no use of `UIGlassContainerEffect` |

**G1 in full**

1. At mount the core emits `SetBackground` before any frame (`core/runtime.rs:1938`, `core/runtime.rs:1962`), and layout ops are appended after them (`app.rs:235`).
2. The effect view is made without a frame (`mounter.rs:1606`), so its height is 0 when `set_background` reads it (`mounter.rs:2411`).
3. The test `wanted > 0.0 && wanted * 2.0 >= height` (`mounter.rs:2412`) is then true for every positive radius.
4. The core sends `SetBackground` again only when the background or the density changes (`core/runtime.rs:2319`), so the capsule stays.

An example in the tree is the benchmark row. It is 64 pt high with radius 18 (`ui/bench.rs:160`, `ui/bench.rs:215`), so it should have 18 pt corners and is configured as a capsule. `tab_dock` is not affected, because it sets no radius (`ui/components.rs:788`).

### 6.3 UNVERIFIED, needs a device

- How G1, G12 and G13 look on screen.
- Whether children that overflow are clipped to the glass shape on iOS 26. Scion does not set `clipsToBounds` on that path.
- Whether UIKit copies a corner configuration into `layer.cornerRadius`. Scion never sets the layer radius for Liquid Glass, yet the shader layer (`mounter/shader.rs:438`), touch feedback (`mounter/feedback.rs:203`) and hero flights (`mounter/hero.rs:60`) read it. If UIKit does not, they get square corners.
- How a shader looks on glass. It is inserted into the effect view's own layer, not its `contentView` (`mounter/shader.rs:407`).
