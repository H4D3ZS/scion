---
name: scion-ui-craft
description: Build restrained, native-feeling Project Scion screens — token-only color, strict 4/8pt spacing, 3-tier type, mandatory 4-state async screens, thumb-zone ergonomics, and 120–200 FPS GPU motion. Read before writing any UI screen or component.
---

# Scion UI Craft — Anti-Slop Native Screens

Read this before writing any `scion-ui` screen or component. Deep motion/gesture
recipes live in `references/motion-and-gestures.md` — read it when you add a
transition, spring, pan gesture, hero transition, or haptic.

## Visual restraint (anti-slop) — `scion check` enforces SCION009
- **Token-only color.** Colors come from `ThemeStyle` semantic tokens
  (`surface`, `surface_elevated`, `ink_primary`, `ink_secondary`, `accent`,
  `success`, `danger`, `border_hairline`). ZERO raw hex literals (`0xRRGGBBAA`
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
- **Populated** → pooled `cx.lazy_list(...)` with an explicit `.template_id(..)`
  and `.placeholder_color(..)` on async images.

```rust
match q.state() {
    QueryState::Loading => cx.shimmer(),
    QueryState::Error(_) => retry_banner(cx),          // keeps cached rows
    QueryState::Ready(items) | QueryState::Stale(items) => product_list(cx, items),
    QueryState::Idle => { q.begin_load(); }
}
```

## Native ergonomics
- **Thumb zone:** primary CTAs (Add to Cart, Checkout, Pay) live in a bottom bar;
  add `.keyboard_docked()` when the screen has text inputs so the bar tracks the
  IME at 120 Hz instead of being covered.
- **Hit targets `>= 44.0 x 44.0`** on every interactive control (`scion verify`
  and `scion identity` fail otherwise). Variant pills, steppers, icon buttons.
- **Focus chains:** multi-field forms use `ReturnKeyType::Next` → `FocusManager`
  → `ReturnKeyType::Done`, not manual tap-to-advance.
- **Safe area:** `Screen` injects safe-area + keyboard insets automatically; do
  not hardcode notch/home-indicator padding.

## 120–200 FPS motion (details in references/motion-and-gestures.md)
- GPU paint-only transforms: `rt.set_transform(node, Transform { .. })` /
  `.transform(..)` → `MutationOp::SetTransform` with `DirtyKind::PaintOnly`
  (no taffy pass). Use for swipe-to-remove, drags, parallax.
- Velocity-retaining springs: `SpringSpec { mass, stiffness, damping,
  initial_velocity }` (`.snappy()`, `.with_velocity(v)`); a retargeted spring
  keeps its instantaneous velocity.
- Hero transitions: `.shared_element("tag")` on the matching nodes on both
  screens; let the framework interpolate frame + corner radius.

## Pre-ship critique (do this before you call a screen done)
1. Run `scion verify` → `"passed": true`, 0 violations, P99 < 2.0 ms.
2. Run `scion identity --tolerance 0.5` → cross-platform parity + 44x44 green.
3. Re-read the screen for: raw hex, emoji, off-scale spacing, a 4th type size,
   missing Empty/Error states, non-tabular prices, a CTA out of the thumb zone.
   Fix before shipping; these are the tells of AI-generated slop.
