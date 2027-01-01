# Native component contracts

What each native-backed component must do on each host. Workstreams A1 (iOS glass), A2 (iOS navigation), A3
(Android) and whoever edits `scion-ui` implement from this file.

- Written against `fe66e23`. Tags, parts, `supports`, `refuse` and `read` are defined in
  [native-request-tags.md](native-request-tags.md). Read its sections 1 to 4 first.
- iOS versions come from the iPhoneOS 26.2 SDK headers, and bindings from `objc2-ui-kit` 0.3.2. Android
  classes were looked up in the API 36 `android.jar`. All of them exist in API 24, from platform
  knowledge.
- Code here is a specification and has not been compiled. **UNVERIFIED** marks what only a device can
  settle. The implementer settles it and edits the line.

## 1. Decisions

| Question the audit left open | Decision | Reason |
|---|---|---|
| Replace custom components? | No. Every one stays, with its current signature | The API is frozen, and custom styling is a real need |
| Where does the native one live? | Beside it: `.mount_native(..)` on a struct, `native_*` for a function | The choice is visible at the call site |
| What if the host has none? | The same call builds the custom component | An app writes one screen |
| New `MutationOp`s for alerts and pickers? | No. A request node and its parts | The wire, reactivity and tests already work for nodes |
| `UINavigationController` or `UITabBarController` as the owner of navigation? | **No** | `RouterState` is the one back stack. UIKit would keep a second one |
| Material Components or AndroidX? | No | Not on the classpath, and nothing here needs them |
| Native popover, checkbox, radio, page control, lists? | No, see section 6 | |

## 2. What every component promises

These hold for all contracts below, which only state differences.

**API**

- The arguments match the custom component's. An extra argument appears only where the custom one has
  hard-coded English or lacks a name for screen readers.
- The returned `NodeBuilder` is a plain `View` around the request node. `.tag`, `.hidden`, `.margin` and
  `.reactive` on it are safe. Without the wrapper, an app's `.tag("x")` would erase the request.
- The app's signal is the truth. If the app refuses a change, the native control goes back.
- `scion-ui` decides with `native::supports(..)` when it builds. A presented request (alert, menu)
  makes a hidden wrapper, so it takes no space and adds no gap.

**Layout.** taffy gives the container its frame. The sizes below are fixed in `scion-ui` and are the
same on every host, so layout does not depend on a native measurement. No Auto Layout, and no
`WRAP_CONTENT`, decides a Scion frame.

**Look.** The control follows `theme.accent` where the platform has a tint, and the OS for the rest.
Hosts set light or dark from `viewport.dark_mode` (`overrideUserInterfaceStyle`; a
`ContextThemeWrapper`), and right-to-left from `viewport.direction`. Fonts, corner radii and shadows of the theme do
**not** apply.

**Accessibility**

- One control is one element with one name. The name is the request node's `a11y_label`, which every
  constructor requires. A visible label beside it is `.a11y_hidden(true)`, so it is not read twice.
- Role and state are the platform control's own. A host sets a label and a hint on it and never
  overrides its traits or its class name. This is what prevents the `toggle_switch` defect.
- `a11y_disabled` on an item disables the native item.

**Hit testing.** At least 44 pt high on iOS and 48 dp on Android. A control smaller than that grows its
touch area, as `ScionSwitch` does (`crates/scion-ios/src/mounter/control.rs:88`).

**Keyboard and focus.** Presenting anything resigns the first responder first, so the keyboard does not
cover it. Focus goes back to nothing, not to the old field. Hardware keyboards get what the platform
control offers, and no more is promised.

**Presented components** (alert, action sheet, menu, sheet, date dialogs)

- One at a time. A second request waits until the first has finished closing, then opens if its `open`
  is still true.
- iOS presents from the topmost controller, as `top_view_controller` does
  (`crates/scion-ios/src/sdk/mod.rs:89`). It must be compiled without its feature gates. It must not use
  `nav_controller` alone, which can be `None` in an embedded app.
- Android needs the real `Activity`, not the application context. Do nothing while it `isFinishing()`.
  Dismiss everything in `ScionViewMounter.release()`, or the window leaks.
- They are separate windows or controllers. The OS makes what is behind them inert and moves the
  screen reader in and out, so the host must not queue its own modal announcement for them.
- `scion mcp` and tests act on the parts (`rt.tap(item)`), which works because the handlers are there.

## 3. Prerequisites

Small additive changes outside the host crates. The coordinator owns or assigns them. **P1 comes before
all host work.**

| # | File | Change | Needed by |
|---|---|---|---|
| P1 | `crates/scion-core/src/native.rs` (new), `lib.rs` | Constants, `declare`, `supports`, `refuse`, `refused`, `read` | Everything with a `scion:native:` tag |
| P2 | `crates/scion-core/src/node.rs` | `NodePatch::set_progress(ProgressValue)`. The diff already emits `SetProgress` (`runtime.rs:2291`) | Progress |
| P3 | `crates/scion-layout/src/style.rs` | `scion:under-bar=<pt>` | Tab bar, glass dock |
| P4 | `crates/scion-ui/src/native.rs` (new), and `components.rs` for the `mount_native` methods, whose fields are private | The functions below and private part builders | Everything |

