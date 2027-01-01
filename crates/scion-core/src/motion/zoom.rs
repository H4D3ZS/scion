//! Pinch, turn, double tap and the drag of what is zoomed in: `.on_zoom_motion(..)`.
//!
//! What lies under the fingers stays under them. A host reports what changed since its last report, and the engine turns that
//! into the same five channels every other motion uses. So a spring that is under way is caught where it is, the release keeps
//! its speed, whatever `.follows(..)` the view goes along, and reduced motion lands instead of flying.
//!
//! The view is laid out at its smallest scale and is a picture that fills its place. Zoomed in, it can be moved until its edge
//! is at the edge of that place, and resists past it.

use super::{
    Channel, Decay, Driver, Held, MotionEngine, MotionPriority, PanPhase, SpringConfig, into_bounds,
    nearest_detent, rubber_band, rubber_band_inverse,
};
use crate::id::NodeId;

/// How two fingers, and one once it is zoomed in, move a view.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoomMotionConfig {
    /// The smallest and the largest scale it rests at. Further than that it resists, and springs back.
    pub scales: (f32, f32),
    /// The scale a double tap goes to, and back from. `None`: a double tap does nothing.
    pub double_tap: Option<f32>,
    /// The angles in degrees it may rest at after two fingers turned it. Empty: it does not turn.
    pub angles: Vec<f32>,
    /// What brings it to rest.
    pub spring: SpringConfig,
    /// What a screen reader calls going closer and going back. Whoever cannot pinch chooses them there.
    pub actions: (String, String),
}

impl Default for ZoomMotionConfig {
    /// From the size it was laid out in to four times that, and a double tap to two and a half.
    fn default() -> Self {
        Self { scales: (1.0, 4.0), double_tap: Some(2.5), angles: Vec::new(), spring: SpringConfig::snappy(), actions: ("Zoom in".into(), "Zoom out".into()) }
    }
}

impl ZoomMotionConfig {
    /// See [`Self::default`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the smallest and the largest scale it rests at.
    #[must_use]
    pub fn scales(mut self, min: f32, max: f32) -> Self {
        let min = if min.is_finite() { min.max(0.05) } else { 1.0 };
        self.scales = (min, if max.is_finite() { max.max(min) } else { min });
        self
    }

    /// Sets the scale of a double tap, or that it does nothing.
    #[must_use]
    pub fn double_tap(mut self, scale: Option<f32>) -> Self {
        self.double_tap = scale;
        self
    }

    /// Lets two fingers turn it, to rest at the nearest of `degrees`.
    #[must_use]
    pub fn turns_to(mut self, degrees: Vec<f32>) -> Self {
        self.angles = degrees;
        self
    }

    /// Lets two fingers turn it, to rest at the nearest quarter.
    #[must_use]
    pub fn turns(self) -> Self {
        self.turns_to((-4..=4).map(|quarter| quarter as f32 * 90.0).collect())
    }

    /// Sets what a screen reader calls going closer and going back, in the language of the app.
    #[must_use]
    pub fn actions(mut self, closer: impl Into<String>, further: impl Into<String>) -> Self {
        self.actions = (closer.into(), further.into());
        self
    }

    /// Sets what brings it to rest.
    #[must_use]
    pub fn spring(mut self, spring: SpringConfig) -> Self {
        self.spring = spring;
        self
    }
}

/// What the fingers on a view with a [`ZoomMotionConfig`] did since the last report. Points are measured from the middle of the
/// place the view was laid out in, in the space of its parent, so that they do not turn or grow with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomSample {
    /// The view.
    pub node: NodeId,
    /// `Began` when the first finger is taken, `Ended` when the last one lifts.
    pub phase: PanPhase,
    /// The point between the fingers.
    pub x: f32,
    /// The point between the fingers.
    pub y: f32,
    /// How far that point moved, without the jump it makes when a finger is added or lifted.
    pub dx: f32,
    /// How far that point moved.
    pub dy: f32,
    /// How many times further apart the fingers are.
    pub scale_by: f32,
    /// By how many degrees they turned, clockwise.
    pub turn_by: f32,
    /// How fast the point moves when the last finger lifts, in points a second.
    pub vx: f32,
    /// How fast the point moves when the last finger lifts.
    pub vy: f32,
}

