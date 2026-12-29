# Navigation ownership audit

Source audit at `6bed49e` (`feat/scion-stability-04`). Read and grep only: nothing was built, run or put on a device. Claims about what UIKit or Android does by itself, rather than what this repository says, are marked UNVERIFIED.

Short paths used below:

| Short | Full |
|---|---|
| `router/lib.rs` | `crates/scion-router/src/lib.rs` |
| `router_host.rs` | `crates/scion-ui/src/router_host.rs` |
| `components.rs`, `responsive.rs`, `adaptive.rs`, `chrome.rs`, `ui/motion.rs` | `crates/scion-ui/src/...` |
| `app.rs`, `mounter.rs`, `mounter/*.rs`, `embed.rs`, `brownfield.rs` | `crates/scion-ios/src/...` |
| `style.rs`, `layout/motion.rs` | `crates/scion-layout/src/...` |
| `*.java` | `templates/android-runner/src/dev/scion/runner/...` |

## Classification

**Navigation overall: CUSTOM.** One Rust store owns the tabs, stacks, modals and gate. Every screen is a plain view in one tree. UIKit supplies one never-pushed host controller, gesture recognizers, animators and a sheet presenter.

| Sub-area | Class | Deciding evidence |
|---|---|---|
| Back stack and tab state | CUSTOM | `RouterState` holds `tabs: Vec<EntryStack<R>>`, `active_tab`, `gate` (`router/lib.rs:308-319`) |
| Native push / pop on iOS | MISSING-NATIVE-INTEGRATION | `PushRoute` / `PopRoute` exist and are ignored (`mounter.rs:1245-1247`) |
| `UINavigationController` | PARTIALLY-NATIVE | Real controller, one root, bar hidden, used to present sheets (`app.rs:1326-1335`, `mounter.rs:2261`) |
| Tab switching | CUSTOM | Hidden / inert flags on `ZStack` children (`router_host.rs:346-362`) |
| `tab_dock` on iOS | PARTIALLY-NATIVE | Custom items inside a real `UIVisualEffectView` (`components.rs:718-790`, `mounter.rs:1595-1630`) |
| `tab_dock` on Android | CUSTOM | No code in the runner or `scion-android` reads `scion:glass` |
| `nav_rail`, `adaptive_nav`, kit `navigation_bar` | CUSTOM | `adaptive.rs:95-223`, `kit/navigation_bar.rs:17-96` |
| Navigation bar, large title | CUSTOM | `components.rs:550-676`, `ui/motion.rs:495-526` |
| Push / pop / modal transitions | CUSTOM | Rust poses and springs, played by `UIViewPropertyAnimator` (`router_host.rs:528-662`, `mounter/motion.rs:138-145`) |
| iOS edge-back gesture | PARTIALLY-NATIVE | `UIScreenEdgePanGestureRecognizer`; transform and commit rule are Scion's (`mounter/feedback.rs:500-506`, `558-601`) |
| Card-modal dismiss gesture | PARTIALLY-NATIVE | `UIPanGestureRecognizer`; no UIKit presentation (`mounter/feedback.rs:713-733`) |
| Router sheet, iOS | PARTIALLY-NATIVE | Real `UISheetPresentationController`, no dismissal callback (`mounter.rs:2214-2281`) |
| Router sheet, Android | MISSING-NATIVE-INTEGRATION | Logged and dropped (`ScionViewMounter.java:954-967`) |
| `BottomSheet::mount` | CUSTOM | `cx.overlay` with a pan (`components.rs:1800-1835`) |
| Search | CUSTOM | `SearchBar` component (`components.rs:308`, `430-437`) |
| Context menu, toolbar | MISSING-NATIVE-INTEGRATION | No references (section 6) |
| Android predictive back | PARTIALLY-NATIVE | System callback, Scion transform (`ScionActivity.java:83-113`, `ScionViewMounter.java:2021-2040`) |
| Android edge-to-edge insets | NATIVE-BACKED | `ScionHost.java:186-190`, `627-695` |
| Deep-link intake | NATIVE-BACKED | OS callbacks into the router (`app.rs:1198-1202`, `1222-1225`; `router_host.rs:827-853`) |
| Restoration | MISSING-NATIVE-INTEGRATION | Rust text snapshot only (`router/lib.rs:1175-1191`) |

