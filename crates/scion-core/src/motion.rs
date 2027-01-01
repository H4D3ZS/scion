//! `scion::motion` — the zero-allocation, arena-backed physics core.
//!
//! This is the canonical, Rust-driven retained motion engine. It complements the existing
//! command→OS-compositor vocabulary in `scion_layout::motion` (one-shot effects played by Core
//! Animation / `ViewPropertyAnimator`): where that plays a fire-and-forget curve on the native
//! compositor, [`MotionEngine`] integrates physics in Rust every presented frame and emits a
//! compact [`MotionBatch`] of only the GPU-composited properties that changed, so native hosts
//! mutate layers directly and skip tree re-diffing and `scion-layout` during animation frames.
//!
//! The engine is driven by a single adaptive frame clock per platform (one `CADisplayLink`,
//! `Choreographer`, or `requestAnimationFrame`), which calls [`MotionEngine::step`] with the real
//! elapsed time and reads [`MotionEngine::is_idle`] to pause itself when nothing is animating.
//!
//! Design invariants:
//! - **Zero per-frame heap allocation.** [`MotionEngine::step`] reuses a dense track arena, a free
//!   list, and a reusable [`MotionBatch`]; steady-state stepping never allocates (buffers only
//!   grow while the number of concurrent tracks grows past their high-water mark).
//! - **Interruptible, velocity-preserving physics.** Springs and decays integrate value-space
//!   velocity (points/second), so retargeting a running track mid-flight inherits its live velocity
//!   instead of snapping to zero.
//! - **100% safe Rust**, no generics in the arena, no procedural macros.

use crate::id::{NodeId, NodeMap};
use crate::mutation::SpringSpec;

/// How a [`DerivedMotion`] behaves outside the first/last input stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extrapolate {
    /// Clamp to the nearest output stop (flat beyond the ends).
    Clamp,
    /// Continue linearly along the nearest segment's slope.
    Extend,
    /// Pass the raw input through unchanged beyond the ends.
    Identity,
}

mod link;
mod owner;
mod play;
mod shape;
mod zoom;

pub use link::{follow, MotionLink};
pub use play::{Ease, Play, PlayId, PlayTarget, PlayTrack, Timeline, TimelineStep, REDUCED_FADE_SECS};
pub use shape::{ShapeItem, shape_items};
pub(crate) use shape::{shape_items_from, shape_items_of};
pub use zoom::{ZoomInput, ZoomMotionConfig, ZoomSample};

/// A WebKit-style unit cubic-bézier timing curve `(x1, y1, x2, y2)` with anchors at `(0,0)`/`(1,1)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    /// First control point x.
    pub x1: f32,
    /// First control point y.
    pub y1: f32,
    /// Second control point x.
    pub x2: f32,
    /// Second control point y.
    pub y2: f32,
}

impl Curve {
    /// A straight line (`y == x`).
    pub const fn linear() -> Self {
        Self { x1: 0.0, y1: 0.0, x2: 1.0, y2: 1.0 }
    }

    /// The iOS system default ease (`0.25, 0.1, 0.25, 1.0`).
    pub const fn ios_default() -> Self {
        Self { x1: 0.25, y1: 0.1, x2: 0.25, y2: 1.0 }
    }

    /// Accelerating ease-in (`0.42, 0.0, 1.0, 1.0`), for something that leaves the screen.
    pub const fn ease_in() -> Self {
        Self { x1: 0.42, y1: 0.0, x2: 1.0, y2: 1.0 }
    }

    /// Decelerating ease-out (`0.0, 0.0, 0.2, 1.0`).
    pub const fn ease_out() -> Self {
        Self { x1: 0.0, y1: 0.0, x2: 0.2, y2: 1.0 }
    }

    /// Symmetric ease-in-out (`0.42, 0.0, 0.58, 1.0`).
    pub const fn ease_in_out() -> Self {
        Self { x1: 0.42, y1: 0.0, x2: 0.58, y2: 1.0 }
    }

    /// A custom cubic-bézier; control x's are clamped to `0..=1` (required for a function of `x`).
    pub const fn custom(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1: x1.clamp(0.0, 1.0), y1, x2: x2.clamp(0.0, 1.0), y2 }
    }

    /// This curve played backwards, so that a way back retraces the way there: what eased in at the
    /// start of the one eases out at the end of the other.
    #[must_use]
    pub const fn reversed(self) -> Self {
        Self { x1: 1.0 - self.x2, y1: 1.0 - self.y2, x2: 1.0 - self.x1, y2: 1.0 - self.y1 }
    }

    fn sample_x(&self, t: f32) -> f32 {
        let mt = 1.0 - t;
        3.0 * mt * mt * t * self.x1 + 3.0 * mt * t * t * self.x2 + t * t * t
    }

    fn sample_y(&self, t: f32) -> f32 {
        let mt = 1.0 - t;
        3.0 * mt * mt * t * self.y1 + 3.0 * mt * t * t * self.y2 + t * t * t
    }

    fn dx_dt(&self, t: f32) -> f32 {
        let mt = 1.0 - t;
        3.0 * mt * mt * self.x1 + 6.0 * mt * t * (self.x2 - self.x1) + 3.0 * t * t * (1.0 - self.x2)
    }

    /// How steep the curve is where it begins: `1` for a straight line, `0` for one that starts from rest.
    fn sets_out_at(&self) -> f32 {
        let slope = if self.x1 > 1e-4 {
            self.y1 / self.x1
        } else if self.y1.abs() < 1e-4 && self.x2 > 1e-4 {
            self.y2 / self.x2
        } else {
            0.0
        };
        slope.clamp(-20.0, 20.0)
    }

    /// The speed that something moving at `velocity` keeps on top of this curve, when the curve takes it `way` further in
    /// `secs`. Nothing for what rests, which sets out as the curve does.
    fn carries(&self, velocity: f32, way: f32, secs: f32) -> f32 {
        if velocity == 0.0 || secs <= 0.0 {
            return 0.0;
        }
        let slope = self.sets_out_at();
        let own = slope * way / secs;
        if slope.abs() <= STEEP {
            // It goes on at exactly the speed it has.
            velocity - own
        } else if own * velocity > 0.0 && own.abs() >= velocity.abs() {
            // A curve that starts with a leap is the faster one, and loses that speed too soon to be corrected by it.
            0.0
        } else {
            velocity
        }
    }

    /// Evaluates the curve's eased progress `y` for a linear progress `x` in `0..=1`.
    ///
    /// Solves `sample_x(t) == x` with Newton-Raphson (bisection fallback), then returns
    /// `sample_y(t)`.
    #[must_use]
    pub fn eval(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        if (self.x1 - self.y1).abs() < 1e-6 && (self.x2 - self.y2).abs() < 1e-6 {
            return x; // The curve is the identity line.
        }
        let mut t = x;
        for _ in 0..8 {
            let err = self.sample_x(t) - x;
            if err.abs() < 1e-5 {
                return self.sample_y(t);
            }
            let d = self.dx_dt(t);
            if d.abs() < 1e-6 {
                break;
            }
            t -= err / d;
        }
        // Bisection fallback for flat / ill-conditioned regions.
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        t = x;
        for _ in 0..24 {
            let xt = self.sample_x(t);
            if (xt - x).abs() < 1e-6 {
                break;
            }
            if xt < x {
                lo = t;
            } else {
                hi = t;
            }
            t = 0.5 * (lo + hi);
        }
        self.sample_y(t)
    }
}

impl Default for Curve {
    fn default() -> Self {
        Self::ios_default()
    }
}

/// A critically-tunable spring in physical (mass/stiffness/damping) terms, the form native layers
/// animate with. Build one directly, from a [`SpringSpec`], or from a calibrated [preset](Self).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringConfig {
    /// Oscillator mass.
    pub mass: f32,
    /// Spring stiffness / tension.
    pub stiffness: f32,
    /// Damping coefficient.
    pub damping: f32,
    /// Velocity (points/second) carried into the flight; preserved when retargeted mid-flight.
    pub initial_velocity: f32,
    /// Distance from target below which the spring is allowed to settle: points, or hundredths for a
    /// scale, an opacity or a color's progress, whose whole range is about 1.
    pub rest_displacement: f32,
    /// Speed below which the spring is allowed to settle, per second in the units of
    /// [`rest_displacement`](Self::rest_displacement).
    pub rest_velocity: f32,
}

impl SpringConfig {
    /// A spring by how it feels. `duration_secs` is about how long the move seems to take, and
    /// `bounce` how far it overshoots: none at `0.0`, more and more towards `1.0`, and below zero
    /// it creeps in instead. Unlike a curve it keeps the speed something already has.
    #[must_use]
    pub const fn new(duration_secs: f32, bounce: f32) -> Self {
        let duration = duration_secs.max(0.05);
        let bounce = bounce.clamp(-0.9, 0.9);
        let damping_ratio = if bounce >= 0.0 { 1.0 - bounce } else { 1.0 / (1.0 + bounce) };
        let pace = 2.0 * std::f32::consts::PI / duration;
        Self {
            mass: 1.0,
            stiffness: pace * pace,
            damping: 2.0 * damping_ratio * pace,
            initial_velocity: 0.0,
            rest_displacement: 0.1,
            rest_velocity: 0.5,
        }
    }

    /// The default for what moves (position, scale, rotation, size): lands with a hint of
    /// overshoot.
    pub const fn movement() -> Self {
        Self::new(0.42, 0.2)
    }

    /// The default for opacity and color: never overshoots, because a fade that goes past its end
    /// flashes.
    pub const fn effects() -> Self {
        Self::new(0.3, 0.0)
    }

    /// Buttons, chips, toggles: quick, nearly overshoot-free.
    ///
    /// The engine default on every host, and what motion acceptance is written against. The two
    /// others that once shared this name are now distinct: `SpringSpec::snappy` is slower and
    /// deprecated, and the quicker one is `Spring::brisk` in `scion_layout::motion`.
    pub const fn snappy() -> Self {
        Self { mass: 1.0, stiffness: 320.0, damping: 32.0, initial_velocity: 0.0, rest_displacement: 0.1, rest_velocity: 0.5 }
    }

    /// Cards, headers, theme transitions: soft and unhurried.
    pub const fn gentle() -> Self {
        Self { mass: 1.0, stiffness: 120.0, damping: 22.0, initial_velocity: 0.0, rest_displacement: 0.1, rest_velocity: 0.5 }
    }

    /// Badge pops, checkmarks: lively overshoot.
    pub const fn bouncy() -> Self {
        Self { mass: 1.0, stiffness: 260.0, damping: 14.0, initial_velocity: 0.0, rest_displacement: 0.1, rest_velocity: 0.5 }
    }

    /// Bottom sheets and modals: weighty with a hint of settle.
    pub const fn sheet() -> Self {
        Self { mass: 1.0, stiffness: 200.0, damping: 28.0, initial_velocity: 0.0, rest_displacement: 0.1, rest_velocity: 0.5 }
    }

    /// Press / release micro-feedback: very quick, critically damped.
    pub const fn press() -> Self {
        Self { mass: 1.0, stiffness: 420.0, damping: 40.0, initial_velocity: 0.0, rest_displacement: 0.05, rest_velocity: 0.5 }
    }

    /// Returns a copy carrying `velocity` (points/second) into the flight.
    #[must_use]
    pub const fn with_velocity(mut self, velocity: f32) -> Self {
        self.initial_velocity = velocity;
        self
    }

    /// Converts a scion-core [`SpringSpec`] (unit physics) into a [`SpringConfig`] with default
    /// rest thresholds, unifying the two spring vocabularies.
    #[must_use]
    pub fn from_spec(spec: SpringSpec) -> Self {
        Self {
            mass: spec.mass,
            stiffness: spec.stiffness,
            damping: spec.damping,
            initial_velocity: spec.initial_velocity,
            rest_displacement: 0.1,
            rest_velocity: 0.5,
        }
    }

    /// The equivalent [`SpringSpec`] (drops the rest thresholds).
    #[must_use]
    pub fn to_spec(self) -> SpringSpec {
        SpringSpec { mass: self.mass, stiffness: self.stiffness, damping: self.damping, initial_velocity: self.initial_velocity }
    }
}

impl Default for SpringConfig {
    fn default() -> Self {
        Self::snappy()
    }
}

/// The default scroll/fling deceleration per millisecond (UIScrollView's "normal" rate).
pub const DECELERATION_NORMAL: f32 = 0.998;
/// A faster "fast" deceleration per millisecond (snappier flings).
pub const DECELERATION_FAST: f32 = 0.990;

/// A momentum-decay driver: `velocity` decays geometrically by `deceleration` per millisecond and
/// integrates into position, optionally rubber-banding and springing back inside `[min, max]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decay {
    /// Initial velocity in points/second (usually a gesture release velocity).
    pub initial_velocity: f32,
    /// Per-millisecond retention factor (e.g. [`DECELERATION_NORMAL`]); `0.0..1.0`.
    pub deceleration: f32,
    /// Lower rubber-band bound (points), if clamped.
    pub min: Option<f32>,
    /// Upper rubber-band bound (points), if clamped.
    pub max: Option<f32>,
}

impl Decay {
    /// A decay flight at `velocity` points/second with the normal deceleration and no bounds.
    #[must_use]
    pub fn new(velocity: f32) -> Self {
        Self { initial_velocity: velocity, deceleration: DECELERATION_NORMAL, min: None, max: None }
    }

    /// Returns a copy clamped (with rubber-band spring-back) to `[min, max]`.
    #[must_use]
    pub fn clamped(mut self, min: f32, max: f32) -> Self {
        self.min = Some(min);
        self.max = Some(max);
        self
    }
}

/// One timed-curve segment from `from` to a target over `duration_secs` along `curve`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing {
    /// Duration in seconds.
    pub duration_secs: f32,
    /// Easing curve.
    pub curve: Curve,
}

impl Timing {
    /// A timing driver running `curve` for `duration_secs`.
    #[must_use]
    pub fn new(duration_secs: f32, curve: Curve) -> Self {
        Self { duration_secs: duration_secs.max(0.0), curve }
    }
}

/// How many times a [`Repeat`](Driver::Repeat) replays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatCount {
    /// A finite number of plays (`0` behaves as `1`).
    Finite(u32),
    /// Repeats forever (never settles).
    Infinite,
}

/// A physics/curve driver advancing a single scalar value toward a target each frame.
///
/// Combinators (`Delay`, `Sequence`, `Repeat`) own their sub-drivers in a `Vec` allocated once at
/// construction; advancing them never allocates.
#[derive(Clone, Debug, PartialEq)]
pub enum Driver {
    /// Integrates value-space spring physics toward the track target.
    Spring(SpringConfig),
    /// Interpolates `from -> to` along a cubic-bézier curve.
    Timing(Timing),
    /// Momentum decay (ignores the track target; settles where friction stops it, or at a bound).
    Decay(Decay),
    /// Waits `secs`, then runs `inner`.
    Delay {
        /// Delay in seconds before `inner` starts.
        secs: f32,
        /// The driver to run after the delay.
        inner: Box<Driver>,
    },
    /// Runs each `(target, driver)` segment to completion in order.
    Sequence(Vec<(f32, Driver)>),
    /// Replays `inner` `count` times, optionally mirroring `from`/`to` each cycle (auto-reverse).
    Repeat {
        /// How many cycles to play.
        count: RepeatCount,
        /// Swap `from`/`to` on alternate cycles for a ping-pong.
        auto_reverse: bool,
        /// The driver replayed each cycle.
        inner: Box<Driver>,
    },
    /// Steps that start at fixed times rather than when the one before them settles, which is what
    /// keeps several tracks together. See [`Play`].
    Timeline(Timeline),
}

/// Per-track mutable progress for combinators, kept in the arena so stepping never allocates.
#[derive(Clone, Debug, Default, PartialEq)]
struct DriverState {
    /// Elapsed time in the current (sub-)driver, seconds. For a `Timeline`, in the current pass.
    elapsed: f32,
    /// Index into a `Sequence`'s segments, cycle count for `Repeat`, or how many steps of a
    /// `Timeline` have begun in this pass.
    cursor: u32,
    /// Finished passes of a `Timeline`.
    passes: u32,
    /// Whether a `Delay` has elapsed / a `Repeat` cycle or a `Timeline` pass is on its reverse leg,
    /// or has to start over when it does not reverse.
    phase: bool,
    /// Where the running segment of a `Sequence` or step of a `Timeline` started.
    start: Option<f32>,
    /// How much faster than its curve a `Timing` set out, because it took over from something that moved.
    carried: f32,
    /// Whether a `Repeat` around this driver is on its way back, so that a `Sequence` has to play
    /// its segments backwards.
    reversed: bool,
    /// Nested state for the inner driver of `Delay`/`Repeat`/`Sequence`.
    inner: Option<Box<DriverState>>,
}

impl DriverState {
    /// The state a flight on `driver` starts from, with a nested state for every level it can reach
    /// so that stepping never has to make one.
    fn for_driver(driver: &Driver) -> Self {
        fn depth(driver: &Driver) -> usize {
            match driver {
                Driver::Delay { inner, .. } | Driver::Repeat { inner, .. } => 1 + depth(inner),
                Driver::Sequence(segments) => 1 + segments.iter().map(|(_, d)| depth(d)).max().unwrap_or(0),
                Driver::Timeline(_) => 1,
                Driver::Spring(_) | Driver::Timing(_) | Driver::Decay(_) => 0,
            }
        }
        (0..depth(driver)).fold(Self::default(), |inner, _| Self { inner: Some(Box::new(inner)), ..Self::default() })
    }

    /// Back to the start for the next segment or cycle, keeping the nested states.
    fn restart(&mut self) {
        let mut next = Some(self);
        while let Some(st) = next {
            (st.elapsed, st.cursor, st.passes, st.phase, st.start, st.carried) = (0.0, 0, 0, false, None, 0.0);
            next = st.inner.as_deref_mut();
        }
    }
}

/// Relative importance of a track, used by the adaptive frame clock to pick a refresh range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MotionPriority {
    /// Micro-states, fades, tints: the standard panel refresh range is enough.
    Standard,
    /// Gestures, scroll, sheets, route transitions: request the panel maximum (up to 120Hz).
    HighImpact,
}

/// Whether reduced motion is honored from the OS setting, always forced, or always ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReduceMotionPolicy {
    /// Follow the OS "Reduce Motion" setting fed via [`MotionEngine::set_system_reduce_motion`].
    System,
    /// Always collapse motion to a settle without travel: at once, or as a short fade.
    Always,
    /// Never reduce, regardless of the OS setting.
    Never,
}

/// A GPU-composited scalar channel a track can drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    /// `transform.translation.x`
    TranslateX,
    /// `transform.translation.y`
    TranslateY,
    /// `transform.scale.x`
    ScaleX,
    /// `transform.scale.y`
    ScaleY,
    /// `transform.rotation` in degrees
    RotateDeg,
    /// Layer opacity (`0..=1`)
    Opacity,
    /// Corner radius in points
    CornerRadius,
}

impl Channel {
    fn mask(self) -> u16 {
        match self {
            Channel::TranslateX => 1 << 0,
            Channel::TranslateY => 1 << 1,
            Channel::ScaleX => 1 << 2,
            Channel::ScaleY => 1 << 3,
            Channel::RotateDeg => 1 << 4,
            Channel::Opacity => 1 << 5,
            Channel::CornerRadius => 1 << 6,
        }
    }
}

/// Bit for the color channel in a [`MotionFrame`]'s changed mask.
const COLOR_MASK: u16 = 1 << 7;

/// Mask of the five transform channels (translate x/y, scale x/y, rotate) that compose into a
/// single affine matrix and so must be applied together.
const TRANSFORM_MASK: u16 = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4);

/// A gamma-correct, linear-space RGBA color that interpolates without muddy midpoints.
///
/// Channels are stored in **linear** light (`0..=1`); construct from / convert to packed sRGB
/// `0xRRGGBBAA` with [`MotionColor::from_srgb_u32`] / [`MotionColor::to_srgb_u32`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionColor {
    /// Linear red `0..=1`.
    pub r: f32,
    /// Linear green `0..=1`.
    pub g: f32,
    /// Linear blue `0..=1`.
    pub b: f32,
    /// Alpha `0..=1` (not gamma-encoded).
    pub a: f32,
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

impl MotionColor {
    /// Decodes a packed `0xRRGGBBAA` sRGB color into linear space.
    #[must_use]
    pub fn from_srgb_u32(rgba: u32) -> Self {
        let f = |shift: u32| ((rgba >> shift) & 0xFF) as f32 / 255.0;
        Self {
            r: srgb_to_linear(f(24)),
            g: srgb_to_linear(f(16)),
            b: srgb_to_linear(f(8)),
            a: f(0),
        }
    }

    /// Encodes back to a packed `0xRRGGBBAA` sRGB color.
    #[must_use]
    pub fn to_srgb_u32(self) -> u32 {
        let q = |c: f32| (linear_to_srgb(c.clamp(0.0, 1.0)) * 255.0).round().clamp(0.0, 255.0) as u32;
        (q(self.r) << 24) | (q(self.g) << 16) | (q(self.b) << 8) | ((self.a.clamp(0.0, 1.0) * 255.0).round() as u32)
    }

    /// Linearly interpolates in linear light (`t` in `0..=1`, unclamped for overshoot).
    #[must_use]
    pub fn lerp(self, to: MotionColor, t: f32) -> MotionColor {
        MotionColor {
            r: self.r + (to.r - self.r) * t,
            g: self.g + (to.g - self.g) * t,
            b: self.b + (to.b - self.b) * t,
            a: self.a + (to.a - self.a) * t,
        }
    }
}

/// A 2D compositor transform: translation, independent scale and rotation, about the view's centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionTransform {
    /// Horizontal translation in points.
    pub translate_x: f32,
    /// Vertical translation in points.
    pub translate_y: f32,
    /// Horizontal scale (`1.0` = identity).
    pub scale_x: f32,
    /// Vertical scale (`1.0` = identity).
    pub scale_y: f32,
    /// Rotation in degrees.
    pub rotate_deg: f32,
}

impl MotionTransform {
    /// The identity transform.
    #[must_use]
    pub const fn identity() -> Self {
        Self { translate_x: 0.0, translate_y: 0.0, scale_x: 1.0, scale_y: 1.0, rotate_deg: 0.0 }
    }
}

impl Default for MotionTransform {
    fn default() -> Self {
        Self::identity()
    }
}

/// Multi-stop interpolation helpers (the `DerivedMotion` of the engine).
///
/// Maps an input scalar (e.g. a scroll offset or gesture translation) through monotonic input
/// stops onto output stops, with configurable [`Extrapolate`] behavior past the ends — the
/// building block for parallax, sticky headers, and gesture-linked crossfades.
pub struct DerivedMotion;

impl DerivedMotion {
    /// Interpolates `input` through `input_stops -> output_stops`.
    ///
    /// `input_stops` must be monotonically increasing and the same length as `output_stops`
    /// (length `>= 2`); malformed inputs return the first output stop (or `0.0` if empty).
    #[must_use]
    pub fn interpolate(input: f32, input_stops: &[f32], output_stops: &[f32], extrapolate: Extrapolate) -> f32 {
        let n = input_stops.len();
        if n < 2 || n != output_stops.len() {
            return output_stops.first().copied().unwrap_or(0.0);
        }
        let seg = |i: usize, x: f32| {
            let (x0, x1) = (input_stops[i], input_stops[i + 1]);
            let (y0, y1) = (output_stops[i], output_stops[i + 1]);
            let span = x1 - x0;
            if span.abs() < f32::EPSILON { y0 } else { y0 + (y1 - y0) * ((x - x0) / span) }
        };
        if input <= input_stops[0] {
            return match extrapolate {
                Extrapolate::Clamp => output_stops[0],
                Extrapolate::Identity => input,
                Extrapolate::Extend => seg(0, input),
            };
        }
        if input >= input_stops[n - 1] {
            return match extrapolate {
                Extrapolate::Clamp => output_stops[n - 1],
                Extrapolate::Identity => input,
                Extrapolate::Extend => seg(n - 2, input),
            };
        }
        let mut i = 0;
        while i + 1 < n && input > input_stops[i + 1] {
            i += 1;
        }
        seg(i, input)
    }
}