P4 builds a value part without changing `scion-core`, because closures added with `.reactive` run after
the slider's own binding:

```rust
let days = cx.create_signal(value.get_untracked().to_days() as f32);
cx.slider(days, min.to_days() as f32..=max.to_days() as f32)
    .step(1.0)
    .reactive(move |p| p.set_control_value(value.get().to_days() as f32))
    .on_value_changed(move |v| value.set(CalendarDate::from_days(v.round() as i64)))
    .control_colors(theme.accent, 0, 0)
    .tag(native::part::VALUE)
    .hidden(true);
```

## 4. Contracts: controls with an OS view already

No tag and no host work, except where stated.

### 4.1 Switch

| | |
|---|---|
| API | `ToggleSwitch::mount_native(cx, on)`. `toggle_switch` and `ToggleSwitch::mount` stay |
| iOS | `UISwitch`, through `cx.switch` (`runtime.rs:2915`) |
| Android | `android.widget.Switch`, through the same primitive |
| Web | `<input type="checkbox">`, through the same primitive |

- Builds a row: the label (`flex_grow`, `a11y_hidden`), then `cx.switch(on)` with `a11y_label(label)` and
  `control_colors(theme.accent, 0, 0)`. Minimum height `theme.min_hit`.
- **Only the switch toggles, not the row.** A tappable row would be a second element with the same job.
- Role and state: the platform's switch, on or off.
- **The custom one is fixed in the same change**: `ToggleSwitch::mount` takes `A11yRole::Switch` and a
  reactive `A11yState::checked(on)`. `Checkbox` takes `A11yRole::Checkbox` with `checked`, and `radio_group`
  takes `A11yRole::Radio` with `checked`. Both hosts already accept all three.
- Not promised: the same size on every host, or a tap on the label.

### 4.2 Progress

| | |
|---|---|
| API | `ProgressBar::mount` is already native. New: `ProgressBar::mount_reactive_native(cx, label, progress, theme)`, with the arguments of `mount_reactive` |
| iOS | `UIProgressView` |
| Android | `android.widget.ProgressBar`, horizontal |
| Web | `<progress>` |

- `mount_reactive_native` is `cx.progress_bar(..)` with `patch.set_progress(..)` (P2). The percentage beside
  it is `a11y_hidden`, because the bar announces its own value. The bar's name is `label`.
- **Host fix, both platforms:** the accent is sent as the node's text colour and dropped. iOS adds a
  `ProgressBar` arm to `set_text_style` (`setProgressTintColor`), and the background becomes
  `setTrackTintColor`. Android uses `setProgressTintList` and `setProgressBackgroundTintList`.
- **Unknown progress is a spinner.** `UIProgressView` has no such state, and today shows a bar stopped at
  50%, which is false. New: `ProgressBar::mount_native` builds `cx.spinner()` for
  `ProgressValue::Indeterminate`, and calls `mount` otherwise.
- Not promised: the bar's height. iOS draws about 4 pt whatever the frame is. `mount_reactive` keeps
  its drawn 8 pt capsule.

### 4.3 Text input behind other components

Text fields never set a keyboard type, autocorrection or content type on either host. That needs its own
API and is **out of scope here**. `otp_pin_input` and `SearchBar` are the components it holds back.

## 5. Contracts: components with a native request

### 5.1 Alert

| | |
|---|---|
| API | `AlertDialog::mount_native(cx, visible, on_confirm)`. Same builder and arguments as `mount` |
| Tag | `scion:native:alert`, with `:persistent` when `dismiss_on_backdrop(false)` |
| Parts | `title`, `message`, `item:cancel` if there is a cancel label, `item` (`item:destructive`) to confirm, `open` |
| iOS | `UIAlertController`, style `Alert`. iOS 8 |
| Android | `android.app.AlertDialog.Builder` |
| Web | Custom `AlertDialog`. UNSUPPORTED natively |

**Behaviour**

- The confirm item's handler runs `on_confirm()` and then sets `visible` to `false`, in today's order.
  Cancel only sets `visible` to `false`.
- iOS: add actions in part order, with styles `Default`, `Cancel` and `Destructive`. `preferredAction` is the
  confirm action, unless it is destructive. UIKit has closed the alert before an action's handler runs,
  so when `open` becomes `false` there is nothing left to dismiss.
- Android: confirm is the positive button, cancel the negative. Theme
  `android.R.style.Theme_DeviceDefault_Dialog_Alert` or `Theme_DeviceDefault_Light_Dialog_Alert`, by
  `dark_mode`. The app's own theme is always light. A destructive confirm button is coloured after
  `show()` with `android.R.attr.colorError` from API 26, and `#B3261E` (light) or `#F2B8B5` (dark) before.