## 1. Where navigation state lives

**The router.** The types are in their own crate, `scion-router`, not in `scion-core` or `scion-ui`.

- `Router<R>` is a `Copy` handle over `Store<RouterBloc<R>>` (`router/lib.rs:843-847`).
- `RouterState<R>` (`router/lib.rs:308-319`) holds one `EntryStack` per tab, `active_tab`, `active_sheet`, `pending_ops`, `gate`, `last_transition`, `last_animated`, `revision` and `dropped_entries`.
- A stack entry is a `RouteEntry { id, route, modal }` (`router/lib.rs:41-48`). `EntryId` is unique per push, so the same route pushed twice is two entries (`router/lib.rs:23-29`).
- **Modals are not a separate stack.** `Present` pushes onto the same stack with `modal: true` (`router/lib.rs:648-660`).
- The gate has its own stack (`router/lib.rs:299-304`). While it is closed, `stack()`, `entries()` and `stack_mut()` all resolve to that stack (`router/lib.rs:436-451`, `477-482`).
- `push_for_result` callbacks live outside the store, in a thread-local map keyed by `EntryId` (`router/lib.rs:124-126`).

**The host.** `HostState<R>` (`router_host.rs:111-134`) holds presentation state only: visited tabs, last seen revision and top, `EntryId -> NodeId`, the exiting screen, the uncovered screen, drag state, and pending enter / back / announce work.

**Signals.** The stage subscribes to a selector on `RouterState::revision` and a local `tick` signal (`router_host.rs:258-259`, `270-271`). The dock subscribes to `select_tab()` and an `is_gated() || is_modal()` selector (`router_host.rs:443-444`).

**Arena nodes.**

- The stage is one `cx.keyed(ContainerKind::ZStack, ...)` node (`router_host.rs:267-268`).
- Each mounted entry is one `View` child tagged `scion:route:<route_id>` (`router_host.rs:330-336`; constant at `crates/scion-core/src/runtime.rs:2539`).

**What `mount_with_tabs` builds: Rust-described containers only, no native controller.**

```
vstack  .background(theme.surface)                    router_host.rs:445, 473
├── stage: keyed ZStack, tagged scion:above-bar       router_host.rs:446 -> 267, 421
│   └── one View per mounted entry (scion:route:*)
└── tab_dock (hidden and inert while gated or modal)  router_host.rs:452-471
```

On iOS each `View` mounts as a `UIView` (`mounter.rs:1345-1347`), apart from the dock, whose tag makes it a `UIVisualEffectView` (`mounter.rs:1339-1341`).

## 2. What `UINavigationController` is used for

**It is a host shell and a sheet presenter, not a navigation stack.** Setup, `app.rs:1326-1335`:

```rust
let root_vc = ScionRootViewController::new(mtm);
let nav_vc = ScionNavigationController::with_root(root_vc.as_ref(), mtm).into_super();
nav_vc.setNavigationBarHidden(true);
...
window.setRootViewController(Some(nav_vc.as_ref()));
```

The code that decides nothing is ever pushed, `mounter.rs:1242-1247`:

```rust
// The router changes screens inside this view tree and gives these ops no view to
// show: a controller pushed for them would cover the app with an empty screen, and
// a pop could remove a screen of the app Scion is embedded in.
MutationOp::PushRoute { .. } | MutationOp::PopRoute { .. } => {
    log_unsupported_once("native route transitions (`PushRoute` / `PopRoute`)");
}
```

