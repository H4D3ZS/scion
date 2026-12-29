//! Composable, zero-generic motion API over the shared [`MotionEngine`](scion_core::MotionEngine).
//!
//! Apps build animations with [`animate`] and compose them with [`sequence`], [`parallel`] and
//! [`stagger`]. Every call produces a concrete [`Motion`] value (no nested generic widget/motion
//! types) and runs on the single shared clock across iOS, Android, Web, and headless tests via
//! [`MotionHost::advance`](scion_core::MotionHost::advance).
//!
//! A composition is a motion like any other, so compositions nest: a part keeps its own delay and
//! its own repeats, and what moves the same property twice moves it one after the other.
//!
//! Defaults follow Apple HIG / Material 3 Expressive:
//! - Movement channels (`translate_x`, `translate_y`, `scale`, `rotate_deg`, `corner_radius`) use
//!   [`SpringConfig::movement`] (`0.42s`, bounce `0.2`), keeping velocity when retargeted.
//! - Opacity and background color use [`SpringConfig::effects`] (`0.30s`, bounce `0.0`, no overshoot).
//! - Under system Reduce Motion, positional motion snaps to its target while opacity/color fade
//!   over 150 ms and infinite repeats rest at their start.

use scion_core::{
    Channel, Curve, Ease, MotionColor, MotionPriority, MotionRequest, NodeId, Play, PlayId,
    PlayTarget, PlayTrack, RepeatCount, SpringConfig, Timeline, TimelineStep, on_play_end,
    request_motion,
};

/// Default pacing duration in seconds when a spring is placed inside a sequence.
const DEFAULT_MOVEMENT_SECS: f32 = 0.42;
/// Default pacing duration in seconds for opacity/color inside a sequence.
const DEFAULT_EFFECT_SECS: f32 = 0.30;

/// Handle returned by [`Motion::play`], allowing mid-flight cancellation or snap-to-end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlayHandle {
    id: PlayId,
}

impl PlayHandle {
    /// Underlying [`PlayId`] reported to completion callbacks.
    #[must_use]
    pub const fn id(self) -> PlayId {
        self.id
    }

    /// Stops every track of this animation where it currently is and fires its completion callback
    /// with `false`.
    pub fn cancel(self) {
        request_motion(MotionRequest::Cancel(self.id));
    }

    /// Snaps every track of this animation to its final pose on the next frame and fires its
    /// completion callback with `true`.
    pub fn finish(self) {
        request_motion(MotionRequest::Finish(self.id));
    }
}

/// An explicit curve or spring override chosen on an [`animate`] builder.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DriverChoice {
    Default,
    Spring { config: SpringConfig, secs: f32 },
    Curve { curve: Curve, secs: f32 },
}

impl DriverChoice {
    fn resolve(self, is_effect: bool) -> (Ease, f32) {
        match self {
            Self::Default => {
                if is_effect {
                    (Ease::Spring(SpringConfig::effects()), DEFAULT_EFFECT_SECS)
                } else {
                    (Ease::Spring(SpringConfig::movement()), DEFAULT_MOVEMENT_SECS)
                }
            }
            Self::Spring { config, secs } => (Ease::Spring(config), secs.max(0.01)),
            Self::Curve { curve, secs } => (Ease::Curve(curve), secs.max(0.0)),
        }
    }
}

/// Steps to values of `T`: when each begins, how long it takes (below zero for as long as its spring
/// does), where it goes, and how, if not like the rest of the builder.
type Steps<T> = Vec<(f32, f32, T, Option<Ease>)>;

#[derive(Clone, Debug)]
struct ScalarSpec {
    channel: Channel,
    from: Option<f32>,
    steps: Steps<f32>,
}

#[derive(Clone, Debug)]
struct ColorSpec {
    from: Option<MotionColor>,
    stops: Steps<MotionColor>,
}

/// One stop of [`NodeMotion::keyframe_track`]: where a property is at a moment, and how it got there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    /// When, as a share of the whole track from `0.0` to `1.0`.
    pub at: f32,
    /// The value there.
    pub value: f32,
    /// How the value comes here from the stop before. The first stop does not use it.
    pub ease: Ease,
}

impl Keyframe {
    /// The property is at `value` at the share `at` of the track, and comes there in a straight line.
    #[must_use]
    pub const fn new(at: f32, value: f32) -> Self {
        Self { at, value, ease: Ease::Curve(Curve::linear()) }
    }

    /// Comes here along `curve`.
    #[must_use]
    pub const fn ease(mut self, curve: Curve) -> Self {
        self.ease = Ease::Curve(curve);
        self
    }

    /// Comes here on a spring, at the speed the stop before left it with. The next stop takes over
    /// at its time, settled or not.
    #[must_use]
    pub const fn spring(mut self, config: SpringConfig) -> Self {
        self.ease = Ease::Spring(config);
        self
    }
}

/// `stops` over `secs` seconds in the order of time: the value at the very start, if they have one,
/// and the steps after it.
fn between_stops<T: Copy>(stops: impl Iterator<Item = (f32, T, Ease)>, secs: f32) -> (Option<T>, Steps<T>) {
    let mut sorted: Vec<(f32, T, Ease)> = stops.map(|(at, value, ease)| (at.clamp(0.0, 1.0) * secs, value, ease)).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let start = sorted.first().filter(|stop| stop.0 <= 0.0).map(|stop| stop.1);
    let mut before = 0.0;
    let steps = sorted.into_iter().skip(usize::from(start.is_some())).map(|(at, value, ease)| {
        (std::mem::replace(&mut before, at), at, value, ease)
    });
    (start, steps.map(|(from, at, value, ease)| (from, at - from, value, Some(ease))).collect())
}

/// Concrete, composable animation description over one or more nodes.
///
/// Built with [`animate`], combined with [`sequence`], [`parallel`] or [`stagger`], and started
/// with [`Motion::play`].
pub struct Motion {
    tracks: Vec<PlayTrack>,
    pass_secs: f32,
    delay_secs: f32,
    count: RepeatCount,
    auto_reverse: bool,
    on_complete: Option<OnComplete>,
}