/// Maximum integration sub-step (seconds): long frames (120Hz drops, backgrounding) are split so
/// stiff springs stay numerically stable.
const MAX_SUBSTEP_SECS: f32 = 1.0 / 240.0;

fn into_bounds(value: f32, min: Option<f32>, max: Option<f32>) -> f32 {
    value.max(min.unwrap_or(f32::NEG_INFINITY)).min(max.unwrap_or(f32::INFINITY))
}

/// A curve that sets out steeper than this has spent its speed before the speed something brought along has run out.
const STEEP: f32 = 1.5;

/// How far something is from its curve that came to it faster by `carried`, after `secs` and that `part` of its way. The speed runs
/// out on the way, and nothing of it is left at the end.
fn carried_on(carried: f32, secs: f32, part: f32) -> f32 {
    let left = (1.0 - part).max(0.0);
    carried * secs * left * left
}

/// Advances a leaf (non-combinator) driver by `dt`, integrating `value`/`velocity` toward `to`.
///
/// `None` while it is still going. Once it has settled, the part of `dt` it did not need, so that
/// what follows it starts on time instead of on the next frame.
fn step_leaf(driver: &Driver, st: &mut DriverState, value: &mut f32, velocity: &mut f32, from: f32, to: f32, dt: f32) -> Option<f32> {
    match driver {
        Driver::Spring(cfg) => {
            if !st.phase {
                st.phase = true;
                if *velocity == 0.0 {
                    *velocity = if st.reversed { -cfg.initial_velocity } else { cfg.initial_velocity };
                }
            }
            // The lightest mass this sub-step integrates without diverging.
            let mass = cfg
                .mass
                .max(
                    cfg.damping * MAX_SUBSTEP_SECS
                        + cfg.stiffness * MAX_SUBSTEP_SECS * MAX_SUBSTEP_SECS * 0.5,
                )
                .max(f32::EPSILON);
            let mut remaining = dt;
            while remaining > 0.0 {
                let h = remaining.min(MAX_SUBSTEP_SECS);
                let x = *value - to;
                let accel = (-cfg.stiffness * x - cfg.damping * *velocity) / mass;
                *velocity += accel * h;
                *value += *velocity * h;
                remaining -= h;
            }
            if (*value - to).abs() <= cfg.rest_displacement && velocity.abs() <= cfg.rest_velocity {
                *value = to;
                *velocity = 0.0;
                return Some(0.0);
            }
            None
        }
        Driver::Timing(t) => {
            if st.elapsed == 0.0 {
                st.carried = t.curve.carries(*velocity, to - from, t.duration_secs);
            }
            st.elapsed += dt;
            if st.elapsed >= t.duration_secs {
                *value = to;
                *velocity = 0.0;
                return Some((st.elapsed - t.duration_secs).min(dt));
            }
            let prev = *value;
            let part = st.elapsed / t.duration_secs;
            *value = from + (to - from) * t.curve.eval(part);
            *value += carried_on(st.carried, st.elapsed, part);
            if dt > 0.0 {
                *velocity = (*value - prev) / dt;
            }
            None
        }
        Driver::Decay(d) => {
            const REBOUND: SpringConfig =
                SpringConfig { mass: 1.0, stiffness: 300.0, damping: 34.0, initial_velocity: 0.0, rest_displacement: 0.1, rest_velocity: 0.5 };
            // Once past a bound the flight latches into a spring-to-bound (`st.phase`) and settles
            // exactly at that bound (`st.cursor`: 0 = min, 1 = max) rather than drifting back inside.
            if st.phase {
                let target = if st.cursor == 0 { d.min.unwrap_or(*value) } else { d.max.unwrap_or(*value) };
                return step_leaf(&Driver::Spring(REBOUND), st, value, velocity, *value, target, dt);
            }
            if st.elapsed == 0.0 && *velocity == 0.0 {
                *velocity = d.initial_velocity;
            }
            st.elapsed += dt;
            let mut remaining = dt;
            while remaining > 0.0 {
                let h = remaining.min(MAX_SUBSTEP_SECS);
                // Geometric per-millisecond friction.
                *velocity *= d.deceleration.powf(h * 1000.0);
                *value += *velocity * h;
                remaining -= h;
            }
            if let Some(min) = d.min
                && *value < min
            {
                st.phase = true;
                st.cursor = 0;
                return step_leaf(&Driver::Spring(REBOUND), st, value, velocity, *value, min, dt);
            }
            if let Some(max) = d.max
                && *value > max
            {
                st.phase = true;
                st.cursor = 1;
                return step_leaf(&Driver::Spring(REBOUND), st, value, velocity, *value, max, dt);
            }
            (velocity.abs() < 1.0).then_some(0.0)
        }
        // Combinators are handled by `step_driver`; a leaf step of one settles immediately.
        Driver::Delay { .. } | Driver::Sequence(_) | Driver::Repeat { .. } | Driver::Timeline(_) => Some(dt),
    }
}

/// The shortest cycle a [`Driver::Repeat`] plays more than once in a frame (seconds). Without it an
/// endless repeat of something that takes no time would never return.
const MIN_CYCLE_SECS: f32 = 1e-4;

/// Advances any driver (leaf or combinator) by `dt`. `None` while it is still going, or else the
/// part of `dt` that was left when it settled.
fn step_driver(driver: &Driver, st: &mut DriverState, value: &mut f32, velocity: &mut f32, from: f32, to: f32, dt: f32) -> Option<f32> {
    match driver {
        Driver::Delay { secs, inner } => {
            let mut dt = dt;
            if !st.phase {
                st.elapsed += dt;
                if st.elapsed < *secs {
                    return None;
                }
                st.phase = true;
                dt = (st.elapsed - *secs).min(dt);
            }
            let inner_st = st.inner.get_or_insert_with(|| Box::new(DriverState::default()));
            inner_st.reversed = st.reversed;
            step_driver(inner, inner_st, value, velocity, from, to, dt)
        }
        Driver::Sequence(segments) => {
            let inner_st = st.inner.get_or_insert_with(|| Box::new(DriverState::default()));
            inner_st.reversed = st.reversed;
            let mut dt = dt;
            while (st.cursor as usize) < segments.len() {
                let mut index = st.cursor as usize;
                let mut target = segments[index].0;
                if st.reversed {
                    // Back to where the segment came from: the end of the one before it.
                    index = segments.len() - 1 - index;
                    target = if index == 0 { to } else { segments[index - 1].0 };
                }
                let seg_from = *st.start.get_or_insert(*value);
                dt = step_driver(&segments[index].1, inner_st, value, velocity, seg_from, target, dt)?;
                st.cursor += 1;
                st.start = None;
                inner_st.restart();
            }
            if segments.is_empty() {
                *value = to;
            }
            Some(dt)
        }
        Driver::Repeat {
            count,
            auto_reverse,
            inner,
        } => {
            let inner_st = st
                .inner
                .get_or_insert_with(|| Box::new(DriverState::default()));
            let mut dt = dt;
            loop {
                if !*auto_reverse && st.phase {
                    st.phase = false;
                    *value = from;
                    *velocity = 0.0;
                }
                let back = *auto_reverse && st.phase;
                inner_st.reversed = st.reversed != back;
                let (cycle_from, cycle_to) = if back { (to, from) } else { (from, to) };
                let left = step_driver(inner, inner_st, value, velocity, cycle_from, cycle_to, dt)?;
                st.cursor = st.cursor.saturating_add(1);
                st.phase = !st.phase;
                inner_st.restart();
                if let RepeatCount::Finite(n) = count
                    && st.cursor >= (*n).max(1)
                {
                    return Some(left);
                }
                // The end of a cycle that used the whole frame is shown before the next one starts.
                if left <= 0.0 || dt - left < MIN_CYCLE_SECS {
                    return None;
                }
                dt = left;
            }
        }
        Driver::Timeline(line) => line.advance(st, value, velocity, from, dt),
        Driver::Spring(_) | Driver::Timing(_) | Driver::Decay(_) => step_leaf(driver, st, value, velocity, from, to, dt),
    }
}

/// Where a flight on `driver` from `from` toward `to` comes to rest. An endless repeat never does:
/// it answers with its start, which is where it can be left without anything looking stuck halfway.
fn lands_at(driver: &Driver, from: f32, to: f32) -> f32 {
    match driver {
        Driver::Spring(_) | Driver::Timing(_) | Driver::Decay(_) => to,
        Driver::Delay { inner, .. } => lands_at(inner, from, to),
        Driver::Sequence(segments) => segments.last().map_or(to, |(target, last)| lands_at(last, from, *target)),
        Driver::Repeat { count, auto_reverse, inner } => {
            let back = match count {
                RepeatCount::Infinite => true,
                RepeatCount::Finite(n) => *auto_reverse && (*n).max(1) % 2 == 0,
            };
            if back { from } else { lands_at(inner, from, to) }
        }
        Driver::Timeline(line) => line.lands_at(from),
    }
}

/// A single node's changed GPU-composited properties for one frame.
///
/// Only the channels flagged in [`changed`](Self::changed) carry meaningful values; the rest hold
/// their last-applied value and must be left untouched by the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionFrame {
    /// The node whose layer to mutate.
    pub node: NodeId,
    /// Bit mask of the channels that changed this frame (see [`MotionFrame::has`]).
    pub changed: u16,
    /// `transform.translation.x`
    pub translate_x: f32,
    /// `transform.translation.y`
    pub translate_y: f32,
    /// `transform.scale.x`
    pub scale_x: f32,
    /// `transform.scale.y`
    pub scale_y: f32,
    /// `transform.rotation` in degrees
    pub rotate_deg: f32,
    /// Opacity `0..=1`
    pub opacity: f32,
    /// Corner radius in points
    pub corner_radius: f32,
    /// Packed `0xRRGGBBAA` sRGB color
    pub color_rgba: u32,
}

impl MotionFrame {
    /// Sets one scalar channel and flags it as changed.
    fn write(&mut self, channel: Channel, value: f32) {
        self.changed |= channel.mask();
        match channel {
            Channel::TranslateX => self.translate_x = value,
            Channel::TranslateY => self.translate_y = value,
            Channel::ScaleX => self.scale_x = value,
            Channel::ScaleY => self.scale_y = value,
            Channel::RotateDeg => self.rotate_deg = value,
            Channel::Opacity => self.opacity = value,
            Channel::CornerRadius => self.corner_radius = value,
        }
    }

    /// Sets what a track animates to its value, and flags it as changed.
    fn write_lane(&mut self, lane: &Lane, value: f32) {
        match lane {
            Lane::Channel(channel) => self.write(*channel, value),
            Lane::Color(stops) => {
                self.changed |= COLOR_MASK;
                self.color_rgba = color_at(stops, value).to_srgb_u32();
            }
        }
    }

    /// The value this frame holds for a scalar `channel`.
    #[must_use]
    pub fn value(&self, channel: Channel) -> f32 {
        match channel {
            Channel::TranslateX => self.translate_x,
            Channel::TranslateY => self.translate_y,
            Channel::ScaleX => self.scale_x,
            Channel::ScaleY => self.scale_y,
            Channel::RotateDeg => self.rotate_deg,
            Channel::Opacity => self.opacity,
            Channel::CornerRadius => self.corner_radius,
        }
    }

    /// Identity pose for `node` with no changed-channel bits set.
    #[must_use]
    pub fn blank(node: NodeId) -> Self {
        Self {
            node,
            changed: 0,
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate_deg: 0.0,
            opacity: 1.0,
            corner_radius: 0.0,
            color_rgba: 0,
        }
    }

    /// Whether `channel` changed in this frame.
    #[must_use]
    pub fn has(&self, channel: Channel) -> bool {
        self.changed & channel.mask() != 0
    }

    /// Whether the color changed in this frame.
    #[must_use]
    pub fn has_color(&self) -> bool {
        self.changed & COLOR_MASK != 0
    }

    /// Whether any transform channel (translate/scale/rotate) changed — these compose into one
    /// affine matrix and must be applied together from [`transform`](Self::transform).
    #[must_use]
    pub fn has_transform(&self) -> bool {
        self.changed & TRANSFORM_MASK != 0
    }

    /// The composed transform state for this frame. Channels that did not animate hold the node's
    /// last value (identity until driven), so writing the whole transform never undoes one.
    #[must_use]
    pub fn transform(&self) -> MotionTransform {
        MotionTransform {
            translate_x: self.translate_x,
            translate_y: self.translate_y,
            scale_x: self.scale_x,
            scale_y: self.scale_y,
            rotate_deg: self.rotate_deg,
        }
    }
}

/// The compact per-frame output of [`MotionEngine::step`]: one [`MotionFrame`] per animating node.
///
/// Reused across frames (its backing storage is cleared, not freed), so reading it must finish
/// before the next [`MotionEngine::step`].
#[derive(Clone, Debug, Default)]
pub struct MotionBatch {
    frames: Vec<MotionFrame>,
    /// Where in `frames` a node is.
    places: NodeMap<u32>,
    crops: Vec<(NodeId, Option<Crop>)>,
}

/// How wide and how high the place is that a picture covers now. Its view has that size already, by its scale.
pub type Crop = [f32; 2];

impl MotionBatch {
    /// The per-node frames changed this step.
    #[must_use]
    pub fn frames(&self) -> &[MotionFrame] {
        &self.frames
    }

    /// The pictures that cover a place whose proportions changed this step. The view of one is scaled with its place, so the host has
    /// to show the part of the picture that has the proportions of the place. `None`: the place is as it was laid out.
    #[must_use]
    pub fn crops(&self) -> &[(NodeId, Option<Crop>)] {
        &self.crops
    }

    /// Whether nothing changed this step.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty() && self.crops.is_empty()
    }

    /// Number of nodes mutated this step.
    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.places.clear();
        self.crops.clear();
    }

    /// What this step changed about `node`.
    fn frame(&self, node: NodeId) -> Option<&MotionFrame> {
        self.frames.get(*self.places.get(&node)? as usize)
    }

    /// Finds or appends the frame for `node`. A new
    /// frame starts from the node's last pose, or from what the tree declares when it has none, so
    /// the channels nothing drives this frame still hold what is on screen when the host composes
    /// the transform.
    fn frame_mut(
        &mut self,
        node: NodeId,
        poses: &NodeMap<MotionFrame>,
        declared: &NodeMap<owner::Declared>,
    ) -> &mut MotionFrame {
        // The tracks of a view that moves in several ways mostly stand beside each other.
        let last = self.frames.len().wrapping_sub(1);
        let known = if self.frames.last().is_some_and(|f| f.node == node) { Some(last) } else { self.places.get(&node).map(|i| *i as usize) };
        if let Some(i) = known {
            return &mut self.frames[i];
        }
        self.places.insert(node, u32::try_from(self.frames.len()).expect("frames within u32"));
        self.frames.push(match poses.get(&node).or_else(|| owner::look(declared, node)) {
            Some(pose) => MotionFrame { changed: 0, ..*pose },
            None => MotionFrame::blank(node),
        });
        self.frames.last_mut().expect("just pushed")
    }
}

/// What a track animates.
#[derive(Clone, Debug, PartialEq)]
enum Lane {
    /// One scalar channel.
    Channel(Channel),
    /// The node's color. The track's value is a place along these stops, one per whole number.
    Color(Vec<MotionColor>),
}

/// The color `place` stops along `stops`, past the ends too, where a spring overshoots.
fn color_at(stops: &[MotionColor], place: f32) -> MotionColor {
    let last = stops.len().saturating_sub(2);
    let i = (place.max(0.0) as usize).min(last);
    match (stops.get(i), stops.get(i + 1)) {
        (Some(from), Some(to)) => from.lerp(*to, place - i as f32),
        (Some(only), None) => *only,
        _ => MotionColor { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
    }
}

/// A live animation occupying one dense arena slot.
#[derive(Clone, Debug)]
struct Track {
    node: NodeId,
    lane: Lane,
    from: f32,
    to: f32,
    value: f32,
    velocity: f32,
    driver: Driver,
    state: DriverState,
    priority: MotionPriority,
    generation: u32,
    active: bool,
    /// `Some` when this track is an exit animation belonging to a ghost; the ghost is reported
    /// complete once every one of its exit tracks has settled.
    exit_ghost: Option<GhostId>,
    /// The [`Play`] this track belongs to, which ends when its last track does.
    play: Option<PlayId>,
    /// Whether it is part of an entrance, whose opacity fades even under reduced motion.
    enters: bool,
    /// Whether its first step has not begun, so that what was moving the property still does.
    waiting: bool,
    /// Whether its value has been written since it started.
    written: bool,
    /// The value it sets as it begins, instead of going on from where the property is. The color
    /// that goes with it is the first of the stops.
    own_start: Option<f32>,
    /// The next live track of the same node, or [`END`]. See [`MotionEngine::on_node`].
    next: u32,
}

/// The end of a chain of tracks.
const END: u32 = u32::MAX;

impl Track {
    /// A track that starts on the next step.
    fn new(node: NodeId, lane: Lane, value: f32, velocity: f32, to: f32, driver: Driver, priority: MotionPriority) -> Self {
        Self {
            node,
            lane,
            from: value,
            to,
            value,
            velocity,
            state: DriverState::for_driver(&driver),
            driver,
            priority,
            generation: 0,
            active: true,
            exit_ghost: None,
            play: None,
            enters: false,
            waiting: false,
            written: false,
            own_start: None,
            next: END,
        }
    }

    /// Whether this is a live track of a node in the tree, on `channel`.
    fn drives(&self, node: NodeId, channel: Channel) -> bool {
        self.active && self.exit_ghost.is_none() && self.node == node && self.lane == Lane::Channel(channel)
    }
}

/// A stable handle to a started track, invalidated when the track settles or is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrackId {
    index: u32,
    generation: u32,
}

/// Identifies a node that has left the tree but whose native view the host keeps mounted in its
/// ghost pool while an exit animation plays.
///
/// A ghost made by a rebuild wraps an id reserved by [`crate::exit::ExitPool`], outside the range
/// any arena issues. It has to: a rebuilt runtime starts its arena over and reissues the departed
/// node's own [`NodeId`], so keeping that id would let a settling exit free a live node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GhostId(pub NodeId);

/// The adaptive refresh hint the frame clock should request this step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameRateHint {
    /// Nothing is animating; the clock may pause.
    Idle,
    /// Only [`MotionPriority::Standard`] work is active; the default panel range suffices.
    Standard,
    /// [`MotionPriority::HighImpact`] work is active; request the panel maximum (up to 120Hz).
    HighImpact,
}

/// A channel a finger is holding, from the moment it goes down until it lifts.
#[derive(Clone, Copy, Debug)]
struct Held {
    node: NodeId,
    channel: Channel,
    /// Where the channel was when the finger went down. Recognizers report translation since
    /// touch-down, so a drag is applied on top of this.
    origin: f32,
    /// How far the finger has moved since.
    moved: f32,
    /// The range past which the drag resists.
    bounds: Option<(f32, f32)>,
}

/// The arena-backed physics engine. One per app, stepped by the platform's single frame clock.
#[derive(Debug)]
pub struct MotionEngine {
    tracks: Vec<Track>,
    /// The newest live track of every node that has one. The others hang on it, by [`Track::next`].
    newest: NodeMap<u32>,
    free: Vec<u32>,
    active_count: usize,
    batch: MotionBatch,
    reduce_policy: ReduceMotionPolicy,
    system_reduce: bool,
    /// Whether [`stop`](Self::stop) ended an exit that no step has reported yet.
    exit_stopped: bool,
    /// Count of still-active exit tracks per ghost; a ghost completes when its count hits zero.
    ghost_counts: Vec<(GhostId, u32)>,
    /// Ghosts whose exit animation finished this step, drained by [`MotionEngine::take_completed_exits`].
    completed_exits: Vec<GhostId>,
    /// One-shot driverless channel values (live drag offsets) emitted on the next [`step`](Self::step).
    immediates: Vec<(NodeId, Channel, f32)>,
    /// Every driven node's last emitted values: what its native view is showing now.
    poses: NodeMap<MotionFrame>,
    /// The channels a finger is holding.
    held: Vec<Held>,
    /// What a finger held in a tree that was replaced, under its new name, and where it was seen. See [`Self::bring_home`].
    orphans: Vec<(NodeId, Channel, f32)>,
    /// The pictures whose place nobody looks after any more, and that the hosts have not been told of.
    uncropped: Vec<NodeId>,
    /// The plays with a live track.
    plays: Vec<play::Running>,
    /// Plays that ended since the host last asked, and whether each one ran to its end.
    ended: Vec<(PlayId, bool)>,
    /// What the tree declares for every node that has a transform, an opacity or a background.
    declared: NodeMap<owner::Declared>,
    /// The nodes a platform animation may be moving. See [`Self::lend`].
    lent: NodeMap<()>,
    /// What moves because something else does, in the order it was asked for.
    links: Vec<link::Live>,
    /// The boxes on their way to another size, whose content keeps its shape.
    shapes: NodeMap<shape::Shape>,
    /// The views that are looked after in one of them.
    in_shape: NodeMap<shape::Place>,
    /// The views taken from the finger that is still on them. What it does no longer counts until it comes down again.
    let_go: NodeMap<()>,
    /// The views that fingers zoomed.
    zoomed: NodeMap<zoom::Zoomed>,
}

/// How a track ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    /// It settled, or the next part of the same [`Play`] went on from it.
    Done,
    /// Something else took the property, the view went away, or the app cancelled it.
    Cut,
}

impl Default for MotionEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionEngine {
    /// Creates an empty engine honoring the OS reduce-motion setting.
    #[must_use]
    pub fn new() -> Self {
        Self {
            tracks: Vec::new(),
            newest: NodeMap::default(),
            free: Vec::new(),
            active_count: 0,
            batch: MotionBatch::default(),
            reduce_policy: ReduceMotionPolicy::System,
            system_reduce: false,
            exit_stopped: false,
            ghost_counts: Vec::new(),
            completed_exits: Vec::new(),
            immediates: Vec::new(),
            poses: NodeMap::default(),
            held: Vec::new(),
            orphans: Vec::new(),
            uncropped: Vec::new(),
            plays: Vec::new(),
            ended: Vec::new(),
            declared: NodeMap::default(),
            lent: NodeMap::default(),
            links: Vec::new(),
            shapes: NodeMap::default(),
            in_shape: NodeMap::default(),
            let_go: NodeMap::default(),
            zoomed: NodeMap::default(),
        }
    }

    /// Drops every track and all ghost/exit bookkeeping (e.g. a full tree teardown on theme
    /// rebuild), returning the engine to idle. Retains allocated capacity for reuse, and the slots
    /// themselves, so a [`TrackId`] from before stays stale.
    pub fn clear(&mut self) {
        self.free.clear();
        self.newest.clear();
        for (i, track) in self.tracks.iter_mut().enumerate().rev() {
            track.active = false;
            self.free.push(u32::try_from(i).expect("index within u32"));
        }
        self.active_count = 0;
        self.exit_stopped = false;
        self.ghost_counts.clear();
        self.completed_exits.clear();
        self.immediates.clear();
        self.poses.clear();
        self.held.clear();
        self.plays.clear();
        self.ended.clear();
        self.declared.clear();
        self.lent.clear();
        self.links.clear();
        self.shapes.clear();
        self.in_shape.clear();
        self.let_go.clear();
        self.zoomed.clear();
        self.batch.clear();
    }