- Android: Back and a tap outside send `open` = `0.0`, through `setOnCancelListener`. With `persistent`, call
  `setCancelable(false)`.
- Two items at most. That is what `AlertDialog` can describe.
- **Screen readers:** title and message are read on opening. Role: the platform's alert.

**Not promised:** text fields in an alert, a tap outside closing it on iOS (UIKit never does), or
identical button order.

### 5.2 Action sheet

| | |
|---|---|
| API | `native_action_sheet(cx, visible, title, actions, cancel_label, theme)`. `cancel_label` is new: `action_sheet` hard-codes "Cancel" |
| Tag | `scion:native:action-sheet` |
| Parts | `title`, one `item` per `SheetAction`, `item:cancel`, `open` |
| iOS | `UIAlertController`, style `ActionSheet`. iOS 8 |
| Android | `AlertDialog.Builder.setTitle` + `setItems` + `setNegativeButton` |
| Web | Custom `action_sheet`. UNSUPPORTED natively |

**Behaviour**

- Each item's handler sets `visible` to `false` and then runs the action, in today's order.
- **iPad:** an action sheet without a source raises an exception and ends the app. Always set the
  popover's `sourceView` to the presenting view, `sourceRect` to its bottom centre, and no arrow. Do this
  on iPhone too, where it is ignored.
- On iPad there is no Cancel button, and a tap outside closes it. UIKit then runs the cancel action:
  send that item's `Click` and nothing else.
- Android: a destructive item is a `SpannableString` in the error colour of 5.1. The list adapter
  keeps spans.
- An empty title is left out, not drawn as a blank line.

**Not promised:** icons, disabled actions, or a sheet at the bottom of the screen on Android. There it is
a centred dialog.

### 5.3 Menu and context menu

| | |
|---|---|
| API | `native_dropdown_menu(cx, label, open, anchor, items, theme, on_select)`: `dropdown_menu` with a spoken `label`. `native_context_menu(..)` takes the same |
| Tag | `scion:native:menu:anchor=<node>`, `scion:native:context-menu:anchor=<node>` |
| Parts | one `item` per `MenuItem` (`:destructive`, `:separated`, `:symbol=`), `open` |
| iOS | `UIButton` with `setMenu:` and `showsMenuAsPrimaryAction` (check C1). Context menu: `UIContextMenuInteraction` (C2) |
| Android | `android.widget.PopupMenu` on the anchor's view |
| Web | Custom `dropdown_menu`. UNSUPPORTED natively |

**Behaviour**

- The app opens it as it does today: `open.set(true)` in the anchor's `on_tap`, or in its `on_long_press` for a
  context menu. The custom fallback and Android need this.
- Each item's handler sets `open` to `false` and runs `on_select(i)`, in today's order.
- **iOS cannot open a menu on request before 17.4**, so the menu must own the tap. Lay a clear `UIButton`
  over the anchor's view, filling it and following its bounds. Remove it with the request. The button is
  the accessible element, with the anchor's label or else `label`, and the anchor's own is turned off.
- iOS reports `open` from `willDisplayMenuForConfiguration` and `willEndForConfiguration`. If the anchor's
  own `on_tap` also ran, `open` = `true` while the menu is showing changes nothing.
- If the app sets `open` itself: from iOS 17.4 (`respondsToSelector:` `performPrimaryAction`) open it. Earlier,
  `refuse` and send `open` = `0.0`.
- `separated` starts a new group: a nested `UIMenu` with `DisplayInline` on iOS. On Android, a new group id
  with `setGroupDividerEnabled(true)` from API 28, and no divider before.
- Symbols: SF Symbols on iOS. On Android, `ScionSymbol` with `setForceShowIcon` from API 29, and no icon
  before.
- Build the menu when the model changes. An open menu is not updated.
- Android: when `open` becomes `true`, call `show()`. `setOnDismissListener` sends `open` = `0.0` only when no item
  was picked. Both menus work this way, so the host adds no listener to the anchor.
- A context menu that is the only way to an action is a mistake: a screen-reader user may not find it.
  The rustdoc must say so.

**Not promised:** `shortcut` text (both platforms leave it out), nested menus, a preview, or the menu's
exact position.

UNVERIFIED on iOS: that a VoiceOver double tap on the clear button opens the menu, and that Scion's long-press
recognizer and `UIContextMenuInteraction` share an anchor without one blocking the other.

### 5.4 Select

| | |
|---|---|
| API | `native_select_picker(cx, label, options, selected, theme)`: the arguments of `select_picker` |
| Tag | `scion:native:select` |
| Parts | one `item` per option with a reactive `A11yState::selected` |
| iOS | `UIButton` titled with the choice, and a `UIMenu` with `SingleSelection` (check C1) |
| Android | `android.widget.Spinner`, dropdown mode, with an `ArrayAdapter` |
| Web | Custom `select_picker`. UNSUPPORTED natively |

- Row: the visible label, then the control in a box of 50% width and `theme.min_hit` height, aligned to
  the end.
