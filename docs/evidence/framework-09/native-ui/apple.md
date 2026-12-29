# Native Apple UI

A2, 2026-12-29; written on `wip/a2-apple-ui` from `9046d75`, built and corrected in step 7. **It compiles for the host and for the simulator's target, and
its host tests ran. Nothing here was seen:** there is no simulator and no iPhone, and no iOS screenshot of Finance or Travel exists in this milestone. Every row is
**code-read** unless it names something else. `file:line` is at step 7; without a directory it is in `crates/scion-ios/src/`.

## 1. What to know first

- **The real materials were in the tree already.** `UIGlassEffect`, `UITabBar`, `UINavigationBar`, `UIToolbar` and sheets with detents
  are mounted since FRAMEWORK-08. What was missing is in §3: a limit to chrome, the app's own appearance, scroll edges, the sheet's material.
- **Neither lab asks for any of it.** No `native_tab_bar`, `NativeAppBar` or `mount_native` in `examples/`; only `benchmarks/perf` has them. On
  iOS 26 the labs would show drawn bars. A19 has to choose `TabBarStyle::Native` and `NativeAppBar`, or the visual standard cannot be met.
- **iOS mounts no dialog, menu, picker, search field, segmented control or stepper of UIKit's** (`native.rs:11`). Scion draws them. Android
  mounts eight of these.
- **The floor is iOS 15.0,** not 17: `store_audit::MIN_IOS_VERSION`, enforced by `ios_floor_tests.rs`.

## 2. Audit

*verified*: the code does it, and a test in the tree covers the decision; *delegated*: Scion does it instead of UIKit, on purpose.

| Piece | Class | What there is, and what is missing |
|---|---|---|
| Stack navigation | delegated | One back stack, in Rust. See "Decision" |
| Back gesture | **defective** in RTL | Own recogniser with the system's edge class, on the left edge only (`mounter/feedback.rs:518`). In Arabic the way back is at the right |
| Navigation bar | partial | Real bar, one item (`mounter/native.rs:443`). No large title, no collapse |
| Tab bar | partial | Real bar, selection owned by the router. No badge, no search tab, no shrinking on scroll (needs `UITabBarController`) |
| Toolbar | partial | Real bar, text or symbol buttons |
| Sheets | verified in logic | `UISheetPresentationController`, any height from iOS 16, swipe reported (`mounter/native.rs:467`). One at a time |
| Alerts, action sheets, menus, context menus | **missing** | Drawn. The requests exist in `scion_core::native`, and iOS refuses them aloud (`navigation.rs:45`) |
| Select, date, time, calendar, segmented, stepper | **missing** | Drawn, as above |
| Search | **missing** | A plain field with the Search key. No `UISearchTextField` |
| Forms | written | §4 |
| Keyboard | partial | Avoided by padding. The system's duration and curve are not used (`observers.rs:41`), and a drag does not dismiss it: `keyboardDismissMode` is never set |
| Pull to refresh, paging, bounce, scroll to top | delegated to UIKit | Stock `UIScrollView` |
| Scroll-edge effect | written | §3. Until now only the bars of controllers would have had it, and there are none |
| Light and dark | written | §3. Following the system was verified in logic; following the *app* was defective |
| Status bar | written, by A6 | It follows the app's own appearance since `5cc197c` (`status_bar_style` in `app.rs`) |
| Reduce Transparency | verified in logic | Glass becomes an opaque fill; a switch redraws it |
| Reduce Motion | partial | The engine obeys. The press animation does not (`mounter.rs:208`) |
| Increase Contrast, Bold Text | **missing** | Not read anywhere |
| VoiceOver: roles, state, modals, escape | verified in logic | `common.rs`, `spoken.rs`. No VoiceOver session on record |
| VoiceOver in a web page or an embedded map | was **defective**, written | One with a label was one closed element: nothing inside could be reached (`spoken.rs:48`) |
| Dynamic Type | corrected, host-tested | The table ended at 2.35. It now has the body sizes of Apple's Human Interface Guidelines (Typography, "Dynamic Type sizes", read 2026-12-29): 14, 15, 16, 17, 19, 21, 23, then 28, 33, 40, 47 and 53 points, over 17. Every text grows by that one factor, where Apple's headings grow by less |
| Background work | written | `Effect::task` ran on the main thread. §6 |
| Right to left | partial | Views are told; frames come from taffy. The back gesture is wrong, above |

