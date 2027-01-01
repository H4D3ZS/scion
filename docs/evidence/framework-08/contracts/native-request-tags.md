# Native request tags

The authoritative list of `scion:` tags: what each asks a host for, where it may appear, what every
host does with it, and how a host says that it cannot.

- Written against `fe66e23`. Line numbers are from that commit unless a row says otherwise.
- Companion: [component-contracts.md](component-contracts.md) says what each component promises.
- **Status words.** *Exists* is in the source today. *New* is specified here and not built.
- Code in this file is a specification. It has not been compiled.

## 1. The five rules

1. **A node has one tag, and it is read once.** `NodeBuilder::tag` overwrites
   (`crates/scion-core/src/runtime.rs:3199`), and hosts read it when they create the view. A tag is
   therefore for what never changes while the node is mounted. State goes in *parts* (section 4).
2. **To combine two tags, nest two nodes.** There is no list syntax. `scion:clip` around
   `scion:glass` is two views.
3. **Hosts declare what they support before the app is built.** `scion-ui` asks once, and builds
   either the native request or the existing custom component. It never builds both.
4. **A native control never invents an event.** It runs a handler that already belongs to one of the
   request's parts.
5. **Nothing is silently ignored.** A host that receives a tag it does not support calls
   `scion_core::native::refuse` (section 3).

Rule 3 is the decision everything else rests on. The alternative was to always mount the custom
component as a hidden fallback and let the host swap it out. That was rejected: it doubles the views,
flashes the fallback on the first frame, and leaves layout and `scion verify` describing something
that is not on screen. Declaring first is also what the repo already does for motion
(`set_played` / `is_played`, `crates/scion-layout/src/motion.rs:649-659`).

## 2. Syntax

```text
tag     = "scion:" name *( ":" option )
name    = "native:" component        a request for a native component
        | "part:" part               one piece of a request's data
        | anything in section 5      the tags that exist today, unchanged
option  = flag | key "=" value
value   = text without ":" ; a list uses "/"
```

- Names, flags and keys are lower-case words joined with `-`.
- `:` before an option and `/` in a list both follow tags that exist (`scion:glass:thin`,
  `scion:grid-cols=2/3/4`).
- An option a host does not know is ignored, and the request still mounts. An unknown *component* is
  refused.
- `scion:` belongs to the framework. App tags must not start with it. Apps identify nodes for tests
  with `.test_id(..)`, which no host interprets.
- `scion:native:x:y=1` has the **base** `scion:native:x`. Hosts and `supports` compare bases only.

## 3. Declaring, asking and refusing

New file `crates/scion-core/src/native.rs`, plus `pub mod native;` in `lib.rs`. It adds no enum
variant, no `MutationOp` and no change to an existing signature. `scion-core` is the right home:
both hosts and `scion-ui` depend on it, and today the tag strings are copied between `scion-ui` and
`scion-ios`.

```rust
/// Bases a host can declare.
pub const ALERT: &str = "scion:native:alert";
// ... one constant for every row of section 6, for `scion:glass` and the other tags a host acts on
// (section 5), and in `native::part` for every part (section 4).

/// Says which bases this thread's host mounts. Hosts call it before the app is built.
pub fn declare(bases: &[&'static str]);

/// Whether the host mounts `tag` natively. Options are ignored. `false` when nothing was declared.
pub fn supports(tag: &str) -> bool;

/// Records that a host met `tag` and did not honour it. `true` the first time for this pair, which
/// is when the host logs it.
pub fn refuse(tag: &str, why: &'static str) -> bool;

/// What was refused so far on this thread, for DevTools, `scion mcp` and tests.
pub fn refused() -> Vec<(String, &'static str)>;

/// The data of the request at `id`, or `None` when its tag is not a model request (section 4).
pub fn read(runtime: &Runtime, id: NodeId) -> Option<NativeModel>;
```

State is `thread_local!`, as `PLAYED` is.

### Who declares, and when