    /// Pre-reserves capacity for `n` concurrent tracks so warm-up frames never allocate.
    pub fn reserve(&mut self, n: usize) {
        self.tracks.reserve(n);
        self.free.reserve(n);
        self.batch.frames.reserve(n);
        self.batch.places.reserve(n);
    }

    /// Sets how reduced motion is resolved (default [`ReduceMotionPolicy::System`]).
    /// Motion already in flight when it comes on lands on the next step, like motion started later.
    pub fn set_reduce_policy(&mut self, policy: ReduceMotionPolicy) {
        let was = self.reduce_motion_active();
        self.reduce_policy = policy;
        self.land_if_reduced(was);
    }

    /// Records the OS "Reduce Motion" setting (fed by each platform's accessibility observer).
    /// Motion already in flight when it comes on lands on the next step, like motion started later,
    /// and what fades under reduced motion fades from where it is.
    pub fn set_system_reduce_motion(&mut self, reduced: bool) {
        let was = self.reduce_motion_active();
        self.system_reduce = reduced;
        self.land_if_reduced(was);
    }

    /// Lands every live track on the next step if reduced motion just came on.
    fn land_if_reduced(&mut self, was: bool) {
        if was || !self.reduce_motion_active() {
            return;
        }
        self.land(|_| true);
    }

    /// Whether motion is reduced now: nothing travels, and an entrance or a [`Play`] only fades.
    #[must_use]
    pub fn reduce_motion_active(&self) -> bool {
        match self.reduce_policy {
            ReduceMotionPolicy::Always => true,
            ReduceMotionPolicy::Never => false,
            ReduceMotionPolicy::System => self.system_reduce,
        }
    }

    /// Whether no track is animating, no immediate value or new link is pending and no stopped exit
    /// or ended play waits to be reported (the frame clock should pause itself).
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.active_count == 0
            && self.immediates.is_empty()
            && !self.exit_stopped
            && self.ended.is_empty()
            && !self.links_waiting()
            && self.shapes.is_empty()
    }

    /// The refresh range the frame clock should request this step.
    #[must_use]
    pub fn frame_rate_hint(&self) -> FrameRateHint {
        // A finger that rests for a moment is about to move again, and a panel that slowed down in
        // between shows the next move late.
        if !self.held.is_empty() || !self.immediates.is_empty() {
            return FrameRateHint::HighImpact;
        }
        if self.active_count == 0 {
            return FrameRateHint::Idle;
        }
        if self.tracks.iter().any(|t| t.active && t.priority == MotionPriority::HighImpact) {
            FrameRateHint::HighImpact
        } else {
            FrameRateHint::Standard
        }
    }

    /// Number of active tracks.
    #[must_use]
    pub fn active_tracks(&self) -> usize {
        self.active_count
    }

    /// The live tracks of `node`, the newest first. Everything that asks about one node goes this way: a grid that is sorted
    /// again asks sixteen times for every view in it, and must not look through the tracks of all the others each time.
    fn on_node(&self, node: NodeId) -> impl Iterator<Item = usize> + '_ {
        let mut at = self.newest.get(&node).copied().unwrap_or(END);
        std::iter::from_fn(move || {
            let index = (at != END).then_some(at as usize)?;
            at = self.tracks[index].next;
            Some(index)
        })
    }

    /// The one after `index` in [`Self::on_node`]. For a loop that frees the tracks it has seen.
    fn next_on_node(&self, index: usize) -> Option<usize> {
        let next = self.tracks[index].next;
        (next != END).then_some(next as usize)
    }

    /// Ends the live tracks of `node` that `which` picks, and says how many. Looks at the next one before it frees one.
    fn free_on_node(&mut self, node: NodeId, mut which: impl FnMut(&Track) -> bool) -> usize {
        let mut freed = 0;
        let mut at = self.newest.get(&node).copied().unwrap_or(END);
        while at != END {
            let index = at as usize;
            at = self.tracks[index].next;
            if which(&self.tracks[index]) {
                self.free_slot(index, Over::Cut);
                freed += 1;
            }
        }
        freed
    }

    fn alloc(&mut self, mut track: Track) -> TrackId {
        self.active_count += 1;
        let node = track.node;
        track.next = self.newest.get(&node).copied().unwrap_or(END);
        let id = self.fill_slot(track);
        self.newest.insert(node, id.index);
        id
    }

    fn fill_slot(&mut self, track: Track) -> TrackId {
        if let Some(index) = self.free.pop() {
            let generation = self.tracks[index as usize].generation.wrapping_add(1);
            let mut t = track;
            t.generation = generation;
            self.tracks[index as usize] = t;
            TrackId { index, generation }
        } else {
            let index = u32::try_from(self.tracks.len()).expect("track arena within u32");
            let mut t = track;
            t.generation = 0;
            self.tracks.push(t);
            TrackId { index, generation: 0 }
        }
    }

    /// Frees the slot of the live track at `index`, and ends its play if it was the last one.
    fn free_slot(&mut self, index: usize, over: Over) {
        self.unlink(index);
        self.tracks[index].active = false;
        self.active_count -= 1;
        self.free.push(u32::try_from(index).expect("index within u32"));
        if let Some(play) = self.tracks[index].play {
            self.leave_play(play, over);
        }
    }

    /// Takes the track at `index` out of the chain of its node.
    fn unlink(&mut self, index: usize) {
        let (node, next) = (self.tracks[index].node, self.tracks[index].next);
        let before = self.on_node(node).find(|&i| self.tracks[i].next as usize == index);
        match before {
            Some(before) => self.tracks[before].next = next,
            None if next == END => {
                self.newest.remove(&node);
            }
            None => {
                self.newest.insert(node, next);
            }
        }
    }

    /// Whether a finger is holding `node`'s `channel`.
    fn is_held(&self, node: NodeId, channel: Channel) -> bool {
        self.held.iter().any(|h| h.node == node && h.channel == channel)
    }

    /// Where `node`'s view is when nothing moves it: its last pose, or else what the tree declares.
    fn at_rest(&self, node: NodeId) -> MotionFrame {
        self.pose(node).copied().unwrap_or_else(|| self.declared(node))
    }

    /// Starts (or retargets) a scalar `channel` on `node` from its current `value` toward `to`.
    /// A track already driving that channel is replaced: two would take turns writing it. A value
    /// queued by [`set_channel_immediate`](Self::set_channel_immediate) goes too, for it is older.
    ///
    /// `value` is the live rendered value (so a retarget starts from where the layer is), and
    /// `velocity` is the live channel velocity carried into springs/decays for clean interruption.
    /// When it is `0`, a spring launches at its own [`SpringConfig::initial_velocity`].
    /// Under active reduced motion the track lands on `to` within one step.
    #[allow(clippy::too_many_arguments, reason = "a physics start needs node, channel, live value+velocity, target, driver, and priority as distinct inputs")]
    pub fn start_scalar(&mut self, node: NodeId, channel: Channel, value: f32, velocity: f32, to: f32, driver: Driver, priority: MotionPriority) -> TrackId {
        let (driver, velocity, to) = self.launch(channel, value, velocity, to, driver);
        self.stop_channel(node, channel);
        self.immediates.retain(|(n, c, _)| *n != node || *c != channel);
        self.alloc(Track::new(node, Lane::Channel(channel), value, velocity, to, driver, priority))
    }

    /// The driver, velocity and target a flight on `channel` starts with. Reduced motion puts it
    /// where the driver would have ended, within one step.
    fn launch(&self, channel: Channel, value: f32, velocity: f32, to: f32, driver: Driver) -> (Driver, f32, f32) {
        if self.reduce_motion_active() {
            return (Driver::Timing(Timing::new(0.0, Curve::linear())), 0.0, lands_at(&driver, value, to));
        }
        let velocity = launch_velocity(&driver, velocity);
        (seed_velocity(channel_rest(driver, channel), velocity), velocity, to)
    }

    /// Starts (or retargets) `node`'s color from `from` toward `to` along `driver` (driving a
    /// `0..=1` progress). A track already driving the color is replaced, and the new one goes on
    /// from the color it had reached. Under active reduced motion the color lands on `to` within
    /// one step.
    pub fn start_color(
        &mut self,
        node: NodeId,
        from: MotionColor,
        to: MotionColor,
        driver: Driver,
        priority: MotionPriority,
    ) -> TrackId {
        let from = self.take_color(node).unwrap_or(from);
        let (driver, end) = if self.reduce_motion_active() {
            (Driver::Timing(Timing::new(0.0, Curve::linear())), lands_at(&driver, 0.0, 1.0))
        } else {
            (unit_rest(driver), 1.0)
        };
        self.alloc(Track::new(node, Lane::Color(vec![from, to]), 0.0, 0.0, end, driver, priority))
    }

    /// Stops the live tracks driving `node`'s color and returns the color it had reached.
    fn take_color(&mut self, node: NodeId) -> Option<MotionColor> {
        let mut taken = None;
        self.free_on_node(node, |t| {
            let Lane::Color(stops) = &t.lane else { return false };
            if t.exit_ghost.is_some() {
                return false;
            }
            if !t.waiting {
                taken = Some(color_at(stops, t.value));
            }
            true
        });
        taken
    }

    /// Starts one exit track for `ghost` (a departed node the host keeps in its ghost pool),
    /// driving `channel` from `value` toward `to`. Both are the preset's, written for a view that is
    /// in its place and still. A view that is not leaves from what it shows, at the speed it has:
    /// whatever else was driving the channel ends here, and `to` moves along with the place the view
    /// belongs.
    ///
    /// Call once per channel in the exit preset; the ghost is reported by
    /// [`take_completed_exits`](Self::take_completed_exits) once every one of its exit tracks has
    /// settled. Under active reduced motion the track settles in one step, so the ghost completes
    /// on the next step (immediate teardown).
    #[allow(clippy::too_many_arguments, reason = "an exit track needs ghost, channel, value+velocity, target, driver, and priority as distinct inputs")]
    pub fn start_exit(&mut self, ghost: GhostId, channel: Channel, value: f32, velocity: f32, to: f32, driver: Driver, priority: MotionPriority) -> TrackId {
        let (value, velocity, to) = self.leave(ghost.0, channel, value, velocity, to);
        let (driver, velocity, to) = self.launch(channel, value, velocity, to, driver);
        match self.ghost_counts.iter_mut().find(|(g, _)| *g == ghost) {
            Some((_, n)) => *n += 1,
            None => self.ghost_counts.push((ghost, 1)),
        }
        self.alloc(Track {
            exit_ghost: Some(ghost),
            ..Track::new(ghost.0, Lane::Channel(channel), value, velocity, to, driver, priority)
        })
    }

    /// Takes the ghosts whose exit animation finished since the last call; the host removes and
    /// frees each one's native view. Also returns ghosts collapsed immediately by reduced motion.
    #[must_use]
    pub fn take_completed_exits(&mut self) -> Vec<GhostId> {
        self.exit_stopped = false;
        let completed = std::mem::take(&mut self.completed_exits);
        for ghost in &completed {
            // The view goes now, and with it whatever else was moving it.
            self.stop_node(ghost.0);
        }
        completed
    }

    /// Whether `ghost` still has an in-flight exit animation.
    #[must_use]
    pub fn ghost_active(&self, ghost: GhostId) -> bool {
        self.ghost_counts.iter().any(|(g, n)| *g == ghost && *n > 0)
    }

    /// Records that an exit track for `ghost` settled, queuing the ghost for teardown once its
    /// last exit track finishes.
    fn on_exit_track_settled(&mut self, ghost: GhostId) {
        if let Some(pos) = self.ghost_counts.iter().position(|(g, _)| *g == ghost) {
            let n = &mut self.ghost_counts[pos].1;
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.ghost_counts.swap_remove(pos);
                self.completed_exits.push(ghost);
            }
        }
    }

    /// Stops a track immediately (does not emit a final frame). A no-op for stale handles.
    /// Stopping the last exit track of a ghost completes it, so its view is still released.
    pub fn stop(&mut self, id: TrackId) {
        if !self.is_active(id) {
            return;
        }
        let index = id.index as usize;
        self.free_slot(index, Over::Cut);
        if let Some(ghost) = self.tracks[index].exit_ghost {
            self.on_exit_track_settled(ghost);
            self.exit_stopped = true;
        }
    }

    /// Whether `id` still refers to a live track.
    #[must_use]
    pub fn is_active(&self, id: TrackId) -> bool {
        self.tracks
            .get(id.index as usize)
            .is_some_and(|t| t.active && t.generation == id.generation)
    }

    /// Stops every in-flight **live** (non-exit) track driving `node`'s `channel`, leaving the
    /// value where it is — so a touch-down / active drag catches a moving spring or decay mid-flight
    /// with zero snap. Returns the value at the moment of interruption, if a track was stopped.
    pub fn stop_channel(&mut self, node: NodeId, channel: Channel) -> Option<f32> {
        let mut stopped = None;
        self.free_on_node(node, |t| {
            let drives = t.drives(node, channel);
            if drives && !t.waiting {
                stopped = Some(t.value);
            }
            drives
        });
        stopped
    }

    /// The track that moves `node`'s `channel` now, and is not one that waits for its turn.
    fn driving(&self, node: NodeId, channel: Channel) -> Option<&Track> {
        self.on_node(node).map(|i| &self.tracks[i]).find(|t| t.drives(node, channel) && !t.waiting)
    }

    /// Stops the live track driving `node`'s `channel` and returns its value and velocity, so a new
    /// motion on the same channel can take over from exactly where the view is. A value that is
    /// queued but not shown yet is taken the same way, standing still.
    pub fn take_channel(&mut self, node: NodeId, channel: Channel) -> Option<(f32, f32)> {
        if let Some(value) = self.queued(node, channel) {
            self.immediates.retain(|(n, c, _)| *n != node || *c != channel);
            return Some((value, 0.0));
        }
        let velocity = self.driving(node, channel)?.velocity;
        self.stop_channel(node, channel).map(|value| (value, velocity))
    }

    /// Moves every live track to the id `rename` gives its node, dropping the tracks (and the
    /// immediates) of nodes it answers `None` for.
    ///
    /// Used across a rebuild, where the same content comes back under other ids. Returns the
    /// ghosts that lost their exit this way, whose views the host still has to free.
    pub fn rekey(&mut self, rename: impl Fn(NodeId) -> Option<NodeId>) -> Vec<GhostId> {
        // The view a finger was on is gone, and with it whoever would have said that the finger lifted.
        for held in std::mem::take(&mut self.held) {
            if let (Some(node), Some(at)) = (rename(held.node), self.shown(held.node, held.channel)) {
                self.orphans.push((node, held.channel, at));
            }
        }
        self.uncropped.clear();
        for i in 0..self.tracks.len() {
            if !self.tracks[i].active {
                continue;
            }
            if let Some(node) = rename(self.tracks[i].node) {
                self.tracks[i].node = node;
            } else {
                self.tracks[i].active = false;
                self.active_count -= 1;
                self.free.push(u32::try_from(i).expect("index within u32"));
                if let Some(play) = self.tracks[i].play {
                    self.leave_play(play, Over::Cut);
                }
            }
        }
        // Every node has another name, so the chains are made anew.
        self.newest.clear();
        for i in 0..self.tracks.len() {
            if self.tracks[i].active {
                let index = u32::try_from(i).expect("index within u32");
                self.tracks[i].next = self.newest.insert(self.tracks[i].node, index).unwrap_or(END);
            }
        }
        // The new tree declares its own styles, under ids that may name something else by now. A
        // retained view keeps the ones it had, for it leaves from there.
        self.declared = std::mem::take(&mut self.declared)
            .into_iter()
            .filter_map(|(node, mut declared)| {
                declared.look.node = rename(node).filter(|node| crate::exit::is_ghost_id(*node))?;
                Some((declared.look.node, declared))
            })
            .collect();
        self.lent.clear();
        // The new tree asks for its own, and what left keeps only the exit it plays.
        self.links.clear();
        self.shapes.clear();
        self.in_shape.clear();
        self.let_go.clear();
        self.zoomed.clear();
        self.immediates.retain_mut(|(node, _, _)| {
            let renamed = rename(*node);
            *node = renamed.unwrap_or(*node);
            renamed.is_some()
        });
        let mut dropped = Vec::new();
        self.ghost_counts.retain(|(ghost, _)| {
            let keep = rename(ghost.0).is_some();
            if !keep {
                dropped.push(*ghost);
            }
            keep
        });
        self.completed_exits.retain(|ghost| {
            let keep = rename(ghost.0).is_some();
            if !keep {
                dropped.push(*ghost);
            }
            keep
        });
        // A retained view still shows its last pose. Every other view is mounted afresh at rest, so
        // all that carries over is what a live track writes back through `snapshot`.
        self.poses = std::mem::take(&mut self.poses)
            .into_iter()
            .filter_map(|(node, frame)| rename(node).map(|node| (node, MotionFrame { node, ..frame })))
            .filter(|(node, _)| crate::exit::is_ghost_id(*node))
            .collect();
        for frame in self.snapshot().frames() {
            self.poses.insert(frame.node, *frame);
        }
        dropped
    }

    /// Where every live track is right now, without advancing any of them.
    ///
    /// A rebuild mounts fresh views at rest; writing this once puts the ones that were moving back
    /// where they were, before the next frame is shown.
    #[must_use]
    pub fn snapshot(&self) -> MotionBatch {
        let mut batch = MotionBatch::default();
        for track in self.tracks.iter().filter(|t| t.active && !t.waiting) {
            batch.frame_mut(track.node, &self.poses, &self.declared).write_lane(&track.lane, track.value);
        }
        batch
    }

    /// Stops every track driving `node`, live or exit, and returns how many were stopped.
    ///
    /// Called by a host when `node`'s native view is destroyed: without it the engine would keep
    /// integrating physics for a view nobody can see, holding the frame clock awake and leaving a
    /// stale pose on a recycled view. A ghost's exit tracks are dropped too, and its pending
    /// completion is discarded along with them — the host is already tearing the view down, so
    /// asking it to release the ghost afterwards would be a double free.
    pub fn stop_node(&mut self, node: NodeId) -> usize {
        let leaves = self.on_node(node).any(|i| self.tracks[i].exit_ghost.is_some());
        let stopped = self.free_on_node(node, |_| true);
        if leaves {
            // A ghost has the id of the node it was.
            self.ghost_counts.retain(|(ghost, _)| ghost.0 != node);
            self.completed_exits.retain(|ghost| ghost.0 != node);
        }
        self.immediates.retain(|(n, _, _)| *n != node);
        self.poses.remove(&node);
        self.held.retain(|held| held.node != node);
        self.declared.remove(&node);
        self.lent.remove(&node);
        self.links.retain(|live| !live.names(node));
        self.forget_shape(node);
        self.let_go.remove(&node);
        self.zoomed.remove(&node);
        stopped
    }

    /// Sets `node`'s `channel` to `value` on the next [`step`](Self::step) (no driver) — the live
    /// drag offset applied straight to the layer on the frame clock. Takes the channel over from a
    /// track driving it (drag wins over a settling spring), and the value stays until something
    /// else drives the channel.
    pub fn set_channel_immediate(&mut self, node: NodeId, channel: Channel, value: f32) {
        self.stop_channel(node, channel);
        self.immediates.push((node, channel, value));
    }

    /// The last values emitted for `node`, which is what its native view shows. `None` until the
    /// engine first drives it, and again once its view is destroyed.
    #[must_use]
    pub fn pose(&self, node: NodeId) -> Option<&MotionFrame> {
        self.poses.get(&node)
    }

    /// The value waiting to be written to `node`'s `channel` on the next step.
    fn queued(&self, node: NodeId, channel: Channel) -> Option<f32> {
        self.immediates.iter().rev().find(|(n, c, _)| *n == node && *c == channel).map(|(_, _, value)| *value)
    }

    /// The transform that keeps `node` looking the way it does now after layout moves it from `pre`
    /// to `post`. A transition that is still playing continues from where the view is, not from
    /// `pre`, where it may never have arrived.
    #[must_use]
    pub fn flip_from_pose(&self, node: NodeId, pre: (f32, f32, f32, f32), post: (f32, f32, f32, f32)) -> MotionTransform {
        let mut pose = self.at_rest(node);
        for (_, channel, value) in self.immediates.iter().filter(|(n, _, _)| *n == node) {
            pose.write(*channel, *value);
        }
        flip_delta_centered(shown_rect(pre, &pose.transform()), post)
    }

    /// Where `node`'s `channel` belongs once nothing disturbs it: the end of the motion driving it,
    /// or else what a drag, a scroll or an earlier motion left it at. `None` when never driven.
    pub(crate) fn resting(&self, node: NodeId, channel: Channel) -> Option<f32> {
        if let Some(value) = self.queued(node, channel) {
            return Some(value);
        }
        // Of the tracks waiting for their turn, the last one has the last word.
        let last = self
            .on_node(node)
            .map(|i| &self.tracks[i])
            .filter(|t| t.lane == Lane::Channel(channel))
            .reduce(|newer, older| if older.begins_in() > newer.begins_in() { older } else { newer });
        if let Some(track) = last {
            return Some(match &track.driver {
                // Where friction would stop it is not known before it does.
                Driver::Decay(d) => into_bounds(track.value, d.min, d.max),
                driver => lands_at(driver, track.from, track.to),
            });
        }
        // In a box that changes size the pose is what keeps its shape, and not where it belongs.
        self.rest_in_shape(node, channel)
            .or_else(|| self.pose(node).or_else(|| owner::look(&self.declared, node)).map(|pose| pose.value(channel)))
    }

    /// Springs `node` from the `inverted` transform of a layout move back to where it rests: at
    /// identity, unless a drag or a scroll moved it. An axis a finger is holding stays under the
    /// finger instead, and springs from there once it is released.
    pub fn start_flip(&mut self, node: NodeId, inverted: MotionTransform, spring: SpringConfig) {
        for (channel, from, identity) in [
            (Channel::TranslateX, inverted.translate_x, 0.0),
            (Channel::TranslateY, inverted.translate_y, 0.0),
            (Channel::ScaleX, inverted.scale_x, 1.0),
            (Channel::ScaleY, inverted.scale_y, 1.0),
        ] {
            if let Some(held) = self.held.iter_mut().find(|h| h.node == node && h.channel == channel) {
                held.origin = rubber_band_inverse(from, held.bounds) - held.moved;
                self.set_channel_immediate(node, channel, from);
                continue;
            }
            let to = self.resting(node, channel).unwrap_or(identity);
            let live = self.take_channel(node, channel);
            if live.is_none() && from == to {
                // It is where it belongs, and the last thing written to it may still be another place.
                if self.shown(node, channel).is_some_and(|shown| shown != to) {
                    self.set_channel_immediate(node, channel, to);
                }
                continue;
            }
            // A transition caught in flight keeps its speed. A scale is relative to the laid out
            // size, so its speed changes with it.
            let velocity = match live {
                Some((shown, velocity)) if identity == 1.0 && shown != 0.0 => velocity * from / shown,
                Some((_, velocity)) => velocity,
                None => 0.0,
            };
            // The spring's own velocity is in points per second: it launches a move, not a scale.
            let moves = matches!(channel, Channel::TranslateX | Channel::TranslateY) && from != to;
            let spring = if moves {
                spring
            } else {
                spring.with_velocity(0.0)
            };
            self.start_scalar(
                node,
                channel,
                from,
                velocity,
                to,
                Driver::Spring(spring),
                MotionPriority::HighImpact,
            );
        }
        // It has a way of its own now, and its box leaves it alone.
        self.forget_shape(node);
    }

    /// Has a view that was on its way to a new place, or was about to set out, written where it rests on the next step,
    /// whatever was written to it before. What a finger holds stays in the hand, and what a play moves goes on with that.
    pub fn land_flip(&mut self, node: NodeId) {
        for (channel, identity) in
            [(Channel::TranslateX, 0.0), (Channel::TranslateY, 0.0), (Channel::ScaleX, 1.0), (Channel::ScaleY, 1.0)]
        {
            let plays = self.driving(node, channel).is_some_and(|track| track.play.is_some());
            if !self.is_held(node, channel) && !plays {
                let to = self.resting(node, channel).unwrap_or(identity);
                self.set_channel_immediate(node, channel, to);
            }
        }
    }

    /// Takes `node` out of the hand of whoever drags it: it springs back to its place, and what the finger still does no
    /// longer moves it. For what the finger held is gone, and the view shows something else.
    pub fn let_go(&mut self, node: NodeId) {
        let held: Vec<Channel> = self.held.iter().filter(|held| held.node == node).map(|held| held.channel).collect();
        if held.is_empty() {
            return;
        }
        self.held.retain(|held| held.node != node);
        self.let_go.insert(node, ());
        for channel in held {
            let to = self.declared(node).value(channel);
            let from = self.shown(node, channel).unwrap_or(to);
            self.start_scalar(node, channel, from, 0.0, to, Driver::Spring(SpringConfig::snappy()), MotionPriority::HighImpact);
        }
    }

    /// Sends what a finger held when its tree was replaced to where it belongs in the new one. Call it once that one is laid out.
    pub(crate) fn bring_home(&mut self) {
        for (node, channel, from) in std::mem::take(&mut self.orphans) {
            let to = self.declared(node).value(channel);
            self.start_scalar(node, channel, from, 0.0, to, Driver::Spring(SpringConfig::snappy()), MotionPriority::HighImpact);
        }
    }

    /// The live value of a scalar track, if still active.
    #[must_use]
    pub fn value_of(&self, id: TrackId) -> Option<f32> {
        let t = self.tracks.get(id.index as usize)?;
        if !t.active || t.generation != id.generation {
            return None;
        }
        matches!(t.lane, Lane::Channel(_)).then_some(t.value)
    }

    /// Advances every active track by `dt_secs` and returns the batch of nodes to mutate.
    ///
    /// Reuses internal buffers — performs no heap allocation in steady state.
    pub fn step(&mut self, dt_secs: f32) -> &MotionBatch {
        self.batch.clear();
        self.exit_stopped = false;
        for node in self.uncropped.drain(..) {
            self.batch.crops.push((node, None));
        }
        if self.active_count == 0 && self.immediates.is_empty() && !self.links_waiting() && self.shapes.is_empty() {
            return &self.batch;
        }
        let dt = dt_secs.max(0.0);
        #[cfg(feature = "motion-acceptance")]
        crate::motion_probe::count(|c| c.stepped_us += (f64::from(dt) * 1e6).round() as u64);
        for i in 0..self.tracks.len() {
            if !self.tracks[i].active || (self.tracks[i].waiting && !self.begin_if_due(i, dt)) {
                continue;
            }
            let t = &mut self.tracks[i];
            let before = t.value;
            let settled =
                step_driver(&t.driver, &mut t.state, &mut t.value, &mut t.velocity, t.from, t.to, dt).is_some();
            // A value that holds still between two steps of a play is written once. A step of no
            // time is a host asking for everything as it is.
            if t.value != before || !t.written || dt == 0.0 {
                t.written = true;
                self.batch.frame_mut(t.node, &self.poses, &self.declared).write_lane(&t.lane, t.value);
                if let Lane::Channel(channel) = t.lane {
                    let (node, value) = (t.node, t.value);
                    self.note_rest(node, channel, value);
                }
            }
            if settled {
                self.free_slot(i, Over::Done);
                if let Some(ghost) = self.tracks[i].exit_ghost {
                    self.on_exit_track_settled(ghost);
                }
            }
        }
        // One-shot immediate values (live drag offsets) are written last, so a drag overrides any
        // track still settling on the same channel this frame. Drained each step.
        let mut immediates = std::mem::take(&mut self.immediates);
        for (node, channel, value) in immediates.drain(..) {
            self.batch.frame_mut(node, &self.poses, &self.declared).write(channel, value);
            self.note_rest(node, channel, value);
        }
        self.immediates = immediates;
        // After everything that moves by itself, so what follows is not a frame behind.
        self.move_links();
        self.move_shapes();
        for frame in &self.batch.frames {
            self.poses.insert(frame.node, *frame);
        }
        &self.batch
    }
}

