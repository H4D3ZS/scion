//! Shared-element hero morphs ([`MotionKind::Hero`](scion_layout::motion::MotionKind::Hero)).
//!
//! The destination view is animated from the source's on-screen rect to its own laid-out rect
//! with `CASpringAnimation`s on `transform.scale`, `transform.translation.{x,y}` and
//! `cornerRadius` (continuous curve), all sharing one spring so the rect travels in a straight
//! line. Model values never change, so taffy's frames stay authoritative. The springs use the
//! same closed-form physics as [`spring_state`], so an interrupted flight's live rect and
//! velocity are known exactly: a reversal (dismiss mid-open) launches from that rect carrying
//! the projected velocity instead of jumping or restarting from rest.

use block2::RcBlock;
use objc2_core_foundation::CGFloat;
use objc2_foundation::{NSNumber, NSString};
use objc2_quartz_core::{CACurrentMediaTime, CALayer, CAMediaTiming, CASpringAnimation, CATransaction};
use objc2_ui_kit::UIView;
use scion_core::NodeId;
use scion_layout::motion::{Spring, spring_coefficients, spring_settle_time, spring_state};

use super::{IosMounter, any_ref};

/// Animated key paths (all on the destination layer).
const KEYS: [&str; 4] = [
    "transform.scale",
    "transform.translation.x",
    "transform.translation.y",
    "cornerRadius",
];

/// A flight in progress: rects are `[center_x, center_y, width, corner_radius]` in window points.
#[derive(Clone, Copy, Debug)]
pub(super) struct HeroFlight {
    started: f64,
    from: [f64; 4],
    to: [f64; 4],
    spring: Spring,
    velocity: f64,
}

impl HeroFlight {
    /// Live rect and rect velocity at `now`, or `None` once settled.
    fn live(&self, now: f64) -> Option<([f64; 4], [f64; 4])> {
        let t = now - self.started;
        if t >= f64::from(spring_settle_time(self.spring)) {
            return None;
        }
        let (x, dx) = spring_state(self.spring, self.velocity as f32, t as f32);
        let (x, dx) = (f64::from(x), f64::from(dx));
        let rect = std::array::from_fn(|i| self.to[i] + x * (self.from[i] - self.to[i]));
        let velocity = std::array::from_fn(|i| dx * (self.from[i] - self.to[i]));
        Some((rect, velocity))
    }
}

fn window_rect(view: &UIView) -> [f64; 4] {
    let r = view.convertRect_toView(view.bounds(), None);
    [
        r.origin.x + r.size.width / 2.0,
        r.origin.y + r.size.height / 2.0,
        r.size.width,
        view.layer().cornerRadius(),
    ]
}

fn remove_hero_animations(layer: &CALayer) {
    for key in KEYS {
        layer.removeAnimationForKey(&NSString::from_str(&format!("scion.hero.{key}")));
    }
}

/// Velocity along the straight path `current -> dest`, in path-lengths per second (the unit of
/// `CASpringAnimation.initialVelocity`), from a rect velocity.
fn path_velocity(current: [f64; 4], dest: [f64; 4], velocity: [f64; 4]) -> f64 {
    let delta: [f64; 3] = std::array::from_fn(|i| dest[i] - current[i]);
    let length_sq: f64 = delta.iter().map(|d| d * d).sum();
    if length_sq < 1e-3 {
        return 0.0;
    }
    (0..3).map(|i| velocity[i] * delta[i]).sum::<f64>() / length_sq
}

