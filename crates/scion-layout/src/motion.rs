//! Shared motion vocabulary between `scion_ui::motion` and the native mounters.
//!
//! Motion never runs on a Rust timer. `scion_ui` enqueues a [`MotionCommand`] (from a tap
//! handler, a reactive closure, or at build time) and each platform mounter drains the queue
//! right after applying the frame's mutation ops, then plays the effect on the OS compositor:
//! Core Animation / `UIViewPropertyAnimator` on iOS, `ViewPropertyAnimator` / `ObjectAnimator`
//! on Android. Continuous gesture-driven behaviours ([`MotionKind::AttachSwipeRow`],
//! [`MotionKind::AttachParallax`]) are attached once and then track touches and scroll offsets
//! natively at display rate with zero Rust round-trips.
//!
//! The queue is per-thread (the UI thread) and lives here because every mounter and the facade
//! already depend on `scion-layout`; no `scion-core` protocol change is involved.

use std::cell::RefCell;

use scion_core::{HapticStyle, NodeId, SpringSpec, TransitionSpec};

/// A critically-tuned spring described the way designers specify it: a `response` (seconds to
/// settle, roughly) and a `damping_ratio` (`1.0` = no overshoot, `< 1.0` = bounce).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    /// Approximate settle time in seconds.
    pub response: f32,
    /// Damping ratio (`0.1..=1.0`).
    pub damping_ratio: f32,
}

impl Spring {
    /// Buttons, chips, toggles: quick and nearly overshoot-free.
    pub const fn snappy() -> Self {
        Self {
            response: 0.28,
            damping_ratio: 0.82,
        }
    }

    /// Like bursts, badge pops, checkmarks: lively overshoot.
    pub const fn bouncy() -> Self {
        Self {
            response: 0.42,
            damping_ratio: 0.55,
        }
    }

    /// Cards, parallax headers, theme transitions: soft and unhurried.
    pub const fn gentle() -> Self {
        Self {
            response: 0.60,
            damping_ratio: 0.92,
        }
    }

    /// Bottom sheets and modals: weighty with a hint of settle.
    pub const fn sheet() -> Self {
        Self {
            response: 0.50,
            damping_ratio: 0.86,
        }
    }

    /// Duration in milliseconds the platform animators run this spring for.
    #[must_use]
    pub fn duration_ms(&self) -> u32 {
        (self.response.max(0.05) * 1000.0).round() as u32
    }

    /// The equivalent declarative [`TransitionSpec`] for frame / visibility transitions.
    #[must_use]
    pub fn transition(&self) -> TransitionSpec {
        TransitionSpec::spring(self.duration_ms(), self.damping_ratio.clamp(0.1, 1.0), self.response)
    }

    /// The equivalent physical [`SpringSpec`] (unit mass): stiffness `(2π / response)^2` and
    /// damping `4π · ζ / response`.
    #[must_use]
    pub fn physical(&self) -> SpringSpec {
        let omega = std::f32::consts::TAU / self.response.max(0.05);
        SpringSpec {
            mass: 1.0,
            stiffness: omega * omega,
            damping: 2.0 * self.damping_ratio.clamp(0.1, 1.0) * omega,
            initial_velocity: 0.0,
        }
    }
}

impl Default for Spring {
    fn default() -> Self {
        Self::snappy()
    }
}

/// A target compositor transform for [`MotionKind::Animate`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionTransform {
    /// Horizontal translation in points.
    pub translate_x: f32,
    /// Vertical translation in points.
    pub translate_y: f32,
    /// Uniform scale.
    pub scale: f32,
    /// Rotation in radians.
    pub rotation_rad: f32,
    /// Opacity `0.0..=1.0`.
    pub opacity: f32,
}

impl MotionTransform {
    /// The identity transform at full opacity.
    pub const IDENTITY: Self = Self {
        translate_x: 0.0,
        translate_y: 0.0,
        scale: 1.0,
        rotation_rad: 0.0,
        opacity: 1.0,
    };
}

