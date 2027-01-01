//! Who may move a view.
//!
//! A view's transform, opacity, corner radius and color can each be moved by something, and only by
//! one thing at a time. From the strongest to the weakest:
//!
//! 1. **A finger** that drags the view, from touch-down until it lifts.
//! 2. **The engine**: a [`Play`](super::Play), an entrance, a layout transition, what a drag turns
//!    into once it is released, a value linked to a scroll offset or to [another view](super::MotionLink).
//! 3. **The platform**: an effect (`pop`, `shake`, press feedback) or the transition of a style
//!    change, both of which the OS runs by itself.
//!
//! Whoever starts takes the property from an equal or a weaker one and goes on from what is on
//! screen. Whoever comes along while a stronger one is at work does not play: an effect is dropped,
//! and a style change becomes the place where the running motion ends.
//!
//! Hosts do not decide any of this. They pass every flush through [`MotionEngine::reconcile`], ask
//! [`MotionEngine::lend`] before they play an effect, and let [`MotionEngine::take_back`] stop what
//! the platform is playing before the engine moves the same view.

use super::{
    Channel, Driver, GhostId, Lane, MotionColor, MotionEngine, MotionFrame, MotionPriority, MotionRequest, Preset,
    PresetTrack, ResolvedPreset, SpringConfig, REDUCED_FADE_SECS, REQUESTS,
};
use crate::id::{NodeId, NodeMap};
use crate::mutation::MutationOp;

/// The channels that make up a view's transform.
const TRANSFORM: [Channel; 5] =
    [Channel::TranslateX, Channel::TranslateY, Channel::ScaleX, Channel::ScaleY, Channel::RotateDeg];

/// What the tree declares for one node.
#[derive(Clone, Copy, Debug)]
pub(super) struct Declared {
    /// How the view looks when nothing moves it.
    pub(super) look: MotionFrame,
    /// The opacity of its visibility and the one of its transform, which multiply.
    alphas: (f32, f32),
}

impl Declared {
    fn blank(node: NodeId) -> Self {
        Self { look: MotionFrame::blank(node), alphas: (1.0, 1.0) }
    }
}

/// The spring that takes a channel home when nothing else says how: one that may overshoot a little
/// for what moves, and one that never does for opacity.
fn home(channel: Channel) -> SpringConfig {
    if channel == Channel::Opacity { SpringConfig::effects() } else { SpringConfig::movement() }
}

/// The properties a play that has not started yet will take from where they are.
fn about_to_play() -> Vec<(NodeId, Option<Channel>)> {
    REQUESTS.with(|queue| {
        let queue = queue.borrow();
        let plays = queue.iter().filter_map(|request| match request {
            MotionRequest::Play(play) => Some(play),
            _ => None,
        });
        plays.flat_map(|play| &play.tracks).filter_map(super::PlayTrack::continues).collect()
    })
}

impl MotionEngine {
    /// Whether a finger or the engine is moving `node`'s `channel`, or is about to.
    #[must_use]
    pub fn owns(&self, node: NodeId, channel: Channel) -> bool {
        self.is_held(node, channel)
            || self.queued(node, channel).is_some()
            || self.on_node(node).any(|i| self.tracks[i].drives(node, channel))
    }

    /// Asks for `node`'s transform and/or opacity on behalf of an effect the platform is about to
    /// play. `false` when a finger or the engine has it: the effect must not play.
    pub fn lend(&mut self, node: NodeId, transform: bool, opacity: bool) -> bool {
        if (transform && TRANSFORM.iter().any(|channel| self.owns(node, *channel)))
            || (opacity && self.owns(node, Channel::Opacity))
        {
            return false;
        }
        if transform || opacity {
            self.lent.insert(node, ());
        }
        true
    }