- iOS: `SingleSelection` needs iOS 15. On 14, set `UIAction.state` to on for the choice, which looks the
  same. Do not use `changesSelectionAsPrimaryAction`: UIKit would keep a selection of its own. The title
  comes from the model.
- iOS speaks the label, with the current option as the value.
- **Android: `Spinner` calls `onItemSelected` once by itself** after an adapter or selection is set. Run an
  item's handler only when the position differs from the model's.
- No `open` part. Whether the list is open is not reported.
- `UIPickerView` is rejected: a wheel needs about 200 pt of height and an accessory bar with a Done
  button.

**Not promised:** search in the list, or more than one choice.

### 5.5 Date, time and calendar

| | Date | Time | Calendar |
|---|---|---|---|
| API | `native_date_picker(cx, label, value, range, theme)` | `native_time_picker(cx, label, value, theme)` | `native_calendar_picker(cx, label, selected, range, theme)` |
| Tag | `scion:native:date` | `scion:native:time` | `scion:native:calendar` |
| Part | `value`: days since 1970-01-01 | `value`: minutes, 0 to 1439 | `value`: days |
| iOS | `UIDatePicker` date, `Compact` (C3) | `UIDatePicker` time, `Compact` (C3) | `UIDatePicker` date, `Inline` (C1) |
| Android | button + `DatePickerDialog` | button + `TimePickerDialog` | `android.widget.CalendarView` |
| Web | UNSUPPORTED natively | UNSUPPORTED natively | UNSUPPORTED natively |
| Box | 44 pt high, 50% wide, after the label | the same | full width, 340 pt high, at most 400 wide |

`range` is `RangeInclusive<CalendarDate>`. `value` is a `Signal<CalendarDate>` or `Signal<TimeOfDay>`.

**Behaviour**

- **No time zones.** A `CalendarDate` is a day on a calendar, not an instant. iOS sets the picker's
  `timeZone` to UTC and converts with `days * 86400` seconds. Android passes year, month and day to the
  dialog. Its month starts at 0. `java.time` needs API 26, so use a `GregorianCalendar`.
- `setMinDate` and `setMaxDate` on Android take local time: use local noon of the day, which no
  daylight-saving change moves to another date. `CalendarView.setDate` is the same.
- The picker is in the user's language, calendar order and first day of the week. Time is 12 or 24 hours
  by the system setting (`DateFormat.is24HourFormat` on Android, automatic on iOS). This is the main
  reason to use them: the custom ones are English, Monday-first and always 12-hour.
- iOS sends each change as it is made. Android sends one on OK and none on Cancel.
- Android: the host draws the button, `android.widget.Button`, with the value from `android.text.format.DateFormat`.
  It speaks the label, with the date as its value. The dialog theme follows `dark_mode`.
- iOS: align the compact picker to the end of its box, at the width UIKit gives it.
- **Fallback:** `date_picker_row` offers only 14 days, so it cannot stand in. Build a row that opens
  `calendar_picker`, and clamp to `range`. Time falls back to `time_picker`, the calendar to
  `calendar_picker`.

**Not promised:** marked days (keep `calendar_picker_marked`), date and time in one control, ranges of
days, or a minute step.

UNVERIFIED: that 340 pt fits the inline iOS picker and Android's `CalendarView` at the largest text size.

### 5.6 Sheet

| | |
|---|---|
| API | `BottomSheet::mount_native(cx, visible, children)`. Same builder and arguments as `mount` |
| Tag | `scion:native:sheet:detents=0.45/0.9`, with `:persistent` when `dismiss_on_backdrop(false)` |
| Parts | `open`, and `content`: the surface `build_sheet_surface` makes, without its grabber |
| iOS | `UISheetPresentationController` (check C4, iOS 15) |
| Android | **Not reachable without a new dependency.** A bottom `Dialog` has no drag and no detents. Custom `BottomSheet` |
| Web | Custom `BottomSheet`. UNSUPPORTED natively |

**Behaviour**

- `content` is hidden unless `visible`. The host moves its view into the sheet's view at (0, 0). While it
  is there the host ignores its origin and its `SetVisibility`, and applies the latest one when the sheet
  has gone. Otherwise the content vanishes before the closing animation.
- **Dismissal is reported.** Set the presentation controller's delegate. `presentationControllerDidDismiss:`
  sends `open` = `0.0` and puts the content back. UIKit does not call it when code closes the sheet, so
  nothing is reported twice.
- `persistent` sets `modalInPresentation`: a drag springs back.
- Detents: from iOS 16 (metaclass responds to `customDetentWithIdentifier:resolver:`), each fraction times
  `maximumDetentValue`. On iOS 15, below 0.85 is medium and the rest large, **without duplicates**: today
  `[0.4, 0.6]` gives two medium ones.
- With none given, use one detent of 0.65, as `mount` does.
- iPhone: `PageSheet`. In a regular width: `FormSheet`, with `preferredContentSize` set to the content's frame,
  which `BottomSheet` already caps at 600 wide.