| Host | Where | Declares |
|---|---|---|
| iOS | `IosMounter::new`, beside `set_played(true)` (`mounter.rs:780`) | what the checks in section 6 find at run time, and the section 5 tags it acts on. `scion_ui` asks while the app builds, on that thread, so the mounter is made first |
| Android | `nativeInit`, beside `set_played(true)` (`jni_bridge.rs:986`) | a constant list: its section 6 rows, whose classes are all in API 24, and its `HOST_TAGS`. It **does** declare `scion:glass`; what it filters out is the three `scion:glass:` materials, because on Android they differ only in opacity, so the base answers for them (`scion-android/src/native.rs:52`) |
| Web | nothing to call | nothing: `supports` is `false` |
| Tests, `scion verify`, `scion mcp` without a device | nothing to call | nothing, so they see the custom component |
| Over-the-air or hot-reload guest | nothing to call | nothing (see below) |

A test that wants the native tree calls `native::declare(&[native::ALERT])` first, and
`native::declare(&[])` when it ends.

**Guests get no tags on any host.** Both mounters apply a guest's frame without the guest's arena
(`IosMounter::apply_guest_frame`, `mounter.rs:814`). The guest has its own `scion-core`, where nothing
is declared, so it builds the custom components and stays correct. The visible effect: **an app
running under `scion dev` hot reload shows the custom component, and the same app built natively
shows the native one.** Judge native components in a native build.

### What "refuse" means in practice

`refuse` is for a request that arrives although it was not declared (an app wrote the tag by hand),
and for one that fails at run time.

| Case | The host must |
|---|---|
| Undeclared or unknown `scion:native:*` | mount the plain container it would mount without the tag, and call `refuse` |
| Declared, but no way to present now (no window, activity finishing) | call `refuse`, then send the `open` part `Value(0.0)`, so the app's signal does not stay `true` |
| A modifier tag it does not honour (`scion:sheet` on Android, which has no native equivalent) | do the fallback in section 5, and call `refuse` |

When `refuse` returns `true`, a debug build logs one line:

```text
[scion] scion:native:sheet refused: android.jar has no draggable sheet
```

On Android the packer calls `refuse`, because it sees the tag before Java does. Java needs no
channel back. iOS logs through `log_unsupported_once` (`crates/scion-ios/src/app.rs:49`).

## 4. Model requests and parts

A **model request** is a `View` tagged `scion:native:<component>` whose direct children are its
**parts**. Parts are ordinary nodes, so reactivity, handlers, accessibility labels and the wire all
work as they do now.

### Parts

Every part except `content` is `.hidden(true)`, which takes it out of layout
(`crates/scion-layout/src/style.rs:155`).

| Tag | Node | Meaning |
|---|---|---|
| `scion:part:title` | `Text` | Title |
| `scion:part:message` | `Text` | Body text |
| `scion:part:item` | `Button` | One choice, in order |
| `scion:part:value` | `Slider` | A number with its range, step, enabled state and colour |
| `scion:part:open` | `Switch` | Whether a presented component is showing |
| `scion:part:content` | `View` | Scion content that the native container hosts. Laid out and visible |

`scion:part:item` options: `cancel`, `destructive`, `separated` (a divider above it), `back`,
`symbol=<SF Symbol name>`.

An item's data comes from fields that exist:

| Field | Source |
|---|---|
| Label | `node.text` |
| Spoken label | `node.a11y_label`, otherwise the label |
| Selected | `node.a11y_state.selected` |
| Enabled | `!node.a11y_disabled` |
| What a pick runs | the `Tap` handler |

`value` and `open` use `Slider` and `Switch` because those kinds already carry `ControlStyle` and a
two-way `ValueChanged` binding (`runtime.rs:2905-2921`). A `Slider`'s value is an `f32`, which is exact
for whole numbers up to 16,777,216. Dates are sent as **days since 1970-01-01** and times as
**minutes since midnight**, so both are exact. A combined date and time is not, and is not offered.