- `pushViewController`, `popViewController` and `setViewControllers` have no matches in `crates`, `templates` or `examples`.
- The subclass overrides only the two status-bar child methods (`app.rs:1135-1145`).
- The mounter reads `nav_controller` in two places: `present_sheet` (`mounter.rs:2215`) and `dismiss_sheet` (`mounter.rs:2265`).
- When embedded, the controller is **the host app's own** `navigationController()`, which may be `None` (`brownfield.rs:196-197`). With `None`, `present_sheet` returns without a message (`mounter.rs:2215-2217`).

**Router ops do not normally reach the mounter at all.** They wait in `pending_ops` until `flush_to_runtime` drains them (`router/lib.rs:1303-1320`). Outside tests, its only caller is `nav_state::restore` (`router/lib.rs:916`). `RouterHost` never calls it. So:

- `router.present_sheet(..)` alone presents nothing in an app that does not call `flush_to_runtime` itself.
- `pending_ops` grows for as long as nobody drains it.

**Documentation that disagrees with the code:**

- `crates/scion-core/src/mutation.rs:590-591` and `crates/scion-cli/src/docs.rs:647` say iOS pushes an empty view controller. It pushes nothing.
- `crates/scion-cli/src/docs.rs:243` says route transitions drive `UINavigationController`. They do not.
- `Route::title` is documented as the native bar title (`router/lib.rs:232-235`), but no iOS code shows it.

## 3. Transitions and edge-back

**Rust-driven, with native recognizers and animators at the edges.**

Screen change:

1. `router.push(..)` dispatches to the store and bumps `revision` (`router/lib.rs:635-647`).
2. The stage's key closure sees the new revision and calls `sync_transition` (`router_host.rs:276-286`).
3. `sync_transition` picks start and end poses by `TransitionKind` and `TransitionStyle`, and queues `MotionKind::Animate` (`router_host.rs:528-662`). An iOS push enters from `+width` while the old screen moves to `-width * 0.3` (`router_host.rs:531-547`; `layout/motion.rs:262`).
4. The iOS mounter plays it with a `UIViewPropertyAnimator` (`mounter/motion.rs:491-499`, `138-145`).
5. The exiting screen stays mounted for 340 ms, then its scope is disposed (`router_host.rs:48`, `742-758`).

`TransitionStyle` is `Auto`, `Ios`, `Material` or `None` (`router_host.rs:57-66`). Reduced motion and `animated: false` skip the animation (`router_host.rs:513-516`).

iOS edge-back, from touch to screen change:

1. `sync_transition` arms the new top when the stack is deeper than one, through `apply_back_gesture` and `MotionKind::BackGesture { beneath }` (`router_host.rs:682-689`, `724-740`).
2. The mounter attaches `ScionPredictiveBackController` with a left-edge `UIScreenEdgePanGestureRecognizer` (`mounter/motion.rs:598-604`, `387-396`; `mounter/feedback.rs:500-508`).
3. On `Began`, `slide` sends `Pan(Began)` and sets both views' transforms directly on every move (`mounter/feedback.rs:565-573`). Rust runs at the start and end of the drag, not on each move.
4. `handle_back_gesture_event` answers `Pan(Began)` by revealing the screen beneath (`router_host.rs:787-800`).
5. On release, `stack_back_commits` decides (`mounter/feedback.rs:576-586`). The rule is `dx + velocity * 0.2 > width * 0.5` (`layout/motion.rs:275-277`).
6. A commit sends `Swipe(Right)`, and Rust calls `router.pop()` (`router_host.rs:811-815`). A cancel sends `Pan(Ended)`, and the native side springs both views home (`mounter/feedback.rs:588-597`).
7. The pop animation continues from the dragged pose at the finger's release speed (`router_host.rs:593-602`; `mounter/motion.rs:497-498`).

