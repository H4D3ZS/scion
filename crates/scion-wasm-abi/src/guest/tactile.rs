//! Plays the commands of [`scion_layout::motion`] for a host without an animator of its own.
//!
//! The iOS and Android mounters hand a press, a pop or a chart to the platform. A browser gets the
//! same commands from its guest, and the loader has no motion of its own on purpose: whatever moves
//! is a play of the motion engine here, and what is left is a short list of [`HostAction`]s.
//!
//! What a page has no equivalent for is reported as [`HostAction::Unplayed`]: the gestures at the
//! edge of a screen, which belong to the browser, whose back button does the same thing.
//!
//! Two commands come out a little different from a phone's. A rolling text rises or falls into place
//! while it fades in, as on Android; iOS also rolls the old digits away. A parallax
//! header stretches only where the browser says how far it was pulled past its top, as Safari does.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use scion_core::motion::{
    Channel, Curve, Ease, MotionPriority, MotionRequest, PanMotionAxis, PanMotionConfig, Play, PlayId, PlayTarget,
    PlayTrack, ReleasePhysics, RepeatCount, ScrollMotionBinding, ScrollStop, SpringConfig, Timeline, TimelineStep,
};
use scion_core::{Frame, Gradient, MotionHost, MutationOp, NodeId, Runtime, ScrollAxis, node_id_to_u64};
use scion_layout::motion::{self as tactile, MotionCommand, MotionKind, PRESS_SCALE, Spring, place_anchored};

/// Room an anchored surface keeps to the edges of the screen, as the phones' mounters do.
const ANCHOR_MARGIN: f32 = 8.0;
/// How far a scrolled parallax header lags behind the page, as in the phones' mounters.
const PARALLAX: f32 = 0.45;
/// How long a text takes to roll, as in the phones' mounters.
const ROLL_SECS: f32 = 0.28;

/// Something the host has to do to a view itself.
#[derive(Clone, Debug, PartialEq)]
pub enum HostAction {
    /// Set the CSS property `property` of `node`'s element.
    Style {
        /// The view.
        node: NodeId,
        /// The property as `element.style` names it.
        property: &'static str,
        /// Its value, without double quotes or backslashes.
        value: String,
    },
    /// Report every press and release of `node` from now on ([`crate::GuestRuntime::press`]).
    WatchPress {
        /// The view.
        node: NodeId,
    },
    /// Say where `of` is on screen, in points from the root's origin
    /// ([`crate::GuestRuntime::measured`]). Only the host knows how far it has been scrolled.
    Measure {
        /// The view that is waiting to be placed, to name in the answer.
        node: NodeId,
        /// The view to measure.
        of: NodeId,
    },
    /// Scroll the container `node`; `None` leaves that axis where it is.
    Scroll {
        /// The scroll container.
        node: NodeId,
        /// Horizontal offset in points.
        x: Option<f32>,
        /// Vertical offset in points.
        y: Option<f32>,
        /// Whether to use the browser's own scroll animation.
        animated: bool,
    },
    /// Nothing plays this kind of command here. Worth a warning in a debug bundle.
    Unplayed {
        /// The [`MotionKind`]'s name.
        kind: &'static str,
    },
}