impl std::fmt::Debug for Motion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Motion")
            .field("tracks", &self.tracks.len())
            .field("pass_secs", &self.pass_secs)
            .field("delay_secs", &self.delay_secs)
            .field("count", &self.count)
            .field("auto_reverse", &self.auto_reverse)
            .finish()
    }
}

/// Fluent single-node motion builder created by [`animate`].
///
/// Call property setters (`.translate_x(..)`, `.opacity(..)`, `.keyframes(..)`), choose timing or
/// a duration/bounce spring, and either `.play()` directly or pass `.build()` (or `Into<Motion>`)
/// into [`sequence`], [`parallel`] or [`stagger`].
#[derive(Clone, Debug)]
pub struct NodeMotion {
    node: NodeId,
    scalars: Vec<ScalarSpec>,
    color: Option<ColorSpec>,
    driver: DriverChoice,
    delay_secs: f32,
    count: RepeatCount,
    auto_reverse: bool,
    priority: MotionPriority,
    /// The length its keyframes were given. Their last stop may come earlier.
    keyframe_secs: f32,
}

/// Begins building an animation targeting `node`.
///
/// Defaults to [`SpringConfig::movement`] for spatial transforms and [`SpringConfig::effects`] for
/// opacity and color.
#[must_use]
pub fn animate(node: NodeId) -> NodeMotion {
    NodeMotion {
        node,
        scalars: Vec::new(),
        color: None,
        driver: DriverChoice::Default,
        delay_secs: 0.0,
        count: RepeatCount::Finite(1),
        auto_reverse: false,
        priority: MotionPriority::Standard,
        keyframe_secs: 0.0,
    }
}

impl NodeMotion {
    fn set_scalar_target(&mut self, channel: Channel, to: f32) {
        if let Some(spec) = self.scalars.iter_mut().find(|s| s.channel == channel) {
            spec.steps = vec![(0.0, -1.0, to, None)];
        } else {
            self.scalars.push(ScalarSpec {
                channel,
                from: None,
                steps: vec![(0.0, -1.0, to, None)],
            });
        }
    }

    fn set_scalar_from(&mut self, channel: Channel, from: f32) {
        if let Some(spec) = self.scalars.iter_mut().find(|s| s.channel == channel) {
            spec.from = Some(from);
        } else {
            self.scalars.push(ScalarSpec {
                channel,
                from: Some(from),
                steps: Vec::new(),
            });
        }
    }

    /// Animates horizontal translation to `x` logical points.
    #[must_use]
    pub fn translate_x(mut self, x: f32) -> Self {
        self.set_scalar_target(Channel::TranslateX, x);
        self
    }

    /// Animates vertical translation to `y` logical points.
    #[must_use]
    pub fn translate_y(mut self, y: f32) -> Self {
        self.set_scalar_target(Channel::TranslateY, y);
        self
    }

    /// Animates both horizontal and vertical translation to `(x, y)` logical points.
    #[must_use]
    pub fn translate(self, x: f32, y: f32) -> Self {
        self.translate_x(x).translate_y(y)
    }

    /// Animates uniform scale to `s`.
    #[must_use]
    pub fn scale(self, s: f32) -> Self {
        self.scale_x(s).scale_y(s)
    }

    /// Animates horizontal scale to `sx`.
    #[must_use]
    pub fn scale_x(mut self, sx: f32) -> Self {
        self.set_scalar_target(Channel::ScaleX, sx);
        self
    }

    /// Animates vertical scale to `sy`.
    #[must_use]
    pub fn scale_y(mut self, sy: f32) -> Self {
        self.set_scalar_target(Channel::ScaleY, sy);
        self
    }

    /// Animates rotation to `degrees`.
    #[must_use]
    pub fn rotate_deg(mut self, degrees: f32) -> Self {
        self.set_scalar_target(Channel::RotateDeg, degrees);
        self
    }

    /// Animates opacity to `alpha` (`0.0..=1.0`).
    #[must_use]
    pub fn opacity(mut self, alpha: f32) -> Self {
        self.set_scalar_target(Channel::Opacity, alpha.clamp(0.0, 1.0));
        self
    }

    /// Animates corner radius to `radius` logical points.
    #[must_use]
    pub fn corner_radius(mut self, radius: f32) -> Self {
        self.set_scalar_target(Channel::CornerRadius, radius.max(0.0));
        self
    }

    /// Animates background fill color to `rgba` (`0xRRGGBBAA`), mixed in linear light.
    #[must_use]
    pub fn background(mut self, rgba: u32) -> Self {
        let color = MotionColor::from_srgb_u32(rgba);
        match &mut self.color {
            Some(spec) => spec.stops = vec![(0.0, -1.0, color, None)],
            None => {
                self.color = Some(ColorSpec {
                    from: None,
                    stops: vec![(0.0, -1.0, color, None)],
                });
            }
        }
        self
    }

    /// Explicitly places horizontal translation at `x` when the animation starts (including while waiting on a delay).
    #[must_use]
    pub fn from_translate_x(mut self, x: f32) -> Self {
        self.set_scalar_from(Channel::TranslateX, x);
        self
    }

    /// Explicitly places vertical translation at `y` when the animation starts.
    #[must_use]
    pub fn from_translate_y(mut self, y: f32) -> Self {
        self.set_scalar_from(Channel::TranslateY, y);
        self
    }

    /// Explicitly places uniform scale at `s` when the animation starts.
    #[must_use]
    pub fn from_scale(mut self, s: f32) -> Self {
        self.set_scalar_from(Channel::ScaleX, s);
        self.set_scalar_from(Channel::ScaleY, s);
        self
    }

    /// Explicitly places horizontal scale at `sx` when the animation starts.
    #[must_use]
    pub fn from_scale_x(mut self, sx: f32) -> Self {
        self.set_scalar_from(Channel::ScaleX, sx);
        self
    }

    /// Explicitly places vertical scale at `sy` when the animation starts: what a section unfolding
    /// from nothing starts at.
    #[must_use]
    pub fn from_scale_y(mut self, sy: f32) -> Self {
        self.set_scalar_from(Channel::ScaleY, sy);
        self
    }

