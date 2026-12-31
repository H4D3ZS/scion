## Motion (WHEN / DO / BECAUSE)

Springs come from `Spring::{landing, exit, tactile, snappy, bouncy, gentle, sheet}`; every
built-in control already uses the right one, and `reduced_motion` (the OS setting) collapses
all of them to an instant step, so never hand-roll durations.

| WHEN | DO | BECAUSE |
| --- | --- | --- |
| Something arrives (toast, sheet, row, dialog) | `.transition(Spring::landing().transition())` on the container that shows it | Arrivals decelerate (ease-out) and settle; the eye tracks the landing. |
| Something leaves | `Spring::exit()` on the node that animates out | Exits accelerate (ease-in) and are shorter than entrances; nothing lingers. |
| A control answers a touch (switch, tab, segment, chevron) | `Spring::tactile()` (built in to `toggle_switch`, `segmented_control`, `tab_dock`; `accordion` grows with `Spring::spatial()`) | A hint of overshoot reads as physical; more than a hint reads as a toy. |
| Moving anything every frame (drag, parallax) | `animate_to(node, MotionTransform, spring)` or `.transform(..)`; never animate `width` / `padding` | Transforms are paint-only on the compositor; layout props force a taffy pass. |
| Showing a changed number | `animated_counter` (odometer roll) with `.tabular()` type | Digits roll instead of flashing; tabular numerals keep the width stable. |
| A list appears | `.entrance(index, DEFAULT_STAGGER_MS)` on each item | A 35 ms cascade reads as one gesture, not a pop. |
| Fading | Prefer a transform (scale `0.97 → 1.0` plus the fade) over opacity alone | Pure opacity fades look like loading; motion carries intent. |
| The OS asks for reduced motion | Nothing: springs and queued effects already collapse, and an entrance or an exit only fades | Accessibility is the default, not an option. |
| A card must follow the finger and keep its momentum | `.on_pan_motion(PanMotionConfig::new(axis).bounds_x(..).snap_x(vec![..]))` | One engine decides rubber-banding, the snap detent and the release on iOS, Android and the web; a touch-down catches an in-flight card where it is. |
| A picture must be zoomed (for development only yet: `docs/MOTION_PARITY.md`) | `zoomable_image(cx, source, label, ZoomMotionConfig::new())` from `scion_ui::gestures`, with a size. On another node `.on_zoom_motion(..)`; `.turns()` lets two fingers turn it | Pinch, double tap and the drag of what is zoomed in are one gesture: the point between the fingers stays there, and a finger scrolls the page until it is zoomed in. VoiceOver and TalkBack offer "Zoom in" and "Zoom out", in your words with `.actions(..)`. iOS and Android. |
| Rows must be dragged to another place (for development only yet: `docs/MOTION_PARITY.md`) | `ReorderableList::new(row_height, height).mount(cx, keys, move \|key, onto\| items.update(\|i\| move_onto(i, \|item\| item.id, key, onto)), cell)`, where `keys()` is the `Vec` of the ids, and a menu or button that moves an item too | A long press lifts the row, the others make room, and the list scrolls at its edges. An item that a sync takes away or puts in does not confuse it. iOS and Android; in a browser the list only scrolls. Not everybody can drag. |
| A header must collapse as a list scrolls | `.on_scroll_motion(ScrollMotionBinding::new(target, axis, vec![ScrollStop::new(channel, input, output)]))`, once for each target. Add `.decorative()` to a parallax | The offset drives channels directly with no re-render, clamped past the last stop. Under reduced motion only what is not decorative still moves. |
| Something must move with a sheet, a card or a drag | `.follows(source, channel, vec![ScrollStop::new(..)])` on the node that follows | It is computed from the source in the same frame, under the finger and on the spring after it, so the two never drift apart. |
| A node must animate *out* when it is removed | `.tag(id).exiting(scion::motion::Preset::FadeOutDown(24.0))`, then change the state the builder reads and call `request_rebuild()` | The departed view stays where it was, inert and hidden from screen readers, until its exit ends; the rows below close the gap if they have `.layout_transition(..)`. |

Give every list item with `.entering(..)`, `.exiting(..)` or `.layout_transition(..)` its own
`.tag(..)`, from an id that stays with the item (never its index). A rebuild matches old rows to new
by tag; without one it matches by position, so removing the first row animates the last one away.
Content that stayed does not enter again. At most 64 exits play at once.

State that must survive a rebuild lives **outside** the runtime — a `thread_local!` the builder
reads, not a `Signal`. `request_rebuild` re-runs the root builder on a fresh runtime with fresh
signals, so a count kept in a signal resets every time. This now behaves identically on iOS,
Android and the web; before this milestone the web runtime ignored rebuild requests entirely.

### Motions by name

`scion::motion_recipes` is the shortest way to the animations apps actually ask for. Each one is a
`Motion`: play it alone, or compose it with `sequence`, `parallel` and `stagger`.

| Ask | Call |
| --- | --- |
| Fade in or out | `fade_in(node)`, `fade_out(node)` |
| Come in from an edge | `slide_in(node, Side::Trailing, 24.0)`, `slide_out(node, Side::Bottom, 24.0)` |
| Grow into place | `scale_in(node)`, `scale_out(node)` |
| The framework's own entrance | `spring_entrance(node)` |
| A list arriving as a wave | `stagger_entrance(nodes, 80)` |
| Press feedback | `.interactive_press()` on the builder (native touch), or `press_down(node)` / `press_up(node)` |
| Something just happened | `bounce(node)` |
| What was typed is refused | `shake(node)` |
| A section opening | `expand(node)` / `collapse(node)`, with `.layout_transition(..)` on the container |
| A sheet | `sheet_in(node, height)` / `sheet_out(node, height)` |
| Screens, when an app drives its own | `push_in`, `push_under`, `pop_out`, `pop_back` — `RouterHost` already plays these |

```rust
# use scion::prelude::*;
# Runtime::new().build(|cx| {
# let badge = cx.vstack(|_| {}).id();
# let card = cx.vstack(|_| {}).id();
sequence([slide_in(badge, Side::Trailing, 24.0), bounce(badge)]).play();
let flight = parallel([fade_in(card), spring_entrance(card)]).play();
flight.cancel(); // or .finish() to snap to the end

// Parts keep their own repeats, and a stop can say how the value comes to it.
sequence([
    animate(badge).scale(1.1).repeat_times(2).auto_reverse(),
    animate(badge).keyframe_track(
        scion::motion::Channel::TranslateY,
        &[Keyframe::new(0.0, 0.0), Keyframe::new(0.4, -24.0), Keyframe::new(1.0, 0.0).spring(scion::motion::SpringConfig::bouncy())],
        500,
    ),
])
.play();
# });
```

Every recipe is an `animate(..)` call with the defaults Apple's and Material's guidance settled on:
write it out by hand when an app wants something else. Reduced motion, cancellation, interruption
and property ownership are the engine's, not yours.
