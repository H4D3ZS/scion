//! Plays: motions whose parts run on one schedule, start on the same frame and end together.
//!
//! Apps describe them with `scion_ui::motion`. What reaches the engine is a [`Play`]: a track for
//! every property it moves, each with steps at fixed times. Fixed times are what keeps a card and
//! its label together through a repeat. Letting every part run until it settles would not, because a
//! spring takes as long as it takes.

use std::cell::Cell;

use super::{
    color_at, lands_at, step_leaf, Channel, Curve, Driver, DriverState, GhostId, Lane, MotionColor, MotionEngine,
    MotionPriority, Over, RepeatCount, SpringConfig, Timing, Track, MIN_CYCLE_SECS,
};
use crate::id::NodeId;

/// How long the opacity of an entrance or an exit, and the opacity and color of a [`Play`], take under reduced
/// motion (seconds), where everything that travels jumps.
pub const REDUCED_FADE_SECS: f32 = 0.15;

/// How far (as a share of its time) a step may be from its end and still count as there. Times are
/// sums of `f32`, so the next step can start a hair before the one before it is through.
const AT_THE_END: f32 = 1.0 - 1e-4;

/// Names one started [`Play`], to cancel it and to recognise its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlayId(u64);

impl PlayId {
    /// A name no other play on this thread has.
    #[must_use]
    pub fn next() -> Self {
        thread_local! {
            static NEXT: Cell<u64> = const { Cell::new(1) };
        }
        Self(NEXT.with(|next| next.replace(next.get() + 1)))
    }
}

/// How a step of a [`Timeline`] gets to its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    /// A spring. It takes over the speed the value has, and goes on settling past the step's time
    /// unless another step begins.
    Spring(SpringConfig),
    /// A curve over exactly the step's time, at rest at the end of it.
    Curve(Curve),
}

/// One step of a [`Timeline`], from wherever the value is when it begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimelineStep {
    /// When it begins, in seconds from the start of a pass.
    pub at: f32,
    /// How long it counts for (seconds): when the next one may begin, and where it begins on the
    /// way back.
    pub secs: f32,
    /// Where it goes, or [`TO_START`](Self::TO_START).
    pub to: f32,
    /// How it gets there.
    pub ease: Ease,
}

impl TimelineStep {
    /// A [`to`](Self::to) that is where the track began. That is only known once it does, so a
    /// motion that repeats inside another one cannot write it down.
    pub const TO_START: f32 = f32::NEG_INFINITY;

    /// Where the step goes on a track that began at `from`.
    fn target(&self, from: f32) -> f32 {
        if self.to == Self::TO_START { from } else { self.to }
    }
}

/// Steps at fixed times, played once or over and over.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    /// Seconds before the first pass.
    pub delay: f32,
    /// The steps, in the order they begin. One that begins while another runs takes over from it.
    pub steps: Vec<TimelineStep>,
    /// Seconds from one pass to the next: how long the whole play takes, not only this track.
    pub pass_secs: f32,
    /// How many passes.
    pub count: RepeatCount,
    /// Whether every other pass plays backwards. Otherwise each one starts over.
    pub auto_reverse: bool,
}

impl Timeline {
    /// Seconds until the first step begins.
    pub(super) fn begins_at(&self) -> f32 {
        self.delay + self.steps.first().map_or(self.pass_secs, |step| step.at)
    }

    /// Where the value rests once the last pass is through, or, for an endless one, where it can be
    /// left: at its start.
    pub(super) fn lands_at(&self, from: f32) -> f32 {
        let back = match self.count {
            RepeatCount::Infinite => true,
            RepeatCount::Finite(n) => self.auto_reverse && n.max(1) % 2 == 0,
        };
        if back { from } else { self.steps.last().map_or(from, |step| step.target(from)) }
    }

    /// The same schedule with every spring replaced by what `change` makes of it.
    pub(super) fn map_springs(mut self, change: impl Fn(SpringConfig) -> SpringConfig) -> Self {
        for step in &mut self.steps {
            if let Ease::Spring(spring) = &mut step.ease {
                *spring = change(*spring);
            }
        }
        self
    }

    /// The `n`th step to begin in a pass: when, and where it goes. On the way `back` the steps run
    /// in reverse, each one to where it came from.
    fn nth(&self, n: usize, back: bool, from: f32) -> Option<(f32, f32, &TimelineStep)> {
        if !back {
            return self.steps.get(n).map(|step| (step.at, step.target(from), step));
        }
        let i = self.steps.len().checked_sub(n + 1)?;
        let step = &self.steps[i];
        let to = if i == 0 { from } else { self.steps[i - 1].target(from) };
        Some(((self.pass_secs - step.at - step.secs).max(0.0), to, step))
    }

