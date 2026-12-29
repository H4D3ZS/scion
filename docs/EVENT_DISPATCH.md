# Native events and the flush

What a host does when the OS calls back while it is applying a frame, and what an app can rely on.

## The invariant

A host (`scion-ios`, `scion-android`) keeps the runtime, the layout engine and the mounter in one
`scion_core::ingress::HostCell`. The callback that flushes holds that cell from the first event it
queues to the last native mutation it applies. UIKit and Android call back from inside that work:

| Native mutation in a flush | Synchronous callback it causes | Confirmed how |
| --- | --- | --- |
| `UIScrollView.setContentOffset:` (a `ScrollTo` motion, a rebuild) | `scrollViewDidScroll:` | by design of UIKit; the handler event goes through the ingress |
| `View.scrollTo` (a `ScrollTo` motion without animation) | `OnScrollChangeListener` → `nativeDispatchScroll` / `nativeDispatchScrollMotion` | reproduced on the Android 16 emulator: a release app aborted with `RefCell already borrowed` before the ingress (knowledge entry 0029) |
| a layout or trait pass UIKit runs while frames are set | `traitCollectionDidChange:`, `viewDidLayoutSubviews`, `viewSafeAreaInsetsDidChange` | reproduced on the iOS 26.3 Simulator for the trait pass: the dark-mode change was lost (knowledge entry 0028) |
| `becomeFirstResponder` (a `SetFocus` op) | `UIKeyboardWillChangeFrameNotification` | traced on the Simulator with focus set from the build: the notification arrived **after** the flush, state free. Not a re-entry |
| `DestroyView` of the focused text input (a rebuild without it; a ghost retained does the same `endEditing:`) | `UIKeyboardWillChangeFrameNotification` with height 0 | reproduced on the Simulator: `keyboard height 0 (busy: true)` during the flush applying `DestroyView`, delivered after it, keyboard gone and inset back to 0. Before `f084055` this height was lost and the layout kept the keyboard's inset |
| the layout pass the keyboard's dismissal causes | `viewDidLayoutSubviews` | reproduced on the Simulator: two viewport changes arrived during the flush that delivered the keyboard height, and were delivered in the next round |
| `presentViewController:` / `dismissViewController:` (a router sheet) | the root controller's layout callbacks | traced on the Simulator: no callback arrived during the flush that presented or dismissed the sheet |
| a rotation | `viewWillTransitionToSize:`, `viewDidLayoutSubviews` | traced on the Simulator: none arrived during a flush |

The traces are `accept/final/reentry/ios-trace.run*.log` in the evidence folder: a debug build of a
scratch app, driven by `agent-device`, with the host's own `arrived during a flush (applying …)`
lines. A brownfield host application was not available; its `viewWillAppear:` / `viewDidDisappear:`
lifecycle goes through the same `handle_lifecycle` and is covered by inference only.

The invariant every host upholds:

> No native callback borrows the app state while a flush holds it; no required state transition is
> lost because of that; and no delivery runs a flush from inside a flush.

Structurally: the state can only be reached through `HostCell::with`, which fails with `Busy` from
inside a flush, and `HostCell::ingress`, which never fails. A callback therefore has two outcomes and
no third: it runs on the state, or it leaves its input. There is no `borrow_mut` on the state outside
`scion_core::ingress`, so a second mutable borrow cannot be written.

## What waits, and how

`with` delivers the ingress as soon as the closure lets go of the state, and again for what that
delivery brought, up to four rounds. What is left after four rounds stays pending; the host keeps its
frame pump awake while anything is pending (iOS `demand()`, Android `nativeFrameDemand`) and
delivers it on the next frame. A scroll handler that scrolls another view on every delivery therefore
costs one frame per round, never the UI thread.

| Kind | Examples | While waiting | Delivered |
| --- | --- | --- | --- |
| Ordered | handler events (tap, text, scroll, focus, swipe, pan, navigation), lifecycle changes | in order; the event queue keeps the newest 1024 and counts what it dropped | after the settings, before the samples; one flush follows |
| Latest wins | keyboard height, font scale, the reduced-motion switch, a viewport read (iOS), the whole viewport (Android) | the last one replaces the earlier | first |
| Flag | a trait change, a display change (iOS) | once | with the viewport; the panel ceiling is read again after the flush |
| Samples | scroll-linked and pan motion samples | in order; the engine takes the last of a node per frame | into the host's sample buffers, for the next frame |

A viewport request on iOS carries at most the size a rotation announced (`viewWillTransitionToSize:`).
The latest request decides: the later a callback, the newer what it reads. A request after the
rotation reads the real bounds, so a stale announced size cannot overwrite them.