/// `driver` with its spring rest thresholds in the units of `channel`.
fn channel_rest(driver: Driver, channel: Channel) -> Driver {
    match channel {
        Channel::ScaleX | Channel::ScaleY | Channel::Opacity => unit_rest(driver),
        Channel::TranslateX | Channel::TranslateY | Channel::RotateDeg | Channel::CornerRadius => driver,
    }
}

/// `driver` for a value whose whole range is about 1. A tenth of a point is invisible; a tenth of a
/// scale or an opacity is a jump, and a change smaller than that would not animate at all.
fn unit_rest(driver: Driver) -> Driver {
    match driver {
        Driver::Spring(cfg) => Driver::Spring(unit_spring(cfg)),
        Driver::Delay { secs, inner } => Driver::Delay { secs, inner: Box::new(unit_rest(*inner)) },
        Driver::Sequence(segments) => Driver::Sequence(segments.into_iter().map(|(to, d)| (to, unit_rest(d))).collect()),
        Driver::Repeat { count, auto_reverse, inner } => {
            Driver::Repeat { count, auto_reverse, inner: Box::new(unit_rest(*inner)) }
        }
        Driver::Timeline(line) => Driver::Timeline(line.map_springs(unit_spring)),
        Driver::Timing(_) | Driver::Decay(_) => driver,
    }
}

/// `spring` with its rest thresholds for a value whose whole range is about 1.
fn unit_spring(spring: SpringConfig) -> SpringConfig {
    SpringConfig {
        rest_displacement: spring.rest_displacement / 100.0,
        rest_velocity: spring.rest_velocity / 100.0,
        ..spring
    }
}

/// Seeds a driver's leading spring/decay with the live channel velocity so an interrupted flight
/// continues from its current speed. Non-physics leaders are returned unchanged.
fn seed_velocity(driver: Driver, velocity: f32) -> Driver {
    match driver {
        Driver::Spring(cfg) => Driver::Spring(cfg.with_velocity(velocity)),
        Driver::Decay(mut d) => {
            if d.initial_velocity == 0.0 {
                d.initial_velocity = velocity;
            }
            Driver::Decay(d)
        }
        other => other,
    }
}

/// The velocity a flight launches with: the live one, or else what its leading spring asks for.
fn launch_velocity(driver: &Driver, velocity: f32) -> f32 {
    if velocity != 0.0 {
        return velocity;
    }
    match driver {
        Driver::Spring(cfg) => cfg.initial_velocity,
        Driver::Delay { inner, .. } => launch_velocity(inner, velocity),
        _ => velocity,
    }
}

// ----- Ergonomic presets (Phase 3 surface, usable standalone) -----------------------------------

/// A compact description of an enter/exit/layout preset, resolved to concrete tracks by the hosts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Preset {
    /// Fade opacity `0 -> 1`.
    FadeIn,
    /// Fade opacity `1 -> 0`.
    FadeOut,
    /// Fade in while sliding up `offset` points.
    FadeInUp(f32),
    /// Fade out while sliding down `offset` points.
    FadeOutDown(f32),
    /// Slide in from `offset` points to the right.
    SlideInRight(f32),
    /// Slide out `offset` points to the right.
    SlideOutRight(f32),
    /// Scale up from `from` to `1.0` with a fade.
    ZoomIn(f32),
    /// Scale down to `to` with a fade.
    ZoomOut(f32),
    /// A spring used for FLIP layout transitions.
    LayoutSpring(SpringConfig),
}

/// One scalar channel start resolved from a [`Preset`]: drive `channel` from `from` to `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresetTrack {
    /// The channel to animate.
    pub channel: Channel,
    /// Starting value.
    pub from: f32,
    /// Target value.
    pub to: f32,
}

/// A [`Preset`] resolved against a node's bounds into concrete tracks plus the driver that plays
/// them, the priority, and whether the node is freed once the motion settles (an exit).
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPreset {
    /// The scalar channel starts (opacity/translate/scale) composing the preset.
    pub tracks: Vec<PresetTrack>,
    /// The driver every track in this preset plays on.
    pub driver: Driver,
    /// The priority for the started tracks.
    pub priority: MotionPriority,
}

impl ResolvedPreset {
    /// The same preset for a node whose own opacity is `opacity`: a fade ends, or starts, there
    /// rather than at fully opaque.
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        for track in self
            .tracks
            .iter_mut()
            .filter(|t| t.channel == Channel::Opacity)
        {
            track.from *= opacity;
            track.to *= opacity;
        }
        self
    }

    /// What is left of an exit under reduced motion: the view fades out where it is, also when the preset only
    /// travels, because something has to say that it went. `opacity` is what the view rests at.
    #[must_use]
    pub fn in_place(mut self, opacity: f32) -> Self {
        if !self.tracks.is_empty() {
            self.tracks = vec![PresetTrack { channel: Channel::Opacity, from: opacity, to: 0.0 }];
        }
        self
    }
}

impl Preset {
    /// A gentle landing spring for entrances.
    fn enter_driver() -> Driver {
        Driver::Spring(SpringConfig { mass: 1.0, stiffness: 220.0, damping: 26.0, initial_velocity: 0.0, rest_displacement: 0.1, rest_velocity: 0.5 })
    }

    /// A quick, critically-damped spring for exits (shorter than the entrance, no overshoot).
    fn exit_driver() -> Driver {
        Driver::Spring(SpringConfig { mass: 1.0, stiffness: 420.0, damping: 42.0, initial_velocity: 0.0, rest_displacement: 0.05, rest_velocity: 0.5 })
    }

    /// Resolves this preset against a node `width`/`height` (points) into concrete channel tracks.
    ///
    /// [`Preset::LayoutSpring`] is not an enter/exit effect and resolves to no tracks (it is applied
    /// via the FLIP path, see [`flip_delta`]).
    #[must_use]
    pub fn resolve(self, width: f32, height: f32) -> ResolvedPreset {
        let (tracks, is_exit) = match self {
            Preset::FadeIn => (vec![PresetTrack { channel: Channel::Opacity, from: 0.0, to: 1.0 }], false),
            Preset::FadeOut => (vec![PresetTrack { channel: Channel::Opacity, from: 1.0, to: 0.0 }], true),
            Preset::FadeInUp(offset) => (
                vec![
                    PresetTrack { channel: Channel::Opacity, from: 0.0, to: 1.0 },
                    PresetTrack { channel: Channel::TranslateY, from: offset, to: 0.0 },
                ],
                false,
            ),
            Preset::FadeOutDown(offset) => (
                vec![
                    PresetTrack { channel: Channel::Opacity, from: 1.0, to: 0.0 },
                    PresetTrack { channel: Channel::TranslateY, from: 0.0, to: offset },
                ],
                true,
            ),
            Preset::SlideInRight(offset) => {
                let from = if offset == 0.0 { width } else { offset };
                (vec![PresetTrack { channel: Channel::TranslateX, from, to: 0.0 }], false)
            }
            Preset::SlideOutRight(offset) => {
                let to = if offset == 0.0 { width } else { offset };
                (vec![PresetTrack { channel: Channel::TranslateX, from: 0.0, to }], true)
            }
            Preset::ZoomIn(from) => (
                vec![
                    PresetTrack { channel: Channel::Opacity, from: 0.0, to: 1.0 },
                    PresetTrack { channel: Channel::ScaleX, from, to: 1.0 },
                    PresetTrack { channel: Channel::ScaleY, from, to: 1.0 },
                ],
                false,
            ),
            Preset::ZoomOut(to) => (
                vec![
                    PresetTrack { channel: Channel::Opacity, from: 1.0, to: 0.0 },
                    PresetTrack { channel: Channel::ScaleX, from: 1.0, to },
                    PresetTrack { channel: Channel::ScaleY, from: 1.0, to },
                ],
                true,
            ),
            Preset::LayoutSpring(_) => (Vec::new(), false),
        };
        let _ = height;
        ResolvedPreset {
            tracks,
            driver: if is_exit { Self::exit_driver() } else { Self::enter_driver() },
            priority: MotionPriority::Standard,
        }
    }
}

/// The inverted transform a node must start at so it appears to still be at its `pre` layout
/// rect, given its new `post` rect — the "Invert" step of a FLIP (First-Last-Invert-Play) layout
/// transition. The host applies this immediately, then springs every channel back to identity.
///
/// Rects are `(x, y, width, height)` in points; scale is taken about the top-left anchor so the
/// translation and scale compose without drift.
#[must_use]
pub fn flip_delta(pre: (f32, f32, f32, f32), post: (f32, f32, f32, f32)) -> MotionTransform {
    let (px, py, pw, ph) = pre;
    let (qx, qy, qw, qh) = post;
    MotionTransform {
        translate_x: px - qx,
        translate_y: py - qy,
        scale_x: if qw.abs() < f32::EPSILON { 1.0 } else { pw / qw },
        scale_y: if qh.abs() < f32::EPSILON { 1.0 } else { ph / qh },
        rotate_deg: 0.0,
    }
}

/// [`flip_delta`] for a view that scales about its centre, which is what `UIView`, an Android
/// `View` and a CSS transform all do unless told otherwise. Every host inverts through this: with
/// the top-left form a resized node starts half the size change away from where it was.
#[must_use]
pub fn flip_delta_centered(pre: (f32, f32, f32, f32), post: (f32, f32, f32, f32)) -> MotionTransform {
    let top_left = flip_delta(pre, post);
    MotionTransform {
        translate_x: top_left.translate_x + (pre.2 - post.2) * 0.5,
        translate_y: top_left.translate_y + (pre.3 - post.3) * 0.5,
        ..top_left
    }
}

/// The box a view laid out at `rect` covers under `transform`, scaled about its centre. Rotation is
/// ignored: a layout transition does not animate it.
#[must_use]
pub fn shown_rect(rect: (f32, f32, f32, f32), transform: &MotionTransform) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = rect;
    let (sw, sh) = (w * transform.scale_x, h * transform.scale_y);
    (x + transform.translate_x + (w - sw) * 0.5, y + transform.translate_y + (h - sh) * 0.5, sw, sh)
}

/// Builds the driver a released pan hands off to: a momentum [`Decay`] seeded with the release
/// velocity (optionally rubber-band-clamped to `[min, max]`), or — when `snap_to` is `Some` — a
/// [`Spring`](Driver::Spring) toward the snap target carrying that velocity in cleanly.
///
/// This is the convenience form, which picks the driver from whether a snap exists. Hosts driving
/// a [`PanMotionConfig`] go through [`MotionEngine::apply_pan_sample`] instead, which honours the
/// config's own [`ReleasePhysics`]; both compose the same [`Decay`] and [`SpringConfig`].
#[must_use]
pub fn pan_release(velocity: f32, snap_to: Option<f32>, bounds: Option<(f32, f32)>) -> Driver {
    match snap_to {
        Some(_) => Driver::Spring(SpringConfig::snappy().with_velocity(velocity)),
        None => {
            let mut d = Decay::new(velocity);
            if let Some((min, max)) = bounds {
                d = d.clamped(min, max);
            }
            Driver::Decay(d)
        }
    }
}

/// Which translation axes a [`PanMotionConfig`] drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanMotionAxis {
    /// Horizontal drag only (`TranslateX`).
    X,
    /// Vertical drag only (`TranslateY`).
    Y,
    /// Both axes.
    Both,
}

impl PanMotionAxis {
    /// Whether this axis set drives `TranslateX`.
    #[must_use]
    pub fn has_x(self) -> bool {
        matches!(self, PanMotionAxis::X | PanMotionAxis::Both)
    }

    /// Whether this axis set drives `TranslateY`.
    #[must_use]
    pub fn has_y(self) -> bool {
        matches!(self, PanMotionAxis::Y | PanMotionAxis::Both)
    }
}

/// The physics a released pan hands off to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReleasePhysics {
    /// Spring toward the nearest snap point (or origin) carrying the release velocity.
    Spring(SpringConfig),
    /// Momentum decay (friction), rubber-band-clamped to the configured bounds.
    Decay(f32),
}

impl Default for ReleasePhysics {
    fn default() -> Self {
        Self::Spring(SpringConfig::snappy())
    }
}

/// What makes a finger on a view a drag of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanStart {
    /// It moved further than a finger trembles.
    #[default]
    Move,
    /// It rested on the view for as long as a long press takes, and the view then comes along. Until that a move scrolls the
    /// page, which is how a row can be dragged in a list that scrolls. The system's tick for picking something up is played.
    LongPress,
}

/// Configures a velocity-preserving pan: which axes to drag, optional rubber-band bounds and snap
/// detents per axis, and the release physics fed into [`pan_release`].
#[derive(Clone, Debug, PartialEq)]
pub struct PanMotionConfig {
    /// Axes the drag drives.
    pub axis: PanMotionAxis,
    /// Rubber-band `[min, max]` bounds for the X offset (points), if clamped.
    pub bounds_x: Option<(f32, f32)>,
    /// Rubber-band `[min, max]` bounds for the Y offset (points), if clamped.
    pub bounds_y: Option<(f32, f32)>,
    /// Snap detents (points) the X offset springs to on release; empty = free.
    pub snap_x: Vec<f32>,
    /// Snap detents (points) the Y offset springs to on release; empty = free.
    pub snap_y: Vec<f32>,
    /// Release physics.
    pub release: ReleasePhysics,
    /// What starts the drag.
    pub start: PanStart,
}

impl PanMotionConfig {
    /// A free pan on `axis` with snappy spring-back to the origin.
    #[must_use]
    pub fn new(axis: PanMotionAxis) -> Self {
        Self { axis, bounds_x: None, bounds_y: None, snap_x: Vec::new(), snap_y: Vec::new(), release: ReleasePhysics::default(), start: PanStart::Move }
    }

    /// Sets the X rubber-band bounds.
    #[must_use]
    pub fn bounds_x(mut self, min: f32, max: f32) -> Self {
        self.bounds_x = Some((min, max));
        self
    }

    /// Sets the Y rubber-band bounds.
    #[must_use]
    pub fn bounds_y(mut self, min: f32, max: f32) -> Self {
        self.bounds_y = Some((min, max));
        self
    }

    /// Sets the X snap detents.
    #[must_use]
    pub fn snap_x(mut self, detents: Vec<f32>) -> Self {
        self.snap_x = detents;
        self
    }

    /// Sets the Y snap detents.
    #[must_use]
    pub fn snap_y(mut self, detents: Vec<f32>) -> Self {
        self.snap_y = detents;
        self
    }

    /// Sets the release physics.
    #[must_use]
    pub fn release(mut self, release: ReleasePhysics) -> Self {
        self.release = release;
        self
    }

    /// Starts the drag with a long press.
    #[must_use]
    pub fn after_long_press(mut self) -> Self {
        self.start = PanStart::LongPress;
        self
    }
}

/// One channel driven by a scroll offset: `channel` interpolated through `input` scroll-offset
/// stops onto `output` values with [`Extrapolate::Clamp`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollStop {
    /// The target channel to drive.
    pub channel: Channel,
    /// Monotonic scroll-offset input stops (points).
    pub input: Vec<f32>,
    /// Output values for each input stop.
    pub output: Vec<f32>,
}

impl ScrollStop {
    /// Builds a scroll→channel mapping.
    #[must_use]
    pub fn new(channel: Channel, input: Vec<f32>, output: Vec<f32>) -> Self {
        Self { channel, input, output }
    }

    /// Resolves this mapping for a scroll `offset` using clamped multi-stop interpolation.
    #[must_use]
    pub fn resolve(&self, offset: f32) -> f32 {
        DerivedMotion::interpolate(offset, &self.input, &self.output, Extrapolate::Clamp)
    }
}

/// Links a scroll container's offset to derived channel animations on a `target` node (collapsing
/// headers, parallax heroes, fade-in bars) — stepped directly on the UI thread with no re-render.
///
/// A container drives as many targets as it has bindings: [`drain_requests`] hands a host all of
/// them as one, with the rest in [`also`](Self::also).
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollMotionBinding {
    /// The node whose channels the scroll offset drives.
    pub target: NodeId,
    /// The scroll axis whose offset is read (`ScrollAxis::Vertical` → `contentOffset.y`).
    pub axis: crate::node::ScrollAxis,
    /// The channel mappings.
    pub maps: Vec<ScrollStop>,
    /// What else the same container drives. See [`each`](Self::each).
    pub also: Vec<ScrollMotionBinding>,
    /// Whether the movement is only for looks. See [`decorative`](Self::decorative).
    pub is_decorative: bool,
}

impl ScrollMotionBinding {
    /// Builds a binding driving `target`'s channels from the `axis` scroll offset.
    #[must_use]
    pub fn new(target: NodeId, axis: crate::node::ScrollAxis, maps: Vec<ScrollStop>) -> Self {
        Self { target, axis, maps, also: Vec::new(), is_decorative: false }
    }

    /// Says that the screen works without this movement: a parallax, a picture that zooms. Under
    /// reduced motion the target then stays the way it is at the top of the content, and only its
    /// opacity goes on following. Leave it out where something would be in the wrong place without
    /// it, such as a bar that is pinned by moving it along.
    #[must_use]
    pub fn decorative(mut self) -> Self {
        self.is_decorative = true;
        self
    }

    /// This binding and the others of the same container, one target at a time.
    pub fn each(&self) -> impl Iterator<Item = &ScrollMotionBinding> {
        std::iter::once(self).chain(&self.also)
    }

    /// Adds `other`, of the same container, to this one. For a channel that both of them move on the
    /// same target, `other` has the last word.
    pub fn absorb(&mut self, other: Self) {
        let Self { target, axis, maps, also, is_decorative } = other;
        let only_older = |old: &mut Vec<ScrollStop>| old.retain(|map| !maps.iter().any(|new| new.channel == map.channel));
        if self.target == target {
            only_older(&mut self.maps);
        }
        self.also.iter_mut().filter(|b| b.target == target).for_each(|b| only_older(&mut b.maps));
        self.also.retain(|b| !b.maps.is_empty());
        let alike = |b: &Self| b.target == target && b.axis == axis && b.is_decorative == is_decorative;
        if alike(self) {
            self.maps.extend(maps);
        } else if let Some(binding) = self.also.iter_mut().find(|b| alike(b)) {
            binding.maps.extend(maps);
        } else {
            self.also.push(Self { target, axis, maps, also: Vec::new(), is_decorative });
        }
        for binding in also {
            self.absorb(binding);
        }
    }
}

/// Where a platform's pan recognizer currently is. Hosts report the phase verbatim; every
/// decision about what it means lives in [`MotionEngine::apply_pan_sample`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanPhase {
    /// The finger went down and the recognizer took the gesture.
    Began,
    /// The finger moved; `translation` is cumulative since `Began`.
    Changed,
    /// The finger lifted; `velocity` is the release velocity.
    Ended,
    /// The system took the touch away (an alert, a call, a parent that started scrolling). Nobody
    /// let go, so the view goes back to where the drag found it, whatever the velocity was.
    Cancelled,
}

impl PanPhase {
    /// The number that stands for this phase wherever a host cannot pass the enum itself: the JNI
    /// call, the browser's input batch and the acceptance probe.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Began => 0,
            Self::Changed => 1,
            Self::Ended => 2,
            Self::Cancelled => 3,
        }
    }

    /// The phase [`code`](Self::code) stands for. A number nobody knows ends the drag without a
    /// flick, so that a view is never left held.
    #[must_use]
    pub const fn from_code(code: u32) -> Self {
        match code {
            0 => Self::Began,
            1 => Self::Changed,
            2 => Self::Ended,
            _ => Self::Cancelled,
        }
    }
}