impl ZoomSample {
    /// Fingers at `(x, y)` that have not moved.
    #[must_use]
    pub const fn at(node: NodeId, phase: PanPhase, x: f32, y: f32) -> Self {
        Self { node, phase, x, y, dx: 0.0, dy: 0.0, scale_by: 1.0, turn_by: 0.0, vx: 0.0, vy: 0.0 }
    }

    fn is_finite(&self) -> bool {
        let moves = [self.x, self.y, self.dx, self.dy, self.vx, self.vy, self.turn_by];
        moves.iter().all(|value| value.is_finite()) && self.scale_by.is_finite() && self.scale_by > 0.0
    }
}

/// What a host reports about a view with a [`ZoomMotionConfig`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomInput {
    /// The fingers moved.
    Moved(ZoomSample),
    /// Two quick taps, at a point measured like those of a [`ZoomSample`].
    DoubleTap {
        /// The view.
        node: NodeId,
        /// Where.
        x: f32,
        /// Where.
        y: f32,
    },
    /// What the view shows is as wide as this many times its height, and lies in the middle of its place as large as fits. A host
    /// says so before anything else about a picture that does not fill its place; without it the view is taken to fill it.
    Shows {
        /// The view.
        node: NodeId,
        /// Width through height.
        aspect: f32,
    },
    /// Somebody chose to go closer, or back, from what a screen reader offers.
    Step {
        /// The view.
        node: NodeId,
        /// Closer, and not back.
        closer: bool,
    },
}

impl ZoomInput {
    /// The view it is about.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        match self {
            Self::Moved(sample) => sample.node,
            Self::DoubleTap { node, .. } | Self::Step { node, .. } | Self::Shows { node, .. } => *node,
        }
    }
}

/// A view that fingers zoomed.
#[derive(Clone, Debug)]
pub(super) struct Zoomed {
    config: ZoomMotionConfig,
    /// What it was laid out in.
    size: (f32, f32),
    aspect: Option<f32>,
}

/// The five channels of a zoom, in the order they are held.
const CHANNELS: [Channel; 5] =
    [Channel::TranslateX, Channel::TranslateY, Channel::ScaleX, Channel::ScaleY, Channel::RotateDeg];

/// Where a view is, as the fingers have it: without the resistance.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    y: f32,
    scale: f32,
    angle: f32,
}

impl Place {
    /// Where nothing is zoomed.
    const REST: Self = Self { x: 0.0, y: 0.0, scale: 1.0, angle: 0.0 };

    /// This place, unless it is none: a view that was put there would never be seen again.
    fn or_rest(self) -> Self {
        let is_one = [self.x, self.y, self.scale, self.angle].iter().all(|value| value.is_finite()) && self.scale > 0.0;
        if is_one { self } else { Self::REST }
    }

    /// The same view, grown `by` times and turned by `degrees` around the point `(x, y)`.
    fn around(self, x: f32, y: f32, by: f32, degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (from_x, from_y) = ((self.x - x) * by, (self.y - y) * by);
        Self {
            x: x + from_x * cos - from_y * sin,
            y: y + from_x * sin + from_y * cos,
            scale: self.scale * by,
            angle: self.angle + degrees,
        }
    }
}

/// The place a view was laid out in, and how large what it shows is in there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Room {
    place: (f32, f32),
    shows: (f32, f32),
}

impl Room {
    fn new((width, height): (f32, f32), aspect: Option<f32>) -> Self {
        let shows = match aspect {
            Some(aspect) => (width.min(height * aspect), height.min(width / aspect)),
            None => (width, height),
        };
        Self { place: (width, height), shows }
    }

    /// How far the view can be moved each way at `scale` and `angle` before an edge of what it shows comes into its place.
    ///
    /// Not at all as large as it was laid out: turned by a quarter it may be longer than its place, and it belongs in the middle.
    fn reach(self, scale: f32, angle: f32) -> [(f32, f32); 2] {
        if scale <= 1.01 {
            return [(0.0, 0.0); 2];
        }
        let (sin, cos) = angle.to_radians().sin_cos();
        let (sin, cos) = (sin.abs(), cos.abs());
        let half = |shown: f32, place: f32| {
            let half = ((shown * scale - place) / 2.0).max(0.0);
            (-half, half)
        };
        let (width, height) = self.shows;
        [half(width * cos + height * sin, self.place.0), half(width * sin + height * cos, self.place.1)]
    }
}