    /// Explicitly places opacity at `alpha` when the animation starts (prevents flash before delayed fades).
    #[must_use]
    pub fn from_opacity(mut self, alpha: f32) -> Self {
        self.set_scalar_from(Channel::Opacity, alpha.clamp(0.0, 1.0));
        self
    }

    /// Explicitly sets starting background color (`0xRRGGBBAA`).
    #[must_use]
    pub fn from_background(mut self, rgba: u32) -> Self {
        let color = MotionColor::from_srgb_u32(rgba);
        match &mut self.color {
            Some(spec) => spec.from = Some(color),
            None => self.color = Some(ColorSpec { from: Some(color), stops: Vec::new() }),
        }
        self
    }

    /// Drives `channel` through normalized keyframe stops `(fraction_0_to_1, value)` over
    /// `duration_ms` with `curve` between consecutive stops.
    ///
    /// A stop at `fraction == 0.0` sets the initial pose (`from`). After a last stop before `1.0`
    /// the value holds still for the rest of the time.
    #[must_use]
    pub fn keyframes(
        self,
        channel: Channel,
        stops: &[(f32, f32)],
        duration_ms: u32,
        curve: Curve,
    ) -> Self {
        let stops: Vec<Keyframe> = stops.iter().map(|&(at, value)| Keyframe::new(at, value).ease(curve)).collect();
        self.keyframe_track(channel, &stops, duration_ms)
    }

    /// [`Self::keyframes`] where every stop says for itself how the value comes to it.
    ///
    /// ```no_run
    /// # use scion_core::{Channel, Curve, SpringConfig};
    /// # use scion_ui::motion::{Keyframe, animate};
    /// # fn demo(card: scion_core::NodeId) {
    /// // Up quickly, a moment there, and down on a spring.
    /// animate(card)
    ///     .keyframe_track(
    ///         Channel::TranslateY,
    ///         &[
    ///             Keyframe::new(0.0, 0.0),
    ///             Keyframe::new(0.3, -40.0).ease(Curve::ease_out()),
    ///             Keyframe::new(0.5, -40.0),
    ///             Keyframe::new(1.0, 0.0).spring(SpringConfig::bouncy()),
    ///         ],
    ///         600,
    ///     )
    ///     .play();
    /// # }
    /// ```
    #[must_use]
    pub fn keyframe_track(mut self, channel: Channel, stops: &[Keyframe], duration_ms: u32) -> Self {
        if stops.is_empty() {
            return self;
        }
        let secs = self.keyframes_take(duration_ms);
        let (from, steps) = between_stops(stops.iter().map(|stop| (stop.at, stop.value, stop.ease)), secs);
        if let Some(existing) = self.scalars.iter_mut().find(|s| s.channel == channel) {
            existing.from = from.or(existing.from);
            existing.steps = steps;
        } else {
            self.scalars.push(ScalarSpec { channel, from, steps });
        }
        self
    }

    /// Drives the background color through `(fraction_0_to_1, 0xRRGGBBAA)` stops over `duration_ms`
    /// with `curve` between them, the way [`Self::keyframes`] drives a channel.
    #[must_use]
    pub fn background_keyframes(mut self, stops: &[(f32, u32)], duration_ms: u32, curve: Curve) -> Self {
        if stops.is_empty() {
            return self;
        }
        let secs = self.keyframes_take(duration_ms);
        let colors = stops.iter().map(|&(at, rgba)| (at, MotionColor::from_srgb_u32(rgba), Ease::Curve(curve)));
        let (from, stops) = between_stops(colors, secs);
        let from = from.or(self.color.take().and_then(|spec| spec.from));
        self.color = Some(ColorSpec { from, stops });
        self
    }

    /// Makes room for keyframes of `duration_ms`, and says how many seconds that is.
    fn keyframes_take(&mut self, duration_ms: u32) -> f32 {
        let secs = (duration_ms as f32 / 1000.0).max(0.001);
        self.keyframe_secs = self.keyframe_secs.max(secs);
        secs
    }

    /// Drives all properties on this builder with a physics spring.
    #[must_use]
    pub fn spring(mut self, config: SpringConfig) -> Self {
        let secs = if config.stiffness > 0.0 && config.mass > 0.0 {
            let omega = (config.stiffness / config.mass).sqrt();
            (2.0 * std::f32::consts::PI / omega).clamp(0.05, 4.0)
        } else {
            DEFAULT_MOVEMENT_SECS
        };
        self.driver = DriverChoice::Spring { config, secs };
        self
    }

    /// Drives all properties with a spring specified by perceptual `duration_secs` and `bounce`
    /// (`0.0` = critically damped, `0.2` = gentle overshoot, `< 0.0` = overdamped), retaining
    /// velocity whenever retargeted mid-flight.
    #[must_use]
    pub fn duration_bounce(mut self, duration_secs: f32, bounce: f32) -> Self {
        let dur = duration_secs.max(0.05);
        self.driver = DriverChoice::Spring {
            config: SpringConfig::new(dur, bounce),
            secs: dur,
        };
        self
    }

    /// Drives all properties with a timed easing [`Curve`] (`Curve::linear`, `ease_in`,
    /// `ease_out`, `ease_in_out`, `cubic_bezier`) over `duration_ms` milliseconds.
    #[must_use]
    pub fn ease(mut self, curve: Curve, duration_ms: u32) -> Self {
        self.driver = DriverChoice::Curve {
            curve,
            secs: duration_ms as f32 / 1000.0,
        };
        self
    }

    /// Waits `ms` milliseconds before starting this motion.
    #[must_use]
    pub fn delay_ms(mut self, ms: u32) -> Self {
        self.delay_secs = ms as f32 / 1000.0;
        self
    }

    /// Repeats this motion `count` times (or [`RepeatCount::Infinite`]).
    #[must_use]
    pub fn repeat(mut self, count: RepeatCount) -> Self {
        self.count = count;
        self
    }