/// One pan recognizer report, in logical points. Translation is cumulative since `Began` and
/// velocity is points per second, matching `UIPanGestureRecognizer` and Android's
/// `VelocityTracker` once divided by display density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanSample {
    /// The node being dragged.
    pub node: NodeId,
    /// Recognizer phase.
    pub phase: PanPhase,
    /// Cumulative X translation (points).
    pub tx: f32,
    /// Cumulative Y translation (points).
    pub ty: f32,
    /// X release velocity (points / second).
    pub vx: f32,
    /// Y release velocity (points / second).
    pub vy: f32,
}

/// What a drag's queued reports come down to when the app leaves the screen before a frame could
/// apply them: grabs and releases stay for the first frame back, moves go.
///
/// The OS cancels the gesture just before it pauses the app, so the release is often in this
/// queue. Without it nothing ever sends the view to a detent. A move is safe to lose because every
/// report carries the whole translation.
pub fn keep_drag_edges(samples: &mut Vec<PanSample>) {
    samples.retain(|sample| sample.phase != PanPhase::Changed);
}

/// Share of an overshoot [`rubber_band`] lets through.
const RUBBER_BAND_DAMPING: f32 = 0.55;

/// Rubber-band resistance past a configured bound: inside the range the offset passes through
/// untouched, outside it the overshoot is damped to 55 %, however far it goes. Every platform
/// drags a node with `.on_pan_motion(..)` through this, so it resists identically on all of them.
///
/// The surfaces a mounter drags itself, a swipe row or a sheet, use `scion_layout::motion::rubber_band`
/// instead, which starts out the same and then stiffens the way UIKit's scroll views do.
#[must_use]
pub fn rubber_band(offset: f32, bounds: Option<(f32, f32)>) -> f32 {
    let Some((min, max)) = bounds else { return offset };
    if offset < min {
        min + (offset - min) * RUBBER_BAND_DAMPING
    } else if offset > max {
        max + (offset - max) * RUBBER_BAND_DAMPING
    } else {
        offset
    }
}

/// The finger translation that [`rubber_band`] shows as `shown`, so catching an overshooting view
/// does not damp the overshoot a second time.
fn rubber_band_inverse(shown: f32, bounds: Option<(f32, f32)>) -> f32 {
    match bounds {
        Some((min, _)) if shown < min => min + (shown - min) / RUBBER_BAND_DAMPING,
        Some((_, max)) if shown > max => max + (shown - max) / RUBBER_BAND_DAMPING,
        _ => shown,
    }
}

/// The snap detent nearest `from`, or `None` when the axis is free.
#[must_use]
pub fn nearest_detent(from: f32, snaps: &[f32]) -> Option<f32> {
    snaps.iter().copied().min_by(|a, b| (a - from).abs().total_cmp(&(b - from).abs()))
}

/// One axis of a pan, resolved from a [`PanMotionConfig`] for [`MotionEngine::apply_pan_sample`].
struct PanAxisDrive<'a> {
    channel: Channel,
    translation: f32,
    velocity: f32,
    bounds: Option<(f32, f32)>,
    snaps: &'a [f32],
    release: ReleasePhysics,
}

impl MotionEngine {
    /// Notes that the finger on `node`'s `channel` has moved by `translation` since it went down, and
    /// answers where the channel was then; `0` when no drag is under way.
    fn pan_origin(&mut self, node: NodeId, channel: Channel, translation: f32) -> f32 {
        self.held.iter_mut().find(|h| h.node == node && h.channel == channel).map_or(0.0, |held| {
            held.moved = translation;
            held.origin
        })
    }

    /// What `node`'s `channel` shows once the values already queued are written.
    fn shown(&self, node: NodeId, channel: Channel) -> Option<f32> {
        self.queued(node, channel)
            .or_else(|| self.pose(node).map(|pose| pose.value(channel)))
    }

    /// Drives one axis of a pan from a recognizer report. `Began` cancels whatever was flying on
    /// that channel so an interrupted card is caught where it actually is, `Changed` writes the
    /// rubber-banded offset from that point straight through with no physics, and `Ended` hands
    /// the release velocity to the configured [`ReleasePhysics`]. `Cancelled` releases with no
    /// velocity toward the detent the drag started from. A translation or velocity that is
    /// not finite is ignored: it would never settle.
    fn apply_pan_axis(&mut self, node: NodeId, phase: PanPhase, axis: PanAxisDrive<'_>) {
        let PanAxisDrive {
            channel,
            translation,
            velocity,
            bounds,
            snaps,
            release,
        } = axis;
        let velocity = if velocity.is_finite() { velocity } else { 0.0 };
        match phase {
            PanPhase::Began => {
                let shown = self
                    .stop_channel(node, channel)
                    .or_else(|| self.shown(node, channel))
                    .unwrap_or_else(|| self.declared(node).value(channel));
                self.held.retain(|h| h.node != node || h.channel != channel);
                let origin = rubber_band_inverse(shown, bounds);
                self.held.push(Held { node, channel, origin, moved: 0.0, bounds });
            }
            PanPhase::Changed if !translation.is_finite() => {}
            PanPhase::Changed => {
                let offset = self.pan_origin(node, channel, translation) + translation;
                self.set_channel_immediate(node, channel, rubber_band(offset, bounds));
            }
            PanPhase::Ended | PanPhase::Cancelled => {
                let cancelled = phase == PanPhase::Cancelled;
                let velocity = if cancelled { 0.0 } else { velocity };
                let origin = self.pan_origin(node, channel, translation);
                let from = if translation.is_finite() {
                    rubber_band(origin + translation, bounds)
                } else {
                    self.shown(node, channel).unwrap_or(0.0)
                };
                self.held.retain(|h| h.node != node || h.channel != channel);
                let driver = match release {
                    ReleasePhysics::Decay(deceleration) => {
                        let mut decay = Decay::new(velocity);
                        decay.deceleration = deceleration;
                        if let Some((min, max)) = bounds {
                            decay = decay.clamped(min, max);
                        }
                        Driver::Decay(decay)
                    }
                    ReleasePhysics::Spring(spring) => Driver::Spring(spring.with_velocity(velocity)),
                };
                let to = match release {
                    ReleasePhysics::Spring(_) => {
                        nearest_detent(if cancelled { origin } else { from }, snaps)
                            .unwrap_or_else(|| self.declared(node).value(channel))
                    }
                    // Where reduced motion puts it at once.
                    ReleasePhysics::Decay(_) => {
                        into_bounds(from, bounds.map(|(min, _)| min), bounds.map(|(_, max)| max))
                    }
                };
                self.start_scalar(node, channel, from, velocity, to, driver, MotionPriority::HighImpact);
            }
        }
    }

    /// Moves what a finger holds by `dx` and `dy` more than the finger did. Does nothing to a node that nobody holds.
    pub fn nudge(&mut self, node: NodeId, dx: f32, dy: f32) {
        for (channel, by) in [(Channel::TranslateX, dx), (Channel::TranslateY, dy)] {
            let Some(held) = self.held.iter_mut().find(|h| h.node == node && h.channel == channel) else { continue };
            if by == 0.0 || !by.is_finite() {
                continue;
            }
            held.origin += by;
            let shown = rubber_band(held.origin + held.moved, held.bounds);
            self.set_channel_immediate(node, channel, shown);
        }
    }

    /// Applies one pan recognizer report against `config`, driving the axes the config enables.
    ///
    /// This is the single authority for interactive pan physics: iOS and Android both report raw
    /// recognizer samples and call this, so rubber-banding, snap selection and release behaviour
    /// cannot drift between platforms.
    pub fn apply_pan_sample(&mut self, sample: PanSample, config: &PanMotionConfig) {
        if !self.let_go.is_empty() {
            match sample.phase {
                PanPhase::Began => {
                    self.let_go.remove(&sample.node);
                }
                _ if self.let_go.contains_key(&sample.node) => return,
                _ => {}
            }
        }
        if config.axis.has_x() {
            self.apply_pan_axis(
                sample.node,
                sample.phase,
                PanAxisDrive {
                    channel: Channel::TranslateX,
                    translation: sample.tx,
                    velocity: sample.vx,
                    bounds: config.bounds_x,
                    snaps: &config.snap_x,
                    release: config.release,
                },
            );
        }
        if config.axis.has_y() {
            self.apply_pan_axis(
                sample.node,
                sample.phase,
                PanAxisDrive {
                    channel: Channel::TranslateY,
                    translation: sample.ty,
                    velocity: sample.vy,
                    bounds: config.bounds_y,
                    snaps: &config.snap_y,
                    release: config.release,
                },
            );
        }
    }

    /// Applies a scroll container's offset `(x, y)` (points) to a [`ScrollMotionBinding`], writing
    /// every mapped channel on every target immediately — no track, no settle, no re-render.
    ///
    /// Under reduced motion a [decorative](ScrollMotionBinding::decorative) binding moves nothing:
    /// its targets stay as they are at the top, except that they still fade.
    pub fn apply_scroll_offset(&mut self, binding: &ScrollMotionBinding, x: f32, y: f32) {
        let reduced = self.reduce_motion_active();
        for binding in binding.each() {
            let offset = match binding.axis {
                crate::node::ScrollAxis::Horizontal => x,
                crate::node::ScrollAxis::Vertical | crate::node::ScrollAxis::Both => y,
            };
            if !offset.is_finite() {
                continue;
            }
            for map in &binding.maps {
                let still = reduced && binding.is_decorative && map.channel != Channel::Opacity;
                // A finger on the target wins over the one that scrolls.
                if !self.is_held(binding.target, map.channel) {
                    let value = map.resolve(if still { 0.0 } else { offset });
                    self.set_channel_immediate(binding.target, map.channel, value);
                }
            }
        }
    }
}

/// A request to the host's [`MotionEngine`], enqueued by a builder modifier (`.entering`,
/// `.exiting`, `.layout_transition`, or an explicit start) and drained by each platform mounter
/// after it applies the frame's mutation ops — the same hand-off shape as `scion_layout::motion`.
#[derive(Clone, Debug, PartialEq)]
pub enum MotionRequest {
    /// Play an entrance [`Preset`] on `node` (resolved by the host against the node's bounds).
    Enter {
        /// Target node.
        node: NodeId,
        /// Entrance preset.
        preset: Preset,
    },
    /// Play an exit [`Preset`] on `node`, then move it to the ghost pool and free it on settle.
    Exit {
        /// Target node.
        node: NodeId,
        /// Exit preset.
        preset: Preset,
    },
    /// FLIP-animate `node` back to identity from a just-measured layout delta with `spring`.
    LayoutTransition {
        /// Target node.
        node: NodeId,
        /// Spring used for the play-back.
        spring: SpringConfig,
    },
    /// Moves of the layout show at once on `node` from now on, and so does one of the frame that brings this.
    NoLayoutTransition {
        /// The node.
        node: NodeId,
    },
    /// Move what a finger holds on by so much, because the page scrolled under the finger that holds it. See
    /// [`MotionEngine::nudge`].
    Nudge {
        /// The node in the hand.
        node: NodeId,
        /// Points to the right.
        dx: f32,
        /// Points down.
        dy: f32,
    },
    /// Take a node out of the hand that drags it. See [`MotionEngine::let_go`].
    LetGo {
        /// The node in the hand.
        node: NodeId,
    },
    /// Attach a velocity-preserving pan driver to `node` (the host wires the gesture recognizer).
    PanMotion {
        /// The node that becomes draggable.
        node: NodeId,
        /// Pan configuration (axes, bounds, snap, release physics).
        config: PanMotionConfig,
    },
    /// Let two fingers zoom and turn `node` (the host wires the recognizers).
    ZoomMotion {
        /// The node.
        node: NodeId,
        /// How far, and what brings it to rest.
        config: ZoomMotionConfig,
    },
    /// Link a scroll container `node`'s offset to derived channel animations on a target node.
    ScrollMotion {
        /// The scroll container whose offset drives the binding.
        node: NodeId,
        /// The scroll→channel binding.
        binding: ScrollMotionBinding,
    },
    /// Start a composition. See [`MotionEngine::play`].
    Play(Play),
    /// Stop a composition where it is. See [`MotionEngine::cancel`].
    Cancel(PlayId),
    /// Put a composition at its end. See [`MotionEngine::finish`].
    Finish(PlayId),
}