/// The same angle without the whole turns, at most half a turn either way. Nobody sees the difference, and a picture that was
/// turned four quarters can be turned a fifth.
fn within_a_turn(angle: f32) -> f32 {
    if angle.is_finite() { angle - 360.0 * (angle / 360.0).round() } else { 0.0 }
}

/// [`rubber_band`] for a scale, whose steps are factors.
fn resist_scale(scale: f32, (min, max): (f32, f32)) -> f32 {
    rubber_band(scale.max(0.01).ln(), Some((min.ln(), max.ln()))).exp()
}

/// Something that is in the hand stays there however it is thrown: at most this far, in seconds of its speed.
const THROW_SECS: f32 = 0.2;

impl MotionEngine {
    /// Does what a host reported, to a view that was laid out in `size`.
    pub fn apply_zoom_input(&mut self, input: ZoomInput, config: &ZoomMotionConfig, size: (f32, f32)) {
        if let ZoomInput::Shows { node, aspect } = input {
            let aspect = Some(aspect).filter(|aspect| aspect.is_finite() && *aspect > 0.0);
            self.zoomed.insert(node, Zoomed { config: config.clone(), size, aspect });
        } else if !matches!(input, ZoomInput::Moved(sample) if sample.phase != PanPhase::Began) {
            let known = self.zoomed.entry(input.node()).or_insert_with(|| Zoomed { config: config.clone(), size, aspect: None });
            (known.config, known.size) = (config.clone(), size);
        }
        match input {
            ZoomInput::Moved(sample) => self.apply_zoom_sample(sample, config, size),
            ZoomInput::DoubleTap { node, x, y } => self.zoom_at(node, x, y, config, size),
            ZoomInput::Step { node, closer } => self.zoom_step(node, closer, config, size),
            ZoomInput::Shows { .. } => {}
        }
    }

    /// Moves a view the way the fingers on it did, or lets it go. `size` is what it was laid out in.
    ///
    /// The one place that decides what a pinch does: the hosts only report.
    pub fn apply_zoom_sample(&mut self, sample: ZoomSample, config: &ZoomMotionConfig, size: (f32, f32)) {
        let node = sample.node;
        let room = self.room(node, size);
        if sample.phase == PanPhase::Began {
            self.grab(node, config, room);
        }
        let Some(mut place) = self.in_hand(node).map(Place::or_rest) else { return };
        if sample.is_finite() && sample.phase != PanPhase::Cancelled {
            place.x += sample.dx;
            place.y += sample.dy;
            // What resists grows by less than the fingers do, and the point between them still stays.
            let was = resist_scale(place.scale, config.scales);
            let is = resist_scale(place.scale * sample.scale_by, config.scales);
            let turn_by = if config.angles.is_empty() { 0.0 } else { sample.turn_by };
            let moved = place.around(sample.x, sample.y, is / was, turn_by);
            // However far the fingers go: it is seen up to a tenth of a percent, and a thousand times as large.
            let scale = (place.scale * sample.scale_by).clamp(config.scales.0 * 1e-3, config.scales.1 * 1e3);
            place = Place { scale, ..moved }.or_rest();
        }
        match sample.phase {
            PanPhase::Began | PanPhase::Changed => self.carry(node, place, config, room),
            PanPhase::Ended | PanPhase::Cancelled => {
                let is_thrown = sample.phase == PanPhase::Ended && sample.is_finite();
                let (vx, vy) = if is_thrown { (sample.vx, sample.vy) } else { (0.0, 0.0) };
                self.open_the_hand(node, place, (sample.x, sample.y), (vx, vy), config, room);
            }
        }
    }

    /// Two quick taps at `(x, y)`: closer, with that point where it was, or back to where nothing is zoomed.
    pub fn zoom_at(&mut self, node: NodeId, x: f32, y: f32, config: &ZoomMotionConfig, size: (f32, f32)) {
        let Some(closer) = config.double_tap.filter(|_| x.is_finite() && y.is_finite()) else { return };
        let room = self.room(node, size);
        self.grab(node, config, room);
        let Some(place) = self.in_hand(node) else { return };
        let rest = config.scales.0;
        let by = if place.scale > rest * 1.01 { rest / place.scale } else { closer.clamp(rest, config.scales.1) / place.scale };
        let to = place.around(x, y, by, 0.0);
        self.settle(node, place, to, (0.0, 0.0), config, room);
    }