**The 17 kinds.** Each mounts the class its row names (`d1_component_hosts.rs`, `d2_context_tests.rs`, by reading the source). Three fall short of their name:

| Kind | Class | Why |
|---|---|---|
| `LazyList` | unsupported | An empty scroll view. iOS also kept a pool of row views that nothing showed; that is gone, and the op says so in the log. **It should stay so:** the rows never reach the arena, and `virtual_list` works |
| `ProgressBar` | partial | Of unknown length it is a still bar, half full |
| `Shimmer` | partial | Two fixed greys, also in the dark |

**Decision: routes do not get a `UINavigationController` stack or a `UITabBarController`.** Either keeps a second answer to "where is the user".
The router can refuse a tab, gate a screen and rebuild a stack from a link, and UIKit would have to be corrected after the fact each time. All
screens also live in one arena with one layout.

What that costs: the system's own pop gesture, titles that collapse, a tab bar that shrinks or becomes a sidebar on iPad.
**What would change the decision:** a device recording in which Scion's back gesture is told apart from the system's, or an iPad app that needs
the sidebar. A17's `every_route()` is then the list to mount against.

## 3. Glass and appearance

| Written | Rule |
|---|---|
| **Chrome only** (`glass.rs:116`) | A `scion:glass` node inside something that scrolls vertically is content. It gets a standard system material, not Liquid Glass, and says so once. An overlay is chrome wherever it was made. This is Apple's own division |
| **The app's appearance** (`mounter/native.rs:427`) | Materials, switches, cursors, the keyboard and web pages took the system's light or dark. Top views and the open sheet now carry what `viewport().dark_mode` says, so A6's `set_appearance` reaches UIKit. The root view keeps the system's, because the host reads it there |
| **Scroll edges** (`edges.rs`) | A bar or glass over the outer third of a visible scroll view is named to it through `UIScrollEdgeElementContainerInteraction` |
| **Sheets** (`mounter/native.rs:581`) | They were always painted. Content without a background now leaves the sheet to the system |

| | iOS 26 | 16 to 18 | 15 |
|---|---|---|---|
| Bars | the system's Liquid Glass | the system's blur | the same |
| `scion:glass`, chrome | `UIGlassEffect`, regular or clear | `UIBlurEffect`, a pixel line on top | the same |
| `scion:glass`, content | `UIBlurEffect` | `UIBlurEffect` | the same |
| Scroll edges | interaction | the bar's background | the same |
| Sheet without a background | the system's material | system background | the same, and only two heights |
| Expanded state for VoiceOver | yes | from 18 | no |

Every newer class or method is looked up first. **An app shows the iOS 26 look only if it is linked with that SDK,** and `UIDesignRequiresCompatibility` must not be in
its plist; no template has it.

**For whoever has a device or simulator with iOS 26:**

1. Bars float and refract; text on them is legible over a photo, a white and a black page.
2. Scrolling content fades under a bar **once**. A bar might bring an effect of its own, and then ours is one too many.
3. Glass does not appear on a card in a list, and the card still looks right in light and dark.
4. A dark app on a light phone: switches, keyboard, sheet and glass are dark. Change it while a sheet is open.
5. A sheet at half height with a clear content shows the system's material. The same on iOS 18 is opaque.
6. Reduce Transparency, on and off, with glass on screen.
7. Every keyboard of §4, a saved password and a message code offered, and a shown password that is not among the suggestions afterwards.
8. VoiceOver walks into a named web page and a named map.
9. An embedded screen, closed and opened again, shows its remote pictures.
10. The largest Dynamic Type size is 3.1 times the default one, and the screens still work there.
11. A slow `Effect::task` started by the first screen does not stop the app, and its result shows without a touch.