- `prefersGrabberVisible` is on. Set `prefersScrollingExpandsWhenScrolledToEdge` when there is more than one
  detent.
- The sheet's background is the content's, not `systemBackgroundColor` (`mounter.rs:2242`).
- Safe area: `content` ends in a `scion:safe-bottom` spacer. The host adds no inset.
- Accessibility: UIKit's modal focus and the escape gesture. The title is a header, and the close button
  stays, since a drag is not available to everyone.

**The router's sheet gets the same repair.** `BottomSheet::mount_content` adds a hidden `open` part inside the
`scion:sheet` node, whose handler calls `on_close`. When the user swipes that sheet away, iOS clears
`sheet_host` and sends `open` = `0.0` to it. The `PresentSheet` op and its arguments do not change.

**Not promised:** reporting which detent is showing, a sheet that leaves the screen behind it usable, or
keyboard avoidance inside the sheet beyond UIKit's own.

UNVERIFIED: content width against the real sheet width in an iPad split view.

### 5.7 Search

| | |
|---|---|
| API | `SearchBar::mount_native(cx, query, on_cancel)`. Same builder and arguments as `mount` |
| Tag | `scion:native:search`, **on the `TextInput` itself** |
| iOS | `UISearchTextField` (check C5) |
| Android | `android.widget.SearchView`, since 1 January 2027. It was rejected here before |
| Web | Custom `SearchBar`. UNSUPPORTED natively |

- `UISearchTextField` replaces the pill, magnifier and clear button. Create it where `UITextField` is
  created, but **do not set its border style or left view** (`mounter.rs:1366-1372`): the left view is the
  magnifier. `clearButtonMode` is `WhileEditing`.
- The clear button must arrive as `TextChanged("")`. UNVERIFIED that UIKit sends `EditingChanged` for it.
- Cancel stays a Scion button beside the field. It clears, closes the keyboard and runs `on_cancel`.
- **Both forms set `ReturnKeyType::Search`.** Neither does today. It works on both hosts.
- *Corrected 1 January 2027: its field is among its children and takes those ops, so it is mounted now.* Why not `SearchView` on Android: it is a layout around a private `EditText`, so Scion's focus, text and
  placeholder ops would not reach it. The custom bar already has a real `EditText`.
- Why not `UISearchController`: it needs a navigation item and presents its own results.
- Accessibility: UIKit's search field role. The placeholder is the label.

**Not promised:** search tokens, suggestions, scopes, or a field that hides on scroll.

### 5.8 Segmented control

| | |
|---|---|
| API | `SegmentedControl::mount_native(cx, label, selected)`. `label` is new: it names the group |
| Tag | `scion:native:segmented` |
| Parts | one `item` per segment with a reactive `A11yState::selected` |
| iOS | `UISegmentedControl` |
| Android | **Not reachable without a new dependency.** Custom. A restyled `RadioGroup` would be drawn by Scion anyway |
| Web | Custom. UNSUPPORTED natively |

- Full width, `theme.min_hit` high. The control fills it.
- `ValueChanged` runs the item at `selectedSegmentIndex`. An index out of range selects none.
- `selectedSegmentTintColor` is left to the system. An accent there fails contrast with many themes.
- Accessibility: each segment is announced as selected or not, and "1 of 3" comes from UIKit.

**Not promised:** icons, segments that wrap or scroll, or long labels in full.

### 5.9 Stepper

| | |
|---|---|
| API | `native_stepper(cx, label, value, min, max, theme)`. `label` is new |
| Tag | `scion:native:stepper` |
| Part | `value` with step 1 |
| iOS | `UIStepper` |
| Android | **Not reachable.** `NumberPicker` is a wheel, a different control. Custom `stepper` |
| Web | Custom. UNSUPPORTED natively |

- Row: the visible label, the value as text, then the control in a 104 x 44 box. `UIStepper` shows no
  number, so Scion does.
- `wraps` is off, and `autorepeat` and `continuous` are on.
- Accessibility: the control's label is `label`, and its value the number.
- **The custom one is fixed in the same change:** buttons are named "Decrease" and "Increase" with nothing
  to say of what. Used through `native_stepper`, they become "Decrease, {label}" and "Increase, {label}".

UNVERIFIED: that `UIStepper` fits in 104 pt on iOS 26.

### 5.10 Tab bar

| | |
|---|---|
| API | `native_tab_bar(cx, items, theme, is_active, on_select)`: the arguments of `tab_dock`. Shell: `RouterHost::tab_bar(TabBarStyle)`, below |
| Tag | `scion:native:tab-bar` |
| Parts | one `item:symbol=..` per tab with a reactive `A11yState::selected` |
| iOS | `UITabBar` on its own, with a `UITabBarDelegate`. **Never `UITabBarController`** |
| Android | **Not reachable without a new dependency.** `TabHost` is a dated top-tab layout. Custom `tab_dock` or `navigation_bar` |
| Web | Custom `tab_dock`. UNSUPPORTED natively |

**Behaviour**