impl IosMounter {
    /// Flies `id` in from `from`'s rect (see the module docs).
    pub(super) fn hero(&mut self, id: NodeId, from: NodeId, spring: Spring) {
        let (Some(target), Some(source)) = (self.views.get(&id).cloned(), self.views.get(&from).cloned())
        else {
            return;
        };
        let now = CACurrentMediaTime();
        let prior = self.hero_flights.remove(&from);
        let (current, velocity) = match prior.and_then(|f| f.live(now)) {
            Some(live) => {
                remove_hero_animations(&source.layer());
                live
            }
            None => {
                // A source that was just hidden (a dismissed overlay) is laid out at zero size;
                // fly from where its own last flight landed instead.
                let rect = window_rect(&source);
                match prior {
                    Some(f) if rect[2] < 1.0 => (f.to, [0.0; 4]),
                    _ => (rect, [0.0; 4]),
                }
            }
        };
        self.hero_flights.remove(&id);
        let layer = target.layer();
        remove_hero_animations(&layer);
        let dest = window_rect(&target);
        if dest[2] < 1.0 || current[2] < 1.0 {
            return;
        }
        let scale = current[2] / dest[2];
        let launch = path_velocity(current, dest, velocity);
        let values = [
            (scale, 1.0),
            (current[0] - dest[0], 0.0),
            (current[1] - dest[1], 0.0),
            // Pre-divide by the scale so the visible radius starts exactly at the source's.
            (current[3] / scale, dest[3]),
        ];

        // The source hides for the flight; the target clips to its morphing corners and rides
        // above its siblings. Everything is restored when the springs finish (or are replaced).
        let source_alpha = source.alpha();
        source.setAlpha(0.0);
        let (clipped, z) = (target.clipsToBounds(), layer.zPosition());
        target.setClipsToBounds(true);
        layer.setZPosition(1000.0);
        let (src, tgt) = (source.clone(), target.clone());
        let restore = RcBlock::new(move || {
            src.setAlpha(source_alpha);
            tgt.setClipsToBounds(clipped);
            tgt.layer().setZPosition(z);
        });

        let (stiffness, damping) = spring_coefficients(spring);
        let duration = f64::from(spring_settle_time(spring));
        CATransaction::begin();
        // SAFETY: `restore` is a heap block that only touches retained views on the main thread.
        unsafe { CATransaction::setCompletionBlock(Some(&restore)) };
        for (key, (start, end)) in KEYS.into_iter().zip(values) {
            let anim = CASpringAnimation::animationWithKeyPath(Some(&NSString::from_str(key)));
            anim.setMass(1.0);
            anim.setStiffness(CGFloat::from(stiffness));
            anim.setDamping(CGFloat::from(damping));
            anim.setInitialVelocity(launch);
            anim.setDuration(duration);
            let (f, t) = (NSNumber::numberWithDouble(start), NSNumber::numberWithDouble(end));
            // SAFETY: NSNumber values for scalar transform / cornerRadius key paths.
            unsafe {
                anim.setFromValue(Some(any_ref(&*f)));
                anim.setToValue(Some(any_ref(&*t)));
            }
            crate::pacing::pace_animation(&anim);
            layer.addAnimation_forKey(&anim, Some(&NSString::from_str(&format!("scion.hero.{key}"))));
        }
        CATransaction::commit();
        self.hero_flights.insert(
            id,
            HeroFlight { started: now, from: current, to: dest, spring, velocity: launch },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_velocity_projects_onto_the_flight_path() {
        let (a, b) = ([0.0, 0.0, 100.0, 8.0], [100.0, 0.0, 100.0, 8.0]);
        // Moving toward the target at 200pt/s along a 100pt path = 2 path-lengths per second.
        assert!((path_velocity(a, b, [200.0, 0.0, 0.0, 0.0]) - 2.0).abs() < 1e-9);
        // Perpendicular motion carries no velocity along the path; reversing flips the sign.
        assert_eq!(path_velocity(a, b, [0.0, 50.0, 0.0, 0.0]), 0.0);
        assert!(path_velocity(a, b, [-100.0, 0.0, 0.0, 0.0]) < 0.0);
        assert_eq!(path_velocity(a, a, [5.0, 5.0, 5.0, 0.0]), 0.0);
    }

    #[test]
    fn interrupted_flight_reports_a_continuous_rect() {
        let flight = HeroFlight {
            started: 10.0,
            from: [0.0, 0.0, 50.0, 4.0],
            to: [100.0, 200.0, 300.0, 20.0],
            spring: Spring::gentle(),
            velocity: 0.0,
        };
        let (start, v) = flight.live(10.0).expect("live");
        assert_eq!(start, flight.from);
        assert!(v.iter().all(|c| c.abs() < 1e-3));
        let (mid, v_mid) = flight.live(10.15).expect("live");
        assert!(mid[0] > 0.0 && mid[0] < 100.0 && v_mid[0] > 0.0);
        assert!(flight.live(20.0).is_none());
    }
}