    /// Takes `node` back before the engine moves it. If the platform may still be animating the
    /// view, `halt` has to stop that where it is and say what the view shows, or `None` if there
    /// was nothing to stop. What the effect had not finished the engine brings home itself, so a
    /// button caught half pressed does not stay that way.
    pub fn take_back(&mut self, node: NodeId, halt: impl FnOnce(NodeId) -> Option<MotionFrame>) {
        if self.lent.remove(&node).is_none() {
            return;
        }
        let Some(shown) = halt(node) else { return };
        let rest = self.at_rest(node);
        for channel in TRANSFORM.into_iter().chain([Channel::Opacity]) {
            let (from, to) = (shown.value(channel), self.resting(node, channel).unwrap_or(rest.value(channel)));
            // Below this nobody sees it: a twentieth of a point, or half a percent.
            let visible = if matches!(channel, Channel::TranslateX | Channel::TranslateY) { 0.05 } else { 0.005 };
            if from.is_finite() && (from - to).abs() > visible && !self.owns(node, channel) {
                self.start_scalar(node, channel, from, 0.0, to, Driver::Spring(home(channel)), MotionPriority::Standard);
            }
        }
    }

    /// What the tree declares for `node`: how its view looks when nothing has moved it.
    #[must_use]
    pub fn declared(&self, node: NodeId) -> MotionFrame {
        self.declared.get(&node).map_or_else(|| MotionFrame::blank(node), |declared| declared.look)
    }

    /// Goes over the ops of a flush before they are applied, and takes note of what they declare.
    /// The notes on a node go with [`stop_node`](Self::stop_node), once its view is gone.
    ///
    /// A style change to a property something is moving must not write over it: the op keeps what
    /// is on screen, and the motion ends at the new value instead. A property that a [`Play`] from
    /// the same event is about to move keeps what is on screen too, so setting a signal and
    /// animating to its new value in one handler does what it says. Hiding a view is final: it
    /// ends whatever was fading it.
    ///
    /// [`Play`]: super::Play
    pub fn reconcile(&mut self, ops: &mut [MutationOp]) {
        let starting = about_to_play();
        self.take_links();
        for op in ops {
            // What the tree declares is about to be written over what a link has put there.
            if let MutationOp::SetVisibility { id, .. } | MutationOp::SetTransform { id, .. } | MutationOp::SetBackground { id, .. } = op {
                self.renew_links(*id);
            }
            match op {
                MutationOp::SetFrame { id, width, height, .. } if !self.zoomed.is_empty() => self.resize_zoomed(*id, (*width, *height)),
                MutationOp::SetVisibility { id, hidden, opacity, transition } => {
                    let node = *id;
                    let declared = self.declared.entry(node).or_insert_with(|| Declared::blank(node));
                    let was = declared.look;
                    declared.alphas.0 = *opacity;
                    declared.look.opacity = declared.alphas.0 * declared.alphas.1;
                    *opacity = declared.look.opacity;
                    if *hidden {
                        self.stop_channel(node, Channel::Opacity);
                        self.immediates.retain(|(n, c, _)| *n != node || *c != Channel::Opacity);
                        if let Some(pose) = self.poses.get_mut(&node) {
                            pose.opacity = *opacity;
                        }
                    } else if let Some(shown) = self.restyle(&was, Channel::Opacity, *opacity, &starting) {
                        (*opacity, *transition) = (shown, None);
                    }
                    if transition.is_some() {
                        self.lent.insert(node, ());
                    }
                }
                MutationOp::SetTransform { id, translate_x, translate_y, scale_x, scale_y, rotation_rad, opacity } => {
                    let node = *id;
                    let declared = self.declared.entry(node).or_insert_with(|| Declared::blank(node));
                    let was = declared.look;
                    declared.alphas.1 = *opacity;
                    let look = &mut declared.look;
                    (look.translate_x, look.translate_y) = (*translate_x, *translate_y);
                    (look.scale_x, look.scale_y, look.rotate_deg) = (*scale_x, *scale_y, rotation_rad.to_degrees());
                    look.opacity = declared.alphas.0 * declared.alphas.1;
                    let now = declared.look;
                    let mut keep = |channel| self.restyle(&was, channel, now.value(channel), &starting).unwrap_or(now.value(channel));
                    *translate_x = keep(Channel::TranslateX);
                    *translate_y = keep(Channel::TranslateY);
                    *scale_x = keep(Channel::ScaleX);
                    *scale_y = keep(Channel::ScaleY);
                    *rotation_rad = keep(Channel::RotateDeg).to_radians();
                    *opacity = keep(Channel::Opacity);
                }
                MutationOp::SetBackground { id, color_rgba, corner_radius, .. } => {
                    let node = *id;
                    let declared = self.declared.entry(node).or_insert_with(|| Declared::blank(node));
                    let was = declared.look;
                    (declared.look.color_rgba, declared.look.corner_radius) = (*color_rgba, *corner_radius);
                    if let Some(shown) = self.restyle(&was, Channel::CornerRadius, *corner_radius, &starting) {
                        *corner_radius = shown;
                    }
                    if let Some(shown) = self.recolor(&was, *color_rgba, &starting) {
                        *color_rgba = shown;
                    }
                }
                _ => {}
            }
        }
    }

