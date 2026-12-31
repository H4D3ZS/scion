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

pub mod page;

use std::cell::{Cell, RefCell};

use scion_core::{
    Channel, HapticStyle, MotionRequest, NodeId, ScrollAxis, ScrollMotionBinding, ScrollStop, SpringSpec, TransitionSpec,
};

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
    /// No spring at all: [`MotionKind::Animate`] puts the node there at once, ending what moved it.
    /// Queue it before the animation proper to say where that starts.
    pub const INSTANT: Self = Self { response: 0.0, damping_ratio: 1.0 };

    /// Whether this is [`Self::INSTANT`].
    #[must_use]
    pub fn is_instant(&self) -> bool {
        self.response <= 0.0
    }

    /// The quickest spring: a drag let go of, and a segmented control's thumb.
    ///
    /// Named `brisk` because three springs were called `snappy` and none of them was the same
    /// curve. This is the shortest at 0.28 s; the engine's default
    /// [`SpringConfig::snappy`](scion_core::SpringConfig::snappy) is 0.35 s and is what motion
    /// acceptance is written against. The curve is unchanged by the rename.
    pub const fn brisk() -> Self {
        Self {
            response: 0.28,
            damping_ratio: 0.82,
        }
    }

    /// Renamed to [`Spring::brisk`], because two other springs were also called `snappy`.
    #[deprecated(note = "renamed to `Spring::brisk`; the curve is unchanged")]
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

    /// **Spatial channel** (position, scale, size, sliding indicators): slightly underdamped so
    /// moving things land with a natural hint of settle (`ζ = 0.8`, 0.42s).
    pub const fn spatial() -> Self {
        Self {
            response: 0.42,
            damping_ratio: 0.80,
        }
    }

    /// **Effects channel** (opacity, tint, blur, color): critically damped, never overshoots,
    /// so fades cannot flash past their target (`ζ = 1.0`, 0.30s).
    pub const fn effects() -> Self {
        Self {
            response: 0.30,
            damping_ratio: 1.0,
        }
    }

    /// **Landing**: something arriving on screen (a toast, a sheet, a row, a progress fill)
    /// decelerates into place, ease-out, with a barely visible settle (`ζ = 0.88`, 0.36s).
    pub const fn landing() -> Self {
        Self {
            response: 0.36,
            damping_ratio: 0.88,
        }
    }

    /// **Exit**: something leaving accelerates away, ease-in, shorter than its entrance and
    /// never overshooting (`ζ = 1.0`, 0.22s).
    pub const fn exit() -> Self {
        Self {
            response: 0.22,
            damping_ratio: 1.0,
        }
    }

    /// **Tactile**: a control answering a touch (switch thumb, tab indicator, segment pill,
    /// accordion chevron): quick, with a hint of overshoot that reads as physical (`ζ = 0.78`,
    /// 0.24s).
    pub const fn tactile() -> Self {
        Self {
            response: 0.24,
            damping_ratio: 0.78,
        }
    }

    /// Duration in milliseconds the platform animators run this spring for.
    #[must_use]
    pub fn duration_ms(&self) -> u32 {
        (self.response.max(0.05) * 1000.0).round() as u32
    }

    /// The equivalent declarative [`TransitionSpec`] for frame / visibility transitions. Under
    /// [`reduced_motion`] it is a near-instant, non-overshooting step: the property still lands
    /// on its value, it just does not travel.
    #[must_use]
    pub fn transition(&self) -> TransitionSpec {
        if reduced_motion() {
            return REDUCED_TRANSITION;
        }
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
        Self::brisk()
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

/// How a control acknowledges a touch at the finger's exact `(x, y)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FeedbackStyle {
    /// Material 3: a radial ink ripple expanding from the touch point with a soft edge fade.
    Ripple,
    /// shadcn / editorial: a crisp `0.97` compression plus a `1px` active ring.
    #[default]
    Compress,
    /// Glass / midnight: a soft specular bloom centered on the touch point.
    Bloom,
}

impl FeedbackStyle {
    /// Stable wire code (`0..=2`).
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Ripple => 0,
            Self::Compress => 1,
            Self::Bloom => 2,
        }
    }

    /// Decodes [`Self::code`].
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Ripple),
            1 => Some(Self::Compress),
            2 => Some(Self::Bloom),
            _ => None,
        }
    }
}

/// Scale a pressed control compresses to in [`FeedbackStyle::Compress`].
pub const PRESS_SCALE: f32 = 0.97;

/// Scale the outgoing screen reaches at full [predictive back](MotionKind::PredictiveBack).
pub const PREDICTIVE_BACK_MIN_SCALE: f32 = 0.90;

/// Corner radius the outgoing screen reaches at full predictive back.
pub const PREDICTIVE_BACK_RADIUS: f32 = 32.0;

