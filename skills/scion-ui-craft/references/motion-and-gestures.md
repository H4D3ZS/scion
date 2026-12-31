# Motion & Gestures (Scion UI Craft reference)

Read when adding a transition, spring, pan gesture, hero transition, or haptic.
Keep host compute under 2.0 ms (`scion verify` P99). This is not a frame rate; 120 Hz is unmeasured.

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
animate(node).translate_x(0.0).spring(SpringConfig::from_spec(spec)).play();
```
A grabbed/retargeted spring keeps its instantaneous velocity, so a fling that is
caught and redirected feels continuous instead of snapping to zero.

## Pan gestures
```rust
node.on_pan_motion(PanMotionConfig::new(axis).bounds_x(..).snap_x(vec![..]));
```
This works on iOS, Android and the web: one engine handles rubber-banding, snapping and
the release. `.on_pan` moves nothing: it tells you about the drag of a node that also has
`.on_pan_motion(..)`, from the touch to the release, so that a sheet can close itself.

When something else has to move with the drag, let it follow the dragged node. It stays in
step under the finger and on the spring afterwards:
```rust
cx.view(|_| {}).follows(sheet, Channel::TranslateY,
    vec![ScrollStop::new(Channel::Opacity, vec![0.0, 400.0], vec![1.0, 0.0])]);
```
Use `lock_pan_axis(dx, dy, slop) -> PanAxis::{Horizontal, Vertical, Undecided}`
so a horizontal carousel nested in a vertical list never steals vertical drags.

### Swipe-to-remove (cart line) pattern
1. `on_pan_motion` with a rest position and an off-screen snap position.
2. Also give a visible remove button: it dispatches the remove event.
   Keep an Undo affordance for 5 s (VirtualClock).

## Shared-element hero transitions
Put `.hero("product-42")` on the source thumbnail and `.hero("detail")` on the
destination image, two different keys. Right after the change that reveals the
destination, call `hero::morph("product-42", "detail")`; swap the keys on the way
back. The host flies position, scale and corner radius, and a flight interrupted
half way turns round from where it is. On the web only position and scale fly.

Between two screens of a router one call does both ways. The card has `.hero(key)`, its tap calls
`hero::push(router, &key, Route::Place(id))`, and the picture at the top of the page has `.hero_of_page()`. The page
grows out of the card; a drag from the leading edge (the system's back gesture on Android) takes it back as a card
that follows the finger, and letting go lays it on the card it came from. With less motion, on the web, or when no such
card is mounted, it is an ordinary push.

## Bars above the keyboard
Lay the bar out at the bottom of the screen and put
`.avoid_keyboard(KeyboardBehavior::PadBottom)` on the screen: it pads its bottom by
the keyboard's height, and the bar goes up with it.

## Haptics (sparingly)
`.haptic(HapticStyle::{Light, Medium, Heavy, Selection, Success, Warning})` or
`rt.perform_haptic(style)`. `.haptic` fires on tap. Both work on iOS and
Android, not the web. Fire on commit moments only (add to cart, pay
success, pull-to-refresh trigger) — never on every scroll tick.

## Entrance stagger & shimmer
`.entrance_stagger(index, delay_ms)` for list-item entrances; `cx.shimmer()`
(`WidgetKind::Shimmer`, animated on iOS and Android, still on the web) for loading skeletons that match the
real card geometry.

## Scroll-linked movement
`.on_scroll_motion(ScrollMotionBinding::new(target, axis, stops))` on the scroll container, once for
each target. Add `.decorative()` to the binding when the screen works without the movement (a parallax,
a zooming picture): people who asked for reduced motion then do not get it. Leave it out for a bar that
is held in place by moving it.

## Reduced motion
Springs and effects already land at once. An entrance fades in and an exit fades out where it is, without
travelling, and the fades of `animate(..)` stay. What is left for you is `.decorative()` above, and `scion::motion::reduced_motion()` before you start
something that repeats for ever.