Each of these is **blocked** on hardware or a simulator. None has been executed.

`crates/scion-ui/src/bench.rs:215` puts glass on every row of a list. From iOS 26 that measures a blur. A5 should know.

## 4. What a text field is for

**One decision for three hosts.** A3 and I found the same gap and chose the same channel: the text traits, which reach every host already. No op
and no wire format changes.

```rust
cx.text_input(email).content_type(TextContent::Username).keyboard(Keyboard::Email);
password.mount_for(cx, TextContent::NewPassword, "Password", "", theme);
cx.text_input(voucher).capitals(Capitals::All).autocorrect(false);
```

| Item | Values | If absent |
|---|---|---|
| `kb=` | text, email, number, decimal, phone, url | from `fill`: email, phone, url alike; one-time-code is number; the rest text |
| `fill=` | name, given-name, family-name, email, phone, url, username, password, new-password, one-time-code, street-address, postal-code | nothing is offered |
| `caps=` | never, words, sentences, all | names and street: words; postal code: all; no `fill` and `kb=text`: sentences; the rest never |
| `fix=` | on, off | on only with neither `fill` nor another keyboard |

The row is `Property::Entry`, and `EntryNames` in `component.rs` has each host's name for every choice. iOS is filled in and read. **Android's column holds what A3
proposed; `None` is A3's to fill. The web's is the HTML standard's, and the browser shell applies it since A15 (`3faee54`), so the rows name iOS and the web.** `d1_component_hosts.rs` fails if a host reads some of the items, or if its row and its source disagree.

| From A3's proposal | |
|---|---|
| Taken | The channel; email, phone, number, decimal, url, code, new password; their Android flags and hints; **a password that is shown stays a password to the keyboard** |
| Changed | One `input=` became two items. A user name that is an email address needs both answers, and `code` was already two in one |
| Changed | Not a field of `TextTraits`. It has nothing to do with measuring, and `runner_contract_tests.rs` builds that struct in full |
| Not taken | `.numberPad`. It has the digits of the user's language, and `"١٢".parse::<i64>()` fails. iOS uses the ASCII one |

- **The leak A3 fixed was here as well:** the eye took the mask away and left ordinary text, corrected and learned. The iOS host now remembers that a field was masked
  (`mounter/entry.rs:72`), and the stock password fields say `password` either way.
- **A saved password needs more than the field.** iOS fills it in for an app that has the associated domain `webcredentials:<host>` **[Apple]**. `[links] hosts` writes none yet (A12, S4).
- `otp_pin_input` promised a numeric keyboard and had none. It asks for a one-time code now. Finance uses it for a *passcode*, where a message code may be offered: A19.
- `Field::mount` with `Rule::email` asks for an address by itself. `Rule::number` does not ask for the decimal keyboard: its comma does not pass the rule.

## 5. An app extension

`scion open ios --new-extension notify` writes a notification service in Swift to `native/ios/extensions/notify/` and `[ios.extensions.notify]` to
`scion.toml`. The generated project then has a second target (`crates/scion-cli/src/xcode/extension.rs`).

| Asked by A11, A12, A14 | Done |
|---|---|
| Own bundle ID, entitlements, `Info.plist` | `<app>.<name>`; the version is the app's |
| App Group on both sides | `app_groups` goes to the app's entitlements as well |
| Own privacy manifest | an empty one, or the one beside the sources |
| Nothing of the app's code in it | Swift only, no Rust library |
| Refusal where it cannot be built | the direct packager stops before the preflight; a cached shell is not signed again |
| Swift only in one place | A14's rule, SCION005: `native/ios/` of a crate whose `scion-plugin.toml` names `ios` under `[plugin] native`. The generator writes that line, and refuses where a manifest without it is there already |