    /// Repeats this motion `times` total passes.
    #[must_use]
    pub fn repeat_times(self, times: u32) -> Self {
        self.repeat(RepeatCount::Finite(times.max(1)))
    }

    /// Repeats this motion indefinitely until cancelled or replaced.
    #[must_use]
    pub fn repeat_forever(self) -> Self {
        self.repeat(RepeatCount::Infinite)
    }

    /// Plays every second repeat backwards to its start.
    #[must_use]
    pub fn auto_reverse(mut self) -> Self {
        self.auto_reverse = true;
        self
    }

    /// Sets the display frame-rate priority requested while this motion runs.
    #[must_use]
    pub fn priority(mut self, priority: MotionPriority) -> Self {
        self.priority = priority;
        self
    }

    /// Converts this single-node builder into a composable [`Motion`].
    #[must_use]
    pub fn build(self) -> Motion {
        let mut tracks = Vec::with_capacity(self.scalars.len() + usize::from(self.color.is_some()));
        let mut pass_secs = self.keyframe_secs;

        for mut spec in self.scalars {
            if spec.steps.is_empty() {
                // Only told where to start: it goes back to how a view is when nothing has moved it.
                let rest = match spec.channel {
                    Channel::ScaleX | Channel::ScaleY | Channel::Opacity => 1.0,
                    Channel::TranslateX | Channel::TranslateY | Channel::RotateDeg | Channel::CornerRadius => 0.0,
                };
                spec.steps.push((0.0, -1.0, rest, None));
            }
            let is_effect = spec.channel == Channel::Opacity;
            let (default_ease, default_secs) = self.driver.resolve(is_effect);
            let mut steps = Vec::with_capacity(spec.steps.len());
            for (at, dur, to, ease_override) in spec.steps {
                let (ease, secs) = match ease_override {
                    Some(ease) => (ease, dur.max(0.0)),
                    None => (default_ease, if dur < 0.0 { default_secs } else { dur }),
                };
                pass_secs = pass_secs.max(at + secs);
                steps.push(TimelineStep { at, secs, to, ease });
            }
            tracks.push(PlayTrack {
                node: self.node,
                target: PlayTarget::Channel(spec.channel),
                start: spec.from,
                timeline: Timeline {
                    delay: 0.0,
                    steps,
                    pass_secs: 0.0,
                    count: RepeatCount::Finite(1),
                    auto_reverse: false,
                },
                priority: self.priority,
            });
        }

        if let Some(spec) = self.color
            && !spec.stops.is_empty()
        {
            let (default_ease, default_secs) = self.driver.resolve(true);
            let mut steps = Vec::with_capacity(spec.stops.len());
            let mut colors = Vec::with_capacity(spec.stops.len());
            for (idx, (at, dur, color, ease_override)) in spec.stops.into_iter().enumerate() {
                let (ease, secs) = match ease_override {
                    Some(ease) => (ease, dur.max(0.0)),
                    None => (default_ease, if dur < 0.0 { default_secs } else { dur }),
                };
                pass_secs = pass_secs.max(at + secs);
                colors.push(color);
                steps.push(TimelineStep {
                    at,
                    secs,
                    to: (idx + 1) as f32,
                    ease,
                });
            }
            tracks.push(PlayTrack {
                node: self.node,
                target: PlayTarget::Color {
                    start: spec.from,
                    stops: colors,
                },
                start: None,
                timeline: Timeline {
                    delay: 0.0,
                    steps,
                    pass_secs: 0.0,
                    count: RepeatCount::Finite(1),
                    auto_reverse: false,
                },
                priority: self.priority,
            });
        }

        Motion {
            tracks,
            pass_secs,
            delay_secs: self.delay_secs,
            count: self.count,
            auto_reverse: self.auto_reverse,
            on_complete: None,
        }
    }

    /// Attaches a completion callback (`true` if it ran to the end, `false` if interrupted or cancelled).
    #[must_use]
    pub fn on_complete(self, callback: impl FnOnce(bool) + 'static) -> Motion {
        self.build().on_complete(callback)
    }

    /// Starts this animation immediately on the shared [`MotionEngine`](scion_core::MotionEngine).
    pub fn play(self) -> PlayHandle {
        self.build().play()
    }
}

impl From<NodeMotion> for Motion {
    fn from(motion: NodeMotion) -> Self {
        motion.build()
    }
}

impl Motion {
    /// Waits `ms` milliseconds before starting this composition.
    #[must_use]
    pub fn delay_ms(mut self, ms: u32) -> Self {
        self.delay_secs += ms as f32 / 1000.0;
        self
    }

    /// Repeats this composition `count` times (keeping all tracks synchronized across passes).
    #[must_use]
    pub fn repeat(mut self, count: RepeatCount) -> Self {
        self.count = count;
        self
    }

    /// Repeats this composition `times` total passes.
    #[must_use]
    pub fn repeat_times(self, times: u32) -> Self {
        self.repeat(RepeatCount::Finite(times.max(1)))
    }

    /// Repeats this composition indefinitely until cancelled or replaced.
    #[must_use]
    pub fn repeat_forever(self) -> Self {
        self.repeat(RepeatCount::Infinite)
    }

    /// Plays every second pass backwards in reverse order.
    #[must_use]
    pub fn auto_reverse(mut self) -> Self {
        self.auto_reverse = true;
        self
    }

    /// Runs `callback(finished)` on the UI thread when all tracks of this composition end
    /// (`true` when completed cleanly, `false` if cancelled or interrupted).
    ///
    /// The callbacks of parts run then too, before this one: a part of a composition does not end by
    /// itself.
    #[must_use]
    pub fn on_complete(mut self, callback: impl FnOnce(bool) + 'static) -> Self {
        self.on_complete = both(self.on_complete, Some(Box::new(callback)));
        self
    }

    /// Nominal duration of one pass of this composition, in seconds (including internal delays).
    #[must_use]
    pub fn duration_secs(&self) -> f32 {
        self.delay_secs + self.pass_secs
    }