/// `actions` as the JSON the loader reads: `[[id, what, value], ..]`. Ids are strings, because a
/// JavaScript number cannot hold one.
#[must_use]
pub fn encode_host_actions(actions: &[HostAction]) -> Vec<u8> {
    let mut out = String::from("[");
    for action in actions {
        if out.len() > 1 {
            out.push(',');
        }
        let coordinate = |v: Option<f32>| v.filter(|v| v.is_finite()).map_or_else(|| "null".to_owned(), |v| v.to_string());
        // Writing to a `String` cannot fail.
        let _ = match action {
            HostAction::Style { node, property, value } => {
                write!(out, r#"["{}","{property}","{value}"]"#, node_id_to_u64(*node))
            }
            HostAction::WatchPress { node } => write!(out, r#"["{}","@press",null]"#, node_id_to_u64(*node)),
            HostAction::Measure { node, of } => {
                write!(out, r#"["{}","@measure","{}"]"#, node_id_to_u64(*node), node_id_to_u64(*of))
            }
            HostAction::Scroll { node, x, y, animated } => {
                let (x, y) = (coordinate(*x), coordinate(*y));
                write!(out, r#"["{}","@scroll",[{x},{y},{animated}]]"#, node_id_to_u64(*node))
            }
            HostAction::Unplayed { kind } => write!(out, r#"["0","@unplayed","{kind}"]"#),
        };
    }
    out.push(']');
    out.into_bytes()
}

/// The commands a guest has queued, and what the ones already played left behind.
#[derive(Debug, Default)]
pub(super) struct Tactile {
    queue: Vec<MotionCommand>,
    /// Whether the host took the last flush's commands. One that never does gets no backlog.
    taken: bool,
    /// Whether something was laid out since the anchored surfaces were last placed.
    moved: bool,
    pressable: BTreeSet<NodeId>,
    pulses: BTreeMap<NodeId, PlayId>,
    /// Anchored surface to its anchor and the gap between them.
    anchors: BTreeMap<NodeId, (NodeId, f32)>,
    /// Heroes waiting to hear where they fly in from.
    heroes: BTreeMap<NodeId, (NodeId, Spring)>,
    /// Nodes with a staggered entrance that are on screen, so it plays again only once they return.
    entered: BTreeSet<NodeId>,
}

impl Tactile {
    /// Forgets a tree that was replaced: the new one reissues its ids.
    pub(super) fn reset(&mut self) {
        let taken = self.taken;
        *self = Self { taken, ..Self::default() };
    }

    /// Takes over what a flush queued. Gradients become part of `ops`; the rest waits for the host.
    pub(super) fn collect(&mut self, ops: &mut Vec<MutationOp>, runtime: &Runtime) {
        if !std::mem::take(&mut self.taken) {
            self.queue.clear();
        }
        self.moved = true;
        self.queue_entrances(ops, runtime);
        for command in tactile::drain() {
            let (start, end, angle) = match command.kind {
                MotionKind::GradientFill { start, end, angle_deg } => (start, end, angle_deg),
                // The wash a phone without a GPU shows.
                MotionKind::Shader { colors, .. } => (colors[0], colors[1], 35.0),
                _ => {
                    self.queue.push(command);
                    continue;
                }
            };
            if let Some(node) = runtime.get_node(command.node) {
                let mut surface = node.surface.clone().unwrap_or_default();
                surface.gradient = Some(Gradient::linear(angle, [start, end]));
                ops.push(MutationOp::SetSurface { id: command.node, surface });
            }
        }
    }

    /// `.entrance_stagger(..)` has no command: a host reads it off the node when that appears.
    fn queue_entrances(&mut self, ops: &[MutationOp], runtime: &Runtime) {
        let staggered = |id: NodeId| runtime.get_node(id).is_some_and(|node| node.entrance_stagger.is_some());
        let mut appeared = Vec::new();
        for op in ops {
            match op {
                MutationOp::CreateView { id, .. } | MutationOp::SetVisibility { id, hidden: false, .. } => {
                    if staggered(*id) && self.entered.insert(*id) {
                        appeared.push(*id);
                    }
                }
                MutationOp::SetVisibility { id, hidden: true, .. } | MutationOp::DestroyView { id } => {
                    self.entered.remove(id);
                }
                _ => {}
            }
        }
        for node in appeared.into_iter().filter(|id| self.entered.contains(id)) {
            if let Some((index, delay)) = runtime.get_node(node).and_then(|n| n.entrance_stagger) {
                tactile::enqueue(MotionCommand { node, kind: tactile::staggered_entrance(index, delay), haptic: None });
            }
        }
    }

    /// Starts everything collected since the last call and returns what is left for the host.
    pub(super) fn play(&mut self, motion: &mut MotionHost, runtime: &Runtime) -> Vec<HostAction> {
        self.taken = true;
        self.heroes.clear();
        self.pressable.retain(|id| runtime.get_node(*id).is_some());
        self.entered.retain(|id| runtime.get_node(*id).is_some());
        self.pulses.retain(|id, _| runtime.get_node(*id).is_some());
        self.anchors.retain(|id, _| runtime.get_node(*id).is_some());
        let mut actions = Vec::new();
        for command in std::mem::take(&mut self.queue) {
            if runtime.get_node(command.node).is_some() {
                self.start(command, motion, runtime, &mut actions);
            }
        }
        // The drags and scroll bindings among them.
        motion.drain_requests();
        actions.extend(self.heroes.iter().map(|(&node, &(of, _))| HostAction::Measure { node, of }));
        if std::mem::take(&mut self.moved) {
            let shown = |id: NodeId| {
                std::iter::successors(runtime.get_node(id), |node| runtime.get_node(node.parent?))
                    .all(|node| !node.resolved_visibility(&runtime.viewport()).hidden)
            };
            let waiting = self.anchors.iter().filter(|(surface, _)| shown(**surface));
            actions.extend(waiting.map(|(&node, &(of, _))| HostAction::Measure { node, of }));
        }
        actions
    }

    fn start(&mut self, command: MotionCommand, motion: &mut MotionHost, runtime: &Runtime, actions: &mut Vec<HostAction>) {
        let node = command.node;
        let frame = runtime.get_node(node).and_then(|n| n.frame).filter(|f| f.width > 0.0 && f.height > 0.0);
        let mut style = |property, value| actions.push(HostAction::Style { node, property, value });
        match command.kind {
            MotionKind::Pop { peak } => {
                let line = keyframes(&[(0.32, peak), (0.7, 0.96), (1.0, 1.0)], 0.42);
                run(motion, scale(node, Some(1.0), &line));
            }
            MotionKind::Shake => {
                let line = keyframes(&[(0.15, -9.0), (0.32, 8.0), (0.5, -6.0), (0.68, 5.0), (0.85, -2.0), (1.0, 0.0)], 0.42);
                run(motion, vec![track(node, Channel::TranslateX, Some(0.0), line)]);
            }
            MotionKind::Pulse { period_ms, delay_ms, min_opacity } => {
                let half = period_ms.max(120) as f32 / 2000.0;
                let line = |to| Timeline {
                    delay: delay_ms as f32 / 1000.0,
                    count: RepeatCount::Infinite,
                    auto_reverse: true,
                    ..keyframes(&[(1.0, to)], half)
                };
                let mut tracks = scale(node, Some(1.0), &line(0.82));
                tracks.push(track(node, Channel::Opacity, Some(1.0), line(min_opacity.clamp(0.0, 1.0))));
                let id = run(motion, tracks);
                self.pulses.insert(node, id);
            }
            MotionKind::StopPulse => {
                if let Some(id) = self.pulses.remove(&node) {
                    motion.engine_mut().finish(id);
                }
            }
            MotionKind::Animate { to, spring } => {
                let channels = [
                    (Channel::TranslateX, to.translate_x),
                    (Channel::TranslateY, to.translate_y),
                    (Channel::ScaleX, to.scale),
                    (Channel::ScaleY, to.scale),
                    (Channel::RotateDeg, to.rotation_rad.to_degrees()),
                    (Channel::Opacity, to.opacity.clamp(0.0, 1.0)),
                ];
                let start = |value| spring.is_instant().then_some(value);
                run(motion, channels.map(|(channel, value)| track(node, channel, start(value), sprung(value, spring, 0))).into());
            }
            MotionKind::Entrance { delay_ms, offset_y, from_scale, spring } => {
                let opacity = motion.engine().declared(node).opacity;
                let mut tracks = scale(node, Some(from_scale), &sprung(1.0, spring, delay_ms));
                tracks.push(track(node, Channel::TranslateY, Some(offset_y), sprung(0.0, spring, delay_ms)));
                tracks.push(track(node, Channel::Opacity, Some(0.0), sprung(opacity, spring, delay_ms)));
                run(motion, tracks);
            }
            MotionKind::VectorPath { points, stroke, width, fill } => {
                let (w, h) = frame.map_or((100.0, 100.0), |f| (f.width, f.height));
                style("backgroundImage", vector_path(&points, stroke, width, fill, w, h));
                style("backgroundSize", "100% 100%".to_owned());
            }
            MotionKind::Arc { progress, track, color, width } => {
                let (w, h) = frame.map_or((100.0, 100.0), |f| (f.width, f.height));
                style("backgroundImage", arc(progress.clamp(0.0, 1.0), track, color, width, w, h));
                style("backgroundSize", "100% 100%".to_owned());
            }
            MotionKind::Hero { from, spring } => {
                self.heroes.insert(node, (from, spring));
            }
            MotionKind::TouchFeedback { .. } => {
                if self.pressable.insert(node) {
                    actions.push(HostAction::WatchPress { node });
                }
            }
            MotionKind::RubberBand { horizontal, limit, spring } => {
                let release = ReleasePhysics::Spring(physical(spring));
                let config = if horizontal {
                    style("touchAction", "pan-y".to_owned());
                    PanMotionConfig::new(PanMotionAxis::X).bounds_x(-limit, limit).snap_x(vec![0.0])
                } else {
                    PanMotionConfig::new(PanMotionAxis::Y).bounds_y(-limit, limit).snap_y(vec![0.0])
                };
                scion_core::motion::request(MotionRequest::PanMotion { node, config: config.release(release) });
            }
            MotionKind::AttachSwipeRow { content, actions_width } => {
                style("overflow", "hidden".to_owned());
                actions.push(HostAction::Style { node: content, property: "touchAction", value: "pan-y".to_owned() });
                let config = PanMotionConfig::new(PanMotionAxis::X)
                    .bounds_x(-actions_width, 0.0)
                    .snap_x(vec![-actions_width, 0.0]);
                scion_core::motion::request(MotionRequest::PanMotion { node: content, config });
            }
            MotionKind::AttachParallax { header, title, header_height } => {
                let h = header_height.max(1.0);
                // By the time the last stop is reached the header has left the screen.
                let gone = h / (1.0 - PARALLAX);
                let input = || vec![-h, 0.0, gone];
                let stretch = |channel| ScrollStop::new(channel, input(), vec![2.0, 1.0, 1.0]);
                let lag = ScrollStop::new(Channel::TranslateY, input(), vec![-0.5 * h, 0.0, PARALLAX * gone]);
                let maps = vec![lag, stretch(Channel::ScaleX), stretch(Channel::ScaleY)];
                let mut binding = ScrollMotionBinding::new(header, ScrollAxis::Vertical, maps).decorative();
                if let Some(title) = title {
                    binding.absorb(tactile::title_fade(title, header_height));
                }
                scion_core::motion::request(MotionRequest::ScrollMotion { node, binding });
            }
            MotionKind::Anchor { anchor, gap } => {
                self.anchors.insert(node, (anchor, gap));
                self.moved = true;
            }
            MotionKind::ScrollTo { y, animated } => actions.push(HostAction::Scroll { node, x: None, y: Some(y), animated }),
            MotionKind::ScrollToX { x, animated } => actions.push(HostAction::Scroll { node, x: Some(x), y: None, animated }),
            MotionKind::RollText { up } => {
                let height = frame.map_or(16.0, |f| f.height);
                let opacity = motion.engine().declared(node).opacity;
                let step = |to| TimelineStep { at: 0.0, secs: ROLL_SECS, to, ease: Ease::Curve(Curve::ease_out()) };
                let from = if up { 0.6 * height } else { -0.6 * height };
                run(
                    motion,
                    vec![
                        track(node, Channel::TranslateY, Some(from), line(vec![step(0.0)], ROLL_SECS)),
                        track(node, Channel::Opacity, Some(0.0), line(vec![step(opacity)], ROLL_SECS)),
                    ],
                );
            }
            // The browser's page is simply there, and its own back button takes it away.
            MotionKind::OpenFrom { .. } => actions.push(HostAction::Unplayed { kind: "OpenFrom" }),
            MotionKind::CloseInto { .. } => actions.push(HostAction::Unplayed { kind: "CloseInto" }),
            MotionKind::PredictiveBack => actions.push(HostAction::Unplayed { kind: "PredictiveBack" }),
            MotionKind::BackGesture { .. } => actions.push(HostAction::Unplayed { kind: "BackGesture" }),
            MotionKind::DismissGesture { .. } => actions.push(HostAction::Unplayed { kind: "DismissGesture" }),
            // Part of `ops` already, and the end of a gesture that never began.
            MotionKind::GradientFill { .. } | MotionKind::Shader { .. } | MotionKind::EndBackGesture => {}
        }
    }

    /// Compresses `node` while it is pressed. A node nobody asked feedback for, or one that is out
    /// of use, stays as it is; one let go always comes back.
    pub(super) fn press(&self, node: NodeId, down: bool, motion: &mut MotionHost, runtime: &Runtime) {
        let ignored = std::iter::successors(runtime.get_node(node), |n| runtime.get_node(n.parent?)).any(|n| n.inert);
        if !self.pressable.contains(&node) || (down && ignored) {
            return;
        }
        let rest = motion.engine().declared(node);
        let by = if down { PRESS_SCALE } else { 1.0 };
        let line = |to: f32| line(vec![TimelineStep { at: 0.0, secs: 0.1, to, ease: Ease::Spring(SpringConfig::press()) }], 0.1);
        run(
            motion,
            vec![
                track(node, Channel::ScaleX, None, line(rest.scale_x * by)),
                track(node, Channel::ScaleY, None, line(rest.scale_y * by)),
            ],
        );
    }

    /// The answer to a [`HostAction::Measure`]: places what was waiting for it.
    pub(super) fn measured(&mut self, node: NodeId, rect: Frame, motion: &mut MotionHost, runtime: &Runtime) -> Option<HostAction> {
        let own = runtime.get_node(node)?.frame?;
        if let Some((from, spring)) = self.heroes.remove(&node) {
            // A source that is hidden by now has no size, but a node keeps the frame it had.
            let source = if rect.width >= 1.0 { rect } else { runtime.get_node(from)?.frame? };
            if source.width >= 1.0 && own.width >= 1.0 {
                fly(node, from, source, own, spring, motion);
            }
        }
        let &(_, gap) = self.anchors.get(&node)?;
        if rect.width <= 0.0 {
            return None;
        }
        let viewport = runtime.viewport();
        let safe = viewport.safe_insets;
        let (left, top) = (safe.left + ANCHOR_MARGIN, safe.top + ANCHOR_MARGIN);
        let bounds = (
            left,
            top,
            viewport.width - left - safe.right - ANCHOR_MARGIN,
            viewport.height - top - safe.bottom - ANCHOR_MARGIN,
        );
        let (x, y, _) = place_anchored((rect.x, rect.y, rect.width, rect.height), (own.width, own.height), bounds, gap);
        // Not `transform`, which is the engine's: a surface that zooms in does so where it belongs.
        Some(HostAction::Style { node, property: "translate", value: format!("{}px {}px", x - own.x, y - own.y) })
    }
}

/// Flies `node` in from `source`, where `from` is, while `from` keeps out of sight.
fn fly(node: NodeId, from: NodeId, source: Frame, own: Frame, spring: Spring, motion: &mut MotionHost) {
    let rect = |f: Frame| (f.x, f.y, f.width, f.height);
    let engine = motion.engine_mut();
    let start = engine.flip_from_pose(node, rect(source), rect(own));
    engine.start_flip(node, start, physical(spring));
    let opacity = engine.declared(from).opacity;
    let landed = tactile::spring_settle_time(spring);
    let back = line(vec![TimelineStep { at: landed, secs: 0.0, to: opacity, ease: Ease::Curve(Curve::linear()) }], landed);
    run(motion, vec![track(from, Channel::Opacity, Some(0.0), back)]);
}

fn physical(spring: Spring) -> SpringConfig {
    SpringConfig::from_spec(spring.physical())
}

fn run(motion: &mut MotionHost, tracks: Vec<PlayTrack>) -> PlayId {
    let play = Play { id: PlayId::next(), tracks };
    let id = play.id;
    motion.engine_mut().play(play);
    id
}

fn track(node: NodeId, channel: Channel, start: Option<f32>, timeline: Timeline) -> PlayTrack {
    PlayTrack { node, target: PlayTarget::Channel(channel), start, timeline, priority: MotionPriority::Standard }
}

fn scale(node: NodeId, start: Option<f32>, timeline: &Timeline) -> Vec<PlayTrack> {
    [Channel::ScaleX, Channel::ScaleY].map(|channel| track(node, channel, start, timeline.clone())).into()
}

fn line(steps: Vec<TimelineStep>, pass_secs: f32) -> Timeline {
    Timeline { delay: 0.0, steps, pass_secs, count: RepeatCount::Finite(1), auto_reverse: false }
}

/// Eased steps to each `(time, value)`, with times as parts of `secs`.
fn keyframes(stops: &[(f32, f32)], secs: f32) -> Timeline {
    let mut at = 0.0;
    let steps = stops.iter().map(|&(time, to)| {
        let step = TimelineStep { at: at * secs, secs: (time - at) * secs, to, ease: Ease::Curve(Curve::ease_in_out()) };
        at = time;
        step
    });
    line(steps.collect(), secs)
}

/// One spring to `to`, or for an instant one a step that takes no time.
fn sprung(to: f32, spring: Spring, delay_ms: u32) -> Timeline {
    let ease = if spring.is_instant() { Ease::Curve(Curve::linear()) } else { Ease::Spring(physical(spring)) };
    let step = TimelineStep { at: 0.0, secs: spring.response.max(0.0), to, ease };
    Timeline { delay: delay_ms as f32 / 1000.0, ..line(vec![step], step.secs) }
}

/// An SVG picture of `width` by `height` points as a CSS `url(..)`.
fn picture(width: f32, height: f32, fit: &str, shapes: &str) -> String {
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" preserveAspectRatio=\"{fit}\">{shapes}</svg>"
    );
    let mut out = String::from("url('data:image/svg+xml,");
    for c in svg.chars() {
        match c {
            '"' => out.push_str("%22"),
            '#' => out.push_str("%23"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            _ => out.push(c),
        }
    }
    out.push_str("')");
    out
}

/// The smoothed line the phones' mounters draw, kept inside its box by the stroke's width.
fn vector_path(points: &[(f32, f32)], stroke: u32, width: f32, fill: Option<u32>, w: f32, h: f32) -> String {
    let at = |&(x, y): &(f32, f32)| {
        (width + x.clamp(0.0, 1.0) * (w - 2.0 * width), width + y.clamp(0.0, 1.0) * (h - 2.0 * width))
    };
    let points: Vec<(f32, f32)> = points.iter().map(at).collect();
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return "none".to_owned();
    };
    let mut curve = format!("M{} {}", first.0, first.1);
    for pair in points.windows(2) {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        let middle = (ax + bx) / 2.0;
        let _ = write!(curve, "C{middle} {ay} {middle} {by} {bx} {by}");
    }
    let mut shapes = String::new();
    if let Some(fill) = fill {
        let _ = write!(shapes, "<path d=\"{curve}L{} {h}L{} {h}Z\" fill=\"#{fill:08x}\"/>", last.0, first.0);
    }
    let _ = write!(
        shapes,
        "<path d=\"{curve}\" fill=\"none\" stroke=\"#{stroke:08x}\" stroke-width=\"{width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
    );
    picture(w, h, "none", &shapes)
}

/// A full ring and, from twelve o'clock on, the part of it that is done.
fn arc(progress: f32, track: u32, color: u32, width: f32, w: f32, h: f32) -> String {
    let (x, y, r) = (w / 2.0, h / 2.0, ((w.min(h) - width) / 2.0).max(1.0));
    let mut shapes = format!("<g fill=\"none\" stroke-width=\"{width}\"><circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\" stroke=\"#{track:08x}\"/>");
    if progress > 0.0 {
        let _ = write!(
            shapes,
            "<circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\" stroke=\"#{color:08x}\" stroke-linecap=\"round\" pathLength=\"1\" \
             stroke-dasharray=\"{progress} 1\" transform=\"rotate(-90 {x} {y})\"/>"
        );
    }
    shapes.push_str("</g>");
    picture(w, h, "xMidYMid", &shapes)
}