### What `read` returns

```rust
pub struct NativeModel {
    pub tag: String,                        // with options
    pub label: Option<String>,              // the request node's a11y_label
    pub hint: Option<String>,
    pub tint: Option<u32>,                  // the request node's text colour, when it set one
    pub title: Option<String>,
    pub message: Option<String>,
    pub items: Vec<NativeItem>,
    pub value: Option<(ControlStyle, Option<HandlerId>)>,
    pub open: Option<(bool, Option<HandlerId>)>,
    pub content: Option<NodeId>,
}

pub struct NativeItem {
    pub node: NodeId,
    pub label: String,
    pub spoken: String,
    pub symbol: Option<String>,
    pub cancel: bool,
    pub destructive: bool,
    pub separated: bool,
    pub back: bool,
    pub enabled: bool,
    pub selected: bool,
    pub tap: Option<HandlerId>,
}

impl NativeModel {
    pub fn flag(&self, name: &str) -> bool;            // "persistent"
    pub fn option(&self, key: &str) -> Option<&str>;   // "anchor" -> "4294967297"
}
```

Both hosts use this one reader, so they cannot disagree about what a request says, and it is tested
without a device.

**Always read the arena, never collect the parts from ops.** After an adopted rebuild (a theme
switch), the core defers the ops of hidden subtrees until they are shown (`runtime.rs`,
`diff_subtree`). Parts are never shown, so a host that relied on their ops would keep old text and
old handlers.

### What a host does with a model request

1. On `CreateView`, mount the request node as the plain container it is today. Remember the node.
2. After each non-empty batch, **including its layout ops**, call `read` for every remembered node.
   There are a handful on a screen.
3. Compare the model with **what the native control shows now**, not with the model of last time, and
   write only what differs. After a user's change the arena may be unchanged because the app refused
   it, and only this comparison puts the control back.
4. When the user acts, run the handler of the part: `Click` to an item's `tap`, `Value(v)` to
   `value` or `open`. Then do step 3 again after the flush it causes, even when that flush is empty.
5. Setting the native control from Rust must not send an event back.
6. On `DestroyView`, dismiss anything presented, send nothing, and drop every reference.

The native control is the only native child the host adds, placed in the container's bounds. The
container's frame stays taffy's. A control with a size of its own keeps it and is aligned inside, as
`place` already does for `UISwitch` (`mounter.rs:733`).

**Exactly one report per interaction.** Picking an item runs only that item's `tap`. Closing without
a pick sends only `open` = `0.0`. When Rust closes it, nothing is sent.

### Android wire

Workstream A3's `OP_SET_TAG` (65), sent right after `OP_CREATE_VIEW`, carries the modifier tags. Model
requests need one more record beside it, `OP_NATIVE` (66), in the range already reserved for records
that are not mutation ops. `read` runs in Rust, so Java never searches for parts:

```text
opcodes  [66, id hi, id lo, component, flags, open (-1 none, 0, 1),
          open handler hi, lo,  value handler hi, lo,
          tint,  tag, label, hint, title, message   (string index, -1 none)
          anchor id hi, lo  (0, 0 none),
          item count, then per item: label, spoken, symbol, flags, tap hi, tap lo]
floats   [value, min, max, step]          only when flags says there is a value
```

- Sent when the model differs from the last one sent for that node, **and always for the owner of a
  handler that has just run**. Java holds the control's state, so Rust cannot see a mismatch.
- It goes at the end of the batch, after layout and before motion.
- The field order is A3's to change. What it carries and when it is sent is not.
- `component` is the row number in section 6, from 1. Never renumber.
- Item flags: 1 cancel, 2 destructive, 4 separated, 8 back, 16 enabled, 32 selected.

## 5. Tags that exist today

These keep their exact strings and meaning. "Read by" lists every reader found in `crates/` and
`templates/`.

### Tags a host acts on