    /// Advances the value by `dt`. `None` while there is more to come; the last pass is over once
    /// its time is up and its last spring has settled.
    pub(super) fn advance(&self, st: &mut DriverState, value: &mut f32, velocity: &mut f32, from: f32, dt: f32) -> Option<f32> {
        let inner = st.inner.get_or_insert_with(|| Box::new(DriverState::default()));
        let mut dt = dt;
        loop {
            let lead = if st.passes == 0 { self.delay } else { 0.0 };
            let begun = st.cursor as usize;
            let last_pass = matches!(self.count, RepeatCount::Finite(n) if st.passes + 1 >= n);
            // What comes next: another step, another pass, or nothing.
            let next = match self.nth(begun, st.phase, from) {
                Some((at, ..)) => lead + at,
                None if last_pass => f32::INFINITY,
                None => lead + self.pass_secs,
            };
            let left = next - st.elapsed;
            let run = left.clamp(0.0, dt);
            let mut settled = true;
            if let Some((at, to, step)) = begun.checked_sub(1).and_then(|n| self.nth(n, st.phase, from)) {
                let start = *st.start.get_or_insert(*value);
                settled = match step.ease {
                    Ease::Spring(spring) => {
                        step_leaf(&Driver::Spring(spring), inner, value, velocity, start, to, run).is_some()
                    }
                    Ease::Curve(curve) => {
                        let progress = if step.secs > 0.0 { (st.elapsed + run - lead - at) / step.secs } else { 1.0 };
                        let there = progress >= AT_THE_END;
                        let curve = if st.phase { curve.reversed() } else { curve };
                        if !inner.phase {
                            inner.phase = true;
                            inner.carried = curve.carries(*velocity, to - start, step.secs);
                        }
                        let carried = super::carried_on(inner.carried, progress * step.secs, progress);
                        let was = std::mem::replace(
                            value,
                            if there { to } else { start + (to - start) * curve.eval(progress) + carried },
                        );
                        if there {
                            *velocity = 0.0;
                        } else if run > 0.0 {
                            *velocity = (*value - was) / run;
                        }
                        there
                    }
                };
            }
            if left > dt {
                st.elapsed += dt;
                let over = next.is_infinite() && settled && st.elapsed >= lead + self.pass_secs;
                return over.then_some(0.0);
            }
            dt -= run;
            st.elapsed = next;
            if begun < self.steps.len() {
                st.cursor += 1;
                st.start = Some(*value);
                inner.restart();
                continue;
            }
            // The end of a pass is shown before the next one starts.
            if dt <= 0.0 {
                return None;
            }
            st.passes = st.passes.saturating_add(1);
            (st.elapsed, st.cursor, st.start) = (0.0, 0, None);
            if self.auto_reverse {
                st.phase = !st.phase;
            } else {
                (*value, *velocity) = (from, 0.0);
            }
            if self.pass_secs < MIN_CYCLE_SECS {
                return None;
            }
        }
    }
}

/// What a [`PlayTrack`] moves.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayTarget {
    /// A scalar channel; steps go to its values.
    Channel(Channel),
    /// The background color; the first step goes to `1.0`, which is the first of these stops, the
    /// next to `2.0`, and so on.
    Color {
        /// The color to start from instead of the one the view has.
        start: Option<MotionColor>,
        /// Where the steps go.
        stops: Vec<MotionColor>,
    },
}

/// One property of one node in a [`Play`].
#[derive(Clone, Debug, PartialEq)]
pub struct PlayTrack {
    /// The node it moves.
    pub node: NodeId,
    /// The property it moves.
    pub target: PlayTarget,
    /// The value the channel is set to when the play starts, for a play that does not start from
    /// where the view is. Behind another track of the play on the same property it is set as this
    /// one begins. `None` leaves the property to whatever is moving it until the first step
    /// begins, and goes on from there.
    pub start: Option<f32>,
    /// When it goes where.
    pub timeline: Timeline,
    /// What it asks of the display.
    pub priority: MotionPriority,
}

impl PlayTrack {
    /// What it moves, if it goes on from wherever that is; `None` when it sets a value of its own.
    pub(super) fn continues(&self) -> Option<(NodeId, Option<Channel>)> {
        match &self.target {
            PlayTarget::Channel(channel) => self.start.is_none().then_some((self.node, Some(*channel))),
            PlayTarget::Color { start, .. } => start.is_none().then_some((self.node, None)),
        }
    }
}

/// A composition to start. Its tracks begin on the same frame, and it ends when the last one does.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    /// The name its end is reported under.
    pub id: PlayId,
    /// Its tracks. Several may move the same property one after another.
    pub tracks: Vec<PlayTrack>,
}

impl Play {
    /// Every node it moves, some of them more than once.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.tracks.iter().map(|track| track.node)
    }
}

/// A play with tracks still to come.
#[derive(Clone, Debug)]
pub(super) struct Running {
    id: PlayId,
    live: u32,
    /// Whether every track that is over ran to its end.
    finished: bool,
}

impl Track {
    /// Seconds until its first step begins.
    pub(super) fn begins_in(&self) -> f32 {
        match &self.driver {
            Driver::Timeline(line) if self.waiting => line.begins_at() - self.state.elapsed,
            _ => 0.0,
        }
    }