impl Default for MotionTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// A built-in GPU fragment shader painted behind a node's content (Metal on iOS, AGSL
/// `RuntimeShader` on Android 13+, a static two-stop gradient elsewhere).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShaderPreset {
    /// Slow domain-warped flow between the three colors (hero washes, onboarding).
    AuroraMesh,
    /// Calm `c0 -> c1` wash; every touch-down sends a soft `c2` ring outward from the finger.
    TouchRipple,
    /// Holographic foil: iridescent diagonal bands sweeping across a `c0 -> c1` base, tinted by
    /// `c2` (premium cards, badges).
    SpecularFoil,
    /// Animated film grain in `c0` over a transparent base (texture on flat surfaces).
    NoiseGrain,
}

impl ShaderPreset {
    /// Every preset, in wire-code order.
    pub const ALL: [Self; 4] = [
        Self::AuroraMesh,
        Self::TouchRipple,
        Self::SpecularFoil,
        Self::NoiseGrain,
    ];

    /// Stable wire code shared with the native renderers (`0..=3`).
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::AuroraMesh => 0,
            Self::TouchRipple => 1,
            Self::SpecularFoil => 2,
            Self::NoiseGrain => 3,
        }
    }

    /// Decodes a wire code from [`Self::code`].
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::AuroraMesh),
            1 => Some(Self::TouchRipple),
            2 => Some(Self::SpecularFoil),
            3 => Some(Self::NoiseGrain),
            _ => None,
        }
    }
}

/// What a [`MotionCommand`] does to its node.
#[derive(Clone, Debug, PartialEq)]
pub enum MotionKind {
    /// Keyframed scale pop `1.0 -> peak -> 0.96 -> 1.0` (like bursts, badge pops).
    Pop {
        /// Peak scale (e.g. `1.32`).
        peak: f32,
    },
    /// Rolls the node's next text change in like an odometer (up = value increased).
    RollText {
        /// `true` when the new value is larger (new digits enter from below).
        up: bool,
    },
    /// A short horizontal error shake.
    Shake,
    /// A repeating opacity + scale pulse (typing dots, live status dots).
    Pulse {
        /// Full cycle in milliseconds.
        period_ms: u32,
        /// Phase delay in milliseconds (for staggered waves).
        delay_ms: u32,
        /// Lowest opacity reached.
        min_opacity: f32,
    },
    /// Stops a running [`MotionKind::Pulse`].
    StopPulse,
    /// Springs the node's compositor transform to `to`.
    Animate {
        /// Target transform.
        to: MotionTransform,
        /// Spring curve.
        spring: Spring,
    },
    /// Cascading entrance: starts `offset_y` lower at `from_scale` and transparent, then
    /// springs to rest after `delay_ms`.
    Entrance {
        /// Delay before the node starts moving.
        delay_ms: u32,
        /// Starting vertical offset in points.
        offset_y: f32,
        /// Starting scale.
        from_scale: f32,
        /// Spring curve.
        spring: Spring,
    },
    /// Native decoration: a linear gradient painted behind the node's content, clipped to its
    /// corner radius (story rings, hero washes). Re-fitted to the node's bounds every frame.
    GradientFill {
        /// Start color (`0xRRGGBBAA`).
        start: u32,
        /// End color (`0xRRGGBBAA`).
        end: u32,
        /// Direction in degrees (`0` = left→right, `90` = top→bottom, `45` = diagonal).
        angle_deg: f32,
    },
    /// Native decoration: a smooth vector polyline through normalized points (`x`, `y` in
    /// `0.0..=1.0`, `y` down) scaled to the node's bounds, with an optional area fill below it
    /// (sparklines). Re-fitted every frame.
    VectorPath {
        /// Normalized points, left to right.
        points: Vec<(f32, f32)>,
        /// Stroke color.
        stroke: u32,
        /// Stroke width in points.
        width: f32,
        /// Optional area fill under the line.
        fill: Option<u32>,
    },
    /// Native decoration: a circular progress arc (full track + progress stroke from 12
    /// o'clock). Re-issuing it animates the arc's end smoothly to the new `progress`.
    Arc {
        /// Progress `0.0..=1.0`.
        progress: f32,
        /// Track color.
        track: u32,
        /// Progress color.
        color: u32,
        /// Stroke width in points.
        width: f32,
    },
    /// Native decoration: a live GPU shader painted behind the node's content, clipped to its
    /// corner radius and re-fitted to its bounds every frame. It animates on the display link
    /// with no per-frame Rust work, and holds a single still frame when the OS Reduce Motion
    /// setting is on. Re-issuing it replaces the previous shader.
    Shader {
        /// Which built-in shader to run.
        preset: ShaderPreset,
        /// Palette (`0xRRGGBBAA`); see each [`ShaderPreset`] for how the three are used.
        colors: [u32; 3],
        /// Animation speed multiplier (`1.0` = designed pace, `0.0` = frozen).
        speed: f32,
        /// Effect strength `0.0..=1.0` (ripple/foil/grain contrast).
        intensity: f32,
    },
    /// Shared-element morph: the node flies in from `from`'s on-screen rect (position, uniform
    /// scale and continuous corner radius) to its own laid-out rect on `spring`, while `from`
    /// hides for the flight. If `from` is itself mid-flight, the morph starts from its live rect
    /// with its current velocity (see [`spring_state`]), so reversals never jump or stall.
    Hero {
        /// The node whose rect the flight starts from.
        from: NodeId,
        /// Spring curve.
        spring: Spring,
    },
    /// Makes the node a swipe-to-reveal row: horizontal pans slide `content` left over the
    /// action pills behind it, with rubber-band resistance past `actions_width` and a haptic
    /// detent when the reveal crosses it.
    AttachSwipeRow {
        /// The sliding foreground node.
        content: NodeId,
        /// Width of the revealed action area in points.
        actions_width: f32,
    },
    /// Makes the node (a vertical scroll view) drive a parallax header: pulling down scales
    /// `header` from its top edge, scrolling up moves it at half speed and fades `title` in.
    AttachParallax {
        /// The header / cover node at the top of the scroll content.
        header: NodeId,
        /// Collapsed-bar title faded in as the header scrolls away.
        title: Option<NodeId>,
        /// Header height in points.
        header_height: f32,
    },
}

