# UIKit's own controls, dialogs and bars

30 December 2026, from `d2c9d7ed`. Tier **simulator** unless a line says otherwise: iPhone 17 Pro, iOS 26.3. Pictures and native trees of
every page are in `~/.scion/evidence/framework-10/native-ios/{sim,mac}/`, each with an `index.html`. They are pages of the gallery
`crates/scion-cli/tests/fixtures/native-rows`, and these commands make them again:

```
scion verify --native --dir crates/scion-cli/tests/fixtures/native-rows [--device sim]
scion dev --once --platform ios --dir crates/scion-cli/tests/fixtures/native-rows     # to touch; the page is the first argument
```

`--device sim` is new: the program that `scion verify --native` generates, on the booted Simulator. A phone has one size, so it takes the six
looks whose names begin with `phone-`.

## 1. The four faults of [mac-host.md](mac-host.md) §4

| Fault | Cause | Outcome |
|---|---|---|
| The sheet of a dark app on a light phone is light glass under white text | The material belongs to the presentation, not to the controller's view. `traitOverrides` of the presentation controller, from iOS 17, tells it | **passed**: `SheetDarkApp/phone-light` |
| A text field paints a box of its own | `UITextBorderStyle::RoundedRect` | **passed**: `Bare`. The hint has the colour of the text now, or the app's own |
| A progress bar in the system's blue, 4 points high | The accent went to no property. UIKit asks the view how high it is, and it answered 4 | **passed**: `Bare`. One of unknown length moves |
| Black title, and black chosen tab, over black | Glass follows what is behind it, and a title does not | **passed**: `BarsBlack/phone-light`. `edges::painted_behind` reads the colour the app painted there |

The last one knows plain colours. Over a picture, a gradient or a native view the bar keeps the app's appearance: nobody there knows the colour.

## 2. What is UIKit's now

| Request | Class | Touched | Outcome |
|---|---|---|---|
| Alert | `UIAlertController` | both choices | **passed** |
| Action sheet | `UIAlertController`; `native_action_sheet_from` points it at a node | a choice | **passed** on the iPhone. A popover on an iPad: not executed |
| Menu | `UIButton.menu` over the anchor | a choice | **passed** |
| Context menu | `UIContextMenuInteraction`, the anchor lifted in its own shape | long press, a choice | **passed** |
| Select | `UIButton.menu`, single selection | a choice | **passed** |
| Date, time | `UIDatePicker`, compact | the day opens its month | seen; a day picked: not executed |
| Calendar | `UIDatePicker`, inline | not executed | seen |
| Segmented control | `UISegmentedControl` | a segment | **passed** |
| Stepper | `UIStepper` | three taps, from 2 to 5 | **passed** |
| Search field | `UISearchTextField` | typed in, cleared with its button | **passed** |
| Tabs: badge, search tab | `UITabBar`; with a search tab `UITabBarController`, on an iPhone from iOS 26 | a tab | **passed** |
| Title that collapses | `UINavigationController` (§3) | dragged down and back | **passed** |
| Toolbar in groups | `UIToolbar`. Buttons between two dividers share one piece of glass | not executed | seen: `Toolbar` |
| Sheets in a row | `UISheetPresentationController`, one after the other | the first closed, the second came | **passed** |

"Seen" is a picture in light, dark, 1.75 times and the largest type, and from right to left. The arena stays the only truth: after each
report the control is compared with it again, so a choice the app refuses goes back.

## 3. Bars that need a controller, without a second truth

The rule stands: no route is pushed on a `UINavigationController`, and none is the page of a `UITabBarController`.

**The controller is there for its bar only.** The one for a title has a single, empty page, for good: nothing to push and nothing to pop. The
one for tabs has empty pages and asks first (`shouldSelectTab`): the router is told, answers, and only the tab it went to is selected.
Neither knows where the user is. Scion's scroll view stays in Scion's tree with the frame Taffy gave it, and is only named to the
title's controller. `source_a_controller_that_is_there_for_its_bar_has_empty_pages` keeps it so, and `mac_answers` presses a tab that the app
refuses.