The router therefore changes **only on commit**. UIKit's `interactivePopGestureRecognizer` is never referenced. An iOS card modal gets a drag-down recognizer instead, which ends in `router.dismiss()` (`router_host.rs:681`, `817-822`).

Android sends system back into the same handler: `ScionActivity.java:98-102` -> `ScionViewMounter.java:432-442` -> `dispatchSwipe(handler, 1)`.

## 4. Tabs and materials

### Tabs

- `Route::TABS` and `Route::tab_roots()` are **app conventions, not framework API**. The Travel Lab defines both (`examples/scion-travel/src/routes.rs:84-94`); the `Route` trait has neither (`router/lib.rs:228-257`). A test keeps their lengths equal (`routes.rs:265`).
- `Router::create_with_tabs` makes one stack per root (`router/lib.rs:982-991`, `392-409`).
- Tabs build on first visit and then stay mounted, hidden and inert (`router_host.rs:296-305`, `360-361`).
- Tapping the active tab pops it to its root; tapping another calls `switch_tab` (`router_host.rs:457-465`).
- `router.gate(fn() -> bool, fallback)` covers every tab with the gate's own stack (`router/lib.rs:1216-1222`, `323-340`).

### What `tab_dock` is made of

A `vstack` holding a 52pt `hstack` of tappable `vstack`s (indicator pill, icon, label) and a bottom safe-area spacer (`components.rs:718-787`). It ends with (`components.rs:788-790`):

```rust
.tag(GLASS_DOCK_TAG)
.background(theme.surface_elevated)
.width(Dimension::Percent(100.0))
```

What that opaque colour becomes:

| Host | Result | Evidence |
|---|---|---|
| iOS with `UIGlassEffect` | Tints the glass at 65% alpha | `mounter.rs:2420-2430` |
| Older iOS | Ignored; `SystemChromeMaterial` blur with a hairline | `mounter.rs:1612-1629`, `2432-2440` |
| Android | An ordinary opaque fill; `surface_elevated` ends in `FF` in every built-in literal | no `scion:glass` match in the runner or `scion-android`; `theme.rs:123`, `172`; `presets.rs:340-606` |

`chrome.rs:5-6` promises a translucent Material surface on Android. No code implements it.

**The iOS glass has nothing to blur.** The dock is a sibling *below* the stage, so content never passes under it (`router_host.rs:445-452`). Behind it is the shell's opaque `theme.surface` (`router_host.rs:473`), and in the Travel Lab a second one (`examples/scion-travel/src/lib.rs:166`). `adaptive_nav` has the same arrangement (`adaptive.rs:207-214`).

### Opaque custom backgrounds where a system material could be

| Place | Line | Note |
|---|---|---|
| Shell behind the dock | `router_host.rs:473` | Flat fill under the glass |
| Travel Lab root | `examples/scion-travel/src/lib.rs:166` | Second flat fill under the glass |
| `tab_dock` | `components.rs:789` | Tint on glass, opaque on Android |
| `nav_rail` | `adaptive.rs:169` | No glass tag |
| Kit `navigation_bar` | `kit/navigation_bar.rs:94` | `surface_container()`, no glass tag |
| Parallax compact bar | `ui/motion.rs:523` | The bar that fades in over a hero |
| `sticky_bar` | `components.rs:1119` | Bottom action bar |
| `PageScaffold` screen | `responsive.rs:653` | Behind `app_bar` and the large-title bar, which set no background of their own |
| Travel `immersive` / `collapsing` screens | `screens/mod.rs:164`, `202` | Full-screen fill |
| Travel `media_button` | `screens/mod.rs:108` | Deliberate, for contrast (`screens/mod.rs:90-91`) |
| Native sheet view | `mounter.rs:2242` | `systemBackgroundColor` over the sheet's own background |
| Sheet and toast surfaces | `components.rs:1905`, `1704` | `Elevation::Overlay` fill (`theme.rs:351-355`) |

### The Travel Lab's shell