    /// Whether `other` moves the same property of the same node.
    fn shares(&self, other: &Track) -> bool {
        let property = match (&self.lane, &other.lane) {
            (Lane::Channel(a), Lane::Channel(b)) => a == b,
            (Lane::Color(_), Lane::Color(_)) => true,
            _ => false,
        };
        property && self.active && other.active && self.node == other.node && self.exit_ghost.is_none() && other.exit_ghost.is_none()
    }

    /// Goes straight to where its driver would have ended, over `secs`.
    pub(super) fn land(&mut self, secs: f32) {
        let end = lands_at(&self.driver, self.from, self.to);
        (self.from, self.to) = (self.value, end);
        if let Lane::Color(stops) = &mut self.lane {
            *stops = vec![color_at(stops, self.value), color_at(stops, end)];
            (self.from, self.value, self.to) = (0.0, 0.0, 1.0);
        }
        self.velocity = 0.0;
        self.driver = Driver::Timing(Timing::new(secs, Curve::ease_out()));
        self.state = DriverState::default();
    }
}

impl MotionEngine {
    /// Starts every track of `play`. Whatever already moves one of its properties goes on until the
    /// track's first step begins, and the track then goes on from there, at the speed it has.
    ///
    /// A property a finger is holding is left alone, and the play then counts as cut short. Under
    /// reduced motion everything that travels jumps to where the play would have ended, and
    /// opacity and color fade there.
    pub fn play(&mut self, play: Play) {
        let Play { id, tracks } = play;
        // Counts as a track itself until they have all started.
        self.plays.push(Running { id, live: 1, finished: true });
        for track in tracks {
            self.start_track(id, track);
        }
        if self.reduce_motion_active() {
            self.land(|track| track.play == Some(id));
        }
        self.leave_play(id, Over::Done);
    }

    /// Stops `id` where it is. A play that is over already is left alone.
    pub fn cancel(&mut self, id: PlayId) {
        for i in 0..self.tracks.len() {
            if self.tracks[i].active && self.tracks[i].play == Some(id) {
                self.free_slot(i, Over::Cut);
            }
        }
    }

    /// Puts everything `id` moves where it would have ended, on the next step.
    pub fn finish(&mut self, id: PlayId) {
        self.land_over(0.0, |track| track.play == Some(id));
    }

    /// The plays that ended since the last call, each with whether it ran to its end. It did not
    /// when something else took over one of its properties, a view went away, or it was cancelled.
    #[must_use]
    pub fn take_ended(&mut self) -> Vec<(PlayId, bool)> {
        std::mem::take(&mut self.ended)
    }

    fn start_track(&mut self, id: PlayId, track: PlayTrack) {
        let PlayTrack { node, target, start, timeline, priority } = track;
        let due = timeline.begins_at() <= 0.0;
        let rest = self.at_rest(node);
        let (lane, value, start) = match target {
            PlayTarget::Channel(channel) => (Lane::Channel(channel), rest.value(channel), start),
            PlayTarget::Color { start: color, stops } => {
                let from = color.unwrap_or_else(|| MotionColor::from_srgb_u32(rest.color_rgba));
                (Lane::Color(std::iter::once(from).chain(stops).collect()), 0.0, color.map(|_| 0.0))
            }
        };
        let driver = match lane {
            Lane::Channel(channel) => super::channel_rest(Driver::Timeline(timeline), channel),
            Lane::Color(_) => super::unit_rest(Driver::Timeline(timeline)),
        };
        if let Some(play) = self.plays.iter_mut().find(|play| play.id == id) {
            play.live += 1;
        }
        let index = self
            .alloc(Track {
                play: Some(id),
                waiting: true,
                own_start: start,
                ..Track::new(node, lane, value, 0.0, value, driver, priority)
            })
            .index as usize;
        // It is newer than anything still waiting for its turn on this property.
        let mut older = self.next_on_node(index);
        while let Some(i) = older {
            older = self.next_on_node(i);
            let other = &self.tracks[i];
            if other.waiting && other.play != Some(id) && other.shares(&self.tracks[index]) {
                self.free_slot(i, Over::Cut);
            }
        }
        // A value of its own shows from the start of the play, unless an earlier part has the property.
        let first = |engine: &Self| {
            let shares = |i: usize| engine.tracks[i].play == Some(id) && engine.tracks[i].shares(&engine.tracks[index]);
            !engine.on_node(node).any(|i| i != index && shares(i))
        };
        if due || (start.is_some() && first(self)) {
            self.begin(index);
        }
    }

    /// Counts a track of `id` out, and ends the play with the last one.
    pub(super) fn leave_play(&mut self, id: PlayId, over: Over) {
        let Some(at) = self.plays.iter().position(|play| play.id == id) else { return };
        let play = &mut self.plays[at];
        play.live -= 1;
        play.finished &= over == Over::Done;
        if play.live == 0 {
            let play = self.plays.swap_remove(at);
            self.ended.push((play.id, play.finished));
        }
    }

