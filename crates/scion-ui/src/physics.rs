//! Dual-channel physics and touch-origin feedback (`scion_ui::physics`).
//!
//! **Two spring channels.** Things that *move* (position, scale, size, sliding indicators) use
//! [`Spring::spatial`]: slightly underdamped so they land with a natural settle. Things that
//! *change appearance* (opacity, tint, blur) use [`Spring::effects`]: critically damped, so a
//! fade can never overshoot into a flash. Both run on the native compositor, and both carry
//! velocity across interruptions: the native animators retarget from the live presentation
//! value, and Rust-driven values use [`SpringTracker`], which retargets mid-flight with its
//! exact instantaneous velocity.
//!
//! **Touch-origin feedback.** [`Tactile::touch_feedback`] plays the theme's paradigm from the
//! finger's exact local `(x, y)`: a Material 3 radial ripple, a shadcn `0.97` press with a `1px`
//! ring, or a glass specular bloom, natively and without consuming the touch.
//!
//! **Rubber band & predictive back.** [`rubber_band`] is the one asymptotic resistance curve
//! used by swipe rows, drags and carousels; [`Tactile::predictive_back`] scales (`1.0 -> 0.90`)
//! and rounds a screen as the user swipes from the leading edge (Android 14's system back
//! gesture drives the same transform).

use scion_core::{EventKind, EventPayload, NodeBuilder, NodeId, SwipeDirection};
pub use scion_layout::motion::{
    FeedbackStyle, PREDICTIVE_BACK_COMMIT, PRESS_SCALE, Spring, place_anchored, predictive_back,
    rubber_band, spring_settle_time, spring_state,
};
use scion_layout::motion::MotionKind;

use crate::motion;
use crate::theme::Theme;

/// A 1-D value animated by a [`Spring`] in Rust (drag-release positions, scrubbers, gauges),
/// whose target can change mid-flight without losing momentum: retargeting re-launches from
/// the exact current value *and* velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringTracker {
    spring: Spring,
    from: f32,
    to: f32,
    launch: f32,
    started: f32,
}

impl SpringTracker {
    /// At rest at `value` on `spring`.
    #[must_use]
    pub const fn new(spring: Spring, value: f32) -> Self {
        Self { spring, from: value, to: value, launch: 0.0, started: 0.0 }
    }

    /// `(value, velocity)` at time `t` seconds.
    #[must_use]
    pub fn sample(&self, t: f32) -> (f32, f32) {
        let distance = self.from - self.to;
        if distance.abs() < f32::EPSILON {
            return (self.to, 0.0);
        }
        let (x, dx) = spring_state(self.spring, self.launch, (t - self.started).max(0.0));
        (self.to + x * distance, dx * distance)
    }

    /// Retargets to `target` at time `t`, preserving the current value and velocity.
    pub fn retarget(&mut self, target: f32, t: f32) {
        let (value, velocity) = self.sample(t);
        self.retarget_with_velocity(target, t, value, velocity);
    }

    /// Releases from a gesture: starts at `value` moving at `velocity` (units/s) toward `target`.
    pub fn retarget_with_velocity(&mut self, target: f32, t: f32, value: f32, velocity: f32) {
        let distance = target - value;
        self.from = value;
        self.to = target;
        self.started = t;
        // spring_state's launch velocity is in path-lengths per second toward the target.
        self.launch = if distance.abs() < f32::EPSILON { 0.0 } else { velocity / distance };
    }

    /// Whether the value has settled at its target by time `t`.
    #[must_use]
    pub fn is_settled(&self, t: f32) -> bool {
        (self.from - self.to).abs() < f32::EPSILON || t - self.started >= spring_settle_time(self.spring)
    }

    /// The current target.
    #[must_use]
    pub const fn target(&self) -> f32 {
        self.to
    }
}

