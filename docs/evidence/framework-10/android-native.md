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
| Push, pop | ignored: the router's host moves the screens | nothing mounted; the whole window slides, and Java keeps a stack (§2, 1) | | **correct** the stack; the slide is to be decided |

## 2. Faults found by reading

1. **Java keeps a second back stack, and it is wrong.** `PushRoute` adds to it and `PopRoute` takes away. The router also sends `PushRoute` for a
   `Replace`, for a gate and for a link that replaces the stack, and sends nothing for a change of tabs. After a `Replace` at the root, Back
   slides the window, tells Rust nothing, and is swallowed. Android's preview of the home screen is off for as long.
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