- `tabBar:didSelectItem:` runs that item's handler, also when it is already selected. The shell's handler
  then pops to the root or switches tab, as now. The bar goes back to the router's tab if the router
  refuses.
- The router owns the tabs. The bar holds no controllers, so gates, lazy tabs, deep links and restore keep
  working without a change.
- The container is a 49 pt row and a `scion:safe-bottom` spacer. `UITabBar` fills both, so its material reaches
  the bottom edge. It claims the bottom inset, as `tab_dock` does (`components.rs:782`).
- `tintColor` is the accent. The background is the system's: Liquid Glass on iOS 26 by itself. Do not set
  `barTintColor`, a background image or a `scion:glass` tag around it.
- Two to five items. For six or more, build `tab_dock`: a lone `UITabBar` has no "More" screen.
- Accessibility: UIKit's tab role, position and selection.

**The shell.** New, additive:

```rust
pub enum TabBarStyle {
    /// Today's: the dock sits under the screens. The default.
    Docked,
    /// The custom glass dock over the screens.
    Floating,
    /// `native_tab_bar` over the screens. `Docked` where the host has none.
    Native,
}
// RouterHost::new(..).tab_bar(TabBarStyle::Native).mount_with_tabs(..)
```

- `Docked` builds exactly the tree of today.
- `Floating` and `Native` build a `zstack`: the stage at full height tagged `scion:under-bar=<pt>`, then the bar
  aligned to the bottom. Without this the glass has nothing to show. `<pt>` is 52 for the dock and 49 for
  the native bar.
