# Finance and Travel beside the best app of their kind

> **31 December 2026, afterwards.** An independent tester used both apps as an accountant and a traveller would, and none of the checks below had seen
> what they found: Finance counts a refund as income, loses money in a transfer, ignores "carry what is left" and moves a bill from the 31st to the
> 28th; in Travel every new journey begins in Lisbon, and its budget takes no entry. What is below is about how the apps look and what was touched,
> and it stands. The rest is being corrected, and another tester follows.

31 December 2026, on `0d8c80ad`. Tiers: **headless** (`scion verify`, 24 scenarios a screen, text measured by a mock), **catalyst**
(`scion verify --native`, eleven looks a screen, UIKit in a window of a Mac), **simulator** (iPhone 17 Pro, iOS 26.3, by hand). No phone was used.

## What ran

| What | Tier | State |
|---|---|---|
| Tests of both apps and their domains, `scion-ui`, `scion-layout`, `choices_tests` of `scion-ios` | headless | 566 **passed**; 1 ignored (the cold launch of Travel in a process of its own) |
| `scion verify --all-screens` | headless | Finance 45 routes and states, Travel 54, **passed** |
| `scion verify --native` | catalyst | Finance 495 of 495, Travel 594 of 594, **passed** |
| Lints of both apps, `scion-ui` and `scion-layout`; of `scion-ios` for the Simulator, a phone and a Mac window; of the wasm crates; `scion check` | compiled | **passed** |
| Lints of `scion-android`, the whole workspace, `aarch64-linux-android` | | *not executed* here |
| First launch, a payment and a stop written down, the app ended and opened again, the lock with a wrong and a right passcode, map, sheet, context menu, dark, large type, light and dark switched while the app is open, Face ID refused, cancelled and recognised | simulator | **passed** |
| Reduce Motion | headless | **passed**; simulator *not executed* |
| The drawn forms of Android and the web, as pictures | | *not executed* |
| Haptics | | *not executed*: a Simulator has none |

Contact sheets of the main screens, light and dark, and nine pictures from the Simulator: `~/.scion/evidence/framework-10/labs-native/`.
On the contact sheets the icons of the tab bar stand on their labels. A window of a Mac gives that bar 49 points; on the Simulator it is right.

## What is there now

- **Bars** are UIKit's: tabs with a search of their own and a badge, titles that collapse, forms that close with a cross. Menus, sheets, date, time and
  choice are the system's. Android and the web draw the same.
- **Travel has 96 photographs** from Wikimedia Commons (CC0, CC BY, public domain; `assets/CREDITS.md`, 12 MB). Seven were cut so that nobody can be
  recognised and no name or date is printed on them. The map is Apple's where there is one, and otherwise a plan that says it is one.
- **Workflows that were missing:** a savings goal can be begun and deleted; a payment that repeats makes a bill; a bill whose day has gone by has a next one;
  a stop begins at the first free time and an overlap is named; what is deleted can be taken back. Face ID, Touch ID or a fingerprint opens Finance in
  place of the passcode, which the specification asked for and nobody had built; not on a phone that does not hold the passcode.
- **States with a route:** somebody who begins (11 screens in Finance, 12 in Travel), what is gone, and a change that could not be saved. There is no
  loading and no offline state, because everything but the ground of the map is on the device before the first frame.

## Faults that pictures and hands found and no check had

| Found | State |
|---|---|
| A message ("Saved") covered the whole window, in every app that puts it in a stack | *closed*, with a test |
| It stayed for good when the page that sent it had closed | *closed*, with a test |
| It was behind the keyboard | *closed*, with a test |
| A card with a gradient lost its words | *closed* in the host; seen, no test |
| The tab bar showed "Dis…" or no label after an introduction | *closed* in the host; seen on a fresh install, no test |
| Finance locked itself when the phone turned dark | *closed*, with a test |
| A dark title lay on the photograph while the page was scrolled | *closed*, with a test |
| An open sheet under a page with a changing name did not come back after the system ended the app | *closed*, with a test |
| From right to left a line over time ran against its labels | *closed*; seen, no test |

## What is still worse than in a leading app, by value

1. **Android and the web were not looked at.** Their audit passes; whether they look good is unknown.
2. **The first time a picture grows into its page the frame is brown for about a second**, until the file is decoded at its new size. The second time it is there.
3. **The lock** does not bring the keyboard up by itself: an app cannot ask for the focus when a screen appears.
4. **On a tablet a small sheet is still a sheet** and not a popover at its button. The host has popovers for menus and lists of actions only.
5. **"Save" is at the foot of a form** and not in its bar, so a long form has to be scrolled.
6. **Titles in Travel** are in the system's type and all other headings in a serif: the bar takes no typeface.
7. The menu of a place says "Save or remove", because a menu is not built again when its place is saved.
8. The tower of Belém stands for the sight, for its country and for the first day. Pictures are 1080 to 1200 pixels wide, which a hero on a large phone shows.
9. The tab bar does not shrink while a page is scrolled (`native-ios.md`: unsupported).
10. Both apps speak English only, from right to left as well.

## For others

- `scion dev` signs a Simulator build without a keychain entitlement, so secure storage refuses there. Signed by hand with one, the lock worked.
- Numbers 2, 3, 4 and 6 need the iOS host or the core.