thread_local! {
    static REQUESTS: std::cell::RefCell<Vec<MotionRequest>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Enqueues a [`MotionRequest`] for the host mounter's next drain.
///
/// [`Preset::LayoutSpring`] has nothing to enter or leave with. Asked for as either, it becomes the
/// layout transition it describes: a host would play nothing for it, and would hold a removed view
/// back for an exit that never ends.
pub fn request(req: MotionRequest) {
    let req = match req {
        MotionRequest::Enter { node, preset: Preset::LayoutSpring(spring) }
        | MotionRequest::Exit { node, preset: Preset::LayoutSpring(spring) } => {
            MotionRequest::LayoutTransition { node, spring }
        }
        req => req,
    };
    REQUESTS.with(|q| q.borrow_mut().push(req));
}

/// Takes every pending [`MotionRequest`] (called by mounters after a frame's ops, and by tests).
///
/// The scroll bindings of one container come as one request, in the place of the first: a host keeps
/// one binding per container, so of several it would play only the last.
#[must_use]
pub fn drain_requests() -> Vec<MotionRequest> {
    let requests = REQUESTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
    if requests.iter().filter(|r| matches!(r, MotionRequest::ScrollMotion { .. })).count() < 2 {
        return requests;
    }
    let mut merged: Vec<MotionRequest> = Vec::with_capacity(requests.len());
    for request in requests {
        let (node, binding) = match request {
            MotionRequest::ScrollMotion { node, binding } => (node, binding),
            other => {
                merged.push(other);
                continue;
            }
        };
        let first = merged.iter_mut().find_map(|request| match request {
            MotionRequest::ScrollMotion { node: of, binding } if *of == node => Some(binding),
            _ => None,
        });
        match first {
            Some(first) => first.absorb(binding),
            None => merged.push(MotionRequest::ScrollMotion { node, binding }),
        }
    }
    merged
}

/// Drops the queued entrances of the nodes `known` accepts: content a rebuild brought back
/// unchanged has already appeared.
pub(crate) fn discard_entrances(known: impl Fn(NodeId) -> bool) {
    REQUESTS.with(|q| {
        q.borrow_mut().retain(|r| !matches!(r, MotionRequest::Enter { node, .. } if known(*node)));
    });
}

/// Whether any entrance is waiting for the next drain.
pub(crate) fn has_queued_entrances() -> bool {
    REQUESTS.with(|q| q.borrow().iter().any(|r| matches!(r, MotionRequest::Enter { .. })))
}

/// Number of pending [`MotionRequest`]s.
#[must_use]
pub fn pending_requests() -> usize {
    REQUESTS.with(|q| q.borrow().len())
}

/// Longest frame delta (seconds) the clock will report: a frame longer than this (a hitch, or
/// returning from the background) is clamped so stiff springs can't explode on resume.
pub const MAX_FRAME_DT_SECS: f32 = 1.0 / 15.0;

/// The single adaptive frame clock shared by every platform driver (one `CADisplayLink`,
/// `Choreographer`, or `requestAnimationFrame`).
///
/// Each platform feeds the frame's presentation timestamp to [`MotionClock::tick`] and gets back a
/// clean, clamped `dt` to pass to [`MotionEngine::step`]. When the engine reports idle the driver
/// pauses itself and calls [`MotionClock::reset`] so the next resumed frame measures `dt` from
/// that tick rather than across the whole pause.
#[derive(Clone, Copy, Debug, Default)]
pub struct MotionClock {
    last_s: Option<f64>,
}

impl MotionClock {
    /// A fresh clock whose first [`tick`](Self::tick) returns `0.0`.
    #[must_use]
    pub fn new() -> Self {
        Self { last_s: None }
    }

    /// Drops the last timestamp so the next [`tick`](Self::tick) returns `0.0` (call on resume
    /// after an idle pause, so `dt` is not measured across the gap).
    pub fn reset(&mut self) {
        self.last_s = None;
    }

    /// Returns the clamped delta (seconds) since the previous tick. The first tick after
    /// construction or [`reset`](Self::reset) returns `0.0`; long frames are clamped to
    /// [`MAX_FRAME_DT_SECS`].
    pub fn tick(&mut self, now_s: f64) -> f32 {
        let dt = match self.last_s {
            Some(prev) if now_s > prev => ((now_s - prev) as f32).min(MAX_FRAME_DT_SECS),
            _ => 0.0,
        };
        self.last_s = Some(now_s);
        dt
    }

    /// Maps the engine's [`FrameRateHint`] to a display [`Demand`](crate::display::Demand) for the
    /// shared pacing path; `Idle` tells the driver to pause.
    #[must_use]
    pub fn demand_for(hint: FrameRateHint) -> crate::display::Demand {
        match hint {
            FrameRateHint::Idle => crate::display::Demand::Idle,
            // Both tiers animate; the iOS layer may still request a narrower range for Standard.
            FrameRateHint::Standard | FrameRateHint::HighImpact => crate::display::Demand::Interactive,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MutationOp;

    fn node(n: u64) -> NodeId {
        crate::id::node_id_from_u64(n)
    }

    #[test]
    fn clock_first_tick_is_zero_then_clamped_delta() {
        let mut c = MotionClock::new();
        assert_eq!(c.tick(10.0), 0.0, "first tick has no previous frame");
        let dt = c.tick(10.0 + 1.0 / 120.0);
        assert!((dt - 1.0 / 120.0).abs() < 1e-5, "120Hz delta, got {dt}");
        // A huge gap (backgrounded) is clamped.
        let big = c.tick(10.0 + 1.0 / 120.0 + 5.0);
        assert!((big - MAX_FRAME_DT_SECS).abs() < 1e-5, "long frame clamped, got {big}");
    }

    #[test]
    fn clock_reset_measures_from_next_tick() {
        let mut c = MotionClock::new();
        c.tick(1.0);
        c.tick(1.1);
        c.reset();
        assert_eq!(c.tick(100.0), 0.0, "reset drops the pause gap");
    }

    #[test]
    fn clock_demand_mapping() {
        use crate::display::Demand;
        assert_eq!(MotionClock::demand_for(FrameRateHint::Idle), Demand::Idle);
        assert_eq!(MotionClock::demand_for(FrameRateHint::Standard), Demand::Interactive);
        assert_eq!(MotionClock::demand_for(FrameRateHint::HighImpact), Demand::Interactive);
    }

    #[test]
    fn preset_resolution_enter_and_exit() {
        let fade = Preset::FadeIn.resolve(100.0, 50.0);
        assert_eq!(fade.tracks, vec![PresetTrack { channel: Channel::Opacity, from: 0.0, to: 1.0 }]);

        let up = Preset::FadeInUp(16.0).resolve(100.0, 50.0);
        assert_eq!(up.tracks.len(), 2);
        assert!(up.tracks.iter().any(|t| t.channel == Channel::TranslateY && t.from == 16.0 && t.to == 0.0));

        // SlideOutRight with 0 offset uses the node width and frees on settle.
        let out = Preset::SlideOutRight(0.0).resolve(320.0, 50.0);
        assert_eq!(out.tracks[0], PresetTrack { channel: Channel::TranslateX, from: 0.0, to: 320.0 });

        let zoom = Preset::ZoomIn(0.8).resolve(100.0, 100.0);
        assert_eq!(zoom.tracks.len(), 3);
        assert!(zoom.tracks.iter().any(|t| t.channel == Channel::ScaleX && t.from == 0.8 && t.to == 1.0));

        // LayoutSpring resolves to no enter/exit tracks (it drives the FLIP path).
        assert!(Preset::LayoutSpring(SpringConfig::gentle()).resolve(10.0, 10.0).tracks.is_empty());
    }

    #[test]
    fn preset_runs_to_completion_on_engine() {
        let mut e = MotionEngine::new();
        let plan = Preset::FadeInUp(20.0).resolve(100.0, 40.0);
        let mut ids = Vec::new();
        for t in &plan.tracks {
            ids.push(e.start_scalar(node(1), t.channel, t.from, 0.0, t.to, plan.driver.clone(), plan.priority));
        }
        for _ in 0..600 {
            e.step(1.0 / 120.0);
            if e.is_idle() {
                break;
            }
        }
        assert!(e.is_idle(), "entrance preset settles");
        for id in ids {
            assert!(!e.is_active(id));
        }
    }

    #[test]
    fn flip_delta_inverts_move_and_resize() {
        // Node moved (10,20)->(60,70) and grew 100x40 -> 200x80.
        let d = flip_delta((10.0, 20.0, 100.0, 40.0), (60.0, 70.0, 200.0, 80.0));
        assert!((d.translate_x - (-50.0)).abs() < 1e-4, "tx={}", d.translate_x);
        assert!((d.translate_y - (-50.0)).abs() < 1e-4, "ty={}", d.translate_y);
        assert!((d.scale_x - 0.5).abs() < 1e-4, "sx={}", d.scale_x);
        assert!((d.scale_y - 0.5).abs() < 1e-4, "sy={}", d.scale_y);
    }

    #[test]
    fn a_layout_move_during_a_transition_continues_from_where_the_view_is() {
        let mut engine = MotionEngine::new();
        let n = node(1);
        let (small, large) = ((10.0, 20.0, 200.0, 56.0), (10.0, 20.0, 200.0, 140.0));
        let start = engine.flip_from_pose(n, small, large);
        engine.start_flip(n, start, SpringConfig::snappy());
        for _ in 0..6 {
            engine.step(1.0 / 60.0);
        }
        let shown = shown_rect(large, &engine.pose(n).unwrap().transform());
        assert!(shown.3 > 60.0 && shown.3 < 136.0, "should be mid-flight, is {shown:?}");

        // Reversed half way: the view must not jump to the large rectangle it never reached.
        let back = engine.flip_from_pose(n, large, small);
        engine.start_flip(n, back, SpringConfig::snappy());
        engine.step(0.0);
        let after = shown_rect(small, &engine.pose(n).unwrap().transform());
        assert!((after.3 - shown.3).abs() < 0.01 && (after.1 - shown.1).abs() < 0.01, "{shown:?} -> {after:?}");
        assert_eq!(engine.active_tracks(), 2, "only height and centre move: the interrupted tracks must be gone, not fighting the new ones");
        for _ in 0..300 {
            engine.step(1.0 / 60.0);
        }
        assert!((engine.pose(n).unwrap().scale_y - 1.0).abs() < 1e-3);
    }

    #[test]
    fn a_layout_move_during_a_transition_keeps_its_speed() {
        let n = node(1);
        let mut engine = MotionEngine::new();
        // Moving right and growing: at (0, 0, 100, 40), then twice as wide and 200 points over.
        let first = ((0.0, 0.0, 100.0, 40.0), (200.0, 0.0, 200.0, 40.0));
        let start = engine.flip_from_pose(n, first.0, first.1);
        engine.start_flip(n, start, SpringConfig::gentle());
        for _ in 0..8 {
            engine.step(1.0 / 120.0);
        }
        // What the eye sees: the drawn centre and width, before and after one short frame.
        let seen = |e: &MotionEngine, rect| {
            let r = shown_rect(rect, &e.pose(n).unwrap().transform());
            (r.0 + r.2 * 0.5, r.2)
        };
        let dt = 1.0 / 240.0;
        let before = seen(&engine, first.1);
        engine.step(dt);
        let mid = seen(&engine, first.1);
        let speed = ((mid.0 - before.0) / dt, (mid.1 - before.1) / dt);
        assert!(speed.0 > 100.0 && speed.1 > 50.0, "should be moving and growing: {speed:?}");

        let second = (300.0, 0.0, 400.0, 40.0);
        let next = engine.flip_from_pose(n, first.1, second);
        engine.start_flip(n, next, SpringConfig::gentle());
        engine.step(dt);
        let after = seen(&engine, second);
        let resumed = ((after.0 - mid.0) / dt, (after.1 - mid.1) / dt);
        // One 240 Hz sub-step can only change the speed by the spring's pull over that time.
        assert!((resumed.0 - speed.0).abs() < 0.35 * speed.0, "centre {speed:?} -> {resumed:?}");
        assert!(resumed.1 > 0.8 * speed.1, "width {speed:?} -> {resumed:?}");
    }

    #[test]
    fn a_cancelled_drag_goes_back_instead_of_flicking() {
        let n = node(1);
        let config = PanMotionConfig::new(PanMotionAxis::X).snap_x(vec![0.0, 200.0]);
        let sample = |phase, tx, vx| PanSample { node: n, phase, tx, ty: 0.0, vx, vy: 0.0 };
        let settle = |phase| {
            let mut e = MotionEngine::new();
            e.apply_pan_sample(sample(PanPhase::Began, 0.0, 0.0), &config);
            e.apply_pan_sample(sample(PanPhase::Changed, 150.0, 0.0), &config);
            e.step(1.0 / 60.0);
            e.apply_pan_sample(sample(phase, 150.0, 3000.0), &config);
            let mut peak = 0.0f32;
            for _ in 0..600 {
                e.step(1.0 / 120.0);
                peak = peak.max(e.pose(n).unwrap().translate_x);
            }
            assert!(e.is_idle());
            (peak, e.pose(n).unwrap().translate_x)
        };
        let (peak, rest) = settle(PanPhase::Ended);
        assert!(peak > 200.0 && rest == 200.0, "a release flicks on: {peak} {rest}");
        let (peak, rest) = settle(PanPhase::Cancelled);
        assert!(peak <= 150.0 && rest == 0.0, "a cancel does not: {peak} {rest}");
    }

    #[test]
    fn a_cancelled_momentum_drag_stays_put() {
        let n = node(1);
        let config = PanMotionConfig::new(PanMotionAxis::X).release(ReleasePhysics::Decay(DECELERATION_NORMAL));
        let mut e = MotionEngine::new();
        for (phase, tx) in [(PanPhase::Began, 0.0), (PanPhase::Changed, 80.0), (PanPhase::Cancelled, 80.0)] {
            e.apply_pan_sample(PanSample { node: n, phase, tx, ty: 0.0, vx: 2000.0, vy: 0.0 }, &config);
        }
        for _ in 0..60 {
            e.step(1.0 / 60.0);
        }
        assert_eq!(e.pose(n).unwrap().translate_x, 80.0);
    }

    #[test]
    fn a_centre_pivoted_view_starts_exactly_on_its_old_rectangle() {
        let (pre, post) = ((10.0, 20.0, 100.0, 40.0), (60.0, 70.0, 200.0, 80.0));
        let d = flip_delta_centered(pre, post);
        // What a view scaling about its centre shows with this transform applied.
        let (w, h) = (post.2 * d.scale_x, post.3 * d.scale_y);
        let x = post.0 + post.2 * 0.5 + d.translate_x - w * 0.5;
        let y = post.1 + post.3 * 0.5 + d.translate_y - h * 0.5;
        assert_eq!((x, y, w, h), pre);
    }

    #[test]
    fn flip_degenerate_size_is_identity_scale() {
        let d = flip_delta((0.0, 0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 0.0));
        assert_eq!((d.scale_x, d.scale_y), (1.0, 1.0));
    }

    #[test]
    fn pan_release_decays_or_snaps_with_velocity() {
        // No snap: a clamped decay carrying the release velocity.
        match pan_release(1500.0, None, Some((-100.0, 100.0))) {
            Driver::Decay(d) => {
                assert_eq!(d.initial_velocity, 1500.0);
                assert_eq!((d.min, d.max), (Some(-100.0), Some(100.0)));
            }
            other => panic!("expected decay, got {other:?}"),
        }
        // Snap: a spring seeded with the release velocity (clean mid-flight hand-off).
        match pan_release(-900.0, Some(0.0), None) {
            Driver::Spring(cfg) => assert_eq!(cfg.initial_velocity, -900.0),
            other => panic!("expected spring, got {other:?}"),
        }
    }

    #[test]
    fn ghost_pool_spawns_batches_and_drains_on_completion() {
        let mut e = MotionEngine::new();
        let ghost = GhostId(node(42));
        // A FadeOutDown exit = opacity 1->0 + translateY 0->offset (two tracks).
        let plan = Preset::FadeOutDown(24.0).resolve(100.0, 40.0);
        for t in &plan.tracks {
            e.start_exit(ghost, t.channel, t.from, 0.0, t.to, plan.driver.clone(), plan.priority);
        }
        assert!(e.ghost_active(ghost));
        let mut saw_ghost_frame = false;
        let mut completed = Vec::new();
        for _ in 0..600 {
            let batch = e.step(1.0 / 120.0);
            if batch.frames().iter().any(|f| f.node == ghost.0) {
                saw_ghost_frame = true;
            }
            completed.extend(e.take_completed_exits());
            if e.is_idle() {
                break;
            }
        }
        assert!(saw_ghost_frame, "ghost received batch frames during its exit");
        assert_eq!(completed, vec![ghost], "ghost reported complete exactly once");
        assert!(!e.ghost_active(ghost));
        assert!(e.is_idle());
    }

    /// Removes `id` the way the iOS and Android hosts do: they start each exit track themselves, at
    /// the preset's own first value and at rest, whatever the view was doing.
    fn leave_natively(e: &mut MotionEngine, id: NodeId, preset: &Preset) {
        let plan = preset.resolve(100.0, 40.0);
        for t in &plan.tracks {
            e.start_exit(GhostId(id), t.channel, t.from, 0.0, t.to, plan.driver.clone(), plan.priority);
        }
    }

    /// Steps `e` until it is idle and returns where `node` was after each frame.
    fn watched(e: &mut MotionEngine, node: NodeId) -> Vec<MotionFrame> {
        let mut seen = Vec::new();
        while !e.is_idle() {
            e.step(1.0 / 60.0);
            seen.push(*e.pose(node).expect("something moves it"));
            assert!(seen.len() < 600, "it never ends");
        }
        seen
    }

    #[test]
    fn under_reduced_motion_an_entrance_fades_in_without_travelling() {
        let row = node(1);
        for preset in [Preset::FadeIn, Preset::FadeInUp(24.0), Preset::SlideInRight(80.0), Preset::ZoomIn(0.8)] {
            let mut e = MotionEngine::new();
            e.set_system_reduce_motion(true);
            e.reconcile(&mut [crate::mutation::MutationOp::SetVisibility { id: row, hidden: false, opacity: 0.6, transition: None }]);
            e.enter(row, &preset, (100.0, 40.0));
            let seen = watched(&mut e, row);
            for pose in &seen {
                let place = (pose.translate_x, pose.translate_y, pose.scale_x, pose.scale_y);
                assert_eq!(place, (0.0, 0.0, 1.0, 1.0), "{preset:?} travels");
            }
            assert!(seen.windows(2).all(|two| two[0].opacity <= two[1].opacity), "{preset:?} flickers");
            assert!(seen[0].opacity > 0.0 && seen[0].opacity < 0.3, "{preset:?} began at {}", seen[0].opacity);
            assert_eq!(seen.last().unwrap().opacity, 0.6, "{preset:?} ends as the tree declares it");
            // 150 ms, so not a jump and not a wait either.
            assert!((8..=11).contains(&seen.len()), "{preset:?} took {} frames", seen.len());
        }
    }

    #[test]
    fn under_reduced_motion_an_exit_fades_out_where_it_is() {
        let row = node(1);
        for preset in [Preset::FadeOut, Preset::FadeOutDown(24.0), Preset::SlideOutRight(80.0), Preset::ZoomOut(0.8)] {
            let mut e = MotionEngine::new();
            e.set_system_reduce_motion(true);
            e.reconcile(&mut [crate::mutation::MutationOp::SetVisibility { id: row, hidden: false, opacity: 0.6, transition: None }]);
            e.exit(row, &preset, (100.0, 40.0));
            let mut seen = Vec::new();
            let gone = loop {
                e.step(1.0 / 60.0);
                seen.push(*e.pose(row).expect("it is on screen"));
                let done = e.take_completed_exits();
                if !done.is_empty() {
                    break done;
                }
                assert!(seen.len() < 600, "{preset:?} never ends");
            };
            assert_eq!(gone, [GhostId(row)]);
            for pose in &seen {
                let place = (pose.translate_x, pose.translate_y, pose.scale_x, pose.scale_y);
                assert_eq!(place, (0.0, 0.0, 1.0, 1.0), "{preset:?} travels");
            }
            assert!(seen.windows(2).all(|two| two[0].opacity >= two[1].opacity), "{preset:?} flickers");
            assert!(seen[0].opacity < 0.6 && seen[0].opacity > 0.3, "{preset:?} began at {}", seen[0].opacity);
            assert!(seen.last().unwrap().opacity <= 0.001, "{preset:?} ends at {}", seen.last().unwrap().opacity);
            assert!((8..=11).contains(&seen.len()), "{preset:?} took {} frames", seen.len());
        }
    }

    #[test]
    fn an_exit_that_is_playing_when_motion_is_reduced_fades_on_and_stays_where_it_is() {
        // One that fades, and two that only travel: a way of their own, and their width.
        for preset in [Preset::FadeOutDown(24.0), Preset::SlideOutRight(80.0), Preset::SlideOutRight(0.0)] {
            let mut e = MotionEngine::new();
            let row = node(1);
            e.exit(row, &preset, (100.0, 40.0));
            for _ in 0..4 {
                e.step(1.0 / 60.0);
            }
            let before = *e.pose(row).unwrap();
            let place = |pose: &MotionFrame| (pose.translate_x, pose.translate_y);
            assert!(before.opacity > 0.2 && place(&before).0.abs() + place(&before).1.abs() > 1.0, "{preset:?}: {before:?}");
            e.set_system_reduce_motion(true);
            let (mut frames, mut shown) = (0, before.opacity);
            loop {
                e.step(1.0 / 60.0);
                let pose = *e.pose(row).expect("it is on screen");
                assert_eq!(place(&pose), place(&before), "{preset:?} goes on travelling");
                assert!(pose.opacity < shown, "{preset:?}: {} after {shown}", pose.opacity);
                shown = pose.opacity;
                frames += 1;
                let gone = e.take_completed_exits();
                if !gone.is_empty() {
                    assert_eq!(gone, [GhostId(row)]);
                    break;
                }
                assert!(frames < 600, "{preset:?} never ends");
            }
            assert!((8..=11).contains(&frames), "{preset:?} took {frames} frames");
            assert!(shown <= 0.001 && e.is_idle(), "{preset:?} ended at {shown}");
        }
    }

    #[test]
    fn an_entrance_that_is_playing_when_motion_is_reduced_fades_on_from_where_it_is() {
        let mut e = MotionEngine::new();
        let row = node(1);
        e.enter(row, &Preset::FadeInUp(24.0), (100.0, 40.0));
        for _ in 0..4 {
            e.step(1.0 / 60.0);
        }
        let before = *e.pose(row).unwrap();
        assert!(before.opacity > 0.05 && before.opacity < 0.8 && before.translate_y > 1.0, "{before:?}");
        e.set_system_reduce_motion(true);
        let seen = watched(&mut e, row);
        assert!(seen.iter().all(|pose| pose.translate_y == 0.0), "what travels is there at once");
        assert!(seen[0].opacity > before.opacity && seen[0].opacity < 0.95, "from {} to {}", before.opacity, seen[0].opacity);
        assert_eq!(seen.last().unwrap().opacity, 1.0);
    }

    #[test]
    fn a_native_host_removes_a_view_from_where_its_entrance_had_got_to() {
        const DT: f32 = 1.0 / 240.0;
        let mut e = MotionEngine::new();
        let row = node(1);
        e.enter(row, &Preset::FadeInUp(24.0), (100.0, 40.0));
        let mut seen = [(0.0, 0.0); 2];
        for _ in 0..12 {
            e.step(DT);
            let pose = e.pose(row).unwrap();
            seen = [seen[1], (pose.opacity, pose.translate_y)];
        }
        let [before, was] = seen;
        assert!(was.0 > 0.05 && was.0 < 0.9 && was.1 > 2.0, "should be entering: {was:?}");

        leave_natively(&mut e, row, &Preset::FadeOutDown(24.0));
        assert_eq!(e.active_tracks(), 2, "the entrance is over, not fighting the exit");
        e.step(DT);
        let pose = e.pose(row).unwrap();
        let rose = was.1 - before.1;
        assert!((pose.opacity - was.0).abs() < 0.05, "jumped from {} to {}", was.0, pose.opacity);
        // It was still rising, and one short step does not turn it round.
        assert!((pose.translate_y - was.1 - rose).abs() < 0.3 * rose.abs(), "moved {} after {rose}", pose.translate_y - was.1);
        for _ in 0..600 {
            e.step(1.0 / 120.0);
        }
        assert_eq!(e.take_completed_exits(), vec![GhostId(row)]);
    }

    #[test]
    fn a_native_host_removes_a_dragged_card_from_where_it_rests() {
        let mut e = MotionEngine::new();
        let card = node(1);
        e.set_channel_immediate(card, Channel::TranslateY, 118.0);
        e.step(1.0 / 60.0);
        leave_natively(&mut e, card, &Preset::FadeOutDown(24.0));
        let mut shown = 118.0;
        while !e.is_idle() {
            e.step(1.0 / 60.0);
            let next = e.pose(card).unwrap().translate_y;
            assert!(next >= shown - 0.01 && next < shown + 12.0, "jumped from {shown} to {next}");
            shown = next;
        }
        assert!((shown - 142.0).abs() < 0.5, "dropped to {shown}, not 24 below where it was");
    }

    #[test]
    fn a_view_the_tree_moved_leaves_from_there() {
        let mut e = MotionEngine::new();
        let badge = node(1);
        e.reconcile(&mut [MutationOp::SetTransform {
            id: badge,
            translate_x: 0.0,
            translate_y: 40.0,
            scale_x: 0.5,
            scale_y: 0.5,
            rotation_rad: 0.0,
            opacity: 1.0,
        }]);
        e.exit(badge, &Preset::FadeOutDown(24.0), (100.0, 40.0));
        e.step(1.0 / 240.0);
        let y = e.pose(badge).unwrap().translate_y;
        assert!((40.0..42.0).contains(&y), "jumped from 40 to {y}");
        for _ in 0..600 {
            e.step(1.0 / 120.0);
        }
        assert!((e.pose(badge).unwrap().translate_y - 64.0).abs() < 0.5, "24 below where it was");

        let badge = node(2);
        e.reconcile(&mut [MutationOp::SetTransform {
            id: badge,
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 0.5,
            scale_y: 0.5,
            rotation_rad: 0.0,
            opacity: 1.0,
        }]);
        e.exit(badge, &Preset::ZoomOut(0.8), (100.0, 40.0));
        let mut scale = 0.5;
        while !e.is_idle() {
            e.step(1.0 / 120.0);
            let next = e.pose(badge).unwrap().scale_x;
            assert!(next < scale + 0.01, "a view that leaves smaller grew from {scale} to {next}");
            scale = next;
        }
    }

    #[test]
    fn ghost_collapses_immediately_under_reduce_motion() {
        let mut e = MotionEngine::new();
        e.set_reduce_policy(ReduceMotionPolicy::Always);
        let ghost = GhostId(node(7));
        let plan = Preset::FadeOut.resolve(50.0, 50.0);
        for t in &plan.tracks {
            e.start_exit(ghost, t.channel, t.from, 0.0, t.to, plan.driver.clone(), plan.priority);
        }
        // One step lands the exit and queues the ghost for teardown on the following step.
        e.step(1.0 / 120.0);
        let done = e.take_completed_exits();
        assert_eq!(done, vec![ghost], "reduced motion tears the ghost down immediately");
        assert!(e.is_idle());
    }

    #[test]
    fn repeated_mount_unmount_churn_leaves_no_leak() {
        let mut e = MotionEngine::new();
        for i in 0..50u64 {
            let ghost = GhostId(node(i));
            let plan = Preset::ZoomOut(0.8).resolve(80.0, 80.0);
            for t in &plan.tracks {
                e.start_exit(ghost, t.channel, t.from, 0.0, t.to, plan.driver.clone(), plan.priority);
            }
            for _ in 0..600 {
                e.step(1.0 / 120.0);
                let _ = e.take_completed_exits();
                if e.is_idle() {
                    break;
                }
            }
        }
        assert!(e.is_idle());
        assert!(e.ghost_counts.is_empty(), "no ghost bookkeeping left: {}", e.ghost_counts.len());
        assert!(e.completed_exits.is_empty());
        // Settled slots are recycled: the arena never grows past a small working set.
        assert!(e.tracks.len() <= 4, "arena recycled, len={}", e.tracks.len());
    }

    #[test]
    fn rubber_band_passes_the_range_through_and_damps_the_overshoot() {
        assert_eq!(rubber_band(40.0, None), 40.0, "a free axis is untouched");
        assert_eq!(rubber_band(40.0, Some((0.0, 100.0))), 40.0, "inside the range is untouched");
        // 20pt past the top edge reads as 11pt of travel.
        assert!((rubber_band(120.0, Some((0.0, 100.0))) - 111.0).abs() < 1e-4);
        assert!((rubber_band(-20.0, Some((0.0, 100.0))) + 11.0).abs() < 1e-4);
    }

    #[test]
    fn nearest_detent_picks_the_closest_and_none_when_free() {
        assert_eq!(nearest_detent(70.0, &[0.0, 100.0]), Some(100.0));
        assert_eq!(nearest_detent(30.0, &[0.0, 100.0]), Some(0.0));
        assert_eq!(nearest_detent(30.0, &[]), None, "a free axis has no detent");
    }

    #[test]
    fn a_pan_drag_writes_through_immediately_and_drives_only_enabled_axes() {
        let mut e = MotionEngine::new();
        let card = node(1);
        let cfg = PanMotionConfig::new(PanMotionAxis::X);
        e.apply_pan_sample(
            PanSample { node: card, phase: PanPhase::Changed, tx: 30.0, ty: 99.0, vx: 0.0, vy: 0.0 },
            &cfg,
        );
        let batch = e.step(1.0 / 60.0);
        let frames: Vec<_> = batch.frames().iter().filter(|f| f.node == card).collect();
        assert_eq!(frames.len(), 1, "one coalesced frame for the dragged node");
        assert!((frames[0].translate_x - 30.0).abs() < 1e-4, "the drag offset is written through");
        assert!(!frames[0].has(Channel::TranslateY), "the disabled Y axis is never driven");
    }

    fn pan(node: NodeId, phase: PanPhase, tx: f32, ty: f32) -> PanSample {
        PanSample { node, phase, tx, ty, vx: 0.0, vy: 0.0 }
    }

    /// Steps to rest and returns `node`'s final X/Y translation.
    fn settle(e: &mut MotionEngine, node: NodeId) -> (f32, f32) {
        for _ in 0..1200 {
            if e.is_idle() {
                break;
            }
            e.step(1.0 / 60.0);
        }
        assert!(e.is_idle(), "the engine settled");
        e.pose(node).map_or((0.0, 0.0), |p| (p.translate_x, p.translate_y))
    }

    #[test]
    fn a_second_drag_continues_from_where_the_card_was_caught() {
        let mut e = MotionEngine::new();
        let card = node(1);
        let cfg = PanMotionConfig::new(PanMotionAxis::X).bounds_x(0.0, 120.0).snap_x(vec![0.0, 120.0]);

        // At rest on the far detent: recognizers restart translation at zero for the next drag.
        for (phase, tx) in [(PanPhase::Began, 0.0), (PanPhase::Changed, 110.0), (PanPhase::Ended, 110.0)] {
            e.apply_pan_sample(pan(card, phase, tx, 0.0), &cfg);
        }
        let (x, _) = settle(&mut e, card);
        assert!((x - 120.0).abs() < 0.5, "rested on the detent, got {x}");
        e.apply_pan_sample(pan(card, PanPhase::Began, 0.0, 0.0), &cfg);
        e.apply_pan_sample(pan(card, PanPhase::Changed, -10.0, 0.0), &cfg);
        let dragged = e.step(1.0 / 60.0).frames()[0].translate_x;
        assert!((dragged - 110.0).abs() < 0.5, "the card followed the finger from its detent, got {dragged}");

        // Mid-flight: the first move after the catch must not jump either.
        e.apply_pan_sample(pan(card, PanPhase::Ended, -80.0, 0.0), &cfg);
        for _ in 0..4 {
            e.step(1.0 / 60.0);
        }
        let caught = e.pose(card).unwrap().translate_x;
        assert!(caught > 1.0 && !e.is_idle(), "still flying at {caught}");
        e.apply_pan_sample(pan(card, PanPhase::Began, 0.0, 0.0), &cfg);
        e.apply_pan_sample(pan(card, PanPhase::Changed, 2.0, 0.0), &cfg);
        let held = e.step(1.0 / 60.0).frames()[0].translate_x;
        assert!((held - (caught + 2.0)).abs() < 0.01, "caught at {caught}, moved to {held}");
    }

    #[test]
    fn catching_an_overshoot_does_not_damp_it_twice() {
        let mut e = MotionEngine::new();
        let card = node(1);
        let cfg = PanMotionConfig::new(PanMotionAxis::X).bounds_x(0.0, 100.0);
        e.apply_pan_sample(pan(card, PanPhase::Began, 0.0, 0.0), &cfg);
        e.apply_pan_sample(pan(card, PanPhase::Changed, 200.0, 0.0), &cfg);
        let over = e.step(1.0 / 60.0).frames()[0].translate_x;
        e.apply_pan_sample(pan(card, PanPhase::Began, 0.0, 0.0), &cfg);
        e.apply_pan_sample(pan(card, PanPhase::Changed, 0.0, 0.0), &cfg);
        let held = e.step(1.0 / 60.0).frames()[0].translate_x;
        assert!((held - over).abs() < 0.01, "caught at {over}, shown at {held}");
    }

    #[test]
    fn an_axis_that_settled_first_keeps_its_offset_while_the_other_flies() {
        let mut e = MotionEngine::new();
        let card = node(1);
        let cfg = PanMotionConfig::new(PanMotionAxis::Both).snap_x(vec![60.0]).snap_y(vec![300.0]);
        // X is released on its detent, so it settles at once; Y still has 300 pt to travel.
        e.apply_pan_sample(pan(card, PanPhase::Began, 0.0, 0.0), &cfg);
        e.apply_pan_sample(pan(card, PanPhase::Changed, 60.0, 0.0), &cfg);
        e.apply_pan_sample(pan(card, PanPhase::Ended, 60.0, 0.0), &cfg);
        let mut y_only = 0;
        for _ in 0..600 {
            if e.is_idle() {
                break;
            }
            let frame = e.step(1.0 / 60.0).frames()[0];
            if !frame.has(Channel::TranslateX) {
                y_only += 1;
            }
            assert!((frame.transform().translate_x - 60.0).abs() < 1.0, "x snapped back to {}", frame.translate_x);
        }
        assert!(y_only > 0, "x settled before y, otherwise this proves nothing");
        assert_eq!(settle(&mut e, card).1.round(), 300.0);
    }

    #[test]
    fn a_layout_move_leaves_a_dragged_card_at_its_offset() {
        let mut e = MotionEngine::new();
        let card = node(1);
        let cfg = PanMotionConfig::new(PanMotionAxis::X).snap_x(vec![0.0, 120.0]);
        for (phase, tx) in [(PanPhase::Began, 0.0), (PanPhase::Changed, 110.0), (PanPhase::Ended, 110.0)] {
            e.apply_pan_sample(pan(card, phase, tx, 0.0), &cfg);
        }
        let move_down = |e: &mut MotionEngine, from: f32, to: f32| {
            let inverted = e.flip_from_pose(card, (0.0, from, 50.0, 50.0), (0.0, to, 50.0, 50.0));
            e.start_flip(card, inverted, SpringConfig::snappy());
        };
        // Once while it still flies to its detent, once at rest, and once during the last move.
        e.step(1.0 / 60.0);
        move_down(&mut e, 0.0, 40.0);
        assert_eq!(settle(&mut e, card), (120.0, 0.0));
        move_down(&mut e, 40.0, 0.0);
        let shown = e.step(1.0 / 60.0).frames()[0];
        assert!((shown.translate_x - 120.0).abs() < 0.01 && shown.translate_y > 20.0, "{shown:?}");
        move_down(&mut e, 0.0, 80.0);
        assert_eq!(settle(&mut e, card), (120.0, 0.0));
    }

    #[test]
    fn a_free_release_past_the_bound_returns_to_it_under_reduced_motion() {
        let mut e = MotionEngine::new();
        e.set_system_reduce_motion(true);
        let card = node(1);
        let cfg = PanMotionConfig::new(PanMotionAxis::X).bounds_x(0.0, 100.0).release(ReleasePhysics::Decay(0.998));
        for (phase, tx) in [(PanPhase::Began, 0.0), (PanPhase::Changed, 200.0), (PanPhase::Ended, 200.0)] {
            e.apply_pan_sample(pan(card, phase, tx, 0.0), &cfg);
        }
        assert_eq!(settle(&mut e, card).0, 100.0);
    }

    #[test]
    fn a_destroyed_node_leaves_no_pose_for_a_recycled_id() {
        let mut e = MotionEngine::new();
        let card = node(1);
        e.set_channel_immediate(card, Channel::TranslateX, 80.0);
        e.step(1.0 / 60.0);
        assert_eq!(e.pose(card).map(|p| p.translate_x), Some(80.0));
        e.stop_node(card);
        assert!(e.pose(card).is_none());
        e.set_channel_immediate(card, Channel::TranslateX, 80.0);
        e.step(1.0 / 60.0);
        e.clear();
        assert!(e.pose(card).is_none());
    }

    #[test]
    fn a_rebuild_leaves_no_old_pose_on_a_reissued_id() {
        let mut e = MotionEngine::new();
        let (moved, gone, departed) = (node(1), node(2), node(3));
        let ghost = crate::id::node_id_from_u64((1 << 32) | 0x8000_0000);
        for id in [moved, gone, departed] {
            e.set_channel_immediate(id, Channel::TranslateX, 80.0);
        }
        e.step(1.0 / 60.0);
        e.start_scalar(moved, Channel::TranslateY, 40.0, 0.0, 0.0, Driver::Spring(SpringConfig::snappy()), MotionPriority::Standard);

        // The moving node comes back as id 2, which used to be another node.
        e.rekey(|id| match id {
            id if id == moved => Some(gone),
            id if id == departed => Some(ghost),
            _ => None,
        });
        assert!(e.pose(moved).is_none() && e.pose(departed).is_none());
        let fresh = e.pose(gone).expect("still animating");
        assert_eq!((fresh.translate_x, fresh.translate_y), (0.0, 40.0), "a fresh view shows only its live track");
        assert_eq!(e.pose(ghost).map(|p| p.translate_x), Some(80.0), "a retained view kept its offset");
    }

    #[test]
    fn a_pan_release_springs_to_the_nearest_detent_carrying_velocity() {
        let mut e = MotionEngine::new();
        let sheet = node(2);
        let cfg = PanMotionConfig::new(PanMotionAxis::Y).snap_y(vec![0.0, 300.0]);
        e.apply_pan_sample(
            PanSample { node: sheet, phase: PanPhase::Changed, tx: 0.0, ty: 220.0, vx: 0.0, vy: 900.0 },
            &cfg,
        );
        e.apply_pan_sample(
            PanSample { node: sheet, phase: PanPhase::Ended, tx: 0.0, ty: 220.0, vx: 0.0, vy: 900.0 },
            &cfg,
        );
        assert_eq!(e.active_tracks(), 1, "the release left exactly one flying track");
        // Settle the spring and confirm it landed on the far detent, not back at the origin.
        let mut last = 0.0;
        for _ in 0..600 {
            let batch = e.step(1.0 / 60.0);
            if let Some(f) = batch.frames().iter().find(|f| f.node == sheet) {
                last = f.translate_y;
            }
            if e.is_idle() {
                break;
            }
        }
        assert!(e.is_idle(), "the spring settled");
        assert!((last - 300.0).abs() < 1.0, "landed on the nearest detent, got {last}");
    }

    #[test]
    fn touching_a_flying_card_catches_it_where_it_is() {
        let mut e = MotionEngine::new();
        let card = node(3);
        let cfg = PanMotionConfig::new(PanMotionAxis::X);
        e.start_scalar(
            card,
            Channel::TranslateX,
            200.0,
            0.0,
            0.0,
            Driver::Spring(SpringConfig::default()),
            MotionPriority::HighImpact,
        );
        for _ in 0..5 {
            let _ = e.step(1.0 / 60.0);
        }
        assert_eq!(e.active_tracks(), 1, "the card is mid-flight");

        e.apply_pan_sample(
            PanSample { node: card, phase: PanPhase::Began, tx: 0.0, ty: 0.0, vx: 0.0, vy: 0.0 },
            &cfg,
        );
        assert_eq!(e.active_tracks(), 0, "touch-down cancelled the flight instead of fighting it");
    }

    #[test]
    fn a_scroll_offset_drives_the_bound_targets_channels() {
        let mut e = MotionEngine::new();
        let header = node(4);
        let binding = ScrollMotionBinding::new(
            header,
            crate::node::ScrollAxis::Vertical,
            vec![ScrollStop::new(Channel::Opacity, vec![0.0, 100.0], vec![1.0, 0.0])],
        );
        // The X offset is ignored on a vertical binding.
        e.apply_scroll_offset(&binding, 999.0, 50.0);
        let batch = e.step(1.0 / 60.0);
        let frame = batch.frames().iter().find(|f| f.node == header).expect("the target was driven");
        assert!((frame.opacity - 0.5).abs() < 1e-4, "half-collapsed, got {}", frame.opacity);
    }

    #[test]
    fn a_container_drives_every_target_bound_to_it() {
        let _ = drain_requests();
        let (list, header, bar) = (node(1), node(2), node(3));
        let vertical = crate::node::ScrollAxis::Vertical;
        let moves = |target, channel, to| {
            ScrollMotionBinding::new(target, vertical, vec![ScrollStop::new(channel, vec![0.0, 100.0], vec![0.0, to])])
        };
        // The header asks twice for one channel: the second time counts.
        for binding in [
            moves(header, Channel::TranslateY, 10.0),
            moves(bar, Channel::Opacity, 1.0),
            moves(header, Channel::TranslateY, 40.0),
            moves(header, Channel::RotateDeg, 8.0),
        ] {
            request(MotionRequest::ScrollMotion { node: list, binding });
        }
        request(MotionRequest::ScrollMotion { node: bar, binding: moves(list, Channel::Opacity, 1.0) });
        // A host keeps one binding per container, so this is all it will ever have.
        let requests = drain_requests();
        assert_eq!(requests.len(), 2, "one for each container: {requests:?}");
        let MotionRequest::ScrollMotion { node: container, binding } = &requests[0] else { panic!("{requests:?}") };
        assert_eq!(*container, list);

        let mut e = MotionEngine::new();
        e.apply_scroll_offset(binding, 0.0, 50.0);
        e.step(1.0 / 60.0);
        let shown = |node| *e.pose(node).expect("it was driven");
        assert_eq!((shown(header).translate_y, shown(header).rotate_deg), (20.0, 4.0));
        assert_eq!(shown(bar).opacity, 0.5);
    }

    #[test]
    fn reduced_motion_stills_what_a_scroll_moves_for_looks_alone() {
        let (picture, pinned) = (node(2), node(3));
        let follows = |target| {
            let stops = |channel| ScrollStop::new(channel, vec![0.0, 100.0], vec![0.0, 100.0]);
            let fade = ScrollStop::new(Channel::Opacity, vec![0.0, 100.0], vec![1.0, 0.0]);
            ScrollMotionBinding::new(target, crate::node::ScrollAxis::Vertical, vec![stops(Channel::TranslateY), fade])
        };
        let mut binding = follows(picture).decorative();
        binding.absorb(follows(pinned));
        for reduced in [false, true] {
            let mut e = MotionEngine::new();
            e.set_system_reduce_motion(reduced);
            e.apply_scroll_offset(&binding, 0.0, 50.0);
            e.step(1.0 / 60.0);
            let at = |node| e.pose(node).map(|pose| (pose.translate_y, pose.opacity));
            assert_eq!(at(picture), Some((if reduced { 0.0 } else { 50.0 }, 0.5)));
            assert_eq!(at(pinned), Some((50.0, 0.5)), "a bar that is moved to stay in place must stay in place");
        }
    }

    #[test]
    fn stop_node_drops_every_track_for_a_destroyed_view() {
        let mut e = MotionEngine::new();
        let doomed = node(1);
        let other = node(2);
        let spring = Driver::Spring(SpringConfig::default());
        e.start_scalar(doomed, Channel::TranslateX, 0.0, 0.0, 10.0, spring.clone(), MotionPriority::Standard);
        e.start_scalar(doomed, Channel::Opacity, 1.0, 0.0, 0.0, spring.clone(), MotionPriority::Standard);
        e.start_scalar(other, Channel::TranslateY, 0.0, 0.0, 10.0, spring.clone(), MotionPriority::Standard);
        e.set_channel_immediate(doomed, Channel::TranslateY, 4.0);
        assert_eq!(e.active_tracks(), 3);

        assert_eq!(e.stop_node(doomed), 2, "both of the doomed node's tracks stop");
        assert_eq!(e.active_tracks(), 1, "an unrelated node keeps animating");

        // Nothing is emitted for the destroyed node any more, including its pending immediate.
        let batch = e.step(1.0 / 60.0);
        assert!(batch.frames().iter().all(|f| f.node == other), "only the survivor is driven");
    }

    #[test]
    fn stop_node_discards_a_ghost_rather_than_reporting_it_complete() {
        let mut e = MotionEngine::new();
        let departed = node(9);
        let ghost = GhostId(departed);
        e.start_exit(
            ghost,
            Channel::Opacity,
            1.0,
            0.0,
            0.0,
            Driver::Timing(Timing::new(1.0, Curve::linear())),
            MotionPriority::Standard,
        );
        assert!(e.ghost_active(ghost));

        assert_eq!(e.stop_node(departed), 1);
        assert!(!e.ghost_active(ghost));
        e.step(1.0 / 60.0);
        assert!(
            e.take_completed_exits().is_empty(),
            "a torn-down ghost must not also be reported for release"
        );
    }

    #[test]
    fn stop_channel_interrupts_midflight_preserving_position() {
        let mut e = MotionEngine::new();
        let id = e.start_scalar(node(1), Channel::TranslateX, 0.0, 0.0, 200.0, Driver::Spring(SpringConfig::gentle()), MotionPriority::HighImpact);
        for _ in 0..15 {
            e.step(1.0 / 120.0);
        }
        let live = e.value_of(id).unwrap();
        assert!(live > 1.0 && live < 199.0, "mid-flight, got {live}");
        let stopped_at = e.stop_channel(node(1), Channel::TranslateX);
        assert_eq!(stopped_at, Some(live), "stop returns the live value");
        assert!(!e.is_active(id), "track stopped");
        assert!(e.is_idle(), "no track left running after interrupt");
    }

    #[test]
    fn set_channel_immediate_overrides_and_keeps_clock_alive() {
        let mut e = MotionEngine::new();
        // A drag offset with no track: the engine is non-idle for the frame and emits it.
        e.set_channel_immediate(node(5), Channel::TranslateX, 42.0);
        assert!(!e.is_idle(), "pending immediate keeps the clock alive");
        let batch = e.step(1.0 / 120.0);
        let f = batch.frames().iter().find(|f| f.node == node(5)).expect("frame");
        assert!(f.has(Channel::TranslateX) && (f.translate_x - 42.0).abs() < 1e-4);
        // One-shot: after the step the engine is idle again.
        assert!(e.is_idle());
    }

    #[test]
    fn immediate_drag_wins_over_settling_track_same_frame() {
        let mut e = MotionEngine::new();
        e.start_scalar(node(9), Channel::TranslateX, 0.0, 0.0, 300.0, Driver::Spring(SpringConfig::gentle()), MotionPriority::HighImpact);
        e.set_channel_immediate(node(9), Channel::TranslateX, 7.0);
        let batch = e.step(1.0 / 120.0);
        let f = batch.frames().iter().find(|f| f.node == node(9)).unwrap();
        assert!((f.translate_x - 7.0).abs() < 1e-4, "drag immediate overrides the spring, got {}", f.translate_x);
    }

    #[test]
    fn pan_release_from_config_decay_and_snap() {
        // No snap, bounded -> clamped decay carrying velocity.
        let cfg = PanMotionConfig::new(PanMotionAxis::Y).bounds_y(-80.0, 80.0).release(ReleasePhysics::Decay(DECELERATION_NORMAL));
        assert!(cfg.axis.has_y() && !cfg.axis.has_x());
        match pan_release(2000.0, None, cfg.bounds_y) {
            Driver::Decay(d) => {
                assert_eq!(d.initial_velocity, 2000.0);
                assert_eq!((d.min, d.max), (Some(-80.0), Some(80.0)));
            }
            other => panic!("expected decay, got {other:?}"),
        }
        // Snap point -> velocity-seeded spring.
        match pan_release(-1200.0, Some(0.0), None) {
            Driver::Spring(c) => assert_eq!(c.initial_velocity, -1200.0),
            other => panic!("expected spring, got {other:?}"),
        }
    }

    #[test]
    fn scroll_stop_interpolates_clamped() {
        // Collapsing header: scale 1.0 -> 0.6 over the first 120pt of scroll, clamped past.
        let s = ScrollStop::new(Channel::ScaleY, vec![0.0, 120.0], vec![1.0, 0.6]);
        assert!((s.resolve(0.0) - 1.0).abs() < 1e-4);
        assert!((s.resolve(60.0) - 0.8).abs() < 1e-4);
        assert!((s.resolve(120.0) - 0.6).abs() < 1e-4);
        assert!((s.resolve(500.0) - 0.6).abs() < 1e-4, "clamped past the last stop");
        assert!((s.resolve(-50.0) - 1.0).abs() < 1e-4, "clamped before the first stop");
    }

    #[test]
    fn motion_request_queue_enqueue_and_drain() {
        assert_eq!(pending_requests(), 0);
        request(MotionRequest::Enter { node: node(1), preset: Preset::FadeIn });
        request(MotionRequest::Exit { node: node(2), preset: Preset::FadeOut });
        request(MotionRequest::LayoutTransition { node: node(3), spring: SpringConfig::gentle() });
        assert_eq!(pending_requests(), 3);
        let drained = drain_requests();
        assert_eq!(drained.len(), 3);
        assert_eq!(pending_requests(), 0, "drain empties the queue");
        assert!(matches!(drained[1], MotionRequest::Exit { .. }));
    }

    #[test]
    fn a_small_scale_or_fade_animates_instead_of_jumping() {
        for (channel, from, to) in [(Channel::ScaleY, 0.92, 1.0), (Channel::Opacity, 0.92, 1.0), (Channel::ScaleX, 1.4, 1.0)] {
            let mut e = MotionEngine::new();
            let card = node(1);
            e.start_scalar(card, channel, from, 0.0, to, Driver::Spring(SpringConfig::snappy()), MotionPriority::Standard);
            let (mut last, mut largest) = (from, 0.0_f32);
            let mut frames = 0;
            while !e.is_idle() && frames < 600 {
                let shown = e.step(1.0 / 60.0).frames().iter().find(|f| f.node == card).map_or(last, |f| f.value(channel));
                largest = largest.max((shown - last).abs());
                last = shown;
                frames += 1;
            }
            assert!(frames > 10 && frames < 120, "{channel:?} took {frames} frames");
            assert!(largest < (to - from).abs() * 0.3, "{channel:?} jumped by {largest}");
            assert_eq!(last, to);
        }
    }

    #[test]
    fn spring_settles_at_target_from_rest() {
        let mut e = MotionEngine::new();
        let id = e.start_scalar(node(1), Channel::TranslateX, 0.0, 0.0, 100.0, Driver::Spring(SpringConfig::snappy()), MotionPriority::Standard);
        let mut last = 0.0;
        for _ in 0..600 {
            e.step(1.0 / 120.0);
            if let Some(v) = e.value_of(id) {
                last = v;
            }
            if e.is_idle() {
                break;
            }
        }
        assert!(e.is_idle(), "spring should settle");
        assert!((last - 100.0).abs() < 0.5, "settled near target, got {last}");
    }

    #[test]
    fn spring_preserves_velocity_on_midflight_retarget() {
        let mut e = MotionEngine::new();
        let id = e.start_scalar(node(1), Channel::TranslateX, 0.0, 0.0, 100.0, Driver::Spring(SpringConfig::gentle()), MotionPriority::HighImpact);
        // Fly partway and capture velocity.
        for _ in 0..12 {
            e.step(1.0 / 120.0);
        }
        let mid_v = {
            let t = &e.tracks[id.index as usize];
            assert!(t.value > 1.0 && t.value < 99.0, "should be mid-flight, got {}", t.value);
            t.velocity
        };
        assert!(mid_v > 1.0, "should be moving, v={mid_v}");
        let live = e.value_of(id).unwrap();
        // Retarget from the live value; the new spring must inherit the live velocity, not zero.
        let id2 = e.start_scalar(node(1), Channel::TranslateX, live, mid_v, 200.0, Driver::Spring(SpringConfig::gentle()), MotionPriority::HighImpact);
        e.stop(id);
        let seeded_v = e.tracks[id2.index as usize].velocity;
        assert!((seeded_v - mid_v).abs() < 1e-3, "retarget inherited velocity {seeded_v} != {mid_v}");
    }

    #[test]
    fn decay_rubber_bands_and_settles_at_bound() {
        let mut e = MotionEngine::new();
        // Fling hard toward +x with an upper bound; it must overshoot then settle AT the bound.
        let id = e.start_scalar(node(7), Channel::TranslateX, 0.0, 0.0, 0.0, Driver::Decay(Decay::new(4000.0).clamped(-50.0, 300.0)), MotionPriority::HighImpact);
        let mut max_seen = 0.0f32;
        let mut last = 0.0f32;
        for _ in 0..1200 {
            e.step(1.0 / 120.0);
            if let Some(v) = e.value_of(id) {
                max_seen = max_seen.max(v);
                last = v;
            }
            if e.is_idle() {
                break;
            }
        }
        assert!(e.is_idle(), "decay should settle");
        assert!(max_seen >= 300.0, "should reach/overshoot the bound, max={max_seen}");
        assert!((last - 300.0).abs() < 2.0, "should settle at the bound, got {last}");
    }

    #[test]
    fn decay_without_bounds_stops_from_friction() {
        let mut e = MotionEngine::new();
        let id = e.start_scalar(node(8), Channel::TranslateY, 0.0, 0.0, 0.0, Driver::Decay(Decay::new(2000.0)), MotionPriority::Standard);
        for _ in 0..3000 {
            e.step(1.0 / 120.0);
            if e.is_idle() {
                break;
            }
        }
        assert!(e.is_idle(), "friction should stop the fling");
        assert!(!e.is_active(id));
    }

    #[test]
    fn multi_stop_interpolation_all_extrapolate_modes() {
        let xs = [0.0, 100.0, 200.0];
        let ys = [0.0, 50.0, 0.0];
        // Interior.
        assert!((DerivedMotion::interpolate(50.0, &xs, &ys, Extrapolate::Clamp) - 25.0).abs() < 1e-4);
        assert!((DerivedMotion::interpolate(150.0, &xs, &ys, Extrapolate::Clamp) - 25.0).abs() < 1e-4);
        assert!((DerivedMotion::interpolate(100.0, &xs, &ys, Extrapolate::Clamp) - 50.0).abs() < 1e-4);
        // Below first.
        assert!((DerivedMotion::interpolate(-100.0, &xs, &ys, Extrapolate::Clamp) - 0.0).abs() < 1e-4);
        assert!((DerivedMotion::interpolate(-100.0, &xs, &ys, Extrapolate::Identity) + 100.0).abs() < 1e-4);
        assert!((DerivedMotion::interpolate(-100.0, &xs, &ys, Extrapolate::Extend) + 50.0).abs() < 1e-4);
        // Above last (last segment slope is -0.5/unit: from (100,50) to (200,0)).
        assert!((DerivedMotion::interpolate(300.0, &xs, &ys, Extrapolate::Clamp) - 0.0).abs() < 1e-4);
        assert!((DerivedMotion::interpolate(300.0, &xs, &ys, Extrapolate::Extend) + 50.0).abs() < 1e-4);
    }

    #[test]
    fn timing_follows_curve_and_lands() {
        let mut e = MotionEngine::new();
        let id = e.start_scalar(node(3), Channel::Opacity, 0.0, 0.0, 1.0, Driver::Timing(Timing::new(0.5, Curve::linear())), MotionPriority::Standard);
        // Halfway through a linear 0.5s timing => ~0.5.
        for _ in 0..30 {
            e.step(1.0 / 120.0);
        }
        let v = e.value_of(id).unwrap();
        assert!((v - 0.5).abs() < 0.05, "linear halfway ~0.5, got {v}");
        for _ in 0..40 {
            e.step(1.0 / 120.0);
        }
        assert!(e.is_idle());
    }

    #[test]
    fn sequence_runs_segments_in_order() {
        let mut e = MotionEngine::new();
        let seq = Driver::Sequence(vec![
            (50.0, Driver::Timing(Timing::new(0.2, Curve::linear()))),
            (10.0, Driver::Timing(Timing::new(0.2, Curve::linear()))),
        ]);
        let id = e.start_scalar(node(4), Channel::TranslateX, 0.0, 0.0, 10.0, seq, MotionPriority::Standard);
        for _ in 0..200 {
            e.step(1.0 / 120.0);
            if e.is_idle() {
                break;
            }
        }
        assert!(e.is_idle(), "sequence should complete");
        // Final value should be the last segment's target (10), not the first (50).
        assert!(!e.is_active(id));
    }

    #[test]
    fn repeat_finite_with_auto_reverse_completes() {
        let mut e = MotionEngine::new();
        let rep = Driver::Repeat {
            count: RepeatCount::Finite(2),
            auto_reverse: true,
            inner: Box::new(Driver::Timing(Timing::new(0.1, Curve::linear()))),
        };
        let id = e.start_scalar(node(5), Channel::ScaleX, 1.0, 0.0, 1.2, rep, MotionPriority::Standard);
        let mut steps = 0;
        for _ in 0..400 {
            e.step(1.0 / 120.0);
            steps += 1;
            if e.is_idle() {
                break;
            }
        }
        assert!(e.is_idle(), "finite repeat should end after {steps} steps");
        assert!(!e.is_active(id));
    }

    #[test]
    fn repeat_infinite_never_settles() {
        let mut e = MotionEngine::new();
        let rep = Driver::Repeat {
            count: RepeatCount::Infinite,
            auto_reverse: false,
            inner: Box::new(Driver::Timing(Timing::new(0.1, Curve::linear()))),
        };
        e.start_scalar(node(6), Channel::RotateDeg, 0.0, 0.0, 360.0, rep, MotionPriority::Standard);
        for _ in 0..1000 {
            e.step(1.0 / 120.0);
        }
        assert!(!e.is_idle(), "infinite repeat keeps the clock running");
    }

    #[test]
    fn reduce_motion_collapses_to_instant_settle() {
        let mut e = MotionEngine::new();
        e.set_reduce_policy(ReduceMotionPolicy::Always);
        let id = e.start_scalar(node(9), Channel::TranslateX, 0.0, 0.0, 250.0, Driver::Spring(SpringConfig::bouncy()), MotionPriority::HighImpact);
        let batch = e.step(1.0 / 120.0);
        assert_eq!(batch.len(), 1);
        let v = batch.frames()[0].translate_x;
        assert!((v - 250.0).abs() < 1e-3, "reduced motion lands immediately, got {v}");
        assert!(e.is_idle(), "reduced track settles in one step");
        assert!(!e.is_active(id));
    }

    #[test]
    fn turning_reduce_motion_on_lands_what_is_already_moving() {
        let mut e = MotionEngine::new();
        let ghost = GhostId(node(7));
        e.start_scalar(node(9), Channel::TranslateX, 0.0, 0.0, 250.0, Driver::Spring(SpringConfig::bouncy()), MotionPriority::HighImpact);
        e.start_exit(ghost, Channel::Opacity, 1.0, 0.0, 0.0, Driver::Timing(Timing::new(0.3, Curve::linear())), MotionPriority::Standard);
        e.step(1.0 / 120.0);
        assert!(!e.is_idle());
        e.set_system_reduce_motion(true);
        let batch = e.step(1.0 / 120.0);
        assert!((batch.frames()[0].translate_x - 250.0).abs() < 1e-3);
        // What leaves fades instead, and is gone within a fifth of a second.
        assert_eq!(e.take_completed_exits(), []);
        for _ in 0..24 {
            e.step(1.0 / 120.0);
        }
        assert_eq!(e.take_completed_exits(), vec![ghost]);
        assert!(e.is_idle());
    }

    #[test]
    fn color_interpolates_in_linear_space() {
        let mut e = MotionEngine::new();
        let from = MotionColor::from_srgb_u32(0x000000FF);
        let to = MotionColor::from_srgb_u32(0xFFFFFFFF);
        e.start_color(node(10), from, to, Driver::Timing(Timing::new(0.3, Curve::linear())), MotionPriority::Standard);
        let mut last = 0u32;
        for _ in 0..60 {
            let b = e.step(1.0 / 120.0);
            if let Some(f) = b.frames().first() {
                assert!(f.has_color());
                last = f.color_rgba;
            }
            if e.is_idle() {
                break;
            }
        }
        assert!(e.is_idle());
        assert_eq!(last & 0xFF, 0xFF, "alpha preserved");
        assert!((last >> 24) & 0xFF > 0xF0, "lands near white");
    }

    #[test]
    fn idle_engine_steps_without_allocating_and_pauses() {
        let mut e = MotionEngine::new();
        assert!(e.is_idle());
        assert_eq!(e.frame_rate_hint(), FrameRateHint::Idle);
        let b = e.step(1.0 / 120.0);
        assert!(b.is_empty());
    }

    #[test]
    fn frame_rate_hint_tracks_highest_priority() {
        let mut e = MotionEngine::new();
        e.start_scalar(node(1), Channel::Opacity, 0.0, 0.0, 1.0, Driver::Timing(Timing::new(1.0, Curve::linear())), MotionPriority::Standard);
        assert_eq!(e.frame_rate_hint(), FrameRateHint::Standard);
        e.start_scalar(node(2), Channel::TranslateY, 0.0, 0.0, 10.0, Driver::Spring(SpringConfig::sheet()), MotionPriority::HighImpact);
        assert_eq!(e.frame_rate_hint(), FrameRateHint::HighImpact);
    }

    #[test]
    fn batch_capacity_is_reused_across_steps() {
        let mut e = MotionEngine::new();
        for i in 0..8 {
            e.start_scalar(node(i), Channel::TranslateX, 0.0, 0.0, 100.0, Driver::Spring(SpringConfig::gentle()), MotionPriority::Standard);
        }
        e.step(1.0 / 120.0);
        let cap = e.batch.frames.capacity();
        assert!(cap >= 8);
        for _ in 0..50 {
            e.step(1.0 / 120.0);
            assert!(e.batch.frames.capacity() <= cap, "batch must not reallocate once warmed");
        }
    }

    #[test]
    fn free_list_reuses_slots_no_unbounded_growth() {
        let mut e = MotionEngine::new();
        for _ in 0..20 {
            let id = e.start_scalar(node(1), Channel::Opacity, 0.0, 0.0, 1.0, Driver::Timing(Timing::new(0.05, Curve::linear())), MotionPriority::Standard);
            for _ in 0..20 {
                e.step(1.0 / 120.0);
                if !e.is_active(id) {
                    break;
                }
            }
        }
        assert!(e.is_idle());
        assert!(e.tracks.len() <= 2, "settled slots should be recycled, arena={}", e.tracks.len());
    }

    #[test]
    fn an_immediate_value_takes_the_channel_over_for_good() {
        let mut e = MotionEngine::new();
        let header = node(1);
        e.start_scalar(
            header,
            Channel::Opacity,
            0.0,
            0.0,
            1.0,
            Driver::Spring(SpringConfig::gentle()),
            MotionPriority::Standard,
        );
        e.step(1.0 / 60.0);
        e.set_channel_immediate(header, Channel::Opacity, 0.25);
        for _ in 0..60 {
            e.step(1.0 / 60.0);
        }
        assert_eq!(
            e.pose(header).map(|p| p.opacity),
            Some(0.25),
            "the entrance took the channel back"
        );
        assert!(e.is_idle());
    }

    #[test]
    fn a_spring_launches_at_its_own_velocity() {
        let spring = SpringConfig::snappy().with_velocity(900.0);
        for driver in [
            Driver::Spring(spring),
            Driver::Delay {
                secs: 0.0,
                inner: Box::new(Driver::Spring(spring)),
            },
        ] {
            let mut e = MotionEngine::new();
            // Already at its target, so only the velocity can move it.
            e.start_scalar(
                node(1),
                Channel::TranslateX,
                0.0,
                0.0,
                0.0,
                driver,
                MotionPriority::Standard,
            );
            let x = e.step(1.0 / 120.0).frames()[0].translate_x;
            assert!(x > 3.0, "the launch velocity was dropped, moved {x}");
        }
        // A live velocity wins over it.
        let mut e = MotionEngine::new();
        e.start_scalar(
            node(1),
            Channel::TranslateX,
            0.0,
            -900.0,
            0.0,
            Driver::Spring(spring),
            MotionPriority::Standard,
        );
        assert!(e.step(1.0 / 120.0).frames()[0].translate_x < -3.0);
    }

    #[test]
    fn a_layout_move_launches_only_the_axis_that_moved() {
        let mut e = MotionEngine::new();
        let inverted = MotionTransform {
            translate_x: -100.0,
            ..MotionTransform::identity()
        };
        e.start_flip(
            node(1),
            inverted,
            SpringConfig::snappy().with_velocity(900.0),
        );
        let first = e.step(1.0 / 120.0).frames()[0];
        assert!(
            first.translate_x > -95.0,
            "the launch velocity was dropped, at {}",
            first.translate_x
        );
        assert_eq!(
            (first.translate_y, first.scale_x, first.scale_y),
            (0.0, 1.0, 1.0)
        );
    }

    #[test]
    fn a_timed_sequence_segment_keeps_its_duration() {
        let mut e = MotionEngine::new();
        let linear = |to: f32| (to, Driver::Timing(Timing::new(0.2, Curve::linear())));
        let sequence = Driver::Sequence(vec![linear(50.0), linear(10.0)]);
        let id = e.start_scalar(
            node(1),
            Channel::TranslateX,
            0.0,
            0.0,
            10.0,
            sequence,
            MotionPriority::Standard,
        );
        for _ in 0..12 {
            e.step(1.0 / 120.0);
        }
        let half = e.value_of(id).expect("still running");
        assert!(
            (half - 25.0).abs() < 0.5,
            "halfway through the first segment, got {half}"
        );
    }

    #[test]
    fn a_second_color_replaces_the_first() {
        let mut e = MotionEngine::new();
        let card = node(1);
        let color = MotionColor::from_srgb_u32;
        let fade = |secs: f32| Driver::Timing(Timing::new(secs, Curve::linear()));
        // Frees the first slot, so the second color is stepped before the one it replaces.
        let gone = e.start_scalar(
            node(2),
            Channel::Opacity,
            0.0,
            0.0,
            1.0,
            fade(1.0),
            MotionPriority::Standard,
        );
        e.start_color(
            card,
            color(0x0000_00FF),
            color(0xFF00_00FF),
            fade(0.2),
            MotionPriority::Standard,
        );
        e.stop(gone);
        e.start_color(
            card,
            color(0x0000_00FF),
            color(0x0000_FFFF),
            fade(0.2),
            MotionPriority::Standard,
        );
        assert_eq!(e.active_tracks(), 1);
        settle(&mut e, card);
        assert_eq!(e.pose(card).map(|p| p.color_rgba), Some(0x0000_FFFF));
    }

    #[test]
    fn a_repeated_spring_starts_over_when_it_does_not_reverse() {
        let mut e = MotionEngine::new();
        let pulse = Driver::Repeat {
            count: RepeatCount::Finite(2),
            auto_reverse: false,
            inner: Box::new(Driver::Spring(SpringConfig::snappy())),
        };
        let id = e.start_scalar(
            node(1),
            Channel::TranslateX,
            0.0,
            0.0,
            100.0,
            pulse,
            MotionPriority::Standard,
        );
        let mut restarts = 0;
        let mut last = 0.0;
        for _ in 0..1200 {
            e.step(1.0 / 60.0);
            let Some(value) = e.value_of(id) else { break };
            restarts += i32::from(value < last - 50.0);
            last = value;
        }
        assert!(e.is_idle(), "both plays finished");
        assert_eq!(restarts, 1, "the second play never moved");
        assert_eq!(e.pose(node(1)).map(|p| p.translate_x), Some(100.0));
    }

    #[test]
    fn stopping_an_exit_still_releases_its_ghost() {
        let mut e = MotionEngine::new();
        let ghost = GhostId(node(1));
        let id = e.start_exit(
            ghost,
            Channel::Opacity,
            1.0,
            0.0,
            0.0,
            Driver::Spring(SpringConfig::gentle()),
            MotionPriority::Standard,
        );
        e.step(1.0 / 60.0);
        e.stop(id);
        assert!(!e.ghost_active(ghost));
        assert!(!e.is_idle(), "a frame has to report it");
        assert!(e.step(1.0 / 60.0).is_empty());
        assert!(e.is_idle());
        assert_eq!(e.take_completed_exits(), vec![ghost]);
    }

    #[test]
    fn a_track_handle_does_not_outlive_a_clear() {
        let mut e = MotionEngine::new();
        let start = |e: &mut MotionEngine| {
            e.start_scalar(
                node(1),
                Channel::Opacity,
                0.0,
                0.0,
                1.0,
                Driver::Spring(SpringConfig::gentle()),
                MotionPriority::Standard,
            )
        };
        let old = start(&mut e);
        e.clear();
        assert!(e.is_idle());
        let new = start(&mut e);
        assert!(!e.is_active(old));
        e.stop(old);
        assert!(
            e.is_active(new),
            "the old handle stopped an unrelated track"
        );
    }

    #[test]
    fn forcing_reduced_motion_lands_what_is_already_moving() {
        let mut e = MotionEngine::new();
        e.start_scalar(
            node(1),
            Channel::TranslateX,
            0.0,
            0.0,
            250.0,
            Driver::Spring(SpringConfig::bouncy()),
            MotionPriority::HighImpact,
        );
        e.step(1.0 / 120.0);
        e.set_reduce_policy(ReduceMotionPolicy::Always);
        assert_eq!(e.step(1.0 / 120.0).frames()[0].translate_x, 250.0);
        assert!(e.is_idle());
    }

    #[test]
    fn a_very_light_spring_settles_instead_of_diverging() {
        let mut e = MotionEngine::new();
        let light = SpringConfig {
            mass: 0.01,
            ..SpringConfig::snappy()
        };
        e.start_scalar(
            node(1),
            Channel::TranslateX,
            0.0,
            0.0,
            100.0,
            Driver::Spring(light),
            MotionPriority::Standard,
        );
        for _ in 0..240 {
            if let Some(f) = e.step(1.0 / 60.0).frames().first() {
                assert!(f.translate_x.abs() < 300.0, "diverged to {}", f.translate_x);
            }
        }
        assert!(e.is_idle());
        assert_eq!(e.pose(node(1)).map(|p| p.translate_x), Some(100.0));
    }

    #[test]
    fn input_that_is_not_finite_leaves_the_card_where_it_is() {
        let mut e = MotionEngine::new();
        let card = node(1);
        let cfg = PanMotionConfig::new(PanMotionAxis::X);
        e.apply_pan_sample(pan(card, PanPhase::Began, 0.0, 0.0), &cfg);
        e.apply_pan_sample(pan(card, PanPhase::Changed, 40.0, 0.0), &cfg);
        e.apply_pan_sample(pan(card, PanPhase::Changed, f32::NAN, 0.0), &cfg);
        e.step(1.0 / 60.0);
        assert_eq!(e.pose(card).map(|p| p.translate_x), Some(40.0));
        let release = PanSample {
            vx: f32::INFINITY,
            ..pan(card, PanPhase::Ended, f32::NAN, 0.0)
        };
        e.apply_pan_sample(release, &cfg);
        assert!(settle(&mut e, card).0.is_finite());

        let binding = ScrollMotionBinding::new(
            card,
            crate::node::ScrollAxis::Vertical,
            vec![ScrollStop::new(Channel::Opacity, vec![0.0, 100.0], vec![1.0, 0.0])],
        );
        e.apply_scroll_offset(&binding, 0.0, f32::NAN);
        assert!(e.is_idle());
    }

    fn linear(secs: f32) -> Driver {
        Driver::Timing(Timing::new(secs, Curve::linear()))
    }

    /// Where a flight on `driver` from 0 toward `to` is after `frames` frames of 30 ms. The last
    /// value written stays once it has settled.
    fn after(driver: Driver, to: f32, frames: usize) -> f32 {
        let mut e = MotionEngine::new();
        e.start_scalar(node(1), Channel::TranslateX, 0.0, 0.0, to, driver, MotionPriority::Standard);
        for _ in 0..frames {
            e.step(0.03);
        }
        e.pose(node(1)).map_or(0.0, |pose| pose.translate_x)
    }

    #[test]
    fn a_segment_starts_when_the_one_before_it_ends_not_on_the_next_frame() {
        let there_and_back = Driver::Sequence(vec![(50.0, linear(0.1)), (10.0, linear(0.1))]);
        // 0.12 s: a fifth of the second segment.
        let x = after(there_and_back, 10.0, 4);
        assert!((x - 42.0).abs() < 0.1, "at {x}");
    }

    #[test]
    fn a_delay_hands_over_only_the_time_past_it() {
        let x = after(Driver::Delay { secs: 0.1, inner: Box::new(linear(0.1)) }, 100.0, 4);
        assert!((x - 20.0).abs() < 0.1, "at {x}");
    }

    #[test]
    fn a_repeat_keeps_time_however_long_it_runs() {
        let spin = Driver::Repeat { count: RepeatCount::Infinite, auto_reverse: false, inner: Box::new(linear(0.1)) };
        // 60.15 s of 100 ms turns is 601 whole ones and a half.
        let turned = after(spin, 360.0, 2005);
        assert!((turned - 180.0).abs() < 5.0, "drifted to {turned}");
    }

    #[test]
    fn an_endless_repeat_of_something_instant_still_returns() {
        for auto_reverse in [false, true] {
            let nothing = Driver::Repeat { count: RepeatCount::Infinite, auto_reverse, inner: Box::new(linear(0.0)) };
            after(nothing, 100.0, 3);
        }
    }

    #[test]
    fn an_auto_reversing_sequence_plays_its_segments_backwards() {
        let there_and_back = Driver::Sequence(vec![(50.0, linear(0.12)), (10.0, linear(0.12))]);
        let twice = Driver::Repeat { count: RepeatCount::Finite(2), auto_reverse: true, inner: Box::new(there_and_back) };
        let at = |frames| after(twice.clone(), 10.0, frames);
        // 0 -> 50 -> 10, then 10 -> 50 -> 0.
        for (frames, expected) in [(4, 50.0), (8, 10.0), (10, 30.0), (12, 50.0), (14, 25.0), (16, 0.0), (20, 0.0)] {
            assert!((at(frames) - expected).abs() < 0.1, "frame {frames}: {} not {expected}", at(frames));
        }
    }

    #[test]
    fn each_spring_of_a_sequence_launches_at_its_own_velocity() {
        let kick = Driver::Spring(SpringConfig::snappy().with_velocity(900.0));
        // Already where the second segment ends, so only its launch velocity can move it.
        let x = after(Driver::Sequence(vec![(0.0, linear(0.03)), (0.0, kick)]), 0.0, 2);
        assert!(x > 3.0, "the launch velocity was dropped, at {x}");
    }

    #[test]
    fn reduced_motion_rests_where_the_motion_would_have_ended() {
        let repeat = |count, auto_reverse| Driver::Repeat { count, auto_reverse, inner: Box::new(linear(0.2)) };
        for (driver, end) in [
            (repeat(RepeatCount::Finite(2), true), 0.0),
            (repeat(RepeatCount::Finite(3), true), 100.0),
            (repeat(RepeatCount::Finite(2), false), 100.0),
            (repeat(RepeatCount::Infinite, true), 0.0),
            (Driver::Sequence(vec![(40.0, linear(0.1)), (70.0, linear(0.1))]), 70.0),
            (Driver::Delay { secs: 1.0, inner: Box::new(linear(0.1)) }, 100.0),
        ] {
            // Whether it comes on before the motion starts or while it plays.
            for started_reduced in [true, false] {
                let mut e = MotionEngine::new();
                e.set_system_reduce_motion(started_reduced);
                e.start_scalar(node(1), Channel::TranslateX, 0.0, 0.0, 100.0, driver.clone(), MotionPriority::Standard);
                if !started_reduced {
                    e.step(0.05);
                    e.set_system_reduce_motion(true);
                }
                e.step(1.0 / 60.0);
                assert!(e.is_idle(), "{driver:?} kept going");
                assert_eq!(e.pose(node(1)).map(|p| p.translate_x), Some(end), "{driver:?}");
            }
        }
    }

    #[test]
    fn a_new_flight_is_not_written_over_by_an_older_queued_value() {
        let mut e = MotionEngine::new();
        e.set_channel_immediate(node(1), Channel::TranslateX, 40.0);
        let id = e.start_scalar(node(1), Channel::TranslateX, 40.0, 0.0, 0.0, linear(0.1), MotionPriority::Standard);
        let shown = e.step(0.03).frames()[0].translate_x;
        assert_eq!(Some(shown), e.value_of(id), "the queued value was written on top");
    }

    #[test]
    fn a_layout_move_starts_from_a_value_still_queued() {
        let mut e = MotionEngine::new();
        let n = node(1);
        e.set_channel_immediate(n, Channel::TranslateY, 30.0);
        let inverted = e.flip_from_pose(n, (0.0, 0.0, 100.0, 40.0), (0.0, 80.0, 100.0, 40.0));
        assert_eq!(inverted.translate_y, -50.0, "80 down in layout, 30 of it already shown");
        e.start_flip(n, inverted, SpringConfig::snappy());
        let first = e.step(1.0 / 240.0).frames()[0].translate_y;
        assert!((-50.0..-49.0).contains(&first), "started at {first}");
        assert_eq!(settle(&mut e, n).1, 30.0, "and it still rests where the drag or scroll put it");
    }

    #[test]
    fn a_dragged_card_stays_under_the_finger_when_the_layout_moves_it() {
        let n = node(1);
        for bounds in [None, Some((-400.0, 20.0))] {
            let mut config = PanMotionConfig::new(PanMotionAxis::Y);
            config.bounds_y = bounds;
            let mut e = MotionEngine::new();
            e.apply_pan_sample(pan(n, PanPhase::Began, 0.0, 0.0), &config);
            e.apply_pan_sample(pan(n, PanPhase::Changed, 0.0, 50.0), &config);
            e.step(1.0 / 60.0);
            let before = e.pose(n).unwrap().translate_y;
            // Reordering a list drops the held row's slot 60 points lower.
            let inverted = e.flip_from_pose(n, (0.0, 0.0, 100.0, 40.0), (0.0, 60.0, 100.0, 40.0));
            e.start_flip(n, inverted, SpringConfig::snappy());
            for _ in 0..10 {
                e.step(1.0 / 60.0);
            }
            let held = e.pose(n).unwrap().translate_y;
            assert!((held - (before - 60.0)).abs() < 1e-3, "slid from under the finger: {held}");
            e.apply_pan_sample(pan(n, PanPhase::Changed, 0.0, 55.0), &config);
            e.step(1.0 / 60.0);
            let moved = e.pose(n).unwrap().translate_y;
            assert!((moved - (held + 5.0)).abs() < 1e-3, "the next move jumped from {held} to {moved}");
            e.apply_pan_sample(pan(n, PanPhase::Ended, 0.0, 55.0), &config);
            assert_eq!(settle(&mut e, n).1, 0.0, "released into its new slot");
        }
    }

    #[test]
    fn a_new_color_goes_on_from_the_one_on_screen() {
        let mut e = MotionEngine::new();
        let (black, white) = (MotionColor::from_srgb_u32(0x0000_00FF), MotionColor::from_srgb_u32(0xFFFF_FFFF));
        e.start_color(node(1), black, white, linear(0.2), MotionPriority::Standard);
        e.step(0.1);
        let shown = e.pose(node(1)).unwrap().color_rgba;
        // The caller names the color the node declares, which is not what is on screen.
        e.start_color(node(1), white, black, linear(0.2), MotionPriority::Standard);
        e.step(0.0);
        assert_eq!(e.pose(node(1)).unwrap().color_rgba, shown);
    }

    #[test]
    fn a_finger_that_rests_keeps_the_panel_fast() {
        let mut e = MotionEngine::new();
        let config = PanMotionConfig::new(PanMotionAxis::X);
        e.apply_pan_sample(pan(node(1), PanPhase::Began, 0.0, 0.0), &config);
        assert_eq!(e.frame_rate_hint(), FrameRateHint::HighImpact);
        e.apply_pan_sample(pan(node(1), PanPhase::Changed, 5.0, 0.0), &config);
        e.step(1.0 / 60.0);
        assert_eq!(e.frame_rate_hint(), FrameRateHint::HighImpact, "between two moves");
        e.apply_pan_sample(pan(node(1), PanPhase::Ended, 5.0, 0.0), &config);
        settle(&mut e, node(1));
        assert_eq!(e.frame_rate_hint(), FrameRateHint::Idle);
    }

    #[test]
    fn a_custom_curve_stays_a_function_of_time() {
        assert_eq!(Curve::custom(-0.5, -0.2, 1.4, 1.3), Curve { x1: 0.0, y1: -0.2, x2: 1.0, y2: 1.3 });
        // Ease-in is behind the clock halfway, ease-out ahead of it.
        assert!(Curve::ease_in().eval(0.5) < 0.4 && Curve::ease_out().eval(0.5) > 0.6);
    }

    #[test]
    fn a_fade_resolves_against_the_nodes_own_opacity() {
        let plan = Preset::ZoomIn(0.8).resolve(100.0, 50.0).with_opacity(0.5);
        let ends = |channel: Channel| {
            plan.tracks
                .iter()
                .find(|t| t.channel == channel)
                .map(|t| (t.from, t.to))
        };
        assert_eq!(ends(Channel::Opacity), Some((0.0, 0.5)));
        assert_eq!(ends(Channel::ScaleX), Some((0.8, 1.0)));
    }
}