Events for a tree that a rebuild replaced are forgotten (`Ingress::forget_tree_input`): the new tree
reissues handler ids, and an event for an unknown id is ignored by the runtime in any case.

Overflow: 1024 handler events is more than any frame produces; past it the oldest are dropped and the
count is logged once in debug builds. Nothing else is bounded by a cap, because nothing else can grow
inside one frame.

## Every entry point, by platform

### iOS (`crates/scion-ios/src/app.rs`)

| Entry | Input | When busy |
| --- | --- | --- |
| `enqueue_event_and_flush` (every control, scroll delegate, text, focus, swipe, embed) | handler event | left: ordered |
| `pump_display_link` | vsync | skipped; the flush paces the link |
| `IosWaker::wake` (async completions) | a flush | skipped; the flush takes it |
| `handle_display_change` | flag | left |
| `handle_keyboard_height_change` | latest wins | left |
| `handle_content_size_change` (Dynamic Type) | latest wins | left |
| `handle_reduce_motion_change` | latest wins (the layout-side switch is set at once) | left |
| `handle_lifecycle` (scene, memory warning, brownfield appear/disappear) | ordered | left |
| `handle_view_controller_viewport_change` (size, safe area, layout; brownfield too) | latest wins, with the announced size | left |
| `handle_trait_change` (appearance, size class, screen; brownfield too) | flag | left |
| `wake_motion` (gesture samples) | pace | skipped; the samples wait in the motion queues, the flush paces |
| `handle_shake`, the acceptance probe's tick | read | skipped this frame |
| motion samples (`push_pan_sample`, `push_scroll_sample`) | the mounter's own queues, drained on the display link | never busy |

### Android (`crates/scion-android/src/jni_bridge.rs`)

| Entry | Input | When busy |
| --- | --- | --- |
| `nativeDispatchClick`, `Text`, `Scroll`, `Simple`, `Focus`, `Swipe`, `Pan`, `Navigation` | handler event | left: ordered |
| `nativeDispatchPanMotion`, `nativeDispatchScrollMotion` | sample | left |
| `nativeOnViewportChanged` (size, insets, density, font scale, dark mode, keyboard, RTL) | latest wins | left |
| `nativeOnLifecycle` | ordered | left |
| `nativeSetReduceMotion` | latest wins | left |
| `nativeOnVsync` | vsync | skipped; the frame that is being applied asked for it |
| devtools reads, `nativeFrameDemand`, the acceptance probe's tick | read | skipped this frame |

Java keeps two callbacks off the frame on its own: focus changes are posted (`SetFocus` moves focus
while the frame is applied), and text set from Rust is not echoed (`updatingTextFromRust`). The
ingress does not depend on either; they stay because they also keep an echo from becoming an event.

### Web (`crates/scion-wasm-abi`, `crates/scion-web`)

The browser never re-enters. Each export (`scion_dispatch_event`, `scion_on_viewport`,
`scion_on_lifecycle`, `scion_set_reduce_motion`) lets go of the guest state before it returns its op
bytes, and the shell's `applyOps` writes the DOM afterwards in JavaScript. A `focus()` or `blur()`
during `applyOps` can only re-enter JavaScript, never a held Rust borrow. This is the separation the
native hosts approximate with the ingress.

What the web shell observes: `prefers-color-scheme` (the system's choice until the theme toggle is
used, then the toggle's), and in the *Fit* preset the window's size (`resize`, a `ResizeObserver` on the
root), its pixel ratio (a `resolution` media query, re-armed after each change; a browser's zoom
changes it), and the on-screen keyboard as the part of the window `visualViewport` does not cover,
reported as the keyboard height. The device presets keep their fixed size, scale and insets. What a
page cannot observe: the system's text size (the font scale stays 1) and safe-area insets outside a
preset (0 in *Fit*; `env(safe-area-inset-*)` is a style, not a value a script reads reliably). The
real-input driver records the font scale and the display size as `not_run` on the web for that reason.

## Tests

- `scion_core::ingress` tests inject input from inside a delivery: order, latest-wins, the announced
  size, the bound on rounds under a storm, overflow, no state, uninstall.
- `benchmarks/native-input/drive.py`, scenario *a scroll from code reaches the scroll handler*:
  real input on the Simulator and the emulator; the Android host aborted here before the ingress.
- The planted faults and the motion scenarios run on every platform on each candidate
  (`docs/MOTION_ACCEPTANCE.md`).

## Diagnostics

In debug and `devtools` builds a host logs `<what> arrived during a flush (applying <mutation>);
delivered after it` (the iOS console, logcat tag `Scion`). `scion diagnose` reports a log that says
`already borrowed` as `framework.reentry`, a verified framework defect that application code neither
causes nor works around, and quotes the mutation from the line above when there is one.