/// Physical parameters of a [`Spring`] for a unit mass: `(stiffness, damping)` with
/// `omega0 = 2pi / response`, `stiffness = omega0^2` and `damping = 2 * zeta * omega0`.
#[must_use]
pub fn spring_coefficients(spring: Spring) -> (f32, f32) {
    let omega0 = std::f32::consts::TAU / spring.response.max(0.05);
    let zeta = spring.damping_ratio.clamp(0.05, 1.0);
    (omega0 * omega0, 2.0 * zeta * omega0)
}

/// Closed-form state of a [`Spring`] flight `t` seconds in: `(remaining, d_remaining_dt)`, where
/// `remaining` is the fraction of the distance still to travel (`1.0` at launch, `0.0` at rest)
/// and the flight launched toward its target at `initial_velocity` (distances per second).
///
/// The native mounters animate with the same physics, so a flight interrupted at `t` has live
/// rect `to + remaining * (from - to)` and velocity `d_remaining_dt * (from - to)`.
#[must_use]
pub fn spring_state(spring: Spring, initial_velocity: f32, t: f32) -> (f32, f32) {
    let omega0 = std::f32::consts::TAU / spring.response.max(0.05);
    // Critically damped presets are evaluated as barely underdamped (same curve, one formula).
    let zeta = spring.damping_ratio.clamp(0.05, 0.999);
    let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
    let (a, dx0) = (1.0, -initial_velocity);
    let b = (zeta * omega0 * a + dx0) / omega_d;
    let decay = (-zeta * omega0 * t).exp();
    let (sin, cos) = (omega_d * t).sin_cos();
    let x = decay * (a * cos + b * sin);
    let dx = decay * (-zeta * omega0 * (a * cos + b * sin) + omega_d * (b * cos - a * sin));
    (x, dx)
}

/// Seconds until a [`spring_state`] flight settles within `0.1%` of its distance.
#[must_use]
pub fn spring_settle_time(spring: Spring) -> f32 {
    let omega0 = std::f32::consts::TAU / spring.response.max(0.05);
    let zeta = spring.damping_ratio.clamp(0.05, 0.999);
    (1000.0f32.ln() / (zeta * omega0)).clamp(0.1, 4.0)
}

