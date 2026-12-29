//! The motions an app asks for by name, each one line long.
//!
//! Every recipe returns a [`Motion`], so it plays on its own (`fade_in(card).play()`) or goes into
//! [`sequence`](crate::motion_compose::sequence), [`parallel`](crate::motion_compose::parallel) and
//! [`stagger`](crate::motion_compose::stagger) with the rest. Nothing here knows about frame
//! scheduling, property ownership or a platform: they are [`animate`] calls with the defaults
//! Apple's and Material's guidance settled on, and every one of them can be written out by hand
//! when an app wants something else.
//!
//! ```no_run
//! # use scion_ui::motion_recipes::{Side, bounce, slide_in, spring_entrance};
//! # use scion_ui::motion_compose::sequence;
//! # fn demo(card: scion_core::NodeId, badge: scion_core::NodeId) {
//! spring_entrance(card).play();
//! sequence([slide_in(badge, Side::Trailing, 24.0), bounce(badge)]).play();
//! # }
//! ```

use scion_core::{Channel, Curve, NodeId};

use crate::motion::{ENTRANCE_OFFSET, ENTRANCE_SCALE, PRESS_SCALE};
use crate::motion_compose::{Motion, NodeMotion, animate, stagger};

/// The side of a view a motion comes from or goes to. Leading and trailing are left and right in a
/// left-to-right language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// The side a line of text starts at.
    Leading,
    /// The side a line of text ends at.
    Trailing,
    /// Above the view.
    Top,
    /// Below the view.
    Bottom,
}

impl Side {
    /// Where a view sitting this far off `self` starts, as `(x, y)` offsets.
    fn offset(self, distance: f32) -> (f32, f32) {
        match self {
            Self::Leading => (-distance, 0.0),
            Self::Trailing => (distance, 0.0),
            Self::Top => (0.0, -distance),
            Self::Bottom => (0.0, distance),
        }
    }
}

/// How long a press takes to settle, and how long the release that follows it takes.
const PRESS_SECS: f32 = 0.12;
/// Scale a bounce reaches before it settles.
const BOUNCE_PEAK: f32 = 1.08;
/// How far a shake travels to each side, in points.
const SHAKE_REACH: f32 = 8.0;

/// Fades a view in from nothing.
#[must_use]
pub fn fade_in(node: NodeId) -> Motion {
    animate(node).from_opacity(0.0).opacity(1.0).build()
}

/// Fades a view out.
#[must_use]
pub fn fade_out(node: NodeId) -> Motion {
    animate(node).opacity(0.0).build()
}

/// Slides a view in from `from`, `distance` points away, fading as it arrives.
#[must_use]
pub fn slide_in(node: NodeId, from: Side, distance: f32) -> Motion {
    let (x, y) = from.offset(distance);
    arriving(animate(node).from_translate_x(x).from_translate_y(y).translate(0.0, 0.0))
}

/// Slides a view out towards `to`, `distance` points away, fading as it leaves.
#[must_use]
pub fn slide_out(node: NodeId, to: Side, distance: f32) -> Motion {
    let (x, y) = to.offset(distance);
    animate(node).translate(x, y).opacity(0.0).build()
}

/// Grows a view into place from slightly small, fading as it arrives.
#[must_use]
pub fn scale_in(node: NodeId) -> Motion {
    arriving(animate(node).from_scale(0.92).scale(1.0))
}

/// Shrinks a view away, fading as it leaves.
#[must_use]
pub fn scale_out(node: NodeId) -> Motion {
    animate(node).scale(0.92).opacity(0.0).build()
}

/// The framework's own entrance: a view rises [`ENTRANCE_OFFSET`] points from
/// [`ENTRANCE_SCALE`], fading in. What [`stagger_entrance`] gives each item.
#[must_use]
pub fn spring_entrance(node: NodeId) -> Motion {
    arriving(
        animate(node)
            .from_translate_y(ENTRANCE_OFFSET)
            .from_scale(ENTRANCE_SCALE)
            .translate(0.0, 0.0)
            .scale(1.0),
    )
}

/// A [`spring_entrance`] for each view in turn, `step_delay_ms` apart: a list that arrives as a
/// wave instead of all at once.
#[must_use]
pub fn stagger_entrance(nodes: impl IntoIterator<Item = NodeId>, step_delay_ms: u32) -> Motion {
    stagger(step_delay_ms, nodes.into_iter().map(spring_entrance))
}