/// Physics and touch behaviors for a [`NodeBuilder`].
pub trait Tactile<'a> {
    /// Plays `theme`'s touch feedback (ripple / compress / bloom) from the exact touch point.
    fn touch_feedback(self, theme: Theme) -> Self;

    /// Plays a specific feedback `style` in `color` from the exact touch point.
    fn touch_feedback_style(self, style: FeedbackStyle, color: u32) -> Self;

    /// Makes the node draggable along one axis with free travel `limit` points, then
    /// [`rubber_band`] resistance; it springs home on release on [`Spring::spatial`].
    fn rubber_band_drag(self, horizontal: bool, limit: f32) -> Self;

    /// Leading-edge predictive back for a screen: the swipe scales / rounds it and committing
    /// calls `on_back`.
    fn predictive_back(self, on_back: impl Fn() + 'static) -> Self;

    /// Floats this overlay surface next to `anchor` (below, flipped above near the bottom edge,
    /// slid to stay on screen), re-fitted against live window geometry every frame.
    fn anchored_to(self, anchor: NodeId, gap: f32) -> Self;
}

impl<'a> Tactile<'a> for NodeBuilder<'a> {
    fn touch_feedback(self, theme: Theme) -> Self {
        self.touch_feedback_style(theme.feedback, theme.feedback_color())
    }

    fn touch_feedback_style(self, style: FeedbackStyle, color: u32) -> Self {
        motion::play(self.id(), MotionKind::TouchFeedback { style, color });
        self
    }

    fn rubber_band_drag(self, horizontal: bool, limit: f32) -> Self {
        motion::play(self.id(), MotionKind::RubberBand { horizontal, limit, spring: Spring::spatial() });
        self
    }

    fn predictive_back(self, on_back: impl Fn() + 'static) -> Self {
        motion::play(self.id(), MotionKind::PredictiveBack);
        self.on_event(EventKind::Swipe, move |payload| {
            if matches!(payload, EventPayload::Swipe(SwipeDirection::Right)) {
                on_back();
            }
        })
    }

    fn anchored_to(self, anchor: NodeId, gap: f32) -> Self {
        motion::play(self.id(), MotionKind::Anchor { anchor, gap });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_settles_on_target() {
        let mut s = SpringTracker::new(Spring::effects(), 0.0);
        s.retarget(100.0, 0.0);
        assert_eq!(s.sample(0.0).0, 0.0);
        let (v, _) = s.sample(spring_settle_time(Spring::effects()));
        assert!((v - 100.0).abs() < 0.2, "{v}");
        assert!(s.is_settled(10.0));
    }

    #[test]
    fn retargeting_mid_flight_preserves_value_and_velocity() {
        let mut s = SpringTracker::new(Spring::spatial(), 0.0);
        s.retarget(200.0, 0.0);
        let t = 0.12;
        let (before, v_before) = s.sample(t);
        assert!(v_before > 0.0);
        s.retarget(-50.0, t);
        let (after, v_after) = s.sample(t);
        assert!((after - before).abs() < 1e-3, "no jump: {before} -> {after}");
        assert!((v_after - v_before).abs() < 0.5, "no velocity loss: {v_before} -> {v_after}");
        let later = s.sample(t + 0.02).0;
        assert!(later > after, "momentum carries it past before turning back");
    }

    #[test]
    fn gesture_release_launches_with_finger_velocity() {
        let mut s = SpringTracker::new(Spring::spatial(), 0.0);
        s.retarget_with_velocity(0.0, 0.0, 80.0, -600.0);
        let (_, v) = s.sample(0.0);
        assert!((v + 600.0).abs() < 1.0, "{v}");
    }

    #[test]
    fn tactile_builders_queue_native_commands() {
        let _ = scion_layout::motion::drain();
        let mut rt = scion_core::Runtime::new();
        let theme = Theme::material3(0x6750_A4FF);
        let (a, b) = rt.build(|cx| {
            let a = cx.view(|_| {}).touch_feedback(theme).id();
            let b = cx.view(|_| {}).rubber_band_drag(false, 80.0).anchored_to(a, 4.0).id();
            (a, b)
        });
        let cmds = scion_layout::motion::drain();
        assert!(cmds.iter().any(|c| c.node == a
            && c.kind == MotionKind::TouchFeedback { style: FeedbackStyle::Ripple, color: theme.feedback_color() }));
        assert!(cmds.iter().any(|c| c.node == b && matches!(c.kind, MotionKind::RubberBand { horizontal: false, .. })));
        assert!(cmds.iter().any(|c| c.node == b && c.kind == MotionKind::Anchor { anchor: a, gap: 4.0 }));
    }
}
