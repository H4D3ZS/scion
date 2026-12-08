# Motion & Gestures (Scion UI Craft reference)

Read when adding a transition, spring, pan gesture, hero transition, or haptic.
All motion must hold the 120–200 FPS budget (`scion verify` P99 < 2.0 ms).

## The fast path: paint-only transforms
`rt.set_transform(node, Transform { translate_x, translate_y, scale_x, scale_y,
rotation_rad, opacity })` (or the `.transform(Transform)` builder) emits
`MutationOp::SetTransform` and marks the node `DirtyKind::PaintOnly` — NO taffy
layout pass runs. It maps to a `CALayer` `CATransform3D`/`opacity` on iOS and a
hardware `RenderNode` on Android. Use it for anything that moves every frame:
drags, swipe-to-remove, parallax headers, sticky bars, carousels.

NEVER animate by mutating layout props (width/padding/margin) per frame — that
forces a layout pass and blows the budget. Animate transform + opacity only.

## Interruptible, velocity-retaining springs
```rust
SpringSpec { mass: 1.0, stiffness: 220.0, damping: 26.0, initial_velocity: 0.0 }
// helpers: SpringSpec::snappy(), .with_velocity(v), .angular_frequency(), .damping_ratio()
node.spring(spec);
```
A grabbed/retargeted spring keeps its instantaneous velocity, so a fling that is
caught and redirected feels continuous instead of snapping to zero.

## Pan gestures with deterministic axis lock
```rust
node.on_pan(|ev: PanEvent| match ev {
    PanEvent::Began => { /* grab */ }
    PanEvent::Changed { dx, dy, vx, vy } => { /* drive SetTransform */ }
    PanEvent::Ended { vx, vy } => { /* hand off to a SpringSpec with .with_velocity(vx) */ }
});
```
Use `lock_pan_axis(dx, dy, slop) -> PanAxis::{Horizontal, Vertical, Undecided}`
so a horizontal carousel nested in a vertical list never steals vertical drags.

### Swipe-to-remove (cart line) pattern
1. `on_pan` Changed → `set_transform` translate_x of the line (paint-only).
2. Past threshold on Ended → animate off-screen with a velocity-seeded spring,
   then dispatch the remove event; keep an Undo affordance for 5 s (VirtualClock).
3. Below threshold → spring back to translate_x = 0.

## Shared-element hero transitions
Put `.shared_element("product-42")` on the source thumbnail and the destination
hero image. Compute the delta with `shared_element_delta(src_frame, src_radius,
dst_frame, dst_radius) -> SharedElementDelta { translate_x, translate_y, scale_x,
scale_y, corner_radius_delta }` and drive it with a spring. Tags must match
exactly across the two screens.

## Keyboard-docked bars
`.keyboard_docked()` + `keyboard_docked_offset(keyboard_height, safe_bottom_inset)`
tracks the IME curve at 120 Hz — no `KeyboardAvoidingView`-style hacks.

## Haptics (sparingly)
`.haptic(HapticStyle::{Light, Medium, Heavy, Selection, Success, Warning})` or
`rt.perform_haptic(style)`. Fire on commit moments only (add to cart, pay
success, pull-to-refresh trigger) — never on every scroll tick.

## Entrance stagger & shimmer
`.entrance_stagger(index, delay_ms)` for list-item entrances; `cx.shimmer()`
(`WidgetKind::Shimmer`, zero per-frame CPU) for loading skeletons that match the
real card geometry.