    /// Lets the waiting track at `i` begin if its time comes within `dt`; `false` while it does not.
    pub(super) fn begin_if_due(&mut self, i: usize, dt: f32) -> bool {
        if self.tracks[i].begins_in() > dt {
            self.tracks[i].state.elapsed += dt;
            return false;
        }
        self.begin(i)
    }

    /// Hands the track at `i` its property, from where that is and at the speed it has. `false` when
    /// a finger holds the property, which ends the track.
    fn begin(&mut self, i: usize) -> bool {
        let (node, play) = (self.tracks[i].node, self.tracks[i].play);
        let channel = match self.tracks[i].lane {
            Lane::Channel(channel) => Some(channel),
            Lane::Color(_) => None,
        };
        if channel.is_some_and(|channel| self.is_held(node, channel)) {
            self.free_slot(i, Over::Cut);
            return false;
        }
        let rest = self.at_rest(node);
        let mut color = MotionColor::from_srgb_u32(rest.color_rgba);
        let mut live = channel.map_or((0.0, 0.0), |channel| (rest.value(channel), 0.0));
        let mut on_node = self.on_node(node).next();
        while let Some(j) = on_node {
            on_node = self.next_on_node(j);
            let other = &self.tracks[j];
            if j == i || other.waiting || !other.shares(&self.tracks[i]) {
                continue;
            }
            match &other.lane {
                Lane::Channel(_) => live = (other.value, other.velocity),
                Lane::Color(stops) => color = color_at(stops, other.value),
            }
            // One part of a play after another is how it is meant to go.
            let over = if other.play == play { Over::Done } else { Over::Cut };
            self.free_slot(j, over);
        }
        if let Some(channel) = channel
            && let Some(queued) = self.queued(node, channel)
        {
            live = (queued, 0.0);
            self.immediates.retain(|(n, c, _)| *n != node || *c != channel);
        }
        let track = &mut self.tracks[i];
        track.waiting = false;
        (track.value, track.velocity) = track.own_start.map_or(live, |start| (start, 0.0));
        track.from = track.value;
        if let Lane::Color(stops) = &mut track.lane
            && track.own_start.is_none()
        {
            stops[0] = color;
        }
        true
    }

    /// Ends the motion of the tracks `which` picks because motion is reduced now: at once, except
    /// that the opacity and color of a play and the opacity of an entrance or an exit fade.
    ///
    /// An exit that only travels has no opacity to fade with, and would be gone at once. It gets one.
    pub(super) fn land(&mut self, which: impl Fn(&Track) -> bool) {
        let opacity = Lane::Channel(Channel::Opacity);
        let fades = |ghost| self.tracks.iter().any(|t| t.active && t.exit_ghost == Some(ghost) && t.lane == opacity);
        let mut bare: Vec<(GhostId, MotionPriority)> = Vec::new();
        for track in self.tracks.iter().filter(|t| t.active && which(t)) {
            if let Some(ghost) = track.exit_ghost
                && !fades(ghost)
                && !bare.iter().any(|(known, _)| *known == ghost)
            {
                bare.push((ghost, track.priority));
            }
        }
        self.land_over(REDUCED_FADE_SECS, which);
        for (ghost, priority) in bare {
            let shown = self.pose(ghost.0).copied().unwrap_or_else(|| self.declared(ghost.0)).opacity;
            let driver = Driver::Timing(Timing::new(0.0, Curve::linear()));
            let id = self.start_exit(ghost, Channel::Opacity, shown, 0.0, 0.0, driver, priority);
            self.tracks[id.index as usize].land(REDUCED_FADE_SECS);
        }
    }