/// Takes a view down under a finger. Pair it with [`press_up`] on release, or use
/// [`Kinetic::interactive_press`](crate::motion::Kinetic::interactive_press), which does both from
/// the native touch itself and needs no state of its own.
#[must_use]
pub fn press_down(node: NodeId) -> Motion {
    animate(node).scale(PRESS_SCALE).duration_bounce(PRESS_SECS, 0.0).build()
}

/// Lets a pressed view back up.
#[must_use]
pub fn press_up(node: NodeId) -> Motion {
    animate(node).scale(1.0).duration_bounce(PRESS_SECS, 0.25).build()
}

/// A single confident bounce: `1.0 -> 1.08 -> 0.97 -> 1.0`. For something that just happened —
/// an item added, a message sent.
#[must_use]
pub fn bounce(node: NodeId) -> Motion {
    animate(node)
        .keyframes(
            Channel::ScaleX,
            &[(0.0, 1.0), (0.4, BOUNCE_PEAK), (0.7, 0.97), (1.0, 1.0)],
            360,
            Curve::ease_out(),
        )
        .keyframes(
            Channel::ScaleY,
            &[(0.0, 1.0), (0.4, BOUNCE_PEAK), (0.7, 0.97), (1.0, 1.0)],
            360,
            Curve::ease_out(),
        )
        .build()
}

/// A short horizontal shake: what a field does when what was typed into it is refused.
#[must_use]
pub fn shake(node: NodeId) -> Motion {
    animate(node)
        .keyframes(
            Channel::TranslateX,
            &[
                (0.0, 0.0),
                (0.2, -SHAKE_REACH),
                (0.4, SHAKE_REACH),
                (0.6, -SHAKE_REACH * 0.5),
                (0.8, SHAKE_REACH * 0.25),
                (1.0, 0.0),
            ],
            320,
            Curve::ease_out(),
        )
        .build()
}

/// Opens a section: its content unfolds from the top edge and fades in.
///
/// The container's own change of size is carried by
/// [`MotionModifiers::layout_transition`](crate::motion::MotionModifiers::layout_transition) on the
/// container, which is what moves everything below it.
#[must_use]
pub fn expand(node: NodeId) -> Motion {
    arriving(animate(node).from_scale_y(0.0).scale_y(1.0))
}

/// Closes a section opened by [`expand`].
#[must_use]
pub fn collapse(node: NodeId) -> Motion {
    animate(node).scale_y(0.0).opacity(0.0).build()
}

/// Raises a sheet `height` points from the bottom edge.
#[must_use]
pub fn sheet_in(node: NodeId, height: f32) -> Motion {
    animate(node).from_translate_y(height).translate_y(0.0).build()
}

/// Lets a sheet back down `height` points.
#[must_use]
pub fn sheet_out(node: NodeId, height: f32) -> Motion {
    animate(node).translate_y(height).build()
}

/// A screen arriving on a push: in from the trailing edge, a whole `width` away.
///
/// [`RouterHost`](crate::router_host::RouterHost) plays these for an app that navigates with the
/// router; they are here for an app that drives its own screens.
#[must_use]
pub fn push_in(node: NodeId, width: f32) -> Motion {
    animate(node).from_translate_x(width).translate_x(0.0).build()
}

/// The screen a push covers, pushed a third of the way out to the leading side.
#[must_use]
pub fn push_under(node: NodeId, width: f32) -> Motion {
    animate(node).translate_x(-width * scion_layout::motion::STACK_PARALLAX).build()
}

/// A screen leaving on a pop: out to the trailing edge.
#[must_use]
pub fn pop_out(node: NodeId, width: f32) -> Motion {
    animate(node).translate_x(width).build()
}

/// The screen a pop uncovers, coming back from where [`push_under`] left it.
#[must_use]
pub fn pop_back(node: NodeId) -> Motion {
    animate(node).translate_x(0.0).build()
}