/// Predictive-back progress past which releasing commits the back navigation.
pub const PREDICTIVE_BACK_COMMIT: f32 = 0.35;

/// Asymptotic rubber-band resistance of the surfaces a mounter drags itself (sheets, swipe rows,
/// carousels, drag handles). A node with `.on_pan_motion(..)` is dragged by the engine instead and
/// resists along a straight line, see [`scion_core::motion::rubber_band`]. The curve is
/// `limit * (1 - 1 / (overshoot * c / limit + 1))` with `c = 0.55`,
/// the curve native scroll views use. Displacement grows almost 1:1 at first and approaches
/// `limit` but never reaches it, so a surface can be pulled but never torn away. Negative
/// overshoots mirror.
#[must_use]
pub fn rubber_band(overshoot: f32, limit: f32) -> f32 {
    if limit <= 0.0 || !overshoot.is_finite() {
        return 0.0;
    }
    let x = overshoot.abs();
    let banded = limit * (1.0 - 1.0 / (x * 0.55 / limit + 1.0));
    banded.copysign(overshoot)
}

/// Predictive-back transform for edge-swipe `progress` (`0.0..=1.0`): `(scale, corner_radius)`,
/// scaling `1.0 -> 0.90` and rounding `0 -> 32pt` along an ease-out curve.
#[must_use]
pub fn predictive_back(progress: f32) -> (f32, f32) {
    let p = progress.clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - p) * (1.0 - p);
    (
        1.0 - (1.0 - PREDICTIVE_BACK_MIN_SCALE) * eased,
        PREDICTIVE_BACK_RADIUS * eased,
    )
}

/// How far a screen sits to the leading side while the one above covers it, as a part of its width.
/// An iOS navigation controller moves it by about this much.
pub const STACK_PARALLAX: f32 = 0.3;

/// Offsets of the top screen of a stack and of the screen beneath it while a finger that came in at
/// the leading edge has moved by `dx` ([`MotionKind::BackGesture`] on iOS).
#[must_use]
pub fn stack_back(dx: f32, width: f32) -> (f32, f32) {
    let x = dx.clamp(0.0, width.max(0.0));
    (x, STACK_PARALLAX * (x - width.max(0.0)))
}

/// Whether a screen let go at `dx` while moving at `velocity` points per second goes back: it does
/// when it would come to rest past the middle.
#[must_use]
pub fn stack_back_commits(dx: f32, velocity: f32, width: f32) -> bool {
    dx > 0.0 && dx + velocity * 0.2 > width * 0.5
}

/// How small the screen behind a card modal is drawn while the card covers it, as iOS draws it.
pub const MODAL_BEHIND_SCALE: f32 = 0.92;

/// Part of the height a card has to be dragged down before letting go dismisses it.
pub const MODAL_DISMISS_COMMIT: f32 = 0.3;

/// Where a card modal sits and how large the screen behind it is drawn while a finger that grabbed
/// the card has moved it by `dy` ([`MotionKind::DismissGesture`] on iOS): `(offset_y, scale_behind)`.
///
/// Downward the card follows the finger; upward it resists, so a card can be pulled a little past
/// its place but never off the top. The screen behind grows back towards its own size as the card
/// leaves, which is what makes the card look like it is being handed back.
#[must_use]
pub fn sheet_dismiss(dy: f32, height: f32) -> (f32, f32) {
    let height = height.max(1.0);
    let offset = if dy >= 0.0 { dy.min(height) } else { rubber_band(dy, height * 0.1) };
    let progress = (offset / height).clamp(0.0, 1.0);
    (offset, MODAL_BEHIND_SCALE + (1.0 - MODAL_BEHIND_SCALE) * progress)
}

/// Whether a card let go at `dy` while moving at `velocity` points per second is dismissed: it is
/// once it would come to rest past [`MODAL_DISMISS_COMMIT`] of the way down.
#[must_use]
pub fn sheet_dismiss_commits(dy: f32, velocity: f32, height: f32) -> bool {
    dy > 0.0 && dy + velocity * 0.2 > height.max(1.0) * MODAL_DISMISS_COMMIT
}

