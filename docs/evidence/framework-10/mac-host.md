# An iOS app in UIKit on a Mac

30 December 2026, macOS 26.2 on an M1 with 8 GB, Mac Catalyst. The tier is **catalyst** unless a line says otherwise: real UIKit
in a window, not an iPhone. Pictures and trees are in `~/.scion/evidence/framework-10/catalyst/{finance,travel,rows}/`, each with an
`index.html`; a name like `goals/phone-dark` below is a file there. How to use it: [TESTING.md](../../TESTING.md).

## 1. What there is

| Command | What it does |
|---|---|
| `scion dev --platform ios --device mac` | the app in a window of a phone's size, with hot reload. The default for iOS when no Simulator is booted and no iPhone is attached |
| `scion device screenshot --platform ios --id mac` | a picture and the native tree of that app, drawn by itself |
| `scion verify --native` | every declared screen in eleven looks, with findings |
| `scion verify --native --baseline <dir>` | the same, compared with stored pictures |

## 2. What was run

| What | Outcome |
|---|---|
| Finance: 33 screens (26, and 7 in other states) in 11 looks, 363 pictures, in 73 to 103 s | seen; **failed**: 104 blocking findings, §4 |
| Travel: 40 screens (26, and 14 in other states) in 11 looks, 440 pictures, in 98 s | seen; **failed**: 46 blocking findings, §4 |
| The rows of [apple.md](../framework-09/native-ui/apple.md) §3, as an app of 12 screens (`crates/scion-cli/tests/fixtures/native-rows`) | §3 |
| Hot reload in the window, on Finance | **passed**: two edits of a text, each on the screen after it (picture and tree). A reload took 0.3 s when only the guest was built, and 4.7 to 5.1 s with its crates |
| `native_verify.rs`: planted faults found in UIKit; UIKit's own views on the first frame; the size and insets of the window; nothing of it in a release build | **passed**, by name (they are ignored by default) |
| `mac_exit.rs` | **passed**, by name |

Stored pictures: 33 of Finance, compared with those of a second run, were all the same file.

Every picture held still: two in a row were equal in all 803 of the labs.

**The mock of the headless audit is wider than Apple's type.** Over 21,483 texts, one line of Apple's is 0.91 times as wide in the middle, and
between 0.67 and 1.3 times at the ends. In 3,618 cases the mock wants a line more than Apple, in 7 a line less. So the headless audit complains too often and seldom
misses a cut text. What it does miss is the title of a button that is cut in its middle: it measures those as text that wraps.

## 3. The eleven rows of apple.md

Seen on a Mac and, with the same program, on an iPhone 17 Pro in the Simulator (iOS 26.3, pictures in `../simulator/rows/`).

| Row | Outcome | What was seen |
|---|---|---|
| 1. Bars float, text on them is legible | **failed** over black | Liquid Glass, floating and bending what is behind it (`BarsPhoto`). The title of a bar over black content in a light app is black on black (`BarsBlack`), and on the iPhone so is the chosen tab |
| 2. Content fades under a bar once | **passed** | `ScrolledUnderBars`, at the top and at the bottom |
| 3. No glass on a card in a list | **passed** | A standard material, legible in light and dark (`CardInList`) |
| 4. A dark app on a light phone | **failed, corrected** but for the sheet | Switches, slider, field and bars were light. §5. On the iPhone the glass of a sheet is still light, under the white text of the dark app (`SheetDarkApp/light`). The keyboard: not executed |
| 5. A sheet at half height shows the system's material | **passed** on the iPhone | `SheetHalf/light`. On a Mac UIKit puts a sheet in a window of its own, 581x641 points. iOS 18: not executed |
| 6. Reduce Transparency | not executed | It is a setting of the owner's Mac |
| 7. Keyboards, saved password, message code | not executed | No keyboard comes up in a window. The Simulator can show them |
| 8. VoiceOver walks into a web page | structure **passed** | The page is a group with a name and not an element, so what is in it can be reached. VoiceOver itself: not executed |
| 9. A screen opened again shows its remote pictures | **passed** | `RemotePicture`, in each of three runtimes one after the other |
| 10. The largest type | **failed** | The host scales by 3.1. The screens do not hold up: §4 |
| 11. A slow task does not stop the app, and its result shows | **passed** | `SlowTask`: 1.2 seconds, and nothing was touched |

## 4. What looks wrong, for the next packages