- One `zstack` holds, in order: `RouterHost::mount_with_tabs`, `toast_host`, `filing_sheet` (`examples/scion-travel/src/lib.rs:154-165`).
- It forces `TransitionStyle::Ios` on both platforms (`lib.rs:155`), as does the Finance Lab (`examples/scion-finance/src/lib.rs:140-142`).
- Its header patterns are `pushed`, `root`, `immersive` and `collapsing` (`screens/mod.rs:73-205`).
- In `pushed`, the app bar is part of the scrolling body, so it scrolls away (`screens/mod.rs:76-79`; `responsive.rs:466-472`, `551-554`).
- `filing_sheet` uses `BottomSheet::mount`, the custom overlay, not a native sheet (`screens/saved.rs:288`).
- It only pushes. There are no `present`, `parse_deep_link` or `nav_state` calls in it.
- Its `title()` is an inherent method (`routes.rs:98`), not the trait's, so `PushRoute` would carry no title.

## 5. What a native container would have to preserve

### Router guarantees

| Guarantee | Where | What makes it hard to map |
|---|---|---|
| Closed gate builds nothing behind it | `router_host.rs:249-254`; test `981-1015` | A tab controller given its children up front must not build them |
| Gate has its own stack, tabs untouched | `router/lib.rs:295-304`, `348-355` | It is a cover over all tabs, not a tab |
| Navigation re-checks the gate first | `router/lib.rs:614-633` | A native tap changes tabs unless something vetoes it |
| Lazy, then permanent, tab roots | `router_host.rs:296-305`; test `1018-1064` | Scroll and signals survive switching |
| Active-tab tap pops to root | `router_host.rs:458-461` | Must happen exactly once |
| Per-instance entry identity | `router/lib.rs:23-29` | A controller must map to an `EntryId`, not a route |
| Modals sit in the tab's stack | `router/lib.rs:648-660` | UIKit presentation is outside the navigation stack |
| Deep link sets tab and whole stack | `router/lib.rs:757-807` | Behind a closed gate it applies silently to the tab (`791`) |
| Results are delivered once | `router/lib.rs:128-140`, `1057-1077` | Any native dismissal must reach the router, or the callback never runs |
| Popped screens are disposed after exit | `router_host.rs:742-758` | Disposal is on a 340 ms timer, not a native completion |
| Restoration replays router events | `router/lib.rs:891-921` | The saved text covers tabs and stacks; not the gate stack, modal flags or `active_sheet` (`880-887`) |
| Transition style, reduced motion | `router_host.rs:513-516` | `Material` and `None` on iOS have no default UIKit equivalent (UNVERIFIED) |
| Interruptible transitions | `router_host.rs:518-522`; test `1126-1174` | A push may arrive before the last one settles |
| Screen-reader announcement | `router_host.rs:502-511` | UIKit may also announce (UNVERIFIED) |
| Scroll kept on revealed routes | `mounter.rs:1131-1139` | Depends on the `scion:route:` tag |

### Layers in the same `zstack`

Toasts and overlay sheets are later siblings of the whole router shell (`examples/scion-travel/src/lib.rs:163-164`), so they cover the dock. If screens moved into separate controller views, one root view could no longer order all three.

### Safe-area ownership

- The dock owns the bottom inset through a spacer inside its glass (`components.rs:782-786`).
- `scion:above-bar` tells screens to add neither the bottom inset nor keyboard room, **but only if a visible sibling follows the stage** (`style.rs:354-369`, `390-400`). With a native tab bar there would be no such sibling, and that check would return false.
- `SAFE_TOP_TAG` spacers read one global `viewport.safe_insets.top` (`style.rs:127-131`). A native bar that adds to a controller's safe area would change that number for every screen.

### Double-ownership risks