    /// Decides what a style change does to a channel whose declared value was `was`. `None`:
    /// nothing is moving it, so the change applies. Otherwise what the view has to keep showing.
    fn restyle(&mut self, was: &MotionFrame, channel: Channel, now: f32, starting: &[(NodeId, Option<Channel>)]) -> Option<f32> {
        let node = was.node;
        if self.is_held(node, channel) {
            return Some(self.shown(node, channel).unwrap_or(was.value(channel)));
        }
        let flying = self.driving(node, channel).map(|t| t.value);
        if starting.contains(&(node, Some(channel))) {
            // The play goes on from here, so this has to be what the engine finds.
            let pose = self.poses.entry(node).or_insert(MotionFrame { changed: 0, ..*was });
            return Some(flying.unwrap_or_else(|| pose.value(channel)));
        }
        let driven = |engine: &Self| engine.on_node(node).any(|i| engine.tracks[i].drives(node, channel));
        if driven(self) && self.resting(node, channel) != Some(now) {
            self.retarget(node, channel, now);
        }
        if driven(self) {
            return Some(flying.unwrap_or_else(|| self.pose(node).unwrap_or(was).value(channel)));
        }
        if let Some(pose) = self.poses.get_mut(&node) {
            pose.write(channel, now);
        }
        self.note_rest(node, channel, now);
        None
    }

    /// Ends the motion of `node`'s `channel` at `to` instead of where it was going.
    fn retarget(&mut self, node: NodeId, channel: Channel, to: f32) {
        // Older than this change, so they do not get their turn.
        self.free_on_node(node, |t| t.waiting && t.drives(node, channel));
        let Some(at) = self.on_node(node).find(|&i| self.tracks[i].drives(node, channel)) else { return };
        let track = &mut self.tracks[at];
        if matches!(track.driver, Driver::Spring(_)) {
            track.to = to;
            return;
        }
        let priority = track.priority;
        if let Some((value, velocity)) = self.take_channel(node, channel) {
            self.start_scalar(node, channel, value, velocity, to, Driver::Spring(home(channel)), priority);
        }
    }

    /// [`Self::restyle`] for the background color.
    fn recolor(&mut self, was: &MotionFrame, now: u32, starting: &[(NodeId, Option<Channel>)]) -> Option<u32> {
        let node = was.node;
        let moving = self
            .on_node(node)
            .map(|i| &self.tracks[i])
            .find(|t| !t.waiting && t.exit_ghost.is_none() && matches!(t.lane, Lane::Color(_)));
        let flying = moving.and_then(|t| match &t.lane {
            Lane::Color(stops) => {
                let end = super::color_at(stops, super::lands_at(&t.driver, t.from, t.to));
                Some((super::color_at(stops, t.value), end.to_srgb_u32()))
            }
            Lane::Channel(_) => None,
        });
        if starting.contains(&(node, None)) {
            let pose = self.poses.entry(node).or_insert(MotionFrame { changed: 0, ..*was });
            return Some(flying.map_or(pose.color_rgba, |(shown, _)| shown.to_srgb_u32()));
        }
        if let Some((shown, end)) = flying {
            if end != now {
                let to = MotionColor::from_srgb_u32(now);
                self.start_color(node, shown, to, Driver::Spring(SpringConfig::effects()), MotionPriority::Standard);
            }
            return Some(shown.to_srgb_u32());
        }
        if let Some(pose) = self.poses.get_mut(&node) {
            pose.color_rgba = now;
        }
        None
    }