    /// How long it takes as a part of a composition: its delay and all of its passes. An endless one
    /// counts for a single pass, so that what comes after it has a time to begin.
    fn span(&self) -> f32 {
        let passes = match self.count {
            RepeatCount::Finite(n) => n.max(1),
            RepeatCount::Infinite => 1,
        };
        self.delay_secs + self.pass_secs * passes as f32
    }

    /// Its tracks as a part of a composition that begins `offset` seconds into it: on the clock of
    /// the composition and with their repeats written out, so that they can repeat with it.
    fn placed(self, offset: f32) -> Vec<PlayTrack> {
        let base = offset + self.delay_secs;
        let steps = self.tracks.iter().map(|track| track.timeline.steps.len()).max().unwrap_or(0);
        let passes = match self.count {
            RepeatCount::Finite(n) if (n as usize).saturating_mul(steps) <= MAX_WRITTEN_STEPS => Some(n.max(1)),
            _ => None,
        };
        let mut tracks = self.tracks;
        for track in &mut tracks {
            let line = &mut track.timeline;
            if repeats_alone(line) {
                line.delay += base;
            } else if let Some(passes) = passes {
                write_out(line, base, self.pass_secs, passes, self.auto_reverse);
            } else {
                // Too many passes to write out. It repeats by itself, next to the composition.
                line.delay = base;
                line.pass_secs = self.pass_secs;
                line.count = self.count;
                line.auto_reverse = self.auto_reverse;
            }
        }
        tracks
    }

    /// Enqueues this animation on the shared [`MotionEngine`](scion_core::MotionEngine) and
    /// returns a [`PlayHandle`] for cancellation or snap-to-end.
    pub fn play(self) -> PlayHandle {
        let id = PlayId::next();
        if let Some(callback) = self.on_complete {
            on_play_end(id, callback);
        }
        let mut tracks = self.tracks;
        for line in tracks.iter_mut().map(|track| &mut track.timeline) {
            line.delay += self.delay_secs;
            if !repeats_alone(line) {
                line.pass_secs = self.pass_secs;
                line.count = self.count;
                line.auto_reverse = self.auto_reverse;
            }
        }
        request_motion(MotionRequest::Play(Play { id, tracks }));
        PlayHandle { id }
    }
}

type OnComplete = Box<dyn FnOnce(bool)>;

/// Calls `first`, then `second`.
fn both(first: Option<OnComplete>, second: Option<OnComplete>) -> Option<OnComplete> {
    match (first, second) {
        (Some(first), Some(second)) => Some(Box::new(move |finished| {
            first(finished);
            second(finished);
        })),
        (one, other) => one.or(other),
    }
}

/// The most steps a part's repeats are written out to.
const MAX_WRITTEN_STEPS: usize = 1024;

/// Whether a part's track goes on repeating by itself instead of with the composition it is in.
fn repeats_alone(line: &Timeline) -> bool {
    line.count != RepeatCount::Finite(1)
}

/// Turns `passes` passes of `line`, each `pass_secs` long, into one, and moves it `base` seconds back.
fn write_out(line: &mut Timeline, base: f32, pass_secs: f32, passes: u32, auto_reverse: bool) {
    let once = std::mem::take(&mut line.steps);
    for pass in 0..passes {
        let begins = base + pass as f32 * pass_secs;
        if auto_reverse && pass % 2 == 1 {
            for (i, step) in once.iter().enumerate().rev() {
                line.steps.push(TimelineStep {
                    at: begins + (pass_secs - step.at - step.secs).max(0.0),
                    secs: step.secs,
                    to: i.checked_sub(1).map_or(TimelineStep::TO_START, |before| once[before].to),
                    ease: match step.ease {
                        Ease::Curve(curve) => Ease::Curve(curve.reversed()),
                        spring @ Ease::Spring(_) => spring,
                    },
                });
            }
            continue;
        }
        if pass > 0 && !auto_reverse {
            line.steps.push(jump(begins, TimelineStep::TO_START));
        }
        line.steps.extend(once.iter().map(|step| TimelineStep { at: begins + step.at, ..*step }));
    }
}

/// A step that is over as it begins.
fn jump(at: f32, to: f32) -> TimelineStep {
    TimelineStep { at, secs: 0.0, to, ease: Ease::Curve(Curve::linear()) }
}

/// One track for each property of each node, with the steps of all its `tracks` in the order they
/// begin. A second track would end the first as it begins, and a repeat of the two would only ever
/// play the last. That is just what has to happen around a track that repeats alone.
fn one_per_property(mut tracks: Vec<PlayTrack>) -> Vec<PlayTrack> {
    let begins = |track: &PlayTrack| track.timeline.delay + track.timeline.steps.first().map_or(0.0, |step| step.at);
    tracks.sort_by(|a, b| begins(a).total_cmp(&begins(b)));
    let mut merged: Vec<PlayTrack> = Vec::with_capacity(tracks.len());
    for track in tracks {
        let before = merged.iter_mut().rev().find(|before| {
            before.node == track.node
                && match (&before.target, &track.target) {
                    (PlayTarget::Channel(a), PlayTarget::Channel(b)) => a == b,
                    (PlayTarget::Color { .. }, PlayTarget::Color { .. }) => true,
                    _ => false,
                }
        });
        match before {
            Some(before) if !repeats_alone(&before.timeline) && !repeats_alone(&track.timeline) => append(before, track),
            _ => merged.push(track),
        }
    }
    merged
}

/// Adds the steps of `next`, which moves the same property as `track` and begins no earlier.
fn append(track: &mut PlayTrack, next: PlayTrack) {
    let at = next.timeline.steps.first().map_or(0.0, |step| step.at);
    track.priority = track.priority.max(next.priority);
    let steps = &mut track.timeline.steps;
    // A step of a color goes to a place in the track's own stops, which are counted from one.
    let mut shift = 0.0;
    if let (PlayTarget::Color { stops, .. }, PlayTarget::Color { start, stops: more }) = (&mut track.target, next.target) {
        if let Some(start) = start {
            stops.push(start);
            steps.push(jump(at, stops.len() as f32));
        }
        shift = stops.len() as f32;
        stops.extend(more);
    }
    if let Some(start) = next.start {
        steps.push(jump(at, start));
    }
    // Its own start is the value it set, or else whatever the steps before left.
    let own_start = steps.last().map_or(TimelineStep::TO_START, |step| step.to);
    steps.extend(next.timeline.steps.into_iter().map(|step| TimelineStep {
        to: if step.to == TimelineStep::TO_START { own_start } else { step.to + shift },
        ..step
    }));
    steps.sort_by(|a, b| a.at.total_cmp(&b.at));
}