    /// Twice as large, or half as large, about the middle of what is seen.
    fn zoom_step(&mut self, node: NodeId, closer: bool, config: &ZoomMotionConfig, size: (f32, f32)) {
        let room = self.room(node, size);
        self.grab(node, config, room);
        let Some(place) = self.in_hand(node) else { return };
        let scale = (place.scale * if closer { 2.0 } else { 0.5 }).clamp(config.scales.0, config.scales.1);
        self.settle(node, place, place.around(0.0, 0.0, scale / place.scale, 0.0), (0.0, 0.0), config, room);
    }

    /// Puts a view that was zoomed right again after it was laid out in another size, at once: turned, a phone would show a
    /// place in which the picture no longer is. A finger that is on it has to come down again.
    pub(super) fn resize_zoomed(&mut self, node: NodeId, size: (f32, f32)) {
        let Some(zoomed) = self.zoomed.get_mut(&node).filter(|zoomed| zoomed.size != size) else { return };
        let (was, room) = (Room::new(zoomed.size, zoomed.aspect), Room::new(size, zoomed.aspect));
        // What was in the middle stays there: the same point of what it shows, which may be larger now.
        let grown = (room.shows.0 / was.shows.0.max(1.0), room.shows.1 / was.shows.1.max(1.0));
        zoomed.size = size;
        let ((min, max), angles) = (zoomed.config.scales, zoomed.config.angles.clone());
        let [x, y, scale, _, angle] =
            CHANNELS.map(|channel| self.resting(node, channel).unwrap_or_else(|| self.declared(node).value(channel)));
        self.held.retain(|held| held.node != node || !CHANNELS.contains(&held.channel));
        let scale = scale.clamp(min, max);
        let angle = nearest_detent(angle, &angles).unwrap_or(angle);
        let [reach_x, reach_y] = room.reach(scale, angle);
        let x = into_bounds(x * grown.0, Some(reach_x.0), Some(reach_x.1));
        let y = into_bounds(y * grown.1, Some(reach_y.0), Some(reach_y.1));
        for (channel, value) in CHANNELS.into_iter().zip([x, y, scale, scale, angle]) {
            self.set_channel_immediate(node, channel, value);
        }
    }

    fn room(&self, node: NodeId, size: (f32, f32)) -> Room {
        Room::new(size, self.zoomed.get(&node).and_then(|zoomed| zoomed.aspect))
    }

    /// Catches the view where it is.
    fn grab(&mut self, node: NodeId, config: &ZoomMotionConfig, room: Room) {
        let shown = CHANNELS.map(|channel| {
            self.stop_channel(node, channel)
                .or_else(|| self.shown(node, channel))
                .unwrap_or_else(|| self.declared(node).value(channel))
        });
        self.held.retain(|held| held.node != node || !CHANNELS.contains(&held.channel));
        let [x, y, scale, _, angle] = shown;
        let angle = within_a_turn(angle);
        let (min, max) = config.scales;
        let raw = rubber_band_inverse(scale.max(0.01).ln(), Some((min.ln(), max.ln()))).exp();
        let [reach_x, reach_y] = room.reach(scale, angle);
        let origins = [rubber_band_inverse(x, Some(reach_x)), rubber_band_inverse(y, Some(reach_y)), raw, raw, angle];
        for (channel, origin) in CHANNELS.into_iter().zip(origins) {
            self.held.push(Held { node, channel, origin, moved: 0.0, bounds: None });
        }
    }

    /// Where the fingers have the view, if they have it.
    fn in_hand(&self, node: NodeId) -> Option<Place> {
        let at = |channel| self.held.iter().find(|held| held.node == node && held.channel == channel).map(|held| held.origin);
        Some(Place {
            x: at(Channel::TranslateX)?,
            y: at(Channel::TranslateY)?,
            scale: at(Channel::ScaleX)?,
            angle: at(Channel::RotateDeg)?,
        })
    }

