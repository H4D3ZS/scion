---
name: scion-ui-craft
description: Build restrained, native-feeling Project Scion screens — token-only color, strict 4/8pt spacing, 3-tier type, mandatory 4-state async screens, thumb-zone ergonomics, and paint-only GPU motion. Read before writing any UI screen or component.
---

# Scion UI Craft — Anti-Slop Native Screens

Read this before writing any `scion-ui` screen or component. Deep motion/gesture
recipes live in `references/motion-and-gestures.md` — read it when you add a
transition, spring, pan gesture, hero transition, or haptic.

## Visual restraint (anti-slop) — `scion check` enforces SCION009
- **Token-only color.** Colors come from the `Theme` a screen is given
  (`theme.surface`, `theme.surface_elevated`, `theme.ink`, `theme.ink_secondary`, `theme.accent`,
  `theme.success`, `theme.danger`, `theme.hairline`). ZERO raw hex literals (`0xRRGGBBAA`
  or `"#rrggbb"`) in screens/components — those belong only in the theme/token
  module. One brand `accent` per screen; everything else is ink/surface.
- **No emoji as UI.** Never use Unicode emoji as icons, badges, or tab glyphs.
- **4/8pt spacing scale only:** `4, 8, 12, 16, 24, 32`. No arbitrary paddings.
- **3-tier type hierarchy:** Title, Body, Meta. Don't invent a fourth size.
- **`tabular-nums`** on every dynamic price, counter, timer, or token count so
  digits don't jitter as they change.
- **Concise factual microcopy.** No SaaS filler ("Oops! Something went wrong,
  please try again later 🙏"). Say what happened and the one action to take.

## Mandatory 4-state screens — `scion check` enforces SCION011
Every `Query<T>` or async `Store<B>` screen renders ALL four states:
- **Loading** → `WidgetKind::Shimmer` (`cx.shimmer()`) matching the real card
  geometry, never a centered spinner.
- **Empty** → one clear sentence of reason + a single primary CTA.
- **Error** → inline, non-destructive retry banner that PRESERVES stale cached
  items (`QueryState::Stale`), never a full-screen wipe.
- **Populated** → `virtual_list(..)` or `VirtualList::builder(..)` (a Rust ring of recycled cells)
  and `.placeholder_color(..)` on async images.

```rust
let q = cx.use_query::<Vec<Product>>();
q.load(cx, move || api.json(api.get("/products")));   // once, here; `api` is a `net::Client`
// A builder runs once, so each state is there from the start and is shown while it holds.
skeleton(cx, Dimension::Percent(100.0), 56.0, theme)
    .reactive(move |patch| patch.set_hidden(!matches!(q.state(), QueryState::Idle | QueryState::Loading)));
StatusBanner::danger("Products did not load", theme).mount(cx)
    .reactive(move |patch| patch.set_hidden(!matches!(q.state(), QueryState::Error(_))));
let products = cx.use_derived(move || q.state().value().cloned().unwrap_or_default());   // cached rows stay
VirtualList::builder(move || products.with(Vec::len), 56.0).build(cx, move |cx, index| { /* a row */ });
```
Only `load` asks for data. `begin_load()` alone changes the state and asks nobody: the shimmer never ends.

## Native ergonomics
- **Thumb zone:** primary CTAs (Add to Cart, Checkout, Pay) live in a bottom bar;
  put `.avoid_keyboard(KeyboardBehavior::PadBottom)` on the screen when it has
  text inputs, so the keyboard lifts the bar instead of covering it.
- **Hit targets `>= 44.0 x 44.0`** on every interactive control (`scion verify`
  and `scion identity` fail otherwise). Variant pills, steppers, icon buttons.
- **Focus chains:** multi-field forms use `ReturnKeyType::Next` → `FocusManager`
  → `ReturnKeyType::Done`, not manual tap-to-advance.
- **Safe area:** `Screen` injects safe-area insets automatically, and the
  keyboard's with `.avoid_keyboard(KeyboardBehavior::PadBottom)`; do
  not hardcode notch/home-indicator padding.

## Paint-only motion (details in references/motion-and-gestures.md)
- GPU paint-only transforms: `rt.set_transform(node, Transform { .. })` /
  `.transform(..)` → `MutationOp::SetTransform` with `DirtyKind::PaintOnly`
  (no taffy pass). Use for swipe-to-remove, drags, parallax.
- Velocity-retaining springs: `SpringSpec { mass, stiffness, damping,
  initial_velocity }` (`.snappy()`, `.with_velocity(v)`); a retargeted spring
  keeps its instantaneous velocity.
- Hero transitions: `.hero(key)` on both ends, then `hero::morph(from, to)` after
  the change that reveals the destination; the host interpolates frame + corner radius.

## Pre-ship critique (do this before you call a screen done)
1. Run `scion verify` → `"passed": true`, 0 violations, P99 < 2.0 ms.
2. Run `scion identity --tolerance 0.5` → cross-platform parity + 44x44 green.
3. Re-read the screen for: raw hex, emoji, off-scale spacing, a 4th type size,
   missing Empty/Error states, non-tabular prices, a CTA out of the thumb zone.
   Fix before shipping; these are the tells of AI-generated slop.