/// Puts each of `items` at its place in one composition. `place` is given the length of each and
/// answers when it begins.
fn compose<M: Into<Motion>>(items: impl IntoIterator<Item = M>, mut place: impl FnMut(f32) -> f32) -> Motion {
    let (mut tracks, mut pass_secs, mut on_complete) = (Vec::new(), 0.0f32, None);
    for item in items {
        let mut motion: Motion = item.into();
        let span = motion.span();
        let begins = place(span);
        pass_secs = pass_secs.max(begins + span);
        on_complete = both(on_complete, motion.on_complete.take());
        tracks.extend(motion.placed(begins));
    }
    Motion {
        tracks: one_per_property(tracks),
        pass_secs,
        delay_secs: 0.0,
        count: RepeatCount::Finite(1),
        auto_reverse: false,
        on_complete,
    }
}

/// Plays `steps` one after another on one synchronized timeline.
///
/// If repeated with `.repeat(..)` / `.auto_reverse()`, the entire sequence repeats and reverses
/// together with zero drift between nodes. A step that repeats plays all its passes before the next
/// one begins; one that repeats forever goes on, and the next begins after its first pass.
#[must_use]
pub fn sequence<M: Into<Motion>>(steps: impl IntoIterator<Item = M>) -> Motion {
    let mut cursor = 0.0f32;
    compose(steps, |span| {
        let begins = cursor;
        cursor += span;
        begins
    })
}

/// Starts every motion in `items` on the same frame and completes when the last one ends.
#[must_use]
pub fn parallel<M: Into<Motion>>(items: impl IntoIterator<Item = M>) -> Motion {
    compose(items, |_| 0.0)
}