    /// Sends the tracks `which` picks to where they would have ended, with `fade` seconds for the
    /// opacity and color of a play, an entrance or an exit and none for anything else. What leaves does not go
    /// on to where it was going: it stays where it is, and fades there.
    fn land_over(&mut self, fade: f32, which: impl Fn(&Track) -> bool) {
        let secs = |track: &Track| {
            let fades = matches!(track.lane, Lane::Color(_) | Lane::Channel(Channel::Opacity));
            if fades && (track.play.is_some() || track.enters || track.exit_ghost.is_some()) { fade } else { 0.0 }
        };
        for track in self.tracks.iter_mut().filter(|t| t.active && !t.waiting && which(t)) {
            if track.exit_ghost.is_some() && !matches!(track.lane, Lane::Channel(Channel::Opacity)) {
                track.to = track.value;
                track.driver = Driver::Timing(Timing::new(0.0, Curve::linear()));
            }
            track.land(secs(track));
        }
        // The parts that have not begun follow in turn, each as if the one before it had arrived.
        loop {
            let waiting = self.tracks.iter().enumerate().filter(|(_, t)| t.active && t.waiting && which(t));
            let Some((i, _)) = waiting.min_by(|(_, a), (_, b)| a.begins_in().total_cmp(&b.begins_in())) else {
                return;
            };
            let before = self.on_node(self.tracks[i].node).map(|j| &self.tracks[j]);
            let before = before.filter(|t| !t.waiting && t.shares(&self.tracks[i])).last().map(|t| match &t.lane {
                Lane::Channel(_) => (t.to, None),
                Lane::Color(stops) => (0.0, Some(color_at(stops, t.to))),
            });
            if !self.begin(i) {
                continue;
            }
            let track = &mut self.tracks[i];
            if let Some((arrived, color)) = before
                && track.own_start.is_none()
            {
                track.from = arrived;
                if let (Lane::Color(stops), Some(color)) = (&mut track.lane, color) {
                    // The color on screen moves in front of the one this part starts from.
                    let shown = std::mem::replace(&mut stops[0], color);
                    let end = color_at(stops, lands_at(&track.driver, 0.0, 0.0));
                    *stops = vec![shown, end];
                    track.driver = Driver::Timing(Timing::new(0.0, Curve::linear()));
                    (track.from, track.to) = (0.0, 1.0);
                }
            }
            track.land(secs(track));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{PanMotionAxis, PanMotionConfig, PanPhase, PanSample};

    const DT: f32 = 1.0 / 100.0;
    const X: Channel = Channel::TranslateX;

    fn node(n: u64) -> NodeId {
        crate::id::node_id_from_u64(n)
    }

    fn line(at: f32, secs: f32, to: f32) -> TimelineStep {
        TimelineStep { at, secs, to, ease: Ease::Curve(Curve::linear()) }
    }

    fn spring(at: f32, secs: f32, to: f32) -> TimelineStep {
        TimelineStep { at, secs, to, ease: Ease::Spring(SpringConfig::new(secs, 0.2)) }
    }

    fn once(steps: Vec<TimelineStep>) -> Timeline {
        let pass_secs = steps.iter().map(|s| s.at + s.secs).fold(0.0, f32::max);
        Timeline { delay: 0.0, steps, pass_secs, count: RepeatCount::Finite(1), auto_reverse: false }
    }

    fn track(n: u64, channel: Channel, timeline: Timeline) -> PlayTrack {
        PlayTrack {
            node: node(n),
            target: PlayTarget::Channel(channel),
            start: None,
            timeline,
            priority: MotionPriority::HighImpact,
        }
    }

    fn play(e: &mut MotionEngine, tracks: Vec<PlayTrack>) -> PlayId {
        let id = PlayId::next();
        e.play(Play { id, tracks });
        id
    }

    /// Advances `e` to `secs` from now in frames of 10 ms.
    fn run(e: &mut MotionEngine, secs: f32) {
        for _ in 0..(secs / DT).round() as usize {
            e.step(DT);
        }
    }

    fn at(e: &MotionEngine, n: u64, channel: Channel) -> f32 {
        e.pose(node(n)).copied().unwrap_or_else(|| e.declared(node(n))).value(channel)
    }

    #[track_caller]
    fn near(found: f32, wanted: f32) {
        assert!((found - wanted).abs() < 0.6, "{found} is not {wanted}");
    }

    /// A curve took over at rest, and the view stood still for a moment before it went on.
    #[test]
    fn a_curve_that_takes_over_goes_on_at_the_speed_there_was() {
        for (curve, to) in [
            (Curve::ease_in_out(), 200.0),
            (Curve::ease_out(), 200.0),
            (Curve::linear(), 200.0),
            (Curve::ease_in_out(), 0.0),
        ] {
            let mut e = MotionEngine::new();
            play(&mut e, vec![track(1, X, once(vec![spring(0.0, 0.5, 100.0)]))]);
            run(&mut e, 0.1);
            let places: Vec<f32> = (0..3)
                .map(|step| {
                    if step == 1 {
                        let ease = Ease::Curve(curve);
                        play(&mut e, vec![track(1, X, once(vec![TimelineStep { at: 0.0, secs: 0.4, to, ease }]))]);
                    }
                    let was = at(&e, 1, X);
                    e.step(DT);
                    (at(&e, 1, X) - was) / DT
                })
                .collect();
            assert!(places[0] > 300.0, "it moves: {places:?}");
            if curve == Curve::ease_out() {
                // It leaps by itself, and must not hold the view back for that.
                assert!(places[1] > places[0] * 0.9 && places[2] > 0.0, "{places:?}");
            } else {
                assert!((places[1] - places[0]).abs() < places[0] * 0.12, "{curve:?} to {to}: {places:?}");
            }
            run(&mut e, 0.6);
            assert_eq!(at(&e, 1, X), to);
            assert_eq!(e.take_ended().len(), 2);
            assert!(e.is_idle());
        }
    }

    #[test]
    fn a_step_begins_on_time_while_the_spring_before_it_settles() {
        let mut e = MotionEngine::new();
        play(&mut e, vec![track(1, X, once(vec![spring(0.0, 0.4, 100.0)])), track(2, X, once(vec![line(0.4, 0.2, 100.0)]))]);
        run(&mut e, 0.5);
        assert!(at(&e, 1, X) != 100.0, "the spring is still settling");
        near(at(&e, 2, X), 50.0);
    }

    #[test]
    fn a_repeat_keeps_its_tracks_together_there_and_back() {
        let mut e = MotionEngine::new();
        let looped = |step| Timeline { pass_secs: 0.6, count: RepeatCount::Finite(3), auto_reverse: true, ..once(vec![step]) };
        let id = play(&mut e, vec![track(1, X, looped(line(0.0, 0.3, 100.0))), track(2, X, looped(line(0.3, 0.3, 100.0)))]);
        // When, and where the two are: one after the other there, in reverse order back.
        let mut now = 0.0;
        for (when, first, second) in [
            (0.15, 50.0, 0.0), (0.45, 100.0, 50.0), (0.75, 100.0, 50.0), (1.05, 50.0, 0.0), (1.35, 50.0, 0.0), (1.65, 100.0, 50.0),
        ] {
            run(&mut e, when - now);
            now = when;
            near(at(&e, 1, X), first);
            near(at(&e, 2, X), second);
        }
        assert!(e.take_ended().is_empty());
        run(&mut e, 0.2);
        assert_eq!(e.take_ended(), vec![(id, true)]);
        assert_eq!((at(&e, 1, X), at(&e, 2, X)), (100.0, 100.0));
        assert!(e.is_idle());
    }

    #[test]
    fn a_repeat_that_does_not_reverse_starts_over_each_time() {
        let mut e = MotionEngine::new();
        play(&mut e, vec![track(1, X, Timeline { count: RepeatCount::Infinite, ..once(vec![line(0.0, 0.2, 100.0)]) })]);
        run(&mut e, 60.1);
        near(at(&e, 1, X), 50.0);
        run(&mut e, 0.05);
        near(at(&e, 1, X), 75.0);
        assert!(!e.is_idle());
    }

    #[test]
    fn the_way_back_retraces_the_curve() {
        let mut e = MotionEngine::new();
        let step = TimelineStep { at: 0.0, secs: 0.5, to: 100.0, ease: Ease::Curve(Curve::ease_out()) };
        play(&mut e, vec![track(1, X, Timeline { count: RepeatCount::Infinite, auto_reverse: true, ..once(vec![step]) })]);
        run(&mut e, 0.1);
        let there = at(&e, 1, X);
        assert!(there > 40.0, "an ease-out is ahead early on, got {there}");
        run(&mut e, 0.8);
        near(at(&e, 1, X), there);
    }

    #[test]
    fn what_moves_a_view_goes_on_until_a_delayed_part_begins() {
        let mut e = MotionEngine::new();
        play(&mut e, vec![track(1, X, once(vec![line(0.0, 1.0, 100.0)]))]);
        run(&mut e, 0.1);
        let late = Timeline { delay: 0.2, ..once(vec![spring(0.0, 0.4, 0.0)]) };
        play(&mut e, vec![track(1, X, late)]);
        run(&mut e, 0.1);
        near(at(&e, 1, X), 20.0);
        run(&mut e, 0.11);
        // It takes over at 30 moving right at 100 points a second, overshooting past 30 before turning back.
        assert!(at(&e, 1, X) > 30.2, "the speed was dropped: {}", at(&e, 1, X));
        run(&mut e, 2.0);
        assert_eq!(at(&e, 1, X), 0.0);
        let ended: Vec<bool> = e.take_ended().into_iter().map(|(_, finished)| finished).collect();
        assert_eq!(ended, [false, true], "the first was cut short, the second was not");
    }

    #[test]
    fn a_start_of_its_own_shows_while_the_play_waits() {
        let mut e = MotionEngine::new();
        let fade = Timeline { delay: 0.3, ..once(vec![line(0.0, 0.2, 1.0)]) };
        play(&mut e, vec![PlayTrack { start: Some(0.0), ..track(1, Channel::Opacity, fade) }]);
        run(&mut e, 0.1);
        assert_eq!(at(&e, 1, Channel::Opacity), 0.0, "a row must not flash before its turn");
        run(&mut e, 0.3);
        near(at(&e, 1, Channel::Opacity) * 100.0, 50.0);
    }

    #[test]
    fn parts_that_follow_each_other_on_one_property_are_not_cut_short() {
        let mut e = MotionEngine::new();
        let id = play(&mut e, vec![track(1, X, once(vec![spring(0.0, 0.3, 100.0)])), track(1, X, once(vec![spring(0.3, 0.3, 20.0)]))]);
        run(&mut e, 0.29);
        assert!(at(&e, 1, X) > 80.0);
        run(&mut e, 2.0);
        assert_eq!(at(&e, 1, X), 20.0);
        assert_eq!(e.take_ended(), vec![(id, true)], "once, at the very end");
    }

    #[test]
    fn a_later_part_with_a_start_of_its_own_waits_for_the_one_before_it() {
        let mut e = MotionEngine::new();
        let second = PlayTrack { start: Some(0.0), ..track(1, X, once(vec![line(0.4, 0.2, 10.0)])) };
        let id = play(&mut e, vec![track(1, X, once(vec![line(0.0, 0.2, 100.0)])), second]);
        run(&mut e, 0.1);
        near(at(&e, 1, X), 50.0);
        run(&mut e, 0.2);
        assert_eq!(at(&e, 1, X), 100.0, "the first part is not cut short");
        run(&mut e, 0.2);
        near(at(&e, 1, X), 5.0);
        run(&mut e, 0.2);
        assert_eq!((at(&e, 1, X), e.take_ended()), (10.0, vec![(id, true)]));
    }

    #[test]
    fn a_play_that_is_interrupted_says_so() {
        let long = || vec![track(1, X, once(vec![line(0.0, 1.0, 100.0)])), track(2, X, once(vec![line(0.0, 0.1, 100.0)]))];
        type Interrupt = fn(&mut MotionEngine, PlayId);
        let interruptions: [(&str, Interrupt); 5] = [
            ("another play", |e, _| {
                play(e, vec![track(1, X, once(vec![line(0.0, 0.1, 0.0)]))]);
            }),
            ("a layout move", |e, _| {
                let inverted = e.flip_from_pose(node(1), (0.0, 0.0, 10.0, 10.0), (50.0, 0.0, 10.0, 10.0));
                e.start_flip(node(1), inverted, SpringConfig::movement());
            }),
            ("a finger", |e, _| {
                let began = PanSample { node: node(1), phase: PanPhase::Began, tx: 0.0, ty: 0.0, vx: 0.0, vy: 0.0 };
                e.apply_pan_sample(began, &PanMotionConfig::new(PanMotionAxis::X));
            }),
            ("the view going away", |e, _| {
                e.stop_node(node(1));
            }),
            ("the app", |e, id| e.cancel(id)),
        ];
        for (what, interrupt) in interruptions {
            let mut e = MotionEngine::new();
            let id = play(&mut e, long());
            run(&mut e, 0.5);
            assert!(e.take_ended().is_empty());
            interrupt(&mut e, id);
            assert!(!e.is_idle(), "{what}: the end still has to be reported");
            assert_eq!(e.take_ended().first(), Some(&(id, false)), "{what}");
        }
    }

    #[test]
    fn cancelling_leaves_a_view_where_it_is_and_finishing_puts_it_at_the_end() {
        for finish in [false, true] {
            let mut e = MotionEngine::new();
            let parts = vec![
                track(1, X, once(vec![line(0.0, 1.0, 100.0)])),
                // Then back a little, and after that a wobble that ends where it began.
                track(1, X, once(vec![line(1.0, 1.0, 60.0)])),
                track(1, X, Timeline { delay: 2.0, count: RepeatCount::Finite(4), auto_reverse: true, ..once(vec![line(0.0, 0.1, 70.0)]) }),
            ];
            let id = play(&mut e, parts);
            run(&mut e, 0.5);
            if finish { e.finish(id) } else { e.cancel(id) }
            e.step(DT);
            near(at(&e, 1, X), if finish { 60.0 } else { 50.0 });
            assert_eq!(e.take_ended(), vec![(id, finish)]);
            assert!(e.is_idle());
        }
    }

    #[test]
    fn a_view_under_a_finger_is_left_alone() {
        let config = PanMotionConfig::new(PanMotionAxis::X);
        let sample = |phase, tx| PanSample { node: node(1), phase, tx, ty: 0.0, vx: 0.0, vy: 0.0 };
        // Held before the play starts, and grabbed before its turn comes.
        for delay in [0.0, 0.2] {
            let mut e = MotionEngine::new();
            if delay == 0.0 {
                e.apply_pan_sample(sample(PanPhase::Began, 0.0), &config);
            }
            let id = play(&mut e, vec![track(1, X, Timeline { delay, ..once(vec![line(0.0, 0.1, 100.0)]) })]);
            e.apply_pan_sample(sample(PanPhase::Began, 0.0), &config);
            e.apply_pan_sample(sample(PanPhase::Changed, 30.0), &config);
            run(&mut e, 0.5);
            assert_eq!(at(&e, 1, X), 30.0, "it moved out from under the finger");
            assert_eq!(e.take_ended(), vec![(id, false)]);
        }
    }

    #[test]
    fn reduced_motion_jumps_and_fades_instead() {
        let start = |e: &mut MotionEngine| {
            play(e, vec![
                track(1, X, Timeline { delay: 0.5, ..once(vec![spring(0.0, 0.4, 100.0)]) }),
                track(1, X, once(vec![spring(1.0, 0.4, 40.0)])),
                track(1, Channel::Opacity, once(vec![line(0.0, 2.0, 0.0)])),
                track(2, Channel::ScaleX, Timeline { count: RepeatCount::Infinite, auto_reverse: true, ..once(vec![line(0.0, 0.5, 1.5)]) }),
            ])
        };
        for from_the_start in [true, false] {
            let mut e = MotionEngine::new();
            e.set_system_reduce_motion(from_the_start);
            let id = start(&mut e);
            if !from_the_start {
                run(&mut e, 0.1);
                e.set_system_reduce_motion(true);
            }
            e.step(DT);
            assert_eq!(at(&e, 1, X), 40.0, "what travels goes to the end of its last part at once");
            assert_eq!(at(&e, 2, Channel::ScaleX), 1.0, "an endless repeat rests where it began");
            let fading = at(&e, 1, Channel::Opacity);
            assert!(fading > 0.05 && fading < 1.0, "opacity fades, got {fading}");
            run(&mut e, 0.16);
            assert_eq!(at(&e, 1, Channel::Opacity), 0.0);
            assert_eq!(e.take_ended(), vec![(id, true)]);
            assert!(e.is_idle(), "nothing keeps the display awake");
        }
    }

    #[test]
    fn a_color_goes_through_its_stops_and_on_from_where_it_was() {
        let color = |rgba| MotionColor::from_srgb_u32(rgba);
        let fade = |e: &mut MotionEngine, start: Option<u32>, stops: &[u32]| {
            let steps = (0..stops.len()).map(|i| line(i as f32 * 0.2, 0.2, i as f32 + 1.0)).collect();
            play(e, vec![PlayTrack {
                target: PlayTarget::Color { start: start.map(color), stops: stops.iter().copied().map(color).collect() },
                ..track(1, X, once(steps))
            }]);
        };
        let shown = |e: &MotionEngine| e.pose(node(1)).map_or(0, |pose| pose.color_rgba);
        let (red, green, blue) = (0xFF00_00FF, 0x00FF_00FF, 0x0000_FFFF);
        let mut e = MotionEngine::new();
        fade(&mut e, Some(red), &[green, blue]);
        e.step(0.0);
        assert_eq!(shown(&e), red);
        run(&mut e, 0.1);
        assert_eq!(shown(&e), color(red).lerp(color(green), 0.5).to_srgb_u32());
        run(&mut e, 0.2);
        let halfway = shown(&e);
        fade(&mut e, None, &[red]);
        e.step(0.0);
        assert_eq!(shown(&e), halfway, "the next one starts from what is on screen");
        run(&mut e, 0.3);
        assert_eq!(shown(&e), red);
    }

    #[test]
    fn a_value_that_holds_still_is_written_once() {
        let mut e = MotionEngine::new();
        play(&mut e, vec![track(1, X, once(vec![line(0.0, 0.1, 50.0), line(0.5, 0.1, 100.0)]))]);
        run(&mut e, 0.12);
        assert_eq!(at(&e, 1, X), 50.0);
        assert!(e.step(DT).is_empty(), "nothing changed, so there is nothing to write");
        assert!(!e.step(0.0).is_empty(), "a host that asks for the pose gets it");
        run(&mut e, 0.4);
        assert!(!e.step(DT).is_empty());
    }

    #[test]
    fn a_hitch_does_not_change_where_anything_is() {
        let start = |e: &mut MotionEngine| {
            let timeline = Timeline { delay: 0.05, count: RepeatCount::Finite(5), auto_reverse: true, ..once(vec![line(0.0, 0.07, 10.0), line(0.1, 0.05, 90.0)]) };
            play(e, vec![track(1, X, timeline)]);
        };
        let (mut smooth, mut rough) = (MotionEngine::new(), MotionEngine::new());
        start(&mut smooth);
        start(&mut rough);
        for _ in 0..12 {
            run(&mut smooth, 0.06);
            rough.step(0.06);
            near(at(&rough, 1, X), at(&smooth, 1, X));
        }
    }

    #[test]
    fn a_step_can_go_back_to_where_its_track_began() {
        let mut e = MotionEngine::new();
        e.set_channel_immediate(node(1), X, 30.0);
        e.step(DT);
        let there_and_back = once(vec![line(0.0, 0.2, 100.0), line(0.2, 0.2, TimelineStep::TO_START)]);
        play(&mut e, vec![track(1, X, there_and_back.clone())]);
        run(&mut e, 0.2);
        near(at(&e, 1, X), 100.0);
        run(&mut e, 0.1);
        near(at(&e, 1, X), 65.0);
        run(&mut e, 0.2);
        assert_eq!(at(&e, 1, X), 30.0);

        // Landing goes there too, and not to the number that stands for it.
        e.set_system_reduce_motion(true);
        play(&mut e, vec![track(1, X, there_and_back)]);
        e.step(DT);
        assert_eq!(at(&e, 1, X), 30.0);
    }

    #[test]
    fn a_repeat_of_nothing_still_returns() {
        for auto_reverse in [false, true] {
            let mut e = MotionEngine::new();
            play(&mut e, vec![track(1, X, Timeline { count: RepeatCount::Infinite, auto_reverse, ..once(vec![line(0.0, 0.0, 5.0)]) })]);
            run(&mut e, 0.1);
        }
        let mut e = MotionEngine::new();
        let id = play(&mut e, Vec::new());
        assert_eq!(e.take_ended(), vec![(id, true)], "an empty play is over at once");
    }
}