The web host receives no tags: `DomMounter::apply` gets ops only (`crates/scion-web/src/dom.rs:97`), so
today it can neither honour nor refuse one. Its column says what to do once it receives them.

| Tag | Node | Read by | iOS mounts | Android: must do | Web |
|---|---|---|---|---|---|
| `scion:glass` | `View` | `mounter.rs:659`, `:1334` | `UIVisualEffectView` with `UIGlassEffect`, or `UIBlurEffect` below iOS 26 | Translucent tonal surface, see below. **Declares** | Authored background. Refuse |
| `scion:glass:clear`, `:thin`, `:thick` | `View` | `mounter.rs:671` | The same with another material | As `scion:glass` at its own alpha; the materials differ in opacity, not blur. Declares the base only | As above |
| `scion:sheet` | `View` | `mounter.rs:683`, `:2245` | The first such node is moved into the sheet a `PresentSheet` op opens | Stays in the tree. Refuse | Stays in the tree |
| `scion:paged` | horizontal `ScrollView` | `mounter.rs:687`, `:1385` | `pagingEnabled` | Snap to whole pages; the code exists (`ScionViewMounter.java:3277`) and today waits for a `test_id` | CSS scroll snap: not built. Refuse |
| `scion:scroll-reset` | `ScrollView`, or a container of one | `mounter.rs:692`, `:1130` | Offset goes to (0, 0) on each visible `SetVisibility` | The same | Not built. Refuse |
| `scion:live-scroll` | `ScrollView` | `mounter.rs:696`, `:1394` | Reports every tick, not only the settled offset | Nothing to do: Android reports every tick of every scroller | No scroll events at all |
| `scion:clip` | any | `mounter.rs:700`, `:1442` | `clipsToBounds` | `setClipBounds` to its own size; parents keep `clipChildren` off for shadows | `overflow: hidden`: not built. Refuse |

**Glass on iOS** (workstream A1). Defects G1 to G16 are in
[ios-native.md](../audit/ios-native.md#62-defects-proven-from-the-source). These are the calls it left
open:

*Corrected by the coordinator after A1 implemented it (`565019b`, `2b1d622`, `e576544`). Six points
below were wrong or unspecified; the implementation is the contract.*

- **Material on iOS 26.** `UIGlassEffectStyle` has two cases, so thickness is tint. The alphas are
  0.35 for `thin`, 0.65 for `regular`, 0.85 for `thick`, and 0.25 for `clear`, which alone uses the
  `Clear` style. **They multiply the authored alpha rather than replacing it** — an author who asked
  for a semi-transparent fill is not silently made opaque.
- **The same tint applies below iOS 26**, over the `UIBlurEffect` fallback. This block previously
  described iOS 26 only, which left the older path unspecified and divergent.
- **Shape.** The authored radius and corners decide it. It becomes a capsule only when
  `radius * 2 >= height` *for the frame being applied* **and all four corners are rounded**, and is
  decided again when the frame changes.
- **Per-corner radii on iOS 26 use `UICornerConfiguration`'s four-corner constructor**, which is in
  the 26.2 header and is the platform's own API for it. (I had told A1 not to attribute per-corner
  work to that class, on the strength of the audit. A1 read the header; A1 is right.) Below 26 it
  remains the CALayer corner mask.
- **Interactive** only when the glass node or a descendant has a `Tap` handler. A plain header is not
  interactive. ~~No tag is needed, because the arena is complete when the view is created.~~ **Wrong:
  `cx.keyed` adds and removes children after creation, so interactivity is re-asked whenever a tap
  handler or a child changes.**
- **Reduce Transparency.** While `UIAccessibilityIsReduceTransparencyEnabled()`, the effect is `nil`
  and the authored fill is drawn at full alpha. **With no authored fill — previously unspecified — the
  surface is `systemBackgroundColor`, so text is never drawn over nothing.** Watch
  `UIAccessibilityReduceTransparencyStatusDidChangeNotification` so that it changes live. It stays in
  the host: nothing is added to `Viewport`.