| Risk | Conflicting code |
|---|---|
| **Two back stacks.** UIKit pops by itself; the router pops only on a committed swipe | `router_host.rs:811-815` against `UINavigationController` |
| **Two edge gestures.** Scion's recognizer is on each pushed screen. In an embedded app the host's own pop gesture may also be live; nothing coordinates them (outcome UNVERIFIED) | `mounter/feedback.rs:500-508`; `brownfield.rs:196` |
| **Two animations.** Scion transforms the same views UIKit would be sliding | `router_host.rs:541-561`; `mounter/feedback.rs:570-573` |
| **Two tab selections.** `active_tab` is changed by dock taps, deep links and restore | `router_host.rs:463`; `router/lib.rs:723-730`, `768`, `899` |
| **Two lifetimes.** Rust removes a screen's node after 340 ms, whatever UIKit is doing | `router_host.rs:749-757` |
| **Two layout authorities.** Rust sets frames for nodes that a controller would also size | `mounter.rs:1893-1905`; the sheet already needs an exemption at `1896` |
| **A pop into someone else's app.** The embedded controller belongs to the host | `brownfield.rs:196-197`; comment at `mounter.rs:1242-1244` |

### Desync that exists today

1. **iOS sheet.** No presentation delegate is set (`mounter.rs:2214-2262`; `UIAdaptivePresentation` has no matches). If the user drags the sheet away, `active_sheet` stays `Some` and `sheet_host` stays set.
2. **Android second stack.** The runner keeps its own `routeStack` (`ScionViewMounter.java:236`), filled by `PushRoute` (`4261-4262`). Restoring flushes those ops (`router/lib.rs:916`), but later `router.pop()` calls are not flushed. At a root screen, back is then taken by `popRoute` (`ScionViewMounter.java:443-446`), which slides the root view and tells the router nothing.
3. **Android card modals under `TransitionStyle::Ios`.** The modal gets `DismissGesture` instead of `BackGesture` (`router_host.rs:681`, `733-737`), which Android ignores (`ScionViewMounter.java:1568-1570`). With `routeStack` empty, `canHandleBack()` is then false (`427-429`) and the back callback is unregistered (`ScionActivity.java:120-131`), so back would leave the app. Neither Lab presents a modal route today.
4. **Dock over a modal flow.** `is_modal()` looks only at the top entry (`router/lib.rs:429-431`). Pushing from a modal makes the top non-modal, so the dock returns (`router_host.rs:444`).

Items 2 to 4 are read from the code and were not reproduced on a device.

## 6. Navigation-adjacent native APIs

Whole-word grep over `.rs`, `.java`, `.kt`, `.swift` and `.m` in `crates`, `templates` and `examples`.

| API | Matches | State |
|---|---:|---|
| `UITabBarController`, `UITabBar`, `UITab` | 0 | Unused |
| `UINavigationBar`, `UINavigationBarAppearance` | 0 | Unused; the bar is hidden at `app.rs:1328` |
| Large titles (`setPrefersLargeTitles`) | 0 | Unused; imitated at `components.rs:609-676` |
| Scroll-edge appearance (`scrollEdge`, `ScrollEdge`) | 0 | Unused |
| `UIToolbar` | 0 | Unused |
| `UISearchController` | 0 | Unused |
| `UIContextMenuInteraction` | 0 | Unused |
| `interactivePopGestureRecognizer` | 0 | Unused |
| `UISplitViewController` | 0 | Unused |
| Android predictive back | `OnBackInvokedCallback` 4, `OnBackAnimationCallback` 2 | **Used** |
| Android edge-to-edge | `setDecorFitsSystemWindows` 1, plus inset listeners | **Used** |
| `NSUserActivity`, `onSaveInstanceState` | 0 | Unused |

**Predictive back:**