| Tried in a small app of its own | Outcome |
|---|---|
| A lone `UINavigationBar` with a large title, made lower as the page scrolls | **failed**: the large title goes, and the small one never comes |
| A controller that is only told of the scroll view | **passed**: both titles, and the insets of the scroll view stay at 0 |
| `tabBarMinimizeBehavior` with a scroll view that is not in the controller's page | **failed**, with a real drag too. The shrinking tab bar is **unsupported** |

`NativeAppBar::page` is the whole page. Where a host has no such bar, Scion draws the title, and that one collapses as well.

## 4. Found on the way, and corrected

- **UIKit added its own insets to every scroll view that reaches the edge of the window**, on top of the room Rust had made: 62 points at the
  top, 34 at the bottom. Hosts set no content inset, and now UIKit does not either.
- **A debug build brought up a keyboard with every menu that a button opened.** The root controller was first responder, to hear a shake. The
  window hears it now.
- The content of a sheet that waits for another one lay on the page meanwhile.
- A search field had black text in the dark. The skeleton had light greys there.
- A sheet or dialog that was asked for while the app started never came, and the app's signal was turned off. There is no window yet then. The
  host waits for it now, two seconds and a half at most.
- A button's title stayed on one line although the layout had made room for two, and was cut in its middle.
- A carousel turned by its own width. It stops at its cards now, one for each swipe (`paging.rs`).
- In a right-to-left app the next screen came from the right, and the way back was at the left edge.

## 5. System behaviour

| What | Outcome |
|---|---|
| A drag takes the keyboard down | **passed** |
| The page makes room for the keyboard on the keyboard's own curve | written. Only frames move with it, so a batch with anything else in it appears at once. How it looks in motion: not executed |
| Reduce Motion: a pressed button fades and does not shrink | written, not executed |
| Bold Text: every weight a step heavier, read once at launch | host-tested. On screen: not executed |
| Back gesture and page transitions from right to left | host-tested for the transitions. The gesture: not executed |
| Pointer of a trackpad on buttons and cards | written, not executed: it needs an iPad |
| Increase Contrast; shortcuts and focus of a hardware keyboard | not built |
| Symbols: rendering modes, scales, effects | not built. A symbol has the weight and size of the text beside it, as before |

## 6. The rows of [apple.md](../framework-09/native-ui/apple.md) §3

Those that were open, on the Simulator: row 1 (bars over black) and row 4 (the sheet of a dark app) **passed**. Row 6 (Reduce Transparency) and row 7
(a saved password, a code from a message): **not executed**. Row 10 (the largest type): the controls here **passed** but for one, a select whose
choice has more letters than the line; the labs are the business of their own record.

## 7. Both labs, on a Mac

Tier **catalyst**, two of the eleven looks: the usual type and the largest, both light. This was before the corrections of the labs' own screens were
on the branch.

| | Pictures | Findings |
|---|---|---|
| Finance | 66 | **failed**: 105 words broken, 22 titles and 1 value cut |
| Travel | 80 | **failed**: 92 words broken, 3 titles cut, 3 out of the window |

Seen in the pictures: the heroes of a city, a journey and a sight begin at the top of the window and not below the status bar, the boxes of the
passcode are clean, and a progress bar has its colour and its height. A title that is one long word gets smaller now, down to the usual size
of text, and keeps its middle. That came after these pictures: not executed on a screen.

**On `bef61bf4`, with the corrections of both on one branch:** all eleven looks, 363 pictures of Finance and 440 of Travel, **passed**: no finding that blocks. In them the
program links the native halves of an app's plugins too, which it did not before `fa50509a`.

## 8. What this does not show

- iOS 15 to 18: no older runtime is installed here. **Not executed**. This said that every newer method was looked up before it was used, and one was
  not: a delegate's, for which a debug build would have ended at the first bar on iOS 15 to 17 ([the review](native-ios-review.md), finding 3).
- An iPad: every page of the gallery was looked at on an iPad Pro 11-inch on the Simulator, 144 pictures without a finding that blocks. The popover of an
  action sheet and its arrow, two columns, the pointer and a window of another size: **not executed**.
- VoiceOver itself. The trees have each control's name, traits and value as UIKit gives them.
- The speed of anything.