    /// Plays `preset` as the entrance of `node`, laid out at `size`, up to what the tree declares
    /// for it. Under reduced motion the view is in its place at once and fades in there, also when
    /// the preset has no fade: it only ever travelled, and something has to say that it is new.
    pub fn enter(&mut self, node: NodeId, preset: &Preset, size: (f32, f32)) {
        let look = self.declared(node);
        let reduced = self.reduce_motion_active();
        let mut plan = preset.resolve(size.0, size.1).with_opacity(look.opacity);
        if reduced && !plan.tracks.is_empty() && !plan.tracks.iter().any(|track| track.channel == Channel::Opacity) {
            plan.tracks.push(PresetTrack { channel: Channel::Opacity, from: 0.0, to: look.opacity });
        }
        for track in &plan.tracks {
            // A preset is written for a view with no transform of its own.
            let place = |value: f32| match track.channel {
                Channel::TranslateX | Channel::TranslateY | Channel::RotateDeg => look.value(track.channel) + value,
                Channel::ScaleX | Channel::ScaleY => look.value(track.channel) * value,
                Channel::Opacity | Channel::CornerRadius => value,
            };
            let id = self.start_scalar(node, track.channel, place(track.from), 0.0, place(track.to), plan.driver.clone(), plan.priority);
            let started = &mut self.tracks[id.index as usize];
            started.enters = true;
            if reduced && track.channel == Channel::Opacity {
                started.land(REDUCED_FADE_SECS);
            }
        }
    }

    /// Plays `preset` as the exit of `node`, laid out at `size`, whose view the host keeps until
    /// the exit is reported by [`take_completed_exits`](Self::take_completed_exits). Nothing else
    /// moves the view any more except to finish what it was doing. Under reduced motion it stays in its place
    /// and fades out there, also when the preset has no fade.
    pub fn exit(&mut self, node: NodeId, preset: &Preset, size: (f32, f32)) {
        self.exit_from(GhostId(node), preset, size, self.declared(node).opacity);
    }

    /// [`Self::exit`] for a host that knows itself how much of the view was seen. Under reduced motion it fades where it is.
    pub fn exit_from(&mut self, ghost: GhostId, preset: &Preset, size: (f32, f32), opacity: f32) {
        let mut plan = preset.resolve(size.0, size.1).with_opacity(opacity);
        if self.reduce_motion_active() {
            plan = plan.in_place(opacity);
        }
        self.start_exits(ghost, &plan);
    }

    /// Starts the exit tracks of `plan` for `ghost` from what is on screen, moving or not.
    pub(crate) fn start_exits(&mut self, ghost: GhostId, plan: &ResolvedPreset) {
        let reduced = self.reduce_motion_active();
        for track in &plan.tracks {
            let id = self.start_exit(ghost, track.channel, track.from, 0.0, track.to, plan.driver.clone(), plan.priority);
            if reduced && track.channel == Channel::Opacity {
                self.tracks[id.index as usize].land(REDUCED_FADE_SECS);
            }
        }
    }