/// Everything that arrives does so from somewhere and out of nothing.
fn arriving(motion: NodeMotion) -> Motion {
    motion.from_opacity(0.0).opacity(1.0).build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::{MotionHost, Runtime};

    fn three_nodes() -> (Runtime, MotionHost, [NodeId; 3]) {
        let mut rt = Runtime::new();
        let mut host = MotionHost::new();
        let ids = rt.build(|cx| {
            let mut ids = [NodeId::default(); 3];
            cx.screen(|cx| {
                for slot in &mut ids {
                    *slot = cx.view(|_| {}).id();
                }
            });
            ids
        });
        let mut ops = rt.flush_mutations();
        host.observe(&mut ops);
        (rt, host, ids)
    }

    #[test]
    fn a_view_arrives_from_the_side_it_was_told_and_rests_in_place() {
        let (mut rt, mut host, [card, _, _]) = three_nodes();
        slide_in(card, Side::Trailing, 40.0).play();
        host.advance(&mut rt, 16);
        let early = host.engine().pose(card).expect("the card is moving");
        assert!(early.translate_x > 0.0, "it comes from the trailing side: {early:?}");
        assert!(early.opacity < 1.0, "fading in as it arrives");

        host.advance(&mut rt, 900);
        let rest = host.engine().pose(card).expect("the card settled");
        assert!(rest.translate_x.abs() < 0.5, "it rests in place: {rest:?}");
        assert!((rest.opacity - 1.0).abs() < 0.02);

        slide_out(card, Side::Bottom, 40.0).play();
        host.advance(&mut rt, 900);
        let gone = host.engine().pose(card).expect("the card left");
        assert!(gone.translate_y > 30.0, "down and out: {gone:?}");
        assert!(gone.opacity < 0.02);
    }

    #[test]
    fn a_press_goes_down_and_comes_back_up() {
        let (mut rt, mut host, [button, _, _]) = three_nodes();
        press_down(button).play();
        host.advance(&mut rt, 200);
        let down = host.engine().pose(button).expect("pressed");
        assert!((down.scale_x - PRESS_SCALE).abs() < 0.01, "down to the press scale: {down:?}");

        press_up(button).play();
        host.advance(&mut rt, 400);
        assert!((host.engine().pose(button).unwrap().scale_x - 1.0).abs() < 0.02);
    }

    #[test]
    fn a_bounce_overshoots_once_and_a_shake_returns_to_where_it_started() {
        let (mut rt, mut host, [item, field, _]) = three_nodes();
        bounce(item).play();
        host.advance(&mut rt, 144);
        let peak = host.engine().pose(item).expect("bouncing").scale_x;
        assert!(peak > 1.02, "it grows past its own size: {peak}");
        host.advance(&mut rt, 400);
        assert!((host.engine().pose(item).unwrap().scale_x - 1.0).abs() < 0.02, "and settles at it");

        shake(field).play();
        host.advance(&mut rt, 64);
        assert!(host.engine().pose(field).unwrap().translate_x < -1.0, "away to one side first");
        host.advance(&mut rt, 400);
        assert!(host.engine().pose(field).unwrap().translate_x.abs() < 0.5, "and back where it was");
    }

    #[test]
    fn a_wave_of_entrances_starts_one_item_at_a_time() {
        let (mut rt, mut host, ids) = three_nodes();
        stagger_entrance(ids, 80).play();
        host.advance(&mut rt, 16);
        assert!(host.engine().pose(ids[0]).expect("the first one started").opacity > 0.0);
        assert_eq!(host.engine().pose(ids[2]).map(|p| p.opacity), Some(0.0), "the last one waits");

        host.advance(&mut rt, 1200);
        for id in ids {
            let rest = host.engine().pose(id).expect("settled");
            assert!((rest.opacity - 1.0).abs() < 0.02, "every item arrived: {rest:?}");
            assert!(rest.translate_y.abs() < 0.5);
        }
    }

    #[test]
    fn a_section_unfolds_from_nothing_and_folds_back_to_it() {
        let (mut rt, mut host, [section, _, _]) = three_nodes();
        expand(section).play();
        host.advance(&mut rt, 16);
        let opening = host.engine().pose(section).expect("opening");
        assert!(opening.scale_y < 1.0 && opening.scale_y > 0.0, "part way open: {opening:?}");
        host.advance(&mut rt, 900);
        assert!((host.engine().pose(section).unwrap().scale_y - 1.0).abs() < 0.02);

        collapse(section).play();
        host.advance(&mut rt, 900);
        assert!(host.engine().pose(section).unwrap().scale_y < 0.02, "closed again");
    }
}