/// Where an anchored surface (popover, dropdown) lands: below its anchor when it fits, flipped
/// above when it would cross the bottom edge, and slid horizontally to stay inside `bounds`.
/// Rects are `(x, y, width, height)` in one coordinate space; returns `(x, y, flipped_above)`.
#[must_use]
pub fn place_anchored(
    anchor: (f32, f32, f32, f32),
    size: (f32, f32),
    bounds: (f32, f32, f32, f32),
    gap: f32,
) -> (f32, f32, bool) {
    let (ax, ay, aw, ah) = anchor;
    let (w, h) = size;
    let (bx, by, bw, bh) = bounds;
    let below = ay + ah + gap;
    let above = ay - gap - h;
    let fits_below = below + h <= by + bh;
    let fits_above = above >= by;
    let (y, flipped) = if fits_below || !fits_above {
        // Below by default; if neither fits, keep below but pin inside the bottom edge.
        (below.min(by + bh - h).max(by), false)
    } else {
        (above, true)
    };
    // Leading-aligned with the anchor, slid back inside the trailing / leading edges.
    let max_x = (bx + bw - w).max(bx);
    let x = if ax + w > bx + bw { (ax + aw - w).clamp(bx, max_x) } else { ax.clamp(bx, max_x) };
    (x, y, flipped)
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
    /// Springs the node's compositor transform to `to`, from wherever it is.
    Animate {
        /// Target transform.
        to: MotionTransform,
        /// Spring curve; [`Spring::INSTANT`] places the node.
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
    /// A page grows out of `card`, the view on the screen beneath that opened it: at first only `picture`, a view of the page,
    /// is seen, lying on the card and cut to its shape, and from there the page opens to its own size ([`page`]). The card
    /// hides meanwhile.
    ///
    /// The host keeps both, and the back gesture of the node ([`Self::BackGesture`]) then has the page follow the finger as a
    /// card instead of sliding it off the screen.
    OpenFrom {
        /// The view that was touched.
        card: NodeId,
        /// The picture in the page that the card shows too. `None`: the page flies as a whole.
        picture: Option<NodeId>,
        /// Spring curve.
        spring: Spring,
    },
    /// The way back of [`Self::OpenFrom`], from wherever the page is and as fast as the finger let it go. A card that is no
    /// longer on the screen has the page fade where it is.
    CloseInto {
        /// Spring curve.
        spring: Spring,
    },
    /// Touch-origin feedback: every touch-down plays `style` from the finger's exact local
    /// `(x, y)` in `color` (ripple ink, active ring, or bloom highlight). Attached once; runs
    /// natively with no Rust round trip and never consumes the touch.
    TouchFeedback {
        /// Visual paradigm.
        style: FeedbackStyle,
        /// Ink / ring / bloom color (`0xRRGGBBAA`).
        color: u32,
    },
    /// Makes the node draggable along one axis with [`rubber_band`] resistance past `limit`
    /// points, springing home on release with the release velocity on `spring`.
    RubberBand {
        /// `true` = horizontal drag, `false` = vertical.
        horizontal: bool,
        /// Free travel before resistance builds, in points.
        limit: f32,
        /// Return spring.
        spring: Spring,
    },
    /// Leading-edge predictive back on a screen node: the edge swipe scales it `1.0 -> 0.90` and
    /// rounds its corners ([`predictive_back`]); releasing past [`PREDICTIVE_BACK_COMMIT`]
    /// delivers the node's `Swipe` handler (direction `Right`), otherwise it springs back.
    /// Android 14+ drives it from the system back gesture (`OnBackAnimationCallback`).
    PredictiveBack,
    /// The back gesture of the screen on top of a stack. On iOS the screen follows the finger from
    /// the leading edge and `beneath`, the screen it goes back to, slides in under it, as in a
    /// navigation controller. On Android the screen shrinks under the system back gesture as with
    /// [`Self::PredictiveBack`].
    ///
    /// The node's `Swipe` handler hears `EventPayload::Pan(Began)` as the gesture starts, so that it
    /// can show `beneath`, then `EventPayload::Swipe(Right)` to go back or `EventPayload::Pan(Ended)`
    /// when the gesture is given up. The node keeps the pose it was let go in until something moves
    /// it; if nothing does, it springs back.
    BackGesture {
        /// The screen underneath, when it is built already.
        beneath: Option<NodeId>,
    },
    /// The dismiss gesture of a card modal: a finger anywhere on the card drags it down
    /// ([`sheet_dismiss`]) while `beneath`, the screen it was presented over, grows back towards
    /// its own size. Letting go past [`sheet_dismiss_commits`] delivers the node's `Swipe` handler
    /// (direction `Down`), otherwise the card springs home.
    ///
    /// iOS only: a card modal is a UIKit idiom, and Android dismisses a full-screen destination
    /// with the system back gesture instead ([`Self::BackGesture`]).
    DismissGesture {
        /// The screen the card was presented over, when it is built already.
        beneath: Option<NodeId>,
    },
    /// Ends the back or dismiss gesture of a node that is covered or on its way out.
    EndBackGesture,
    /// Positions the node (an overlay surface sized by layout) next to `anchor` with
    /// [`place_anchored`] against the window's live geometry, re-fitted every frame.
    Anchor {
        /// The trigger the surface hangs from.
        anchor: NodeId,
        /// Gap between anchor and surface in points.
        gap: f32,
    },
    /// Scrolls the node's native scroll view to vertical offset `y` (clamped to its content),
    /// through the real scroll view so delegates, live-scroll recycling and parallax all run.
    ScrollTo {
        /// Target vertical content offset in points.
        y: f32,
        /// Animate with the platform's scroll animation instead of jumping.
        animated: bool,
    },
    /// Scrolls the node's native horizontal scroll view to horizontal offset `x` (clamped to its
    /// content), used by paged carousels and horizontal rails.
    ScrollToX {
        /// Target horizontal content offset in points.
        x: f32,
        /// Animate with the platform's scroll animation instead of jumping.
        animated: bool,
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

/// Seconds until a [`spring_state`] flight launched from rest stays within `0.1%` of its
/// distance for good. Found by sampling the closed-form motion (240Hz, up to 4s): the
/// exponential bound alone undershoots near-critical springs, whose `(1 + ωt)` term keeps
/// them ~1% short at `ln(1000) / ζω`, which would end a native animation visibly early.
#[must_use]
pub fn spring_settle_time(spring: Spring) -> f32 {
    const DT: f32 = 1.0 / 240.0;
    let mut last_out = 0.0f32;
    let mut t = 0.0f32;
    while t <= 4.0 {
        if spring_state(spring, 0.0, t).0.abs() >= 1e-3 {
            last_out = t;
        }
        t += DT;
    }
    (last_out + DT).clamp(0.1, 4.0)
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
    static REDUCED_MOTION: Cell<bool> = const { Cell::new(false) };
    static PLAYED: Cell<bool> = const { Cell::new(false) };
}

/// Says that this thread's commands are played. The iOS and Android mounters call it when they
/// start.
pub fn set_played(played: bool) {
    PLAYED.with(|p| p.set(played));
}

/// Whether anything plays the commands queued here. The web host, an over-the-air guest and a test
/// without a mounter do not: what is animated must be right without its animation, and content that
/// waits for one to end must not wait there.
#[must_use]
pub fn is_played() -> bool {
    PLAYED.with(Cell::get)
}

/// The transition every spring collapses to under reduced motion: one short, critically damped
/// step, so state changes stay visible without travel.
pub const REDUCED_TRANSITION: TransitionSpec = TransitionSpec::spring(1, 1.0, 0.01);

/// Records the OS "Reduce Motion" setting (`UIAccessibilityIsReduceMotionEnabled`, Android's
/// animator duration scale of 0). Read by [`Spring::transition`] at build time and by
/// [`enqueue`] for every queued effect: transforms and scrolling from code snap to their final
/// state, entrances fade in where they are, pops, shakes, pulses and odometer rolls are dropped, a
/// parallax header keeps only its title bar, gradients, paths and gestures stay.
pub fn set_reduced_motion(reduced: bool) {
    REDUCED_MOTION.with(|r| r.set(reduced));
}

/// Whether the OS asked for reduced motion (see [`set_reduced_motion`]).
#[must_use]
pub fn reduced_motion() -> bool {
    REDUCED_MOTION.with(Cell::get)
}

/// An entrance under reduced motion: the view fades in where it is, without waiting for its turn.
const REDUCED_ENTRANCE: MotionKind = MotionKind::Entrance {
    delay_ms: 0,
    offset_y: 0.0,
    from_scale: 1.0,
    spring: Spring { response: scion_core::motion::REDUCED_FADE_SECS, damping_ratio: 1.0 },
};

/// The last item of a cascade that still waits for its turn. The ones after it come in with it.
const LAST_IN_TURN: usize = 24;

/// The entrance `.entrance_stagger(index, delay_ms)` asks for, the way it plays now: a rise of 12
/// points with a fade, or only the fade under [`reduced_motion`]. No command carries it. A host
/// finds it on the node when its view appears, and has to ask here for what to play.
#[must_use]
pub fn staggered_entrance(index: usize, delay_ms: u32) -> MotionKind {
    if reduced_motion() {
        return REDUCED_ENTRANCE;
    }
    let delay_ms = index.min(LAST_IN_TURN) as u32 * delay_ms;
    MotionKind::Entrance { delay_ms, offset_y: 12.0, from_scale: 0.97, spring: Spring::gentle() }
}

/// How the title bar of a parallax header appears: across the last part of a `header_height` that
/// has scrolled away. The iOS and Android mounters do the same without coming here.
#[must_use]
pub fn title_fade(title: NodeId, header_height: f32) -> ScrollMotionBinding {
    let input = vec![header_height * 0.55, header_height * 0.85];
    ScrollMotionBinding::new(title, ScrollAxis::Vertical, vec![ScrollStop::new(Channel::Opacity, input, vec![0.0, 1.0])])
}

/// `kind` as it plays on `node` under reduced motion: `None` drops it.
fn reduce(node: NodeId, kind: MotionKind) -> Option<MotionKind> {
    Some(match kind {
        MotionKind::Pop { .. }
        | MotionKind::Shake
        | MotionKind::Pulse { .. }
        | MotionKind::RollText { .. }
        | MotionKind::Hero { .. }
        | MotionKind::OpenFrom { .. }
        | MotionKind::CloseInto { .. } => {
            return None;
        }
        // The picture stays put. The bar still has to appear: it holds the title of the screen, and
        // nothing but the scroll offset ever shows it.
        MotionKind::AttachParallax { title, header_height, .. } => {
            if let Some(title) = title {
                scion_core::request_motion(MotionRequest::ScrollMotion { node, binding: title_fade(title, header_height) });
            }
            return None;
        }
        MotionKind::ScrollTo { y, .. } => MotionKind::ScrollTo { y, animated: false },
        MotionKind::ScrollToX { x, .. } => MotionKind::ScrollToX { x, animated: false },
        MotionKind::Animate { to, spring } => MotionKind::Animate {
            to,
            spring: if spring.is_instant() { spring } else { Spring { response: 0.01, damping_ratio: 1.0 } },
        },
        MotionKind::Entrance { .. } => REDUCED_ENTRANCE,
        other => other,
    })
}

/// Enqueues a motion command for the mounter's next drain (reduced under [`reduced_motion`]).
pub fn enqueue(command: MotionCommand) {
    let command = if reduced_motion() {
        match reduce(command.node, command.kind) {
            Some(kind) => MotionCommand { kind, ..command },
            None => return,
        }
    } else {
        command
    };
    QUEUE.with(|q| q.borrow_mut().push(command));
}

/// Takes every pending motion command (called by mounters after applying a frame's ops, and by
/// headless tests to assert what would play).
#[must_use]
pub fn drain() -> Vec<MotionCommand> {
    QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

/// Keeps only the queued commands that restyle an existing view (gradient, vector path, arc and
/// shader colors), dropping the ones that would replay entrances or re-attach gestures. Used
/// when a rebuild is reconciled onto the views already mounted (a theme switch).
pub fn retain_restyles() {
    QUEUE.with(|q| {
        q.borrow_mut().retain(|c| {
            matches!(
                c.kind,
                MotionKind::GradientFill { .. } | MotionKind::VectorPath { .. } | MotionKind::Arc { .. } | MotionKind::Shader { .. }
            )
        });
    });
}

/// Number of pending commands.
#[must_use]
pub fn pending() -> usize {
    QUEUE.with(|q| q.borrow().len())
}

/// Samples older than this (seconds before the newest) are ignored by [`VelocityTracker`].
pub const VELOCITY_HORIZON_S: f64 = 0.100;
/// A gap this long (seconds) between samples means the finger stopped; earlier samples are dropped.
pub const VELOCITY_STOP_GAP_S: f64 = 0.040;
/// Samples kept by [`VelocityTracker`] (enough for 100ms of a 240Hz digitizer, coalesced).
pub const VELOCITY_MAX_SAMPLES: usize = 32;

/// Release velocity from raw touch samples, independent of the digitizer and display rates.
///
/// Feed every sample the platform has, including coalesced (iOS `coalescedTouches(for:)`) and
/// historical (Android `MotionEvent.getHistorical*`) ones, each with its own hardware
/// timestamp. The velocity is the slope of a least-squares line through the last
/// [`VELOCITY_HORIZON_S`] of samples, so constant motion yields the exact speed whether it was
/// sampled at 60Hz, 120Hz or 360Hz, and one jittery sample cannot spike a fling.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VelocityTracker {
    samples: Vec<(f64, f32, f32)>,
}

impl VelocityTracker {
    /// An empty tracker.
    #[must_use]
    pub const fn new() -> Self {
        Self { samples: Vec::new() }
    }

    /// Forgets every sample (touch down).
    pub fn reset(&mut self) {
        self.samples.clear();
    }

    /// Adds a sample at `time_s` (hardware timestamp, seconds) and position (`x`, `y`). Samples
    /// must arrive in time order; an out-of-order one is ignored.
    pub fn add(&mut self, time_s: f64, x: f32, y: f32) {
        if let Some(&(last, _, _)) = self.samples.last() {
            if time_s < last {
                return;
            }
            if time_s - last > VELOCITY_STOP_GAP_S {
                self.samples.clear();
            }
        }
        self.samples.push((time_s, x, y));
        let horizon = time_s - VELOCITY_HORIZON_S;
        let stale = self.samples.iter().take_while(|s| s.0 < horizon).count();
        let excess = self.samples.len().saturating_sub(VELOCITY_MAX_SAMPLES).max(stale);
        self.samples.drain(..excess);
    }

    /// Samples currently in the window.
    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Whether no samples are in the window.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// Velocity (`vx`, `vy`) in position units per second; zero with fewer than two samples.
    #[must_use]
    pub fn velocity(&self) -> (f32, f32) {
        let n = self.samples.len();
        if n < 2 {
            return (0.0, 0.0);
        }
        let t0 = self.samples[n - 1].0;
        let mean_t = self.samples.iter().map(|s| s.0 - t0).sum::<f64>() / n as f64;
        let var_t: f64 = self.samples.iter().map(|s| (s.0 - t0 - mean_t).powi(2)).sum();
        if var_t <= f64::EPSILON {
            return (0.0, 0.0);
        }
        let slope = |pos: fn(&(f64, f32, f32)) -> f32| {
            let mean = self.samples.iter().map(|s| f64::from(pos(s))).sum::<f64>() / n as f64;
            let cov: f64 = self.samples.iter().map(|s| (s.0 - t0 - mean_t) * (f64::from(pos(s)) - mean)).sum();
            (cov / var_t) as f32
        };
        (slope(|s| s.1), slope(|s| s.2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_order_by_feel() {
        assert!(Spring::brisk().response < Spring::gentle().response);
        assert!(Spring::bouncy().damping_ratio < Spring::brisk().damping_ratio);
        assert!(Spring::gentle().damping_ratio > Spring::sheet().damping_ratio);
        let p = Spring::brisk().physical();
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
        let (k, c) = spring_coefficients(Spring::brisk());
        assert!((c / (2.0 * k.sqrt()) - 0.82).abs() < 1e-3);
    }

    #[test]
    fn spatial_overshoots_slightly_and_effects_never_do() {
        let min = |s: Spring| (0..800).map(|i| spring_state(s, 0.0, i as f32 / 400.0).0).fold(1.0, f32::min);
        let spatial = min(Spring::spatial());
        assert!(spatial < -0.005 && spatial > -0.05, "spatial settles past target a little: {spatial}");
        assert!(min(Spring::effects()) >= -1e-3, "effects never overshoot");
        // Interrupting with a velocity carries it: the launch slope equals the velocity.
        let (_, v) = spring_state(Spring::effects(), 2.5, 0.0);
        assert!((v + 2.5).abs() < 1e-4);
    }

    #[test]
    fn an_instant_placement_stays_one_under_reduced_motion() {
        let node = NodeId::default();
        let _ = drain();
        set_reduced_motion(true);
        for spring in [Spring::INSTANT, Spring::gentle()] {
            enqueue(MotionCommand { node, kind: MotionKind::Animate { to: MotionTransform::IDENTITY, spring }, haptic: None });
        }
        enqueue(MotionCommand { node, kind: MotionKind::BackGesture { beneath: None }, haptic: None });
        set_reduced_motion(false);
        let instant: Vec<_> = drain()
            .into_iter()
            .map(|c| if let MotionKind::Animate { spring, .. } = c.kind { Some(spring.is_instant()) } else { None })
            .collect();
        assert_eq!(instant, [Some(true), Some(false), None], "gestures stay");
    }

    #[test]
    fn a_dragged_screen_uncovers_the_one_beneath() {
        let close = |(a, b): (f32, f32), (c, d): (f32, f32)| (a - c).abs() < 1e-4 && (b - d).abs() < 1e-4;
        assert!(close(stack_back(0.0, 400.0), (0.0, -120.0)), "at rest the screen beneath is covered");
        assert!(close(stack_back(200.0, 400.0), (200.0, -60.0)));
        assert_eq!(stack_back(400.0, 400.0), (400.0, 0.0), "gone: the one beneath is in place");
        assert_eq!(stack_back(-30.0, 400.0).0, 0.0, "it is not pulled past the edge");
        assert_eq!(stack_back(900.0, 400.0), (400.0, 0.0));

        assert!(stack_back_commits(210.0, 0.0, 400.0));
        assert!(!stack_back_commits(190.0, 0.0, 400.0));
        assert!(stack_back_commits(60.0, 900.0, 400.0), "a flick");
        assert!(!stack_back_commits(250.0, -600.0, 400.0), "brought back at the last moment");
        assert!(!stack_back_commits(0.0, 5000.0, 400.0));
    }

    #[test]
    fn a_dragged_card_hands_the_screen_behind_it_back() {
        let (offset, behind) = sheet_dismiss(0.0, 800.0);
        assert_eq!(offset, 0.0);
        assert!((behind - MODAL_BEHIND_SCALE).abs() < 1e-4, "at rest the screen behind is held small");
        let (offset, behind) = sheet_dismiss(400.0, 800.0);
        assert_eq!(offset, 400.0, "it follows the finger down");
        assert!((behind - (MODAL_BEHIND_SCALE + (1.0 - MODAL_BEHIND_SCALE) * 0.5)).abs() < 1e-4);
        assert_eq!(sheet_dismiss(1200.0, 800.0), (800.0, 1.0), "gone: the screen behind is itself again");
        let pulled_up = sheet_dismiss(-200.0, 800.0).0;
        assert!(pulled_up > -80.0 && pulled_up < 0.0, "upward it resists: {pulled_up}");

        assert!(sheet_dismiss_commits(250.0, 0.0, 800.0));
        assert!(!sheet_dismiss_commits(230.0, 0.0, 800.0));
        assert!(sheet_dismiss_commits(40.0, 1200.0, 800.0), "a flick down");
        assert!(!sheet_dismiss_commits(300.0, -900.0, 800.0), "caught on the way back up");
        assert!(!sheet_dismiss_commits(-50.0, 4000.0, 800.0), "a card pulled up is never dismissed");
    }

    #[test]
    fn rubber_band_is_asymptotic_and_symmetric() {
        assert_eq!(rubber_band(0.0, 120.0), 0.0);
        let small = rubber_band(10.0, 120.0);
        assert!(small > 4.0 && small < 10.0, "near 1:1 at first, resisting: {small}");
        let huge = rubber_band(100_000.0, 120.0);
        assert!(huge < 120.0 && huge > 119.0, "never reaches the limit: {huge}");
        assert_eq!(rubber_band(-40.0, 120.0), -rubber_band(40.0, 120.0));
        let mut prev = 0.0;
        for i in 1..200 {
            let v = rubber_band(i as f32 * 5.0, 120.0);
            assert!(v > prev);
            prev = v;
        }
    }

    #[test]
    fn predictive_back_scales_and_rounds() {
        assert_eq!(predictive_back(0.0), (1.0, 0.0));
        let (s, r) = predictive_back(1.0);
        assert!((s - 0.90).abs() < 1e-6 && (r - 32.0).abs() < 1e-6);
        assert_eq!(predictive_back(3.0), predictive_back(1.0));
    }

    #[test]
    fn anchored_surfaces_flip_and_stay_on_screen() {
        let screen = (0.0, 0.0, 375.0, 812.0);
        // Room below: hangs under the anchor, leading-aligned.
        assert_eq!(place_anchored((20.0, 100.0, 80.0, 44.0), (200.0, 300.0), screen, 4.0), (20.0, 148.0, false));
        // Near the bottom: flips above.
        let (_, y, flipped) = place_anchored((20.0, 700.0, 80.0, 44.0), (200.0, 300.0), screen, 4.0);
        assert!(flipped && (y - 396.0).abs() < 1e-3);
        // Near the trailing edge: trailing-aligned with the anchor, inside the screen.
        let (x, _, _) = place_anchored((330.0, 100.0, 40.0, 44.0), (200.0, 100.0), screen, 4.0);
        assert!((x - 170.0).abs() < 1e-3);
        // Taller than the screen: pinned inside, never off the top.
        let (_, y, _) = place_anchored((20.0, 400.0, 80.0, 44.0), (200.0, 2000.0), screen, 4.0);
        assert!(y >= 0.0);
    }

    #[test]
    fn feedback_codes_round_trip() {
        for s in [FeedbackStyle::Ripple, FeedbackStyle::Compress, FeedbackStyle::Bloom] {
            assert_eq!(FeedbackStyle::from_code(s.code()), Some(s));
        }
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

    #[test]
    fn velocity_is_exact_at_any_sampling_rate() {
        for hz in [60.0, 120.0, 165.0, 240.0, 360.0] {
            let mut t = VelocityTracker::new();
            for i in 0..40 {
                let time = f64::from(i) / hz;
                t.add(time, 1_500.0 * time as f32, -800.0 * time as f32);
            }
            let (vx, vy) = t.velocity();
            assert!((vx - 1_500.0).abs() < 1.0 && (vy + 800.0).abs() < 1.0, "{hz}Hz: {vx}, {vy}");
            assert!(t.len() <= VELOCITY_MAX_SAMPLES);
        }
    }

    #[test]
    fn velocity_resets_on_pauses_and_resists_jitter() {
        let mut t = VelocityTracker::new();
        assert_eq!(t.velocity(), (0.0, 0.0));
        for i in 0..10 {
            t.add(f64::from(i) / 120.0, i as f32 * 10.0, 0.0);
        }
        // The finger rests 60ms, then barely moves: no stale fling survives.
        t.add(0.075 + 0.060, 90.0, 0.0);
        t.add(0.075 + 0.068, 90.5, 0.0);
        assert!(t.velocity().0.abs() < 100.0, "{:?}", t.velocity());
        // A single 6pt outlier in a 1000pt/s drag moves the estimate far less than a two-point
        // difference would (6pt / 4ms = 1500pt/s).
        let mut j = VelocityTracker::new();
        for i in 0..24 {
            let time = f64::from(i) / 240.0;
            let x = 1_000.0 * time as f32 + if i == 23 { 6.0 } else { 0.0 };
            j.add(time, x, 0.0);
        }
        assert!((j.velocity().0 - 1_000.0).abs() < 400.0, "{:?}", j.velocity());
        t.add(0.0, 0.0, 0.0);
        assert_eq!(t.len(), 2, "out-of-order samples are ignored");
        t.reset();
        assert!(t.is_empty());
    }

    #[test]
    fn reduced_motion_drops_hero_morph_and_parallax() {
        let _ = (drain(), scion_core::drain_requests());
        set_reduced_motion(true);
        let id = NodeId::default();
        enqueue(MotionCommand {
            node: id,
            kind: MotionKind::Hero { from: id, spring: Spring::spatial() },
            haptic: None,
        });
        enqueue(MotionCommand {
            node: id,
            kind: MotionKind::AttachParallax { header: id, header_height: 200.0, title: None },
            haptic: None,
        });
        assert!(drain().is_empty(), "hero morph and parallax must be skipped under reduced motion");
        assert_eq!(scion_core::pending_requests(), 0, "a header without a title bar has nothing to do");
        set_reduced_motion(false);
    }

    #[test]
    fn an_entrance_under_reduced_motion_is_a_fade_in_place_and_nobody_waits() {
        let _ = drain();
        let node = NodeId::default();
        let full = staggered_entrance(30, 10);
        let MotionKind::Entrance { delay_ms, offset_y, .. } = full else { panic!("{full:?}") };
        assert_eq!((delay_ms, offset_y), (240, 12.0), "the 31st comes in with the 25th");
        set_reduced_motion(true);
        enqueue(MotionCommand { node, kind: full, haptic: None });
        let asked = staggered_entrance(30, 10);
        set_reduced_motion(false);
        assert_eq!(drain()[0].kind, asked, "queued by an app or found on a node, it is the same");
        let MotionKind::Entrance { delay_ms, offset_y, from_scale, spring } = asked else { panic!("{asked:?}") };
        assert_eq!((delay_ms, offset_y, from_scale), (0, 0.0, 1.0));
        assert!(spring.response >= 0.1, "too short to be seen as a fade: {}", spring.response);
    }

    /// The bar is built with no opacity, so dropping the parallax whole hid the title for good.
    #[test]
    fn reduced_motion_still_shows_the_title_bar_of_a_parallax_header() {
        let _ = (drain(), scion_core::drain_requests());
        let node = scion_core::node_id_from_u64;
        let (scroller, header, title) = (node(1), node(2), node(3));
        set_reduced_motion(true);
        enqueue(MotionCommand {
            node: scroller,
            kind: MotionKind::AttachParallax { header, title: Some(title), header_height: 200.0 },
            haptic: None,
        });
        set_reduced_motion(false);
        assert!(drain().is_empty());

        let mut host = scion_core::MotionHost::new();
        host.set_reduce_motion(true);
        host.drain_requests();
        assert_eq!(host.take_pending_binds(), [scion_core::GestureBind::Scroll(scroller)]);
        for (offset, opacity) in [(0.0, 0.0), (140.0, 0.5), (400.0, 1.0)] {
            host.push_scroll_offset(scroller, 0.0, offset);
            host.step(0.0, &mut Vec::new());
            let shown = host.engine().pose(title).expect("the bar follows").opacity;
            assert!((shown - opacity).abs() < 1e-3, "at {offset} the bar shows {shown}");
        }
        assert!(host.engine().pose(header).is_none(), "the picture stays where it is");
    }

    #[test]
    fn reduced_motion_scrolls_without_travelling() {
        let _ = drain();
        set_reduced_motion(true);
        for kind in [MotionKind::ScrollTo { y: 40.0, animated: true }, MotionKind::ScrollToX { x: 40.0, animated: true }] {
            enqueue(MotionCommand { node: NodeId::default(), kind, haptic: None });
        }
        set_reduced_motion(false);
        let kinds: Vec<MotionKind> = drain().into_iter().map(|command| command.kind).collect();
        assert_eq!(kinds, [MotionKind::ScrollTo { y: 40.0, animated: false }, MotionKind::ScrollToX { x: 40.0, animated: false }]);
    }
}