    /// Takes `node`'s `channel` for an exit written for a view at `value` that ends at `to`.
    /// Returns the value and velocity it really starts with, and where it really ends: how far it
    /// travels counts from where the view belongs, which the tree or a drag may have moved.
    pub(super) fn leave(&mut self, node: NodeId, channel: Channel, value: f32, velocity: f32, to: f32) -> (f32, f32, f32) {
        // From here on it goes its own way.
        self.links.retain(|live| !live.moves(node));
        let home = self.resting(node, channel).unwrap_or(value);
        let to = match channel {
            Channel::TranslateX | Channel::TranslateY | Channel::RotateDeg => to + home - value,
            Channel::ScaleX | Channel::ScaleY if value != 0.0 => to * home / value,
            Channel::ScaleX | Channel::ScaleY | Channel::Opacity | Channel::CornerRadius => to,
        };
        let look = self.pose(node).or_else(|| look(&self.declared, node));
        let still = match (look, channel) {
            (Some(look), Channel::Opacity) => look.opacity.min(value),
            (Some(look), channel) => look.value(channel),
            (None, _) => value,
        };
        let (from, velocity) = self.take_channel(node, channel).unwrap_or((still, velocity));
        (from, velocity, to)
    }
}

/// The looks alone, for the batch to start a frame from.
pub(super) fn look(declared: &NodeMap<Declared>, node: NodeId) -> Option<&MotionFrame> {
    declared.get(&node).map(|declared| &declared.look)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::node_id_from_i32_pair;
    use crate::motion::{
        Curve, Ease, PanMotionAxis, PanMotionConfig, PanPhase, PanSample, Play, PlayId, PlayTarget,
        PlayTrack, RepeatCount, Timeline, TimelineStep,
    };
    use crate::mutation::TransitionSpec;
    use crate::{MotionHost, Runtime, on_play_end};
    use std::cell::Cell;
    use std::rc::Rc;

    fn node(n: i32) -> NodeId {
        node_id_from_i32_pair(0, n)
    }

    fn line_play(id: NodeId, channel: Channel, secs: f32, to: f32) -> Play {
        Play {
            id: PlayId::next(),
            tracks: vec![PlayTrack {
                node: id,
                target: PlayTarget::Channel(channel),
                start: None,
                timeline: Timeline {
                    delay: 0.0,
                    steps: vec![TimelineStep { at: 0.0, secs, to, ease: Ease::Curve(Curve::linear()) }],
                    pass_secs: secs,
                    count: RepeatCount::Finite(1),
                    auto_reverse: false,
                },
                priority: MotionPriority::Standard,
            }],
        }
    }

    #[test]
    fn ownership_refuses_platform_effects_while_engine_or_finger_owns_property() {
        let mut engine = MotionEngine::new();
        let card = node(1);
        assert!(engine.lend(card, true, true), "idle view can be lent to platform");

        // Engine takes transform X; transform lend is now refused, opacity lend still allowed.
        engine.play(line_play(card, Channel::TranslateX, 1.0, 100.0));
        assert!(!engine.lend(card, true, false));
        assert!(engine.lend(card, false, true));

        // Finger drags Y; transform lend refused even before release.
        let cfg = PanMotionConfig::new(PanMotionAxis::Y);
        engine.apply_pan_sample(
            PanSample { node: card, phase: PanPhase::Began, tx: 0.0, ty: 0.0, vx: 0.0, vy: 0.0 },
            &cfg,
        );
        assert!(!engine.lend(card, true, false));
    }

    #[test]
    fn take_back_halts_platform_effect_and_springs_half_pressed_view_home() {
        let mut engine = MotionEngine::new();
        let btn = node(2);
        assert!(engine.lend(btn, true, true));

        let mut halted = false;
        engine.take_back(btn, |id| {
            halted = true;
            Some(MotionFrame { scale_x: 0.96, scale_y: 0.96, opacity: 0.85, ..MotionFrame::blank(id) })
        });
        assert!(halted);
        assert!(!engine.is_idle(), "engine should spring half-pressed view back to rest");
        for _ in 0..120 {
            engine.step(1.0 / 60.0);
        }
        let pose = engine.pose(btn).expect("pose");
        assert!((pose.scale_x - 1.0).abs() < 0.01);
        assert!((pose.opacity - 1.0).abs() < 0.01);
    }

    #[test]
    fn reconcile_keeps_on_screen_value_and_retargets_engine_on_style_change() {
        let mut engine = MotionEngine::new();
        let card = node(3);
        let mut ops = vec![MutationOp::SetVisibility {
            id: card,
            hidden: false,
            opacity: 1.0,
            transition: None,
        }];
        engine.reconcile(&mut ops);

        engine.play(line_play(card, Channel::Opacity, 1.0, 0.2));
        for _ in 0..30 {
            engine.step(1.0 / 60.0);
        }
        let mid = engine.pose(card).expect("mid").opacity;
        assert!(mid > 0.4 && mid < 0.8, "got {mid}");

        // Style update arrives while opacity is mid-flight: op keeps on-screen alpha and drops
        // platform transition, while the engine retargets to the new declared opacity (0.9).
        let mut update = vec![MutationOp::SetVisibility {
            id: card,
            hidden: false,
            opacity: 0.9,
            transition: Some(TransitionSpec::ease(200)),
        }];
        engine.reconcile(&mut update);
        match &update[0] {
            MutationOp::SetVisibility { opacity, transition, .. } => {
                assert!((*opacity - mid).abs() < 1e-3, "must keep on-screen opacity {mid}, got {opacity}");
                assert!(transition.is_none(), "platform transition must yield to running engine");
            }
            other => panic!("unexpected op {other:?}"),
        }
        for _ in 0..120 {
            engine.step(1.0 / 60.0);
        }
        assert!((engine.pose(card).expect("settled").opacity - 0.9).abs() < 0.02);
    }

    #[test]
    fn reconcile_hiding_a_view_stops_opacity_flight_and_keeps_drag_value() {
        let mut engine = MotionEngine::new();
        let card = node(4);
        engine.play(line_play(card, Channel::Opacity, 1.0, 0.2));
        engine.step(0.2);

        let mut hide = vec![MutationOp::SetVisibility {
            id: card,
            hidden: true,
            opacity: 0.0,
            transition: None,
        }];
        engine.reconcile(&mut hide);
        assert!(!engine.owns(card, Channel::Opacity), "hiding ends opacity animation");

        let cfg = PanMotionConfig::new(PanMotionAxis::X);
        engine.apply_pan_sample(
            PanSample { node: card, phase: PanPhase::Began, tx: 0.0, ty: 0.0, vx: 0.0, vy: 0.0 },
            &cfg,
        );
        engine.apply_pan_sample(
            PanSample { node: card, phase: PanPhase::Changed, tx: 42.0, ty: 0.0, vx: 0.0, vy: 0.0 },
            &cfg,
        );
        let mut restyle = vec![MutationOp::SetTransform {
            id: card,
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_rad: 0.0,
            opacity: 1.0,
        }];
        engine.reconcile(&mut restyle);
        match &restyle[0] {
            MutationOp::SetTransform { translate_x, .. } => {
                assert!((*translate_x - 42.0).abs() < 1e-3, "finger owns translate_x");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn motion_host_advance_runs_timers_and_play_completion_together() {
        let mut rt = Runtime::new();
        let mut host = MotionHost::new();
        let card = rt.build(|cx| {
            let mut id = NodeId::default();
            cx.screen(|cx| {
                id = cx.view(|_| {}).id();
            });
            id
        });
        let mut ops = rt.flush_mutations();
        host.observe(&mut ops);

        let done = Rc::new(Cell::new(None));
        let done_cb = Rc::clone(&done);
        let play = line_play(card, Channel::TranslateX, 0.2, 80.0);
        on_play_end(play.id, move |finished| done_cb.set(Some(finished)));
        crate::motion::request(MotionRequest::Play(play));

        host.advance(&mut rt, 100);
        assert_eq!(done.get(), None);
        let mid = host.engine().pose(card).expect("mid").translate_x;
        assert!(mid > 20.0 && mid < 65.0, "got {mid}");

        host.advance(&mut rt, 200);
        assert_eq!(done.get(), Some(true));
        assert!((host.engine().pose(card).expect("end").translate_x - 80.0).abs() < 0.5);
    }
}