**For *native-ios* (the host's controls):**

| | What | Picture |
|---|---|---|
| 1 | **The sheet of a dark app on a light phone is light glass under white text.** The controller has the app's appearance, and what UIKit puts around it does not | `simulator/rows/SheetDarkApp/light` |
| 2 | **A text field without a background paints its own:** a white box in light, a black one in dark. Passcode, search in both labs | `lock/phone-dark`, `journey-1-day-0-add/phone-dark` |
| 3 | A progress bar is the system's blue and not the app's accent, and 4 points high where Rust computed 8 | `goals/phone-light`, `journey-1-packing/phone-light` |
| 4 | The title of a navigation bar over dark content in a light app (row 1 above) | `BarsBlack/phone-light` |

**For the owner of `scion-ui`:**

| | What | Picture |
|---|---|---|
| 1 | **A segmented control shows the wrong choice until it is touched.** The pill is moved by an effect that reads the width of the track from a plain `Cell`, which is zero when the effect runs first. Every choice but the first is affected, on every host that plays motion | `budget-form/phone-light`: Monthly is chosen, the pill is on Weekly. `transaction-form-1`, `taste` |
| 2 | Its titles are cut in the middle: "Inv…nts" at the usual size, dots at the largest, where the pill does not grow either | `account-form/phone-light`, `account-form/phone-light-largest` |
| 3 | From right to left the chevron of "Back" and the arrows of a month still point left and right as before | `calendar/phone-light-rtl` |
| 4 | "100%" in a ring is cut from 1.75 times the type | `goals/phone-light-1.75x` |

**For the owner of the labs' screens:** titles that break inside a word at the largest type ("Insight s", "Budget s", "Discov er"); a category that gets
40 points beside its amount (`budgets/phone-light-largest`); days of the calendar that touch each other; the first line of a hero that is cut off
(`discover/phone-light-largest`); the caption of the gallery and its counter outside the window from 1.75 times (`gallery-1`); the pins of the map, all at one edge
from right to left (`map-1/phone-light-rtl`); a donut whose figure runs over the ring (`analytics/phone-light-largest`).

Items 2 and 3, and the first three of the next table, look the same on the iPhone in the Simulator.

## 5. Corrected

- **Bars, sheets and the app's appearance were missing after a launch** until something else happened. A flush left them to the next one when input was waiting, and
  UIKit reports the viewport during most flushes. When it had not changed, no other flush came. Seen in the capture, which boots the runtime as an app does.
- **An app that shows a view of its own aborted when it ended** (`exit`), which is a crash report on every end. `mac_exit.rs` failed before and passes.

- **`scion dev` could not hot reload an app that calls the framework `scion`,** which is every scaffolded app and both labs, on any device: it asked Cargo for
  `scion-framework/hot-reload`, and Cargo wants the name the app uses. A test failed before and passes.

## 6. How far a Mac can be trusted

The 33 screens of Finance, at the size and with the insets of an iPhone 17 Pro, in light, dark, the largest type and right to left, on both:

- The same nodes and the same native classes, in all 132 pairs. 1 of 4,377 texts has another number of lines.
- At the usual size text is 3 per cent narrower on the iPhone in the middle, 11 at most, and at the largest size the same. Half of all views are where they are on the Mac to
  0.2 points, and 99 of 100 to 5. At the largest size small differences in height add up down a page: half of the views are 7 points off, and 1 in 100 by 95.

So a picture from a Mac is not one to compare a phone's with. What differs besides is UIKit's own drawing:

| On a Mac | On the iPhone |
|---|---|
| The titles of the native tab bar lie on its icons, because the bar is lower there | they do not |
| Switches, sliders and tinted glass are grey, as in any window that is not in front | in their colours |
| A sheet is a window of its own | a sheet, at the height that was asked for |
| Glass over black stays light | turns dark, and the chosen tab with it |

So the Mac is good for layout, text, labels, touch and the app's own drawing. Bars, sheets and colours of system controls want the Simulator.

## 7. Open

- **Hot reload of Finance lands on the tab "You"** and not on the introduction it was on. The guest starts without the app's gate, which is a gap of the reload on every
  device, and not of this host.
- `scion verify --native` runs on a Mac only. The program it generates also runs on a Simulator (that is how §6 was made), and no command starts it there.
- A gate step for the two rows of TESTING.md that need a Mac, and for the lint of `aarch64-apple-ios-macabi`.

## 8. What this cannot show

- An iPhone: its idiom, its status bar, Dynamic Island, keyboard, sheets, gestures and speed. A window has the idiom of an iPad.
- Whether an amount is right or a colour is ugly: §4 has six faults that only looking at the pictures found.
- A control outside the window: its frame, text and label are judged, a touch on it is not. The report counts them.
- A screen that shows today's date differs tomorrow. Both labs can fix it (`set_today`), and `build_app` does not.