- **A border and a gradient are drawn over the material. A shadow is refused**, out loud through
  `native::refuse`, because a rounded glass view clips its content and cannot cast one.
- iOS always declares `scion:glass`: `UIBlurEffect` below iOS 26 is a system material too.

**Known incomplete (G12).** Showing, hiding and entrances use UIKit's own effect animation. But
opacity sent frame by frame by the motion engine (`.entering`, `.exiting`, scroll-driven) and the
`SetTransform` op's opacity still set `alpha` on the effect view, which `UIVisualEffectView.h` advises
against — a `UIVisualEffect` has no strength property. A parent with `alpha` below 1 is unsolved too.
Scrubbing a paused `UIViewPropertyAnimator` might do it and must not be shipped unseen.

**New tag, specified but not built (G16).** `UIGlassEffect.h` says a container renders all its glass
in one view *behind* the `contentView`, so grouping siblings automatically would reorder glass against
non-glass siblings, and the merge distance is a design choice. **It is therefore opt-in, and A1's
proposal is accepted as the contract:**

| Tag | Node | iOS | Android | Web |
|---|---|---|---|---|
| `scion:glass-group[=<spacing pt>]` | a `View` whose children are glass | `UIGlassContainerEffect` on iOS 26; a plain view below | Refuse — Android has no backdrop blur to merge | Refuse |

It needs a `scion-ui` builder, an Android entry (`chrome_tests` compares tag lists), and its
`DECLARED` entry **in the commit that mounts it** — never before, since `scion-ui` trusts a
declaration and does not also build the drawn component, so a base declared early shows an empty box.

**Glass on Android** (workstream A3). *This paragraph is the coordinator's correction: what A4 specified
here — authored alpha untouched, `colorBackgroundFloating`, and no declaration — was wrong on all
three counts. The implementation at `f2fc48e` and after is the contract.*

A **translucent** tonal surface. `ScionChrome.glassFill` keeps the authored hue and caps its alpha at
the material's own ceiling (`ScionChrome.glassAlpha`): `0xE6` for `scion:glass`, `0xAD` for `:clear`,
`0xD1` for `:thin`, `0xF2` for `:thick`. The cap is a `min`, so an author who asked for something more
transparent than the material keeps it. A dark base is lifted 6% first, because its shadow would not
show.

With no authored fill, the surface is the wallpaper's neutral from API 31
(`android.R.color.system_neutral1_50` / `_900`), and M3's baseline surface container below it — not
`colorBackgroundFloating`. Dynamic colour goes no further: a node that names a colour keeps it,
because its text was chosen to be read on that colour. Night mode re-resolves the neutral without
Rust resending anything (`ScionViewMounter.java:299`).

Add no blur: `RenderEffect` blurs a view's *own* content, not its backdrop, and must not be used
here. When the user has raised the system contrast (API 34 `UiModeManager`), the fill becomes fully
opaque.

Android **does** declare `scion:glass` (`crates/scion-android/src/pack.rs:138`,
`src/native.rs:51-52`). It declares the base tag and not the three material options, since on Android
they differ only in opacity. So `supports("scion:glass")` answers *"will this be a system-styled
surface"*, not *"will the backdrop be blurred"* — no host promises the second.

**Scope.** These alphas are for **chrome** — bars, docks, toolbars, sheet backgrounds. They are not a
licence to put glass behind content cards; see the same boundary in
[component-contracts.md](component-contracts.md) §5.10.

**`scion:sheet`** has no way to report a swipe that closes it. The fix is in the *Sheets* contract: an
`open` part under the content. The tag and the `PresentSheet` op stay as they are.

### Tags that stay in Rust

Hosts must ignore these without refusing them.