- **Xcode builds it.** `xcode_builds_the_app_extension` (ignored by default: it needs Xcode) makes the unsigned `.appex` for a device.
- An archive of a whole app with the extension in it: **not executed**. The disk was too full to start it.
- Signing it, and iOS starting it: **blocked**, no account and no device. The first signed build has to register the new bundle ID: by hand, or with
  `--allow-provisioning-updates`.
- `scion deploy` and `scion dev` leave an extension out, and say so. `signing.rs` and the audit read only the main bundle (A12, S11).
- **No plugin's adapter goes into an extension.** Its target compiles the Swift and Objective-C of its own directory, and links neither the Rust library nor an `.xcframework`.
- Widgets, Live Activities, App Intents, share: **unsupported**. A kind is a variant of `ExtensionKind`: its point, its class or `@main`, its frameworks. The first two need SwiftUI sources and no principal class.

## 6. The other two

**An embedded screen that is opened again.** A7 ends the runtime. In the mounter, what is kept by node stayed, and the next runtime numbers its nodes from the start. So the second opening
found its pictures already asked for, and showed **no remote picture at all**. `IosMounter::new` now begins with none of it: pictures, renders on their way, drags, queued motion. The same happened when iOS
connected a new scene.

**Tasks off the main thread.** `scion-ios` never set a task spawner, so an `Effect::task` ran where it was started and the app stood still. Each one now
has a thread, as on Android. The patch that was waiting for this set it after the app's builder had run; the first screen's own tasks would still have
run on the main thread, and with no waker. Both are now set before either build. What relied on the main thread: nothing in this repository starts a task
that touches UIKit. **An app of somebody else's can:** off the main thread, `sdk::haptics` and `sdk::system_ui` do nothing and say nothing, `sdk::device`
answers with placeholders, and the share sheet, the pickers, push registration and the camera refuse. The other way round, a plugin's blocking call was refused on the
main thread, so on iOS none could have worked from a task.

**What announces itself.** The list in `mounter/control.rs` was slider and switch, written out. It now follows from the contract: a control that binds a number or a switch. A new one is in it when its row is.

## 7. Outcomes

| What | Outcome |
|---|---|
| `scion-ios` compiles, lint-clean, for the host and `aarch64-apple-ios-sim` | **passed** |
| 13 tests in `scion-ios/tests/native_ui_tests.rs`, the size table in `ios_common_tests.rs`; 4 in `text_traits.rs`; 1 each in `validate.rs`, `d1_component_contract.rs`, `d1_component_hosts.rs`; 6 in `release_tests.rs` | **passed**, but for `an_app_extension_is_a_target_of_its_own_inside_the_app`: it **failed** on a path that its own test spelled through a link, was corrected, and has not run again |
| Xcode makes the extension out of the generated project | **passed**, unsigned |
| An unsigned archive of an app with the extension in it | not executed: the disk was full |
| `aarch64-apple-ios`, the optional features, and the whole workspace, on the commits of step 7 | not executed when this was written: the disk was full |
| Generated docs (`llms.txt`, the API index) | not executed: stale until regenerated |
| §3's list, keyboards, AutoFill, VoiceOver | **blocked**: no simulator, no device |

Nine of the thirteen iOS tests read the mounter's source, wholly or in part. They show that a call is made, not that UIKit does what it is told.

## 8. For others

| For | What |
|---|---|
| A3 | §4: four items in `ScionText.java`, the `None`s, then `Hosts::ANDROID` in the two `Property::Entry` rows |
| Web | Done by A15 in the browser shell. The second mounter, `scion-web/src/dom.rs`, reads `secure` and none of the four items |
| A3 found, mine to do after its merge | `sdk/network.rs` answers "offline" before the first report; `NetworkStatus::UNREPORTED` is for that |

**Next, in this order:** alerts, action sheets and menus through `UIAlertController` and `UIMenu` (the requests are there, only the host lacks them); the date picker; the back gesture in
RTL; a keyboard that follows the finger.