    /// Shows `place` with the resistance of what is past the ends.
    fn carry(&mut self, node: NodeId, place: Place, config: &ZoomMotionConfig, room: Room) {
        let shown = Self::resisted(place, config, room);
        let raw = [place.x, place.y, place.scale, place.scale, place.angle];
        for ((channel, raw), value) in CHANNELS.into_iter().zip(raw).zip([shown.x, shown.y, shown.scale, shown.scale, shown.angle]) {
            if let Some(held) = self.held.iter_mut().find(|held| held.node == node && held.channel == channel) {
                held.origin = raw;
            }
            self.set_channel_immediate(node, channel, value);
        }
    }

    fn resisted(place: Place, config: &ZoomMotionConfig, room: Room) -> Place {
        let scale = resist_scale(place.scale, config.scales);
        let [reach_x, reach_y] = room.reach(scale, place.angle);
        Place { x: rubber_band(place.x, Some(reach_x)), y: rubber_band(place.y, Some(reach_y)), scale, ..place }
    }

    fn open_the_hand(&mut self, node: NodeId, place: Place, at: (f32, f32), speed: (f32, f32), config: &ZoomMotionConfig, room: Room) {
        let shown = Self::resisted(place, config, room);
        let (min, max) = config.scales;
        let shown = Place { angle: within_a_turn(shown.angle), ..shown };
        let angle = nearest_detent(shown.angle, &config.angles).unwrap_or(shown.angle);
        let to = shown.around(at.0, at.1, shown.scale.clamp(min, max) / shown.scale, angle - shown.angle);
        self.settle(node, shown, to, speed, config, room);
    }