| Tag | Node | Read by | Meaning |
|---|---|---|---|
| `scion:safe-sides` | `Screen` | `style.rs:332` | Only the left and right insets |
| `scion:safe-no-bottom` | `Screen` | `style.rs:334` | All but the bottom inset |
| `scion:safe-top`, `scion:safe-bottom` | spacer `View` | `style.rs:127`, `:132` | As tall as that inset |
| `scion:safe-top-immersive` | spacer `View` | `style.rs:346` | The top inset, only on a screen that has not kept it clear |
| `scion:above-bar` | container | `style.rs:350` | A visible sibling after it owns the bottom edge |
| `scion:grid-cols=c/m/e` | container | `traits.rs:31` | An equal-column grid |
| `scion:route:<id>` | `View` | `runtime.rs:2539`, `mounter.rs:1131` | A routed screen. iOS also reads it, to keep its scroll position |
| `scion:hook` | hidden `View` | `runtime.rs:2534` | Backs `use_derived` and `use_effect` |

`scion:route:` is the exception to the option syntax: everything after it is the route id.

**Android must also keep the scroll position of `scion:route:` screens.** iOS puts scroll views back
to the top when a hidden subtree is shown, except under this tag. Before Android gains that reset for
`scion:scroll-reset`, it must apply it to `scion:scroll-reset` nodes only.

### Look like tags, are not

| String | What it is |
|---|---|
| `scion:font=`, `scion:lh=`, `scion:tnum`, `scion:secure`, `scion:rich`, ... | Text traits in `font_family` (`crates/scion-core/src/text_traits.rs`) |
| `scion:listing:`, `scion:detail:`, `scion:media:`, `scion:lightbox:` | Hero keys (`blocks/commerce.rs:976`, `blocks/social.rs:375`) |

### New layout tag

| Tag | Node | Read by | Meaning |
|---|---|---|---|
| `scion:under-bar=<pt>` | container | `scion-layout` only | Its screens run to the bottom edge, **behind** a visible later sibling that is `<pt>` tall plus the bottom inset |