- API 34+ uses `OnBackAnimationCallback`, API 33 a plain callback, and older versions `onBackPressed` (`ScionActivity.java:83-113`, `224-229`).
- It is enabled in the manifest (`AndroidManifest.xml:18`) and in shipped builds (`crates/scion-cli/src/ship.rs:1211`).
- The callback is registered only while Scion can handle back (`ScionActivity.java:116-133`).
- `onBackStarted` is not overridden, and nothing sends `Pan(Began)`. The screen beneath therefore stays hidden while the top one shrinks.
- `ScionFragment` takes no part in back handling (`ScionFragment.java:12-14`).

**Edge-to-edge:** system bars are transparent on every version. API 30+ uses `setDecorFitsSystemWindows(false)`; older versions use layout flags (`ScionHost.java:635-673`). Keyboard height is reported as 0 below API 30 (`ScionHost.java:688-694`).

**Bindings:** the locally cached `objc2-ui-kit` 0.3 source contains generated files for all of the unused UIKit classes checked: tab bar, navigation bar, toolbar, search controller and context menu.

## 7. Seams available

| Seam | Where | What it offers |
|---|---|---|
| Semantic `tag` | `crates/scion-core/src/node.rs:642`; read at `mounter.rs:1333-1337` | The mounter picks a native class from a string on the node, with no new `WidgetKind`. iOS reads tags straight from the arena; Android does not. |
| `scion:route:<id>` | `router_host.rs:334`; `mounter.rs:1131` | Every screen's root view can already be found by the iOS mounter. It names the route, not the `EntryId`, so duplicate pushes share a tag. |
| `PushRoute` / `PopRoute` | `crates/scion-core/src/mutation.rs:592-604` | Cross-platform ops with id, title and `animated`, already encoded for each host. They carry no `NodeId` and no tab, and there is no tab-switch op. |
| `PresentSheet` and `scion:sheet` | `mounter.rs:2214-2281`; `chrome.rs:48` | A working example of moving a Rust subtree into a native controller's view and back, including the layout exemption. It has no callback into Rust. |
| `TransitionStyle` | `router_host.rs:57-82` | One public switch, resolved per platform in one function. |
| `TransitionKind`, `last_animated`, `revision` | `router/lib.rs:52-69`, `461-475` | A readable description of each change. It is the last one only; several changes in one frame collapse. |
| Back-gesture protocol | `router_host.rs:779-825` | The router accepts `Began`, `Ended` and `Swipe` whatever recognizer sent them. iOS and Android already share it. |
| `set_navigation_controller` | `mounter.rs:892-894` | The mounter already holds the controller, standalone or embedded. |
| `WidgetKind::PlatformView` | `crates/scion-core/src/mutation.rs:47`; `embed.rs:78-117` | Hosts a registered `UIView` with create, update and unmount. It is a leaf view: no child controller containment and no Rust children. |
| `with_native_view` | `crates/scion-core/src/runtime.rs:4136` | Hands the app the mounted native view after mount. |
| `scion:above-bar`, safe-area tags | `style.rs:332-400` | Inset ownership is already declared per container rather than hard-coded. |
| `ScionViewController` | `brownfield.rs:87-199` | A Scion screen as a real `UIViewController`, limited to one runtime per process (`brownfield.rs:11-12`). |

### In short

- There is **one** source of navigation truth today on iOS: `RouterState`. The native controller holds no competing stack because route ops are ignored on purpose.
- Android already has a second one, `routeStack`, which is normally empty and fills on restore.
- The sheet is the only place where a native container holds Scion content. It shows both the working pattern (reparenting) and the missing half (no dismissal report to the router).
- The existing ops cannot drive native containers as they stand: they lack a `NodeId`, an `EntryId` and a tab, and `RouterHost` does not flush them.

## UNVERIFIED

- All runtime behaviour, including the four desync cases above.
- How UIKit's pop gesture and Scion's edge recognizer interact in an embedded app.
- How the iOS 26 glass looks over the flat fill, and whether `mounter.rs:2242` hides a system sheet material.
- Whether a native transition would duplicate Scion's screen-reader announcement.
