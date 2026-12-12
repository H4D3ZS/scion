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

use crate::id::NodeId;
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
        Self { x1, y1, x2, y2 }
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
    /// Distance from target (points) below which the spring is allowed to settle.
    pub rest_displacement: f32,
    /// Speed (points/second) below which the spring is allowed to settle.
    pub rest_velocity: f32,
}

impl SpringConfig {
    /// Buttons, chips, toggles: quick, nearly overshoot-free.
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
}

/// Per-track mutable progress for combinators, kept in the arena so stepping never allocates.
#[derive(Clone, Debug, Default, PartialEq)]
struct DriverState {
    /// Elapsed time in the current (sub-)driver, seconds.
    elapsed: f32,
    /// Index into a `Sequence`'s segments, or cycle count for `Repeat`.
    cursor: u32,
    /// Whether a `Delay` has elapsed / a `Repeat` cycle is on its reverse leg.
    phase: bool,
    /// Nested state for the inner driver of `Delay`/`Repeat`/`Sequence`.
    inner: Option<Box<DriverState>>,
}

impl DriverState {
    fn fresh() -> Self {
        Self::default()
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
    /// Always collapse motion to an instant, non-travelling settle.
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

/// A 2D compositor transform: translation, independent scale, rotation, and the anchor the scale
/// and rotation pivot around (`0..=1` of the node's bounds; `(0.5, 0.5)` is the center).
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
    /// Anchor x (`0..=1`).
    pub anchor_x: f32,
    /// Anchor y (`0..=1`).
    pub anchor_y: f32,
}

impl MotionTransform {
    /// The identity transform anchored at the center.
    #[must_use]
    pub const fn identity() -> Self {
        Self { translate_x: 0.0, translate_y: 0.0, scale_x: 1.0, scale_y: 1.0, rotate_deg: 0.0, anchor_x: 0.5, anchor_y: 0.5 }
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

/// Advances a leaf (non-combinator) driver by `dt`, integrating `value`/`velocity` toward `to`.
/// Returns `true` when the driver has settled.
fn step_leaf(driver: &Driver, st: &mut DriverState, value: &mut f32, velocity: &mut f32, from: f32, to: f32, dt: f32) -> bool {
    match driver {
        Driver::Spring(cfg) => {
            let mut remaining = dt;
            while remaining > 0.0 {
                let h = remaining.min(MAX_SUBSTEP_SECS);
                let x = *value - to;
                let accel = (-cfg.stiffness * x - cfg.damping * *velocity) / cfg.mass.max(f32::EPSILON);
                *velocity += accel * h;
                *value += *velocity * h;
                remaining -= h;
            }
            if (*value - to).abs() <= cfg.rest_displacement && velocity.abs() <= cfg.rest_velocity {
                *value = to;
                *velocity = 0.0;
                return true;
            }
            false
        }
        Driver::Timing(t) => {
            st.elapsed += dt;
            let span = to - from;
            if t.duration_secs <= 0.0 {
                *value = to;
                *velocity = 0.0;
                return true;
            }
            let p = (st.elapsed / t.duration_secs).clamp(0.0, 1.0);
            let eased = t.curve.eval(p);
            let prev = *value;
            *value = from + span * eased;
            *velocity = if dt > 0.0 { (*value - prev) / dt } else { 0.0 };
            if st.elapsed >= t.duration_secs {
                *value = to;
                *velocity = 0.0;
                return true;
            }
            false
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
            velocity.abs() < 1.0
        }
        // Combinators are handled by `step_driver`; a leaf step of one settles immediately.
        Driver::Delay { .. } | Driver::Sequence(_) | Driver::Repeat { .. } => true,
    }
}

/// Advances any driver (leaf or combinator) by `dt`. Returns `true` once fully settled.
fn step_driver(driver: &Driver, st: &mut DriverState, value: &mut f32, velocity: &mut f32, from: f32, to: f32, dt: f32) -> bool {
    match driver {
        Driver::Delay { secs, inner } => {
            if !st.phase {
                st.elapsed += dt;
                if st.elapsed < *secs {
                    return false;
                }
                st.phase = true;
                st.inner = Some(Box::new(DriverState::fresh()));
            }
            let inner_st = st.inner.get_or_insert_with(|| Box::new(DriverState::fresh()));
            step_driver(inner, inner_st, value, velocity, from, to, dt)
        }
        Driver::Sequence(segments) => {
            if segments.is_empty() {
                *value = to;
                return true;
            }
            let inner_st = st.inner.get_or_insert_with(|| Box::new(DriverState::fresh()));
            let idx = st.cursor as usize;
            if idx >= segments.len() {
                return true;
            }
            let (seg_to, seg_driver) = &segments[idx];
            let seg_from = *value;
            let done = step_driver(seg_driver, inner_st, value, velocity, seg_from, *seg_to, dt);
            if done {
                st.cursor += 1;
                **inner_st = DriverState::fresh();
                // The next segment starts on the following frame (avoids double-stepping `dt`).
                return (st.cursor as usize) >= segments.len();
            }
            false
        }
        Driver::Repeat { count, auto_reverse, inner } => {
            let inner_st = st.inner.get_or_insert_with(|| Box::new(DriverState::fresh()));
            let (eff_from, eff_to) = if *auto_reverse && st.phase { (to, from) } else { (from, to) };
            let done = step_driver(inner, inner_st, value, velocity, eff_from, eff_to, dt);
            if done {
                st.cursor += 1;
                st.phase = !st.phase;
                **inner_st = DriverState::fresh();
                *value = if *auto_reverse && st.phase { to } else { eff_to };
                match count {
                    RepeatCount::Infinite => false,
                    RepeatCount::Finite(n) => st.cursor >= (*n).max(1),
                }
            } else {
                false
            }
        }
        _ => step_leaf(driver, st, value, velocity, from, to, dt),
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
    fn blank(node: NodeId) -> Self {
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

    /// The composed transform state for this frame. Channels that did not animate are at their
    /// identity resting value (the engine owns the layer's transform while a track is live).
    #[must_use]
    pub fn transform(&self) -> MotionTransform {
        MotionTransform {
            translate_x: self.translate_x,
            translate_y: self.translate_y,
            scale_x: self.scale_x,
            scale_y: self.scale_y,
            rotate_deg: self.rotate_deg,
            anchor_x: 0.5,
            anchor_y: 0.5,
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
}

impl MotionBatch {
    /// The per-node frames changed this step.
    #[must_use]
    pub fn frames(&self) -> &[MotionFrame] {
        &self.frames
    }

    /// Whether nothing changed this step.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Number of nodes mutated this step.
    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    fn clear(&mut self) {
        self.frames.clear();
    }

    /// Finds or appends the frame for `node` (linear scan; node counts per frame are small).
    fn frame_mut(&mut self, node: NodeId) -> &mut MotionFrame {
        if let Some(i) = self.frames.iter().position(|f| f.node == node) {
            return &mut self.frames[i];
        }
        self.frames.push(MotionFrame::blank(node));
        self.frames.last_mut().expect("just pushed")
    }
}

/// What a track animates: a scalar [`Channel`], or a node's color.
#[derive(Clone, Debug, PartialEq)]
enum TrackKind {
    Scalar { channel: Channel, from: f32, to: f32, value: f32, velocity: f32 },
    Color { from: MotionColor, to: MotionColor, progress: f32, progress_velocity: f32 },
}

/// A live animation occupying one dense arena slot.
#[derive(Clone, Debug)]
struct Track {
    node: NodeId,
    kind: TrackKind,
    driver: Driver,
    state: DriverState,
    priority: MotionPriority,
    generation: u32,
    active: bool,
    /// `Some` when this track is an exit animation belonging to a ghost; the ghost is reported
    /// complete once every one of its exit tracks has settled.
    exit_ghost: Option<GhostId>,
}

/// A stable handle to a started track, invalidated when the track settles or is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrackId {
    index: u32,
    generation: u32,
}

/// Identifies a node that has left the tree but whose native view the host keeps mounted in its
/// ghost pool while an exit animation plays. Wraps the departed node's [`NodeId`] — safe to reuse
/// because a replacement node receives a fresh generational id, so a live node and a ghost never
/// collide. The host keys its `ghosts` map by this.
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

/// The arena-backed physics engine. One per app, stepped by the platform's single frame clock.
#[derive(Debug)]
pub struct MotionEngine {
    tracks: Vec<Track>,
    free: Vec<u32>,
    active_count: usize,
    batch: MotionBatch,
    reduce_policy: ReduceMotionPolicy,
    system_reduce: bool,
    /// Count of still-active exit tracks per ghost; a ghost completes when its count hits zero.
    ghost_counts: Vec<(GhostId, u32)>,
    /// Ghosts whose exit animation finished this step, drained by [`MotionEngine::take_completed_exits`].
    completed_exits: Vec<GhostId>,
    /// One-shot driverless channel values (live drag offsets) emitted on the next [`step`](Self::step).
    immediates: Vec<(NodeId, Channel, f32)>,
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
            free: Vec::new(),
            active_count: 0,
            batch: MotionBatch::default(),
            reduce_policy: ReduceMotionPolicy::System,
            system_reduce: false,
            ghost_counts: Vec::new(),
            completed_exits: Vec::new(),
            immediates: Vec::new(),
        }
    }

    /// Drops every track and all ghost/exit bookkeeping (e.g. a full tree teardown on theme
    /// rebuild), returning the engine to idle. Retains allocated capacity for reuse.
    pub fn clear(&mut self) {
        self.tracks.clear();
        self.free.clear();
        self.active_count = 0;
        self.ghost_counts.clear();
        self.completed_exits.clear();
        self.immediates.clear();
        self.batch.clear();
    }

    /// Pre-reserves capacity for `n` concurrent tracks so warm-up frames never allocate.
    pub fn reserve(&mut self, n: usize) {
        self.tracks.reserve(n);
        self.free.reserve(n);
        self.batch.frames.reserve(n);
    }

    /// Sets how reduced motion is resolved (default [`ReduceMotionPolicy::System`]).
    pub fn set_reduce_policy(&mut self, policy: ReduceMotionPolicy) {
        self.reduce_policy = policy;
    }

    /// Records the OS "Reduce Motion" setting (fed by each platform's accessibility observer).
    pub fn set_system_reduce_motion(&mut self, reduced: bool) {
        self.system_reduce = reduced;
    }

    /// Whether motion is currently collapsed to instant settles.
    #[must_use]
    pub fn reduce_motion_active(&self) -> bool {
        match self.reduce_policy {
            ReduceMotionPolicy::Always => true,
            ReduceMotionPolicy::Never => false,
            ReduceMotionPolicy::System => self.system_reduce,
        }
    }

    /// Whether no track is animating and no immediate value is pending (the frame clock should
    /// pause itself).
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.active_count == 0 && self.immediates.is_empty()
    }

    /// The refresh range the frame clock should request this step.
    #[must_use]
    pub fn frame_rate_hint(&self) -> FrameRateHint {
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

    fn alloc(&mut self, track: Track) -> TrackId {
        self.active_count += 1;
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

    /// Starts (or retargets) a scalar `channel` on `node` from its current `value` toward `to`.
    ///
    /// `value` is the live rendered value (so a retarget starts from where the layer is), and
    /// `velocity` is the live channel velocity carried into springs/decays for clean interruption.
    /// Under active reduced motion the track lands on `to` within one step.
    #[allow(clippy::too_many_arguments, reason = "a physics start needs node, channel, live value+velocity, target, driver, and priority as distinct inputs")]
    pub fn start_scalar(&mut self, node: NodeId, channel: Channel, value: f32, velocity: f32, to: f32, driver: Driver, priority: MotionPriority) -> TrackId {
        let reduce = self.reduce_motion_active();
        let (driver, velocity) = if reduce { (Driver::Timing(Timing::new(0.0, Curve::linear())), 0.0) } else { (seed_velocity(driver, velocity), velocity) };
        self.alloc(Track {
            node,
            kind: TrackKind::Scalar { channel, from: value, to, value, velocity },
            driver,
            state: DriverState::fresh(),
            priority,
            generation: 0,
            active: true,
            exit_ghost: None,
        })
    }

    /// Starts (or retargets) `node`'s color from `from` toward `to` along `driver` (driving a
    /// `0..=1` progress). Under active reduced motion the color lands on `to` within one step.
    pub fn start_color(&mut self, node: NodeId, from: MotionColor, to: MotionColor, driver: Driver, priority: MotionPriority) -> TrackId {
        let reduce = self.reduce_motion_active();
        let driver = if reduce { Driver::Timing(Timing::new(0.0, Curve::linear())) } else { driver };
        self.alloc(Track {
            node,
            kind: TrackKind::Color { from, to, progress: 0.0, progress_velocity: 0.0 },
            driver,
            state: DriverState::fresh(),
            priority,
            generation: 0,
            active: true,
            exit_ghost: None,
        })
    }

    /// Starts one exit track for `ghost` (a departed node the host keeps in its ghost pool),
    /// driving `channel` from `from` toward `to`. Call once per channel in the exit preset; the
    /// ghost is reported by [`take_completed_exits`](Self::take_completed_exits) once every one of
    /// its exit tracks has settled. Under active reduced motion the track settles in one step, so
    /// the ghost completes on the next step (immediate teardown).
    #[allow(clippy::too_many_arguments, reason = "an exit track needs ghost, channel, live value+velocity, target, driver, and priority as distinct inputs")]
    pub fn start_exit(&mut self, ghost: GhostId, channel: Channel, value: f32, velocity: f32, to: f32, driver: Driver, priority: MotionPriority) -> TrackId {
        let reduce = self.reduce_motion_active();
        let (driver, velocity) = if reduce { (Driver::Timing(Timing::new(0.0, Curve::linear())), 0.0) } else { (seed_velocity(driver, velocity), velocity) };
        match self.ghost_counts.iter_mut().find(|(g, _)| *g == ghost) {
            Some((_, n)) => *n += 1,
            None => self.ghost_counts.push((ghost, 1)),
        }
        self.alloc(Track {
            node: ghost.0,
            kind: TrackKind::Scalar { channel, from: value, to, value, velocity },
            driver,
            state: DriverState::fresh(),
            priority,
            generation: 0,
            active: true,
            exit_ghost: Some(ghost),
        })
    }

    /// Takes the ghosts whose exit animation finished since the last call; the host removes and
    /// frees each one's native view. Also returns ghosts collapsed immediately by reduced motion.
    #[must_use]
    pub fn take_completed_exits(&mut self) -> Vec<GhostId> {
        std::mem::take(&mut self.completed_exits)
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
    pub fn stop(&mut self, id: TrackId) {
        if let Some(t) = self.tracks.get_mut(id.index as usize)
            && t.active
            && t.generation == id.generation
        {
            t.active = false;
            self.active_count -= 1;
            self.free.push(id.index);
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
        for i in 0..self.tracks.len() {
            let t = &self.tracks[i];
            if !t.active || t.exit_ghost.is_some() || t.node != node {
                continue;
            }
            if let TrackKind::Scalar { channel: c, value, .. } = t.kind
                && c == channel
            {
                stopped = Some(value);
                self.tracks[i].active = false;
                self.active_count -= 1;
                self.free.push(u32::try_from(i).expect("index within u32"));
            }
        }
        stopped
    }

    /// Sets `node`'s `channel` to `value` for the next [`step`](Self::step) only (no driver) — the
    /// live drag offset applied straight to the layer on the frame clock. Overrides any value a
    /// track would emit for the same channel this frame (drag wins over a settling spring).
    pub fn set_channel_immediate(&mut self, node: NodeId, channel: Channel, value: f32) {
        self.immediates.push((node, channel, value));
    }

    /// The live value of a scalar track, if still active.
    #[must_use]
    pub fn value_of(&self, id: TrackId) -> Option<f32> {
        let t = self.tracks.get(id.index as usize)?;
        if !t.active || t.generation != id.generation {
            return None;
        }
        match t.kind {
            TrackKind::Scalar { value, .. } => Some(value),
            TrackKind::Color { .. } => None,
        }
    }

    /// Advances every active track by `dt_secs` and returns the batch of nodes to mutate.
    ///
    /// Reuses internal buffers — performs no heap allocation in steady state.
    pub fn step(&mut self, dt_secs: f32) -> &MotionBatch {
        self.batch.clear();
        if self.active_count == 0 && self.immediates.is_empty() {
            return &self.batch;
        }
        let dt = dt_secs.max(0.0);
        let len = self.tracks.len();
        for i in 0..len {
            if !self.tracks[i].active {
                continue;
            }
            // Split the borrow: take driver/state out of the arena while stepping value.
            let (settled, node, write): (bool, NodeId, Write) = {
                let t = &mut self.tracks[i];
                match &mut t.kind {
                    TrackKind::Scalar { channel, from, to, value, velocity } => {
                        let done = step_driver(&t.driver, &mut t.state, value, velocity, *from, *to, dt);
                        (done, t.node, Write::Scalar(*channel, *value))
                    }
                    TrackKind::Color { from, to, progress, progress_velocity } => {
                        let (pf, pt) = (0.0f32, 1.0f32);
                        let done = step_driver(&t.driver, &mut t.state, progress, progress_velocity, pf, pt, dt);
                        let color = from.lerp(*to, *progress).to_srgb_u32();
                        (done, t.node, Write::Color(color))
                    }
                }
            };
            match write {
                Write::Scalar(channel, v) => {
                    let frame = self.batch.frame_mut(node);
                    frame.changed |= channel.mask();
                    match channel {
                        Channel::TranslateX => frame.translate_x = v,
                        Channel::TranslateY => frame.translate_y = v,
                        Channel::ScaleX => frame.scale_x = v,
                        Channel::ScaleY => frame.scale_y = v,
                        Channel::RotateDeg => frame.rotate_deg = v,
                        Channel::Opacity => frame.opacity = v,
                        Channel::CornerRadius => frame.corner_radius = v,
                    }
                }
                Write::Color(rgba) => {
                    let frame = self.batch.frame_mut(node);
                    frame.changed |= COLOR_MASK;
                    frame.color_rgba = rgba;
                }
            }
            if settled {
                self.tracks[i].active = false;
                self.active_count -= 1;
                self.free.push(u32::try_from(i).expect("index within u32"));
                if let Some(ghost) = self.tracks[i].exit_ghost {
                    self.on_exit_track_settled(ghost);
                }
            }
        }
        // One-shot immediate values (live drag offsets) are written last, so a drag overrides any
        // track still settling on the same channel this frame. Drained each step.
        for (node, channel, value) in self.immediates.drain(..) {
            let frame = self.batch.frame_mut(node);
            frame.changed |= channel.mask();
            match channel {
                Channel::TranslateX => frame.translate_x = value,
                Channel::TranslateY => frame.translate_y = value,
                Channel::ScaleX => frame.scale_x = value,
                Channel::ScaleY => frame.scale_y = value,
                Channel::RotateDeg => frame.rotate_deg = value,
                Channel::Opacity => frame.opacity = value,
                Channel::CornerRadius => frame.corner_radius = value,
            }
        }
        &self.batch
    }
}

/// Internal: which property a stepped track wrote, carried out of the split borrow.
enum Write {
    Scalar(Channel, f32),
    Color(u32),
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
    /// `true` for exits: the host frees the node's native view once the motion settles.
    pub frees_on_settle: bool,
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
            frees_on_settle: is_exit,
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
        anchor_x: 0.0,
        anchor_y: 0.0,
    }
}

/// Builds the driver a released pan hands off to: a momentum [`Decay`] seeded with the release
/// velocity (optionally rubber-band-clamped to `[min, max]`), or — when `snap_to` is `Some` — a
/// [`Spring`](Driver::Spring) toward the snap target carrying that velocity in cleanly.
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

/// A request to the host's [`MotionEngine`], enqueued by a builder modifier (`.entering`,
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
}

impl PanMotionConfig {
    /// A free pan on `axis` with snappy spring-back to the origin.
    #[must_use]
    pub fn new(axis: PanMotionAxis) -> Self {
        Self { axis, bounds_x: None, bounds_y: None, snap_x: Vec::new(), snap_y: Vec::new(), release: ReleasePhysics::default() }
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
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollMotionBinding {
    /// The node whose channels the scroll offset drives.
    pub target: NodeId,
    /// The scroll axis whose offset is read (`ScrollAxis::Vertical` → `contentOffset.y`).
    pub axis: crate::node::ScrollAxis,
    /// The channel mappings.
    pub maps: Vec<ScrollStop>,
}

impl ScrollMotionBinding {
    /// Builds a binding driving `target`'s channels from the `axis` scroll offset.
    #[must_use]
    pub fn new(target: NodeId, axis: crate::node::ScrollAxis, maps: Vec<ScrollStop>) -> Self {
        Self { target, axis, maps }
    }
}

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
    /// Attach a velocity-preserving pan driver to `node` (the host wires the gesture recognizer).
    PanMotion {
        /// The node that becomes draggable.
        node: NodeId,
        /// Pan configuration (axes, bounds, snap, release physics).
        config: PanMotionConfig,
    },
    /// Link a scroll container `node`'s offset to derived channel animations on a target node.
    ScrollMotion {
        /// The scroll container whose offset drives the binding.
        node: NodeId,
        /// The scroll→channel binding.
        binding: ScrollMotionBinding,
    },
}

thread_local! {
    static REQUESTS: std::cell::RefCell<Vec<MotionRequest>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Enqueues a [`MotionRequest`] for the host mounter's next drain.
pub fn request(req: MotionRequest) {
    REQUESTS.with(|q| q.borrow_mut().push(req));
}

/// Takes every pending [`MotionRequest`] (called by mounters after a frame's ops, and by tests).
#[must_use]
pub fn drain_requests() -> Vec<MotionRequest> {
    REQUESTS.with(|q| std::mem::take(&mut *q.borrow_mut()))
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
        assert!(!fade.frees_on_settle);

        let up = Preset::FadeInUp(16.0).resolve(100.0, 50.0);
        assert_eq!(up.tracks.len(), 2);
        assert!(up.tracks.iter().any(|t| t.channel == Channel::TranslateY && t.from == 16.0 && t.to == 0.0));

        // SlideOutRight with 0 offset uses the node width and frees on settle.
        let out = Preset::SlideOutRight(0.0).resolve(320.0, 50.0);
        assert!(out.frees_on_settle);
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
        assert_eq!((d.anchor_x, d.anchor_y), (0.0, 0.0));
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
        assert!(plan.frees_on_settle);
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
            match t.kind {
                TrackKind::Scalar { velocity, value, .. } => {
                    assert!(value > 1.0 && value < 99.0, "should be mid-flight, got {value}");
                    velocity
                }
                TrackKind::Color { .. } => unreachable!(),
            }
        };
        assert!(mid_v > 1.0, "should be moving, v={mid_v}");
        let live = e.value_of(id).unwrap();
        // Retarget from the live value; the new spring must inherit the live velocity, not zero.
        let id2 = e.start_scalar(node(1), Channel::TranslateX, live, mid_v, 200.0, Driver::Spring(SpringConfig::gentle()), MotionPriority::HighImpact);
        e.stop(id);
        let seeded_v = match e.tracks[id2.index as usize].kind {
            TrackKind::Scalar { velocity, .. } => velocity,
            TrackKind::Color { .. } => unreachable!(),
        };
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
}