/// Starts each motion in `items` offset by `i * step_delay_ms` on one synchronized timeline.
#[must_use]
pub fn stagger<M: Into<Motion>>(step_delay_ms: u32, items: impl IntoIterator<Item = M>) -> Motion {
    let mut index = 0.0f32;
    compose(items, |_| {
        let begins = index * step_delay_ms as f32 / 1000.0;
        index += 1.0;
        begins
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use scion_core::{MotionHost, Runtime, Viewport};

    use super::*;

    #[test]
    fn a_motion_told_only_where_to_start_goes_back_to_rest() {
        let (mut rt, mut host, a, _) = two_nodes();
        animate(a).from_opacity(0.0).from_translate_y(40.0).from_scale(0.5).play();
        host.advance(&mut rt, 16);
        let first = *host.engine().pose(a).expect("it plays");
        assert!(first.opacity < 0.5 && first.translate_y > 20.0 && first.scale_x < 0.8, "{first:?}");
        host.advance(&mut rt, 1500);
        let last = host.engine().pose(a).unwrap();
        assert!((last.opacity - 1.0).abs() < 0.01 && last.translate_y.abs() < 0.2 && (last.scale_y - 1.0).abs() < 0.01);
    }

    fn two_nodes() -> (Runtime, MotionHost, NodeId, NodeId) {
        let mut rt = Runtime::with_viewport(Viewport::default());
        let mut host = MotionHost::new();
        let (a, b) = rt.build(|cx| {
            let mut ids = (NodeId::default(), NodeId::default());
            cx.screen(|cx| {
                ids.0 = cx.view(|_| {}).id();
                ids.1 = cx.view(|_| {}).id();
            });
            ids
        });
        let mut ops = rt.flush_mutations();
        host.observe(&mut ops);
        (rt, host, a, b)
    }

    #[test]
    fn sequence_parallel_stagger_and_completion_run_on_seekable_clock() {
        let (mut rt, mut host, a, b) = two_nodes();
        let done = Rc::new(Cell::new(None));
        let done_cb = Rc::clone(&done);

        sequence([
            animate(a).translate_x(100.0).ease(Curve::linear(), 200),
            animate(b).translate_x(50.0).ease(Curve::linear(), 200),
        ])
        .on_complete(move |ok| done_cb.set(Some(ok)))
        .play();

        host.advance(&mut rt, 100);
        let ax = host.engine().pose(a).expect("a").translate_x;
        assert!((ax - 50.0).abs() < 4.0, "a mid={ax}");
        assert!(host.engine().pose(b).is_none(), "b waits for a");
        assert_eq!(done.get(), None);

        host.advance(&mut rt, 200);
        let bx = host.engine().pose(b).expect("b").translate_x;
        assert!((bx - 25.0).abs() < 4.0, "b mid={bx}");

        host.advance(&mut rt, 150);
        assert_eq!(done.get(), Some(true));
        assert!((host.engine().pose(a).unwrap().translate_x - 100.0).abs() < 0.5);
        assert!((host.engine().pose(b).unwrap().translate_x - 50.0).abs() < 0.5);

        // Stagger starts b 100ms after a.
        stagger(100, [
            animate(a).from_opacity(0.0).opacity(1.0).ease(Curve::linear(), 200),
            animate(b).from_opacity(0.0).opacity(1.0).ease(Curve::linear(), 200),
        ])
        .play();
        host.advance(&mut rt, 64);
        assert!(host.engine().pose(a).unwrap().opacity > 0.2);
        assert_eq!(host.engine().pose(b).unwrap().opacity, 0.0, "b waits for stagger");
        host.advance(&mut rt, 300);
        assert!((host.engine().pose(a).unwrap().opacity - 1.0).abs() < 0.01);
        assert!((host.engine().pose(b).unwrap().opacity - 1.0).abs() < 0.01);
    }

    /// `ms` more, and where `node` is on `channel` then.
    fn later(rt: &mut Runtime, host: &mut MotionHost, ms: u64, node: NodeId, channel: Channel) -> f32 {
        host.advance(rt, ms);
        host.engine().pose(node).map_or(f32::NAN, |pose| pose.value(channel))
    }

    #[track_caller]
    fn near(found: f32, wanted: f32) {
        assert!((found - wanted).abs() < 0.5, "{found} is not {wanted}");
    }

    fn slide(node: NodeId, x: f32, ms: u32) -> NodeMotion {
        animate(node).translate_x(x).ease(Curve::linear(), ms)
    }

    #[test]
    fn a_part_of_a_sequence_plays_all_its_repeats_before_the_next_begins() {
        let (mut rt, mut host, a, b) = two_nodes();
        sequence([slide(a, 100.0, 160).repeat_times(3).auto_reverse(), slide(b, 100.0, 160)]).play();
        // There, back, there, and only then the other one.
        for (ms, first) in [(80, 50.0), (160, 50.0), (80, 0.0), (80, 50.0), (64, 90.0)] {
            near(later(&mut rt, &mut host, ms, a, Channel::TranslateX), first);
            assert!(host.engine().pose(b).is_none(), "the second began while the first was still repeating");
        }
        near(later(&mut rt, &mut host, 96, b, Channel::TranslateX), 50.0);
    }

    #[test]
    fn a_part_that_starts_over_goes_back_to_where_it_was_found() {
        let (mut rt, mut host, a, _) = two_nodes();
        slide(a, 40.0, 16).play();
        host.advance(&mut rt, 64);
        parallel([slide(a, 140.0, 160).repeat_times(2)]).play();
        near(later(&mut rt, &mut host, 80, a, Channel::TranslateX), 90.0);
        near(later(&mut rt, &mut host, 160, a, Channel::TranslateX), 90.0);
        near(later(&mut rt, &mut host, 160, a, Channel::TranslateX), 140.0);
        assert!(host.is_idle());
    }

    #[test]
    fn a_repeated_sequence_repeats_every_step_of_one_property() {
        let there_and_back = |a| sequence([slide(a, 100.0, 160), slide(a, 20.0, 160)]);
        let (mut rt, mut host, a, _) = two_nodes();
        there_and_back(a).repeat_forever().play();
        near(later(&mut rt, &mut host, 80, a, Channel::TranslateX), 50.0);
        near(later(&mut rt, &mut host, 160, a, Channel::TranslateX), 60.0);
        // The second pass and the third are the first again.
        for _ in 0..2 {
            near(later(&mut rt, &mut host, 160, a, Channel::TranslateX), 50.0);
            near(later(&mut rt, &mut host, 160, a, Channel::TranslateX), 60.0);
        }

        // And with the way back, which goes through both of them in reverse.
        let (mut rt, mut host, a, _) = two_nodes();
        there_and_back(a).repeat_forever().auto_reverse().play();
        for wanted in [50.0, 60.0, 60.0, 50.0, 50.0, 60.0] {
            let ms = if host.engine().active_tracks() == 0 { 80 } else { 160 };
            near(later(&mut rt, &mut host, ms, a, Channel::TranslateX), wanted);
        }
    }

    #[test]
    fn a_later_part_that_says_where_it_starts_does_not_end_the_earlier_one() {
        let (mut rt, mut host, a, _) = two_nodes();
        let fade = |from, to| animate(a).from_opacity(from).opacity(to).ease(Curve::linear(), 160);
        let blink = animate(a).keyframes(Channel::Opacity, &[(0.0, 1.0), (0.5, 0.0), (1.0, 1.0)], 320, Curve::linear());
        sequence([fade(0.0, 0.5), fade(1.0, 0.0), blink.repeat_forever()]).play();
        let mut shown = |ms| later(&mut rt, &mut host, ms, a, Channel::Opacity) * 100.0;
        near(shown(80), 25.0);
        near(shown(160), 50.0);
        near(shown(160), 50.0);
        near(shown(80), 0.0);
        near(shown(80), 50.0);
        near(shown(160), 50.0);
        assert!(!host.is_idle(), "it blinks for good");
    }

    #[test]
    fn an_endless_part_goes_on_while_the_others_end() {
        let (mut rt, mut host, a, b) = two_nodes();
        let endless = slide(a, 100.0, 160).repeat_forever().auto_reverse();
        parallel([endless, slide(b, 10.0, 160)]).play();
        near(later(&mut rt, &mut host, 80, a, Channel::TranslateX), 50.0);
        near(later(&mut rt, &mut host, 3200, a, Channel::TranslateX), 50.0);
        near(host.engine().pose(b).unwrap().translate_x, 10.0);
        assert!(!host.is_idle());
    }

    #[test]
    fn the_callbacks_of_parts_run_with_the_whole() {
        let (mut rt, mut host, a, b) = two_nodes();
        let heard = Rc::new(std::cell::RefCell::new(Vec::new()));
        let hears = |name: &'static str| {
            let heard = Rc::clone(&heard);
            move |finished| heard.borrow_mut().push((name, finished))
        };
        sequence([
            slide(a, 10.0, 80).on_complete(hears("a")),
            parallel([slide(b, 10.0, 80).on_complete(hears("b"))]),
        ])
        .on_complete(hears("both"))
        .play();
        host.advance(&mut rt, 120);
        assert!(heard.borrow().is_empty(), "the composition is still playing");
        host.advance(&mut rt, 120);
        assert_eq!(*heard.borrow(), [("a", true), ("b", true), ("both", true)]);
    }

    #[test]
    fn every_keyframe_can_come_about_in_its_own_way() {
        let (mut rt, mut host, a, b) = two_nodes();
        let stops = [
            Keyframe::new(0.0, 0.0),
            Keyframe::new(0.25, 100.0),
            Keyframe::new(0.5, 100.0),
            Keyframe::new(0.75, 0.0).spring(SpringConfig::new(0.1, 0.5)),
        ];
        animate(a).keyframe_track(Channel::TranslateX, &stops, 640).repeat_forever().play();
        near(later(&mut rt, &mut host, 80, a, Channel::TranslateX), 50.0);
        near(later(&mut rt, &mut host, 160, a, Channel::TranslateX), 100.0);
        let mut lowest = 0.0f32;
        for _ in 0..20 {
            lowest = lowest.min(later(&mut rt, &mut host, 16, a, Channel::TranslateX));
        }
        assert!(lowest < -5.0, "a bouncy spring goes past its stop, got {lowest}");
        // The last quarter is part of every pass although no stop is in it.
        near(later(&mut rt, &mut host, 160, a, Channel::TranslateX), 50.0);

        let (red, green, blue) = (0xFF00_00FF, 0x00FF_00FF, 0x0000_FFFF);
        animate(b).background_keyframes(&[(0.0, red), (0.5, green), (1.0, blue)], 320, Curve::linear()).play();
        let mut shown = |ms| {
            host.advance(&mut rt, ms);
            host.engine().pose(b).unwrap().color_rgba
        };
        assert_eq!(shown(160), green);
        let between = MotionColor::from_srgb_u32(green).lerp(MotionColor::from_srgb_u32(blue), 0.5);
        assert_eq!(shown(80), between.to_srgb_u32());
        assert_eq!(shown(96), blue);
    }

    #[test]
    fn colors_that_follow_each_other_repeat_as_one() {
        let (mut rt, mut host, a, _) = two_nodes();
        let (red, green, blue) = (0xFF00_00FF, 0x00FF_00FF, 0x0000_FFFF);
        let paint = |rgba| animate(a).background(rgba).ease(Curve::linear(), 160);
        sequence([paint(red), paint(green).from_background(blue)]).repeat_times(2).play();
        for wanted in [red, green, red, green] {
            // A frame before the end of each step, where the color is almost the one it goes to.
            host.advance(&mut rt, 144);
            let shown = host.engine().pose(a).unwrap().color_rgba;
            let far = |shift: u32| ((shown >> shift) & 0xFF).abs_diff((wanted >> shift) & 0xFF);
            assert!(far(24) < 100 && far(16) < 100 && far(8) < 100, "{shown:08x} is far from {wanted:08x}");
            host.advance(&mut rt, 16);
        }
    }

    #[test]
    fn keyframes_repeat_cancel_finish_and_reduced_motion_work() {
        let (mut rt, mut host, a, b) = two_nodes();

        // Keyframes: bounce x from 0 -> 80 at 50% -> 20 at 100%.
        animate(a)
            .keyframes(Channel::TranslateX, &[(0.0, 0.0), (0.5, 80.0), (1.0, 20.0)], 200, Curve::linear())
            .play();
        host.advance(&mut rt, 100);
        assert!((host.engine().pose(a).unwrap().translate_x - 80.0).abs() < 4.0);
        host.advance(&mut rt, 120);
        assert!((host.engine().pose(a).unwrap().translate_x - 20.0).abs() < 0.5);

        // Cancel stops in place and reports finished=false; finish snaps to end and reports true.
        let cancelled = Rc::new(Cell::new(None));
        let c_cb = Rc::clone(&cancelled);
        let h1 = animate(a).translate_x(200.0).ease(Curve::linear(), 400).on_complete(move |ok| c_cb.set(Some(ok))).play();
        host.advance(&mut rt, 100);
        let stopped_at = host.engine().pose(a).unwrap().translate_x;
        h1.cancel();
        host.advance(&mut rt, 16);
        assert_eq!(cancelled.get(), Some(false));
        assert!((host.engine().pose(a).unwrap().translate_x - stopped_at).abs() < 5.0);

        let finished = Rc::new(Cell::new(None));
        let f_cb = Rc::clone(&finished);
        let h2 = animate(b).translate_x(120.0).ease(Curve::linear(), 500).on_complete(move |ok| f_cb.set(Some(ok))).play();
        host.advance(&mut rt, 32);
        h2.finish();
        host.advance(&mut rt, 32);
        assert_eq!(finished.get(), Some(true));
        assert!((host.engine().pose(b).unwrap().translate_x - 120.0).abs() < 0.5);

        // Reduced motion collapses spatial travel immediately and fades opacity over ~150ms.
        host.set_reduce_motion(true);
        parallel([
            animate(a).translate_x(300.0).duration_bounce(0.6, 0.3),
            animate(a).from_opacity(1.0).opacity(0.0).ease(Curve::ease_out(), 800),
        ])
        .play();
        host.advance(&mut rt, 32);
        assert!((host.engine().pose(a).unwrap().translate_x - 300.0).abs() < 0.5);
        let mid_alpha = host.engine().pose(a).unwrap().opacity;
        assert!(mid_alpha > 0.1 && mid_alpha < 0.95, "opacity fades smoothly: {mid_alpha}");
        host.advance(&mut rt, 200);
        assert!(host.engine().pose(a).unwrap().opacity < 0.01);
    }

    #[test]
    fn duration_bounce_spring_retargets_keeping_velocity_and_opacity_never_overshoots() {
        let (mut rt, mut host, a, b) = two_nodes();
        animate(a).translate_x(200.0).duration_bounce(0.5, 0.25).play();
        host.advance(&mut rt, 80);
        let before = host.engine().pose(a).unwrap().translate_x;
        // Retarget backwards while moving fast in +x: must carry momentum past `before` on the next step.
        animate(a).translate_x(0.0).duration_bounce(0.5, 0.2).play();
        host.advance(&mut rt, 16);
        let next = host.engine().pose(a).unwrap().translate_x;
        assert!(next > before, "velocity dropped on retarget: {before} -> {next}");
        host.advance(&mut rt, 1200);
        assert!(host.engine().pose(a).unwrap().translate_x.abs() < 0.5);

        // Default opacity spring (`effects`) never overshoots past 1.0.
        animate(b).from_opacity(0.0).opacity(1.0).play();
        for _ in 0..40 {
            host.advance(&mut rt, 16);
            assert!(host.engine().pose(b).unwrap().opacity <= 1.001);
        }
    }
}