It exists because glass needs something behind it. Today the stage ends where the dock begins, so the
material blurs a flat fill ([navigation.md](../audit/navigation.md#4-tabs-and-materials), section 4).

- `bar` = `<pt>` + `safe_insets.bottom`. It counts only while such a sibling is visible, as `bar_below`
  already checks for `scion:above-bar` (`style.rs:390`). Otherwise the screen behaves as if untagged.
- Follow the last visible in-flow child down from the `Screen`. If that reaches a vertical
  `ScrollView`, its **content** gets `bar` of extra bottom space, so the last row can scroll clear
  and rows pass behind the bar. Otherwise the `Screen` gets it as bottom padding.
  **Departure, accepted (A0, `5deb05a`):** where the screen ends in **side-by-side panes**, following
  the last child would leave the *other* pane's last row covered. The whole screen is padded instead.
  The rule above is right for a single column and wrong for two, and the implementation is right.
- With `KeyboardBehavior::PadBottom` the space is `max(bar, keyboard_height)`, not the sum.
- The space reaches hosts through `SetFrame` and `SetContentSize`. Hosts set no content inset.

## 6. Native components

**Kind** is where the tag may appear. In any other place it is refused. **No** means the host does not
declare it, and `scion-ui` builds the custom component.

| Tag | Kind | Options | iOS | iOS check | Android | Web |
|---|---|---|---|---|---|---|
| `scion:native:alert` | hidden `View` | `persistent` | `UIAlertController` (alert) | none needed | `android.app.AlertDialog` | No |
| `scion:native:action-sheet` | hidden `View` | none | `UIAlertController` (action sheet) | none needed | `AlertDialog` with `setItems` | No |
| `scion:native:menu` | hidden `View` | `anchor=<node>` | `UIButton.menu` over the anchor | C1 | `PopupMenu` | No |
| `scion:native:context-menu` | hidden `View` | `anchor=<node>` | `UIContextMenuInteraction` on the anchor | C2 | `PopupMenu` on a long press | No |
| `scion:native:select` | `View` | none | `UIButton.menu`, single selection | C1 | `android.widget.Spinner` | No |
| `scion:native:date` | `View` | none | `UIDatePicker`, compact | C3 | a button that opens `DatePickerDialog` | No |
| `scion:native:time` | `View` | none | `UIDatePicker`, compact, time | C3 | a button that opens `TimePickerDialog` | No |
| `scion:native:calendar` | `View` | none | `UIDatePicker`, inline | C1 | `android.widget.CalendarView` | No |
| `scion:native:sheet` | `View` | `persistent`, `detents=a/b` | `UISheetPresentationController` | C4 | No | No |
| `scion:native:segmented` | `View` | none | `UISegmentedControl` | none needed | No | No |
| `scion:native:stepper` | `View` | none | `UIStepper` | none needed | No | No |
| `scion:native:search` | **`TextInput`** | none | `UISearchTextField` | C5 | `android.widget.SearchView`, since 1 January 2027 | No |
| `scion:native:tab-bar` | `View` | none | `UITabBar`, standalone | none needed | No | No |
| `scion:native:nav-bar` | `View` | none | `UINavigationBar`, standalone | none needed | No | No |
| `scion:native:toolbar` | `View` | none | `UIToolbar`, standalone | none needed | No | No |

`scion:native:search` is a **class request**, not a model request: the host picks another class for the
same kind, as it does for `scion:glass`. `UISearchTextField` is a `UITextField`, so every op a text
field receives still applies.

**No tag is needed** for the switch, slider, spinner and progress bar. Their `WidgetKind` already mounts
the OS control, and the work left is in `scion-ui`.

`<node>` is `scion_core::node_id_to_u64(id)` in decimal. `detents` are fractions of the largest height a
sheet can have.

### The iOS checks

The audit found the deployment floor to be 13.0, 15.0 or 16.0 depending on the path. Workstream B4 is
settling it. Keep the checks whatever the number becomes: they cost one lookup each at launch.

```rust
let has = |class: &CStr, sel: Sel| AnyClass::get(class).is_some_and(|c| c.responds_to(sel));

let c1 = has(c"UIButton", sel!(setMenu:));                              // iOS 14
let c2 = AnyClass::get(c"UIContextMenuInteraction").is_some();          // iOS 13
let c3 = has(c"UIDatePicker", sel!(setPreferredDatePickerStyle:));      // iOS 13.4
let c4 = AnyClass::get(c"UISheetPresentationController").is_some();     // iOS 15
let c5 = AnyClass::get(c"UISearchTextField").is_some();                 // iOS 13
```

- `AnyClass::responds_to` asks about **instances**. For a class method, ask the metaclass.
- The inline date picker style is a new enum value with no selector of its own, so the calendar uses
  C1, which is also iOS 14.0.
- Checks for details inside a component are in its contract. A missing detail never makes the whole
  component undeclared.

### Reserved, not to be implemented now

`scion:native:popover`, `scion:native:checkbox`, `scion:native:radio`, `scion:native:page-control`,
`scion:native:list`. The reasons are in the companion file. Reserved bases are refused.

### Adding one later

1. Add the constant and a row in this table.
2. Reuse the parts in section 4. Add a part only when none fits.
3. Give it a custom component to fall back to **before** a host declares it.
4. Add it to the host's declared list in the same commit that mounts it, never earlier.

## 7. Tests each owner adds

| Owner | Test |
|---|---|
| `scion-core` | `supports` ignores options and is `false` with nothing declared; `refuse` returns `true` once per pair; `read` finds each part, an item's five fields, and the new handler and text after an adopted rebuild |
| `scion-ui` | For each component: nothing declared builds the same tree as the custom one; declared builds the request, and its item and value handlers change the app's signal |
| `scion-android` | A model is sent when it changes, and again after its handler ran without changing anything; the Java and Rust constants agree (`runner_contract_tests.rs` pattern) |
| `scion-ios` | The declared list on the test device; dismissal by swipe sends `open` once |
| `scion-layout` | `scion:under-bar`: with a scroller, without one, with the bar hidden, with the keyboard up |