/// One motion instruction for a node, optionally paired with a haptic.
#[derive(Clone, Debug, PartialEq)]
pub struct MotionCommand {
    /// Target node.
    pub node: NodeId,
    /// Effect.
    pub kind: MotionKind,
    /// Haptic fired as the effect starts.
    pub haptic: Option<HapticStyle>,
}

thread_local! {
    static QUEUE: RefCell<Vec<MotionCommand>> = const { RefCell::new(Vec::new()) };
}

/// Enqueues a motion command for the mounter's next drain.
pub fn enqueue(command: MotionCommand) {
    QUEUE.with(|q| q.borrow_mut().push(command));
}

/// Takes every pending motion command (called by mounters after applying a frame's ops, and by
/// headless tests to assert what would play).
#[must_use]
pub fn drain() -> Vec<MotionCommand> {
    QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// Number of pending commands.
#[must_use]
pub fn pending() -> usize {
    QUEUE.with(|q| q.borrow().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_order_by_feel() {
        assert!(Spring::snappy().response < Spring::gentle().response);
        assert!(Spring::bouncy().damping_ratio < Spring::snappy().damping_ratio);
        assert!(Spring::gentle().damping_ratio > Spring::sheet().damping_ratio);
        let p = Spring::snappy().physical();
        let derived_ratio = p.damping / (2.0 * (p.stiffness * p.mass).sqrt());
        assert!((derived_ratio - 0.82).abs() < 1e-3);
        assert_eq!(Spring::sheet().duration_ms(), 500);
    }

    #[test]
    fn shader_preset_codes_round_trip() {
        for (i, preset) in ShaderPreset::ALL.into_iter().enumerate() {
            assert_eq!(preset.code(), i as i32);
            assert_eq!(ShaderPreset::from_code(preset.code()), Some(preset));
        }
        assert_eq!(ShaderPreset::from_code(4), None);
        assert_eq!(ShaderPreset::from_code(-1), None);
    }

    #[test]
    fn spring_state_launches_settles_and_carries_velocity() {
        let spring = Spring::gentle();
        let (x0, v0) = spring_state(spring, 0.0, 0.0);
        assert!((x0 - 1.0).abs() < 1e-6 && v0.abs() < 1e-4);
        let (x_end, _) = spring_state(spring, 0.0, spring_settle_time(spring));
        assert!(x_end.abs() < 2e-3, "settled at {x_end}");
        // A launch velocity is the negative slope of the remaining distance at t = 0.
        let (_, v_launch) = spring_state(spring, 3.0, 0.0);
        assert!((v_launch + 3.0).abs() < 1e-4);
        // Finite-difference check of the analytic derivative mid-flight.
        let (t, h) = (0.12, 1e-3);
        let (x1, dx) = spring_state(spring, 1.5, t);
        let (x2, _) = spring_state(spring, 1.5, t + h);
        assert!(((x2 - x1) / h - dx).abs() < 0.05, "{} vs {dx}", (x2 - x1) / h);
        // Bouncy overshoots past the target; gentle does not.
        let min = |s: Spring| (0..400).map(|i| spring_state(s, 0.0, i as f32 / 200.0).0).fold(1.0, f32::min);
        assert!(min(Spring::bouncy()) < -0.05);
        assert!(min(Spring::gentle()) > -0.01);
        let (k, c) = spring_coefficients(Spring::snappy());
        assert!((c / (2.0 * k.sqrt()) - 0.82).abs() < 1e-3);
    }

    #[test]
    fn queue_round_trips() {
        let _ = drain();
        let id = scion_core::node_id_from_u64(1 << 32 | 1);
        enqueue(MotionCommand {
            node: id,
            kind: MotionKind::Pop { peak: 1.32 },
            haptic: Some(HapticStyle::Medium),
        });
        assert_eq!(pending(), 1);
        let cmds = drain();
        assert_eq!(cmds.len(), 1);
        assert_eq!(pending(), 0);
    }
}