- `Floating` is allowed only where `supports(GLASS)`, which is **iOS and Android** — A4 wrote this rule
  believing Android refused the tag, and it does not (see
  [native-request-tags.md](native-request-tags.md) §5, coordinator's correction). On Android the dock
  is a translucent tonal surface rather than a blurred one: content stays sharp behind it, so
  `scion:under-bar` still earns its keep. Where the tag is refused — the web host today — it builds
  `Docked`, because an opaque bar over content gains nothing.
- `Floating` is for the **dock**. It does not extend to content cards, which stay on an authored
  surface on every host: glass is chrome, not decoration.
- The bar hides while gated or on a modal, as now, and the space goes with it.

**Not promised:** badges, a bar that shrinks on scroll, the iPad sidebar, or the iOS 26 accessory.

UNVERIFIED: the height a lone `UITabBar` wants on iOS 26. Measure `sizeThatFits` and change the constant if
it is not 49 plus the inset.

### 5.11 Navigation bar

| | |
|---|---|
| API | `NativeAppBar::new(title, theme).back(label, on_back).actions(items, on_action).mount(cx)`. New type. `items` are `MenuItem` |
| Tag | `scion:native:nav-bar` |
| Parts | `title`, `item:back` if any, one `item:symbol=..` per action |
| iOS | `UINavigationBar` on its own, one `UINavigationItem`. **Never `UINavigationController`** |
| Android | Custom `app_bar_with_back` and `icon_button`. `android.widget.Toolbar` is reachable and rejected |
| Web | Custom. UNSUPPORTED natively |

**Behaviour**

- **Back is a left bar button** with the symbol `chevron.backward`, not a second navigation item. The bar then
  has nothing to pop, so it cannot disagree with the router. The handler is the app's, usually
  `router.pop()`.
- The edge-back gesture stays Scion's. It is attached to the screen, not to the bar.
- 44 pt high, below the top inset. The bar's delegate returns `TopAttached` from `positionForBar:`, which
  carries its background up under the status bar.
- An action with a symbol shows it and speaks its label. Without one it shows the label. At most three;
  put the rest in a menu.
- Leave the appearance to the system: `UINavigationBarAppearance` with the default background.
- Accessibility: the title is a header.
- Why not `Toolbar`: it lays out its own title and icons and gives nothing `app_bar` lacks, except an
  overflow menu, which `native_dropdown_menu` covers.

**Not promised: large titles that collapse.** UIKit does that only inside a `UINavigationController` that tracks
the scroll view. Keep `large_title_bar` and `PageScaffold`. Also not promised: the long-press list on the back
button, a search field in the bar, or a reactive title.

UNVERIFIED: the height a lone bar wants on iOS 26.

### 5.12 Toolbar

| | |
|---|---|
| API | `native_toolbar(cx, items, theme, on_select)`. `items` are `MenuItem`. There is no toolbar today |
| Tag | `scion:native:toolbar` |
| Parts | one `item` per action |
| iOS | `UIToolbar` on its own, with flexible space between items |
| Android, web | Custom: `sticky_bar` with one `icon_button` per item. `android.jar` has `Toolbar` and `ActionMenuView`; this said that it has none |

- 44 pt and a `scion:safe-bottom` spacer that the bar fills. A screen has a toolbar or a tab bar, not both.
- Labels are spoken. A disabled item is dimmed and announced as such.
- **Not promised:** free content in the bar. Use `sticky_bar`.

### 5.13 Lists

**No native list.** `virtual_list`, `virtual_grid` and the sectioned ones stay as they are: native scrolling with
Scion's own recycling (`crates/scion-ui/src/virtualize.rs:17-20`). `UICollectionView` would call back into the
runtime during layout, `RecyclerView` is not on the classpath, and both would own the rows' frames.

What implementers must do:

- Leave `cx.lazy_list` in place and say in its rustdoc and in `docs.rs` that no host builds its rows, and to use
  `virtual_list`. The frozen API keeps the method.
- Correct the comments and labels that name `UICollectionView` or `RecyclerView`, such as
  `crates/scion-android/src/jni_bridge.rs:1931`.
- Give the virtual lists' scroller `A11yRole::List` where it has none.

Not promised: a spoken "3 of 50", native swipe actions, reordering, or a native table look. Pull to refresh is
iOS only: `SwipeRefreshLayout` needs AndroidX. An Android screen needs another way to refresh, such as a button.

## 6. What stays custom

| Component | Why |
|---|---|
| `bar_chart`, `line_chart`, `donut_chart` | Neither SDK has a chart view. Swift Charts is SwiftUI only |
| `skeleton`, `shimmer` | No equivalent |
| `progress_ring` | No determinate ring in either SDK |
| `avatar_stack`, `avatar` | No equivalent |
| `otp_pin_input` | No equivalent. The field under it is native and needs its content type (4.3) |
| `toast`, `toast_host`, `StatusBanner` | iOS has none. Android's `Toast` has no action, no dismiss button and no colour |
| Recycled lists | Section 5.13 |
| `popover` | On iPhone UIKit turns a popover into a full sheet unless overridden, and the content would need hosting as a sheet does, for little gain |
| `Modal`, `product_detail` | Free layouts over the screen. Use `BottomSheet::mount_native` for a system sheet |
| `checkbox`, `radio_group` | iOS has neither. On Android the role and state fix in 4.1 makes TalkBack say the same as for a real one |
| `carousel` dots | A page control on one platform only, for decoration. Fix Android paging first |
| `Button` struct, `icon_button` | Already announced as buttons, and the look is the theme's. Correct the comment that calls the struct a "native button" |
| `nav_rail`, `adaptive_nav` | The iPad sidebar exists only in `UITabBarController` |
| `large_title_*`, `ParallaxHeader` | Section 5.11 |
| `command_palette`, `data_table`, `accordion`, `sticky_bar`, cards, rows, `blocks/` | Styling is the point, or no equivalent |

## 7. Order of work

By value against effort. Each step ships alone and leaves the tree green.

| # | Work | Effort | Who | Why here |
|---|---|---|---|---|
| 0 | P1, P2 | S | coordinator | Everything waits for it |
| 1 | Switch, and the role fixes for `toggle_switch`, `checkbox`, `radio_group` | S | `scion-ui` | An accessibility defect, and no host work |
| 2 | Android tag delivery: paging, clip, scroll reset, tonal glass | S | A3, in progress | Repairs four symptoms with one change |
| 3 | Progress: tint, reactive native bar, spinner for unknown | S | `scion-ui`, A2, A3 | Shows a wrong colour and a false 50% today |
| 4 | Alert, action sheet | M | A2, A3 | The most common system presentation. It proves the request path on both hosts |
| 5 | Sheet, with the dismissal report for `scion:sheet` | M | A2 | Half built, and it fixes a state that gets stuck |
| 6 | Select, date, time | M | A2, A3 | Localization and accessibility for free |
| 7 | Menu, context menu | M | A2, A3 | |
| 8 | Search, and the Search return key everywhere | S | A2, `scion-ui` | One class swap |
| 9 | P3, `TabBarStyle`, glass fixes G1 to G16 | L | coordinator, A1 | Gives the glass something to show |
| 10 | Tab bar | M | A2 | Needs step 9 |
| 11 | Segmented control, stepper | S | A2 | iOS only |
| 12 | Calendar | S | A2, A3 | After the dates of step 6 |
| 13 | Navigation bar, toolbar | M | A2 | iOS only, and the custom bar is sound |

Steps 5 to 8 can run in parallel once 4 has settled the shared presenting and `OP_NATIVE` code. On iOS, put requests in a
new `crates/scion-ios/src/mounter/native.rs`, so that A2 and A1 share only the calls into it from `mounter.rs`. **A3's native list
is steps 4, 6, 7 and 12.** Nothing else in section 5 asks Android for a native control.

**Not in this list, on purpose:** putting `UINavigationController` or `UITabBarController` under the router. It needs an
answer for each hazard in [navigation.md](../audit/navigation.md#5-what-a-native-container-would-have-to-preserve),
and no component here depends on it.

## 8. UNSUPPORTED, by host

What will remain unsupported when every step above is done. "Custom" means that the user still gets a working,
Scion-drawn component.

| Behaviour | iOS | Android | Web |
|---|---|---|---|
| Native alert, action sheet, menu, select, date, time, calendar | yes | yes | UNSUPPORTED, custom |
| Native sheet with drag and detents | iOS 15+ | UNSUPPORTED, custom | UNSUPPORTED, custom |
| Sheet heights at any fraction | iOS 16+; 15 has two | custom has them | custom has them |
| Native segmented control, stepper | yes | UNSUPPORTED, custom | UNSUPPORTED, custom |
| Native search field | yes | UNSUPPORTED, custom around a real `EditText` | UNSUPPORTED, custom |
| Native tab bar, navigation bar, toolbar | yes | UNSUPPORTED, custom | UNSUPPORTED, custom |
| Native push and pop, system-owned back stack | UNSUPPORTED | UNSUPPORTED | UNSUPPORTED |
| Native collapsing large title | UNSUPPORTED, custom | UNSUPPORTED, custom | UNSUPPORTED, custom |
| Native list recycling | UNSUPPORTED, Scion recycles | UNSUPPORTED, Scion recycles | UNSUPPORTED |
| Pull to refresh | yes | UNSUPPORTED | UNSUPPORTED |
| Material that blurs what is behind it | yes | UNSUPPORTED, tonal surface | UNSUPPORTED, authored fill |
| `thin` and `thick` glass that differ from `regular` | yes; by tint alone on iOS 26 | UNSUPPORTED | UNSUPPORTED |
| Unknown progress as a moving bar | UNSUPPORTED, spinner | UNSUPPORTED, spinner | UNSUPPORTED, spinner |
| Opening a menu from code | iOS 17.4+ | yes | custom |
| Menu shortcut text | UNSUPPORTED | UNSUPPORTED | custom |
| Menu dividers and icons | yes | API 28+ and API 29+ | custom |
| Closing an alert by tapping outside | UNSUPPORTED | yes | custom |
| Marked days in a native calendar | UNSUPPORTED, custom | UNSUPPORTED, custom | UNSUPPORTED, custom |
| Date and time in one native control | UNSUPPORTED | UNSUPPORTED | UNSUPPORTED |
| Keyboard type and autofill content type | UNSUPPORTED | UNSUPPORTED | UNSUPPORTED |
| Any native component in a hot-reload or over-the-air guest | UNSUPPORTED, custom | UNSUPPORTED, custom | not applicable |

## 9. Accepting a component

A component is done when all of these are true. Compiling is not one of them.

1. With nothing declared, the call builds the custom tree. A test says so.
2. With it declared, a test on the parts changes the app's signal, and a refused change leaves the signal
   alone.
3. On a device, the control returns to the app's value after a refused change.
4. On a device, closing it each way the platform allows (button, swipe, Back, outside) leaves the signal
   `false` and runs a handler once.
5. VoiceOver or TalkBack says one name, the right role and the current state. Record what was said.
6. It has been seen in light, dark, right-to-left and the largest text size.
7. Its **UNVERIFIED** lines here are settled, and section 8 still tells the truth.

---

## Departures accepted by the coordinator

A0 implemented this contract and could not follow seven of its points literally. Each is recorded
here with the ruling, because a contract that quietly disagrees with the code is worse than no
contract. In every case below the implementation stands and the contract text is what was wrong.

| # | Contract said | Why it could not be followed | Ruling |
|---|---|---|---|
| 1 | Follow the last child down to place a screen under a bar | Side-by-side panes leave the *other* pane's last row covered | Pad the whole screen. Corrected in [native-request-tags.md](native-request-tags.md) §5 |
| 2 | A date range picker honours its range | A slider cannot have equal ends, so a one-day range has nowhere to go | Sent as a **disabled** control. Better than a slider that silently accepts one value |
| 3 | Tint the control "when the app set one" | The core cannot distinguish an accent equal to its default ink from an unset one | The accent shifts by one step of blue. Accepted as the least-bad answer; the real fix is an `Option` in the theme, which is a wider change than this milestone |
| 4 | `refuse()` keyed per tag | A menu on many anchors would record and log once per anchor | Stores the **base** (`scion:native:menu`, not `…:anchor=7`). Already ratified; a host test must expect the base |
| 5 | The drawn calendar marks today | No "today" is passed to it | No day is marked. The contract has to pass a date before this can work — the host must not read a clock of its own |
| 6 | The drawn date, calendar and stepper match the native one node for node | The drawn component has no range limits and no visible label | They add nodes. The node-for-node rule holds for menus, select, time picker and tab bar, which is where it was testable |
| 7 | A hidden sheet wrapper | A hidden wrapper leaves the content with no layout at all | Zero-height wrapper. Call it where the parent is as wide as the window |

**Still open against this contract**, carried rather than closed:

- **Disabled toolbar items** are specified, but `MenuItem` has no disabled field. The contract asks for
  something the type cannot express.
- **Router sheet dismissal (§5.6) is not built.** `read()` does not cover `scion:sheet`, so a host
  would have to locate the `open` part itself — which is exactly the thing `read()` exists to prevent.
  This is the one place where the seam does not yet reach a component the contract specifies.
- `TabBarStyle`, and the switch and progress changes, are not started.