    /// Lets go of the view at `from`, on its way to `to` or as near as its edges allow.
    fn settle(&mut self, node: NodeId, from: Place, to: Place, speed: (f32, f32), config: &ZoomMotionConfig, room: Room) {
        let (from, to) = (from.or_rest(), to.or_rest());
        self.held.retain(|held| held.node != node || !CHANNELS.contains(&held.channel));
        let [reach_x, reach_y] = room.reach(to.scale, to.angle);
        for (channel, from, to, speed, reach) in
            [(Channel::TranslateX, from.x, to.x, speed.0, reach_x), (Channel::TranslateY, from.y, to.y, speed.1, reach_y)]
        {
            let inside = into_bounds(to, Some(reach.0), Some(reach.1));
            // A picture that is thrown runs out like a page does. One at its edge, or with nowhere to go, springs.
            if from == inside && speed != 0.0 && reach.0 < reach.1 {
                let decay = Driver::Decay(Decay::new(speed).clamped(reach.0, reach.1));
                self.start_scalar(node, channel, from, speed, inside, decay, MotionPriority::HighImpact);
                continue;
            }
            let landing = into_bounds(to + speed * THROW_SECS, Some(reach.0), Some(reach.1));
            let spring = Driver::Spring(config.spring.with_velocity(speed));
            self.start_scalar(node, channel, from, speed, landing, spring, MotionPriority::HighImpact);
        }
        for (channel, from, to) in [
            (Channel::ScaleX, from.scale, to.scale),
            (Channel::ScaleY, from.scale, to.scale),
            (Channel::RotateDeg, from.angle, to.angle),
        ] {
            let spring = Driver::Spring(config.spring.with_velocity(0.0));
            self.start_scalar(node, channel, from, 0.0, to, spring, MotionPriority::HighImpact);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::node_id_from_i32_pair;
    use crate::mutation::MutationOp;

    const SIZE: (f32, f32) = (300.0, 400.0);

    fn node() -> NodeId {
        node_id_from_i32_pair(0, 1)
    }

    fn sample(phase: PanPhase, x: f32, y: f32) -> ZoomSample {
        ZoomSample::at(node(), phase, x, y)
    }

    /// Translation, scale and angle as shown.
    fn shown(engine: &mut MotionEngine) -> [f32; 4] {
        engine.step(0.0);
        let pose = engine.pose(node()).expect("it was moved");
        assert_eq!(pose.scale_x, pose.scale_y, "it keeps its shape");
        [pose.translate_x, pose.translate_y, pose.scale_x, pose.rotate_deg]
    }

    fn rest(engine: &mut MotionEngine) -> [f32; 4] {
        for _ in 0..1200 {
            if engine.is_idle() {
                return shown(engine);
            }
            engine.step(1.0 / 60.0);
        }
        panic!("it never comes to rest");
    }

    /// Where the point `(x, y)` of the picture is on the screen, both measured from the middle.
    fn on_screen([tx, ty, scale, angle]: [f32; 4], x: f32, y: f32) -> (f32, f32) {
        let (sin, cos) = angle.to_radians().sin_cos();
        (tx + (x * cos - y * sin) * scale, ty + (x * sin + y * cos) * scale)
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05
    }

    #[test]
    fn the_point_between_the_fingers_stays_between_them() {
        let config = ZoomMotionConfig::new().turns();
        let mut engine = MotionEngine::new();
        engine.apply_zoom_sample(sample(PanPhase::Began, 40.0, -30.0), &config, SIZE);
        let mut at = (40.0, -30.0);
        for step in 0..12 {
            let (dx, dy) = (1.5, -1.0);
            at = (at.0 + dx, at.1 + dy);
            let report = ZoomSample { dx, dy, scale_by: 1.08, turn_by: 0.5 * step as f32, ..sample(PanPhase::Changed, at.0, at.1) };
            engine.apply_zoom_sample(report, &config, SIZE);
            let place = shown(&mut engine);
            assert!(near(on_screen(place, 40.0, -30.0), at), "step {step}: {place:?}");
        }
    }

    #[test]
    fn it_resists_past_its_scales_and_springs_back_with_the_edge_at_the_edge() {
        let config = ZoomMotionConfig::new().scales(1.0, 3.0);
        for (scale_by, ends_at) in [(0.5, 1.0), (6.0, 3.0)] {
            let mut engine = MotionEngine::new();
            engine.apply_zoom_sample(sample(PanPhase::Began, 150.0, 0.0), &config, SIZE);
            engine.apply_zoom_sample(ZoomSample { scale_by, ..sample(PanPhase::Changed, 150.0, 0.0) }, &config, SIZE);
            let held = shown(&mut engine)[2];
            assert!(if scale_by < 1.0 { held > 0.5 && held < 1.0 } else { held > 3.0 && held < 6.0 }, "{held}");
            engine.apply_zoom_sample(sample(PanPhase::Ended, 150.0, 0.0), &config, SIZE);
            let [x, y, scale, _] = rest(&mut engine);
            assert!((scale - ends_at).abs() < 0.01, "{scale}");
            let edge = (ends_at - 1.0) * SIZE.0 / 2.0;
            assert!(x.abs() <= edge + 0.5 && y.abs() < 0.5, "{x} {y}, and it may go {edge} far");
        }
    }

    #[test]
    fn one_finger_moves_what_is_zoomed_in_and_a_throw_ends_at_the_edge() {
        let config = ZoomMotionConfig::new();
        let mut engine = MotionEngine::new();
        engine.zoom_at(node(), 0.0, 0.0, &config, SIZE);
        assert!((rest(&mut engine)[2] - 2.5).abs() < 0.01);
        engine.apply_zoom_sample(sample(PanPhase::Began, 0.0, 0.0), &config, SIZE);
        engine.apply_zoom_sample(ZoomSample { dx: 60.0, ..sample(PanPhase::Changed, 60.0, 0.0) }, &config, SIZE);
        assert_eq!(shown(&mut engine)[0], 60.0);
        engine.apply_zoom_sample(ZoomSample { vx: 4000.0, ..sample(PanPhase::Ended, 60.0, 0.0) }, &config, SIZE);
        assert!((rest(&mut engine)[0] - 225.0).abs() < 0.5, "{:?}", rest(&mut engine));
    }

    #[test]
    fn a_double_tap_goes_closer_to_that_point_and_back() {
        let config = ZoomMotionConfig::new();
        let mut engine = MotionEngine::new();
        engine.zoom_at(node(), 50.0, 80.0, &config, SIZE);
        let place = rest(&mut engine);
        assert!(near(on_screen(place, 50.0, 80.0), (50.0, 80.0)), "{place:?}");
        engine.zoom_at(node(), -20.0, 10.0, &config, SIZE);
        let [x, y, scale, _] = rest(&mut engine);
        assert!(x.abs() < 0.2 && y.abs() < 0.2 && (scale - 1.0).abs() < 0.01, "{x} {y} {scale}");
    }

    #[test]
    fn a_turn_ends_at_the_nearest_quarter_and_a_view_that_does_not_turn_stays_upright() {
        for (config, ends_at) in [(ZoomMotionConfig::new().turns(), 90.0), (ZoomMotionConfig::new(), 0.0)] {
            let mut engine = MotionEngine::new();
            engine.apply_zoom_sample(sample(PanPhase::Began, 0.0, 0.0), &config, SIZE);
            engine.apply_zoom_sample(ZoomSample { turn_by: 60.0, ..sample(PanPhase::Changed, 0.0, 0.0) }, &config, SIZE);
            engine.apply_zoom_sample(sample(PanPhase::Ended, 0.0, 0.0), &config, SIZE);
            let angle = rest(&mut engine)[3];
            assert!((angle - ends_at).abs() < 0.2, "{angle}");
        }
    }

    /// Seen on the iPhone Simulator: a square photograph in a place that is turned to be wide left half of it black.
    #[test]
    fn a_picture_that_does_not_fill_its_place_is_held_by_its_own_edges() {
        let config = ZoomMotionConfig::new();
        let mut engine = MotionEngine::new();
        let (tall, wide) = ((370.0, 420.0), (768.0, 420.0));
        engine.apply_zoom_input(ZoomInput::Shows { node: node(), aspect: 1.0 }, &config, tall);
        engine.apply_zoom_input(ZoomInput::DoubleTap { node: node(), x: -180.0, y: 200.0 }, &config, tall);
        let [x, y, scale, _] = rest(&mut engine);
        assert!((x - 270.0).abs() < 0.5 && (y + (370.0 * scale - 420.0) / 2.0).abs() < 0.5, "no black under it: {x} {y}");
        engine.reconcile(&mut [MutationOp::SetFrame { id: node(), x: 0.0, y: 0.0, width: wide.0, height: wide.1, transition: None }]);
        let [x, y, scale, _] = shown(&mut engine);
        let shows = 420.0 * scale;
        assert!(x.abs() <= (shows - wide.0) / 2.0 + 0.01 && y.abs() <= (shows - wide.1) / 2.0 + 0.01, "{x} {y} of {shows}");
        assert!(x > 100.0, "and still as far to that side as it goes: {x}");
    }

    /// Seen on the iPhone Simulator: 25 points beside the middle, which is half of what the place is higher than wide.
    #[test]
    fn a_picture_that_is_turned_and_small_again_is_in_the_middle() {
        let config = ZoomMotionConfig::new().turns();
        let mut engine = MotionEngine::new();
        for report in [
            ZoomSample { scale_by: 2.2, ..sample(PanPhase::Changed, 0.0, 0.0) },
            ZoomSample { dx: -90.0, dy: 40.0, ..sample(PanPhase::Changed, 0.0, 0.0) },
            ZoomSample { turn_by: 80.0, ..sample(PanPhase::Changed, 0.0, 0.0) },
            ZoomSample { scale_by: 0.3, ..sample(PanPhase::Changed, 0.0, 0.0) },
        ] {
            engine.apply_zoom_sample(sample(PanPhase::Began, 0.0, 0.0), &config, SIZE);
            engine.apply_zoom_sample(report, &config, SIZE);
            engine.apply_zoom_sample(sample(PanPhase::Ended, 0.0, 0.0), &config, SIZE);
            rest(&mut engine);
        }
        let [x, y, scale, angle] = rest(&mut engine);
        assert!(x.abs() < 0.2 && y.abs() < 0.2 && (scale - 1.0).abs() < 0.01 && (angle - 90.0).abs() < 0.3, "{x} {y} {scale} {angle}");
    }

    #[test]
    fn a_screen_reader_goes_closer_and_back_in_steps() {
        let config = ZoomMotionConfig::new();
        let mut engine = MotionEngine::new();
        let mut step = |closer| {
            engine.apply_zoom_input(ZoomInput::Step { node: node(), closer }, &config, SIZE);
            rest(&mut engine)[2]
        };
        for (closer, scale) in [(true, 2.0), (true, 4.0), (true, 4.0), (false, 2.0), (false, 1.0), (false, 1.0)] {
            assert!((step(closer) - scale).abs() < 0.01, "{scale}");
        }
    }

    /// The fifth quarter went back to the fourth.
    #[test]
    fn it_can_be_turned_on_and_on() {
        let config = ZoomMotionConfig::new().turns();
        for way in [80.0, -80.0] {
            let mut engine = MotionEngine::new();
            for turn in 1..=9 {
                engine.apply_zoom_sample(sample(PanPhase::Began, 0.0, 0.0), &config, SIZE);
                engine.apply_zoom_sample(ZoomSample { turn_by: way, ..sample(PanPhase::Changed, 0.0, 0.0) }, &config, SIZE);
                engine.apply_zoom_sample(sample(PanPhase::Ended, 0.0, 0.0), &config, SIZE);
                let angle = rest(&mut engine)[3];
                let off = within_a_turn(angle - way.signum() * 90.0 * turn as f32);
                assert!(off.abs() < 0.3, "turn {turn}: {angle}");
            }
        }
    }

    /// The picture was wholly outside of its place until somebody touched it.
    #[test]
    fn a_phone_that_is_turned_shows_the_picture_in_its_new_place_at_once() {
        for in_the_hand in [false, true] {
            let config = ZoomMotionConfig::new();
            let mut engine = MotionEngine::new();
            engine.apply_zoom_input(ZoomInput::DoubleTap { node: node(), x: -390.0, y: 0.0 }, &config, (800.0, 300.0));
            assert!((rest(&mut engine)[0] - 585.0).abs() < 0.5);
            if in_the_hand {
                engine.apply_zoom_input(ZoomInput::Moved(sample(PanPhase::Began, 0.0, 0.0)), &config, (800.0, 300.0));
            }
            let mut turned = [MutationOp::SetFrame { id: node(), x: 0.0, y: 0.0, width: 300.0, height: 800.0, transition: None }];
            engine.reconcile(&mut turned);
            let [x, _, scale, _] = shown(&mut engine);
            assert!(engine.is_idle(), "it does not fly there");
            assert!(x.abs() <= (300.0 * scale - 300.0) / 2.0 + 0.01 && scale > 2.4, "{x} at {scale}");
            engine.apply_zoom_input(ZoomInput::Moved(ZoomSample { dx: 500.0, ..sample(PanPhase::Changed, 0.0, 0.0) }), &config, (300.0, 800.0));
            assert_eq!(shown(&mut engine)[0], x, "the finger has to come down again");
        }
    }

    #[test]
    fn fingers_catch_it_on_its_way_without_a_jump() {
        let config = ZoomMotionConfig::new();
        let mut engine = MotionEngine::new();
        engine.zoom_at(node(), 30.0, 30.0, &config, SIZE);
        for _ in 0..6 {
            engine.step(1.0 / 60.0);
        }
        let before = shown(&mut engine);
        engine.apply_zoom_sample(sample(PanPhase::Began, 10.0, 0.0), &config, SIZE);
        let caught = shown(&mut engine);
        for (a, b) in before.iter().zip(caught) {
            assert!((a - b).abs() < 0.01, "{before:?} {caught:?}");
        }
    }

    #[test]
    fn reduced_motion_follows_the_fingers_and_lands_at_once() {
        let config = ZoomMotionConfig::new();
        let mut engine = MotionEngine::new();
        engine.set_system_reduce_motion(true);
        engine.apply_zoom_sample(sample(PanPhase::Began, 0.0, 0.0), &config, SIZE);
        engine.apply_zoom_sample(ZoomSample { scale_by: 8.0, ..sample(PanPhase::Changed, 0.0, 0.0) }, &config, SIZE);
        assert!(shown(&mut engine)[2] > 4.0);
        engine.apply_zoom_sample(sample(PanPhase::Ended, 0.0, 0.0), &config, SIZE);
        engine.step(1.0 / 60.0);
        assert!(engine.is_idle(), "one step");
        assert_eq!(shown(&mut engine)[2], 4.0);
    }

    #[test]
    fn a_report_that_is_no_number_moves_nothing() {
        let config = ZoomMotionConfig::new();
        let mut engine = MotionEngine::new();
        engine.apply_zoom_sample(sample(PanPhase::Began, 0.0, 0.0), &config, SIZE);
        for bad in [
            ZoomSample { scale_by: f32::NAN, ..sample(PanPhase::Changed, 0.0, 0.0) },
            ZoomSample { scale_by: 0.0, ..sample(PanPhase::Changed, 0.0, 0.0) },
            ZoomSample { dx: f32::INFINITY, ..sample(PanPhase::Ended, 0.0, 0.0) },
        ] {
            engine.apply_zoom_sample(bad, &config, SIZE);
        }
        assert_eq!(rest(&mut engine), [0.0, 0.0, 1.0, 0.0]);
    }
}
