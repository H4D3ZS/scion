//! Platform-neutral motion bookkeeping: the layer between a frame's [`MutationOp`] stream and the
//! [`MotionEngine`].
//!
//! The engine owns physics. This owns everything a host has to remember *around* the engine, all of
//! which is identical on every platform:
//!
//! * which nodes were created by this flush, so an entrance plays once per mount and not on every
//!   flush that happens to touch the node;
//! * which nodes registered an exit, so their view can be held back as a ghost when the node leaves
//!   the tree and destroyed only once the exit settles;
//! * each node's last rectangle, so a layout move can be inverted into a FLIP play-back;
//! * which nodes are draggable or scroll-linked, and the samples reported for them since the last
//!   displayed frame.
//!
//! A host supplies three things: the frame's ops ([`MotionHost::observe`]), the samples its
//! recognizers reported ([`MotionHost::push_pan_sample`], [`MotionHost::push_scroll_offset`]), and
//! a per-frame tick ([`MotionHost::step`]). Everything else — when an animation starts, what it
//! does, when it is finished — is decided here and in the engine, never per platform.

use std::collections::hash_map::Entry;

use crate::exit::ExitPool;
use crate::id::{NodeId, NodeMap};
use crate::motion::{
    GhostId, MotionClock, MotionEngine, MotionFrame, MotionRequest, PanMotionConfig, PanSample, PlayId, Preset,
    ScrollMotionBinding, SpringConfig, ZoomInput, ZoomMotionConfig,
};
use crate::mutation::{MutationOp, WidgetKind};
use crate::node::Frame;
use crate::runtime::Runtime;

/// A node rectangle in the coordinate space the host's ops use.
type Rect = (f32, f32, f32, f32);

/// Shared motion bookkeeping around a [`MotionEngine`]. See the [module docs](self).
#[derive(Debug, Default)]
pub struct MotionHost {
    engine: MotionEngine,
    clock: MotionClock,
    /// Exit presets from `.exiting(..)`, consulted when the node is destroyed.
    exits: NodeMap<Preset>,
    /// Springs from `.layout_transition(..)`, consulted when the node's rectangle moves.
    layout_transitions: NodeMap<SpringConfig>,
    /// Drag configs from `.on_pan_motion(..)`.
    pans: NodeMap<PanMotionConfig>,
    /// Zoom configs from `.on_zoom_motion(..)`.
    zooms: NodeMap<ZoomMotionConfig>,
    /// Scroll-linked bindings from `.on_scroll_motion(..)`, keyed by the scroll container.
    scrolls: NodeMap<ScrollMotionBinding>,
    /// The last rectangle seen for each node, for FLIP inversion and preset resolution.
    rects: NodeMap<Rect>,
    /// What each node is: text and pictures keep their shape in a box that grows.
    kinds: NodeMap<WidgetKind>,
    /// Each attached node's parent: a move is measured against the ancestors animating with it.
    parents: NodeMap<NodeId>,
    /// Nodes whose view was created by the ops observed since the last drain.
    created: Vec<NodeId>,
    /// Recognizer samples reported since the last [`Self::step`].
    pan_samples: Vec<PanSample>,
    /// What fingers did to views that zoom since the last [`Self::step`].
    zoom_inputs: Vec<ZoomInput>,
    /// Scroll offsets `(node, x, y)` reported since the last [`Self::step`].
    scroll_samples: Vec<(NodeId, f32, f32)>,
    /// Reused copy of a step's frames, so a running animation allocates nothing per frame.
    frames: Vec<MotionFrame>,
    /// Nodes whose recognizers a host has not attached yet.
    pending_binds: Vec<GestureBind>,
    /// Views outliving a rebuild for their exit animation.
    pool: ExitPool,
    /// Whether the host has ever asked for a frame. One that never does would hold ghosts forever.
    steps: bool,
}

/// A recognizer a host must attach to a node's native view or element.
///
/// Rust decides *that* a node is draggable or scroll-linked; the host attaches a reporter and
/// sends samples back. No policy crosses the boundary in either direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GestureBind {
    /// Attach a drag recognizer to this node.
    Pan(NodeId),
    /// Attach recognizers for a pinch, a turn, a double tap and the drag of what is zoomed in.
    Zoom(NodeId),
    /// Watch this scroll container's offset.
    Scroll(NodeId),
}

impl MotionHost {
    /// A host with no motion registered and an idle engine.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The engine this host drives, for hosts that need to start tracks directly.
    #[must_use]
    pub fn engine(&self) -> &MotionEngine {
        &self.engine
    }

    /// Mutable access to the engine, for hosts that need to start tracks directly.
    pub fn engine_mut(&mut self) -> &mut MotionEngine {
        &mut self.engine
    }

    /// Whether nothing is animating, so the host can stop asking for frames.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.engine.is_idle() && self.pan_samples.is_empty() && self.zoom_inputs.is_empty() && self.scroll_samples.is_empty()
    }

    /// Mirrors the OS / browser reduced-motion preference into the engine.
    pub fn set_reduce_motion(&mut self, reduced: bool) {
        self.engine.set_system_reduce_motion(reduced);
    }

    /// Records one pan recognizer sample, applied on the next [`Self::step`].
    pub fn push_pan_sample(&mut self, sample: PanSample) {
        self.pan_samples.push(sample);
    }

    /// Records what fingers did to a view that zooms, applied on the next [`Self::step`].
    pub fn push_zoom_input(&mut self, input: ZoomInput) {
        self.zoom_inputs.push(input);
    }

    /// Records a scroll container's offset (points), applied on the next [`Self::step`].
    pub fn push_scroll_offset(&mut self, node: NodeId, x: f32, y: f32) {
        self.scroll_samples.push((node, x, y));
    }

    /// Takes the recognizers the host still has to attach.
    pub fn take_pending_binds(&mut self) -> Vec<GestureBind> {
        std::mem::take(&mut self.pending_binds)
    }

    /// The drag config registered for `node`, if it is draggable.
    #[must_use]
    pub fn pan_config(&self, node: NodeId) -> Option<&PanMotionConfig> {
        self.pans.get(&node)
    }

    /// The scroll-linked binding registered for container `node`, if any.
    #[must_use]
    pub fn scroll_binding(&self, node: NodeId) -> Option<&ScrollMotionBinding> {
        self.scrolls.get(&node)
    }

    /// Drops every animation, ghost and registration, for a host that is about to tear the whole
    /// tree down and rebuild it.
    ///
    /// Call this **before** observing a rebuild's ops. Otherwise the old tree's destroys turn into
    /// ghost exits, and because a freshly constructed runtime reissues generational ids from the
    /// start, one of those exits can later tell the host to destroy a node id the *new* tree is
    /// using — which looks like parts of the UI silently disappearing a few hundred milliseconds
    /// after a rebuild.
    pub fn reset_for_rebuild(&mut self) {
        self.engine.clear();
        self.clock.reset();
        self.exits.clear();
        self.layout_transitions.clear();
        self.pans.clear();
        self.zooms.clear();
        self.scrolls.clear();
        self.rects.clear();
        self.kinds.clear();
        self.parents.clear();
        self.created.clear();
        self.pan_samples.clear();
        self.zoom_inputs.clear();
        self.scroll_samples.clear();
        self.pending_binds.clear();
        self.pool.clear();
    }

    /// Starts a rebuild from `old` into the not yet flushed `fresh`: returns the ops that take the
    /// old tree down, keeping the views whose exit plays.
    ///
    /// Apply them first, unobserved (they name old ids, which `fresh` reissues). Then
    /// [`Self::observe`] the ops `fresh` flushes and end with [`Self::finish_rebuild`].
    pub fn begin_rebuild(&mut self, old: &Runtime, fresh: &Runtime) -> Vec<MutationOp> {
        if !self.steps {
            self.reset_for_rebuild();
        }
        let ops = self.pool.begin(old, fresh, &self.exits, &self.layout_transitions, &mut self.engine);
        // The registrations belong to the old tree; `fresh` has queued its own.
        self.exits.clear();
        self.layout_transitions.clear();
        self.pans.clear();
        self.zooms.clear();
        self.scrolls.clear();
        self.rects.clear();
        self.kinds.clear();
        self.parents.clear();
        self.created.clear();
        self.pan_samples.clear();
        self.zoom_inputs.clear();
        self.scroll_samples.clear();
        self.pending_binds.clear();
        ops
    }

    /// Ends a rebuild once `fresh` is laid out: returns the ops that put the exiting views into the
    /// new tree, to apply after everything it flushed.
    pub fn finish_rebuild(&mut self, fresh: &Runtime) -> Vec<MutationOp> {
        self.pool.finish(fresh, &mut self.engine, false)
    }

    /// Views held back for an exit right now.
    #[must_use]
    pub fn exits_in_flight(&self) -> usize {
        self.pool.len()
    }

    /// Re-bases the frame clock without stepping, so a resume measures from the next frame instead
    /// of replaying the whole gap, and discards the moves of a drag the app was left in. A queued
    /// release or scroll offset still applies: dropping it would strand the view it moves.
    pub fn suspend(&mut self) {
        self.clock.reset();
        crate::motion::keep_drag_edges(&mut self.pan_samples);
    }

    /// Reads a frame's mutation ops, updating what the host must remember and **rewriting the
    /// stream in place**: the `DestroyView` of a node with a registered exit is removed, because
    /// its view has to stay mounted until the exit finishes.
    ///
    /// Call this with the ops a flush produced, before they reach the platform applier. Returns the
    /// ghosts whose exit started, purely so a host can log or assert on them; the engine already
    /// owns them and reports each one through [`Self::step`] when it settles.
    pub fn observe(&mut self, ops: &mut Vec<MutationOp>) -> Vec<GhostId> {
        self.engine.reconcile(ops);
        let mut ghosts = Vec::new();
        let leaving = crate::exit::leaving(ops, |id| self.exits.contains_key(&id));
        // Where the nodes these ops move were.
        let mut before: NodeMap<Rect> = NodeMap::default();
        ops.retain(|op| match op {
            MutationOp::CreateView { id, kind } => {
                self.created.push(*id);
                self.kinds.insert(*id, *kind);
                true
            }
            MutationOp::SetFrame { id, x, y, width, height, .. } => {
                let next: Rect = (*x, *y, *width, *height);
                let previous = self.rects.insert(*id, next);
                if let Some(pre) = previous
                    && pre != next
                    && !self.layout_transitions.is_empty()
                {
                    before.entry(*id).or_insert(pre);
                }
                true
            }
            MutationOp::AttachChild { parent, child, .. } => {
                self.parents.insert(*child, *parent);
                true
            }
            MutationOp::DetachChild { parent, child } => {
                if self.parents.get(child) == Some(parent) {
                    self.parents.remove(child);
                }
                !leaving.contains(child)
            }
            MutationOp::DestroyView { id } => {
                let exit = self.exits.remove(id);
                let (w, h) = self.rects.get(id).map_or((0.0, 0.0), |r| (r.2, r.3));
                self.rects.remove(id);
                self.kinds.remove(id);
                self.parents.remove(id);
                self.layout_transitions.remove(id);
                // Recognizers die with the view; a recycled id must not inherit a drag.
                self.pans.remove(id);
                self.zooms.remove(id);
                self.scrolls.remove(id);
                self.pending_binds.retain(
                    |bind| !matches!(bind, GestureBind::Pan(n) | GestureBind::Zoom(n) | GestureBind::Scroll(n) if n == id),
                );
                match exit {
                    Some(preset) => {
                        self.engine.exit(*id, &preset, (w, h));
                        ghosts.push(GhostId(*id));
                        // Withhold the destroy: the view outlives the node until the exit settles.
                        false
                    }
                    None => {
                        // Nothing may keep driving a view that is going away this frame.
                        self.engine.stop_node(*id);
                        true
                    }
                }
            }
            _ => true,
        });
        if !before.is_empty() {
            self.start_layout_transitions(&before);
        }
        ghosts
    }

    /// Plays the layout transitions of the nodes that moved from where `before` has them.
    ///
    /// Frames are absolute, so both rectangles are measured from the nearest ancestor that is
    /// animating too: content riding along inside a moving card does not move twice.
    fn start_layout_transitions(&mut self, before: &NodeMap<Rect>) {
        let shifted = |a: f32, b: f32| (a - b).abs() > 0.01;
        let frame = |(x, y, width, height): Rect| Frame { x, y, width, height };
        // Made when the first box changes its size.
        let mut children: Option<NodeMap<Vec<NodeId>>> = None;
        for (node, spring) in &self.layout_transitions {
            let Some(mut post) = self.rects.get(node).copied() else {
                continue;
            };
            let mut pre = before.get(node).copied().unwrap_or(post);
            let ancestor =
                std::iter::successors(self.parents.get(node), |up| self.parents.get(*up)).find(
                    |up| self.layout_transitions.contains_key(*up) && self.rects.contains_key(*up),
                );
            if let Some(ancestor) = ancestor
                && let Some(now) = self.rects.get(ancestor).copied()
            {
                let was = before.get(ancestor).copied().unwrap_or(now);
                pre.0 -= was.0;
                pre.1 -= was.1;
                post.0 -= now.0;
                post.1 -= now.1;
            }
            if shifted(pre.0, post.0)
                || shifted(pre.1, post.1)
                || shifted(pre.2, post.2)
                || shifted(pre.3, post.3)
            {
                // FLIP: the view is already at its new rectangle, so start from the inverted
                // transform and spring back to identity.
                let inverted = self.engine.flip_from_pose(*node, pre, post);
                self.engine.start_flip(*node, inverted, *spring);
                if !(shifted(pre.2, post.2) || shifted(pre.3, post.3)) {
                    continue;
                }
                let children = children.get_or_insert_with(|| {
                    let mut children: NodeMap<Vec<NodeId>> = NodeMap::default();
                    for (child, parent) in &self.parents {
                        children.entry(*parent).or_default().push(*child);
                    }
                    children
                });
                let Some(after) = self.rects.get(node).copied().filter(|_| children.contains_key(node)) else { continue };
                let items = crate::motion::shape_items_of(*node, children, |id| {
                    let now = self.rects.get(&id).copied().filter(|_| !self.layout_transitions.contains_key(&id))?;
                    Some((*self.kinds.get(&id)?, frame(before.get(&id).copied().unwrap_or(now)), frame(now)))
                });
                self.engine.keep_shapes(*node, frame(before.get(node).copied().unwrap_or(after)), frame(after), &items);
            }
        }
    }

    /// Drains the builder-enqueued [`MotionRequest`] queue into the engine and the registries.
    ///
    /// Entrances start only for nodes whose view was created by the ops observed since the last
    /// drain, so re-rendering a screen does not replay every entrance on it.
    pub fn drain_requests(&mut self) {
        let created = std::mem::take(&mut self.created);
        self.engine.take_links();
        for request in crate::motion::drain_requests() {
            match request {
                MotionRequest::Enter { node, preset } => {
                    if !created.contains(&node) {
                        continue;
                    }
                    let size = self.rects.get(&node).map_or((0.0, 0.0), |r| (r.2, r.3));
                    self.engine.enter(node, &preset, size);
                }
                MotionRequest::Exit { node, preset } => {
                    self.exits.insert(node, preset);
                }
                MotionRequest::LayoutTransition { node, spring } => {
                    self.layout_transitions.insert(node, spring);
                }
                MotionRequest::NoLayoutTransition { node } => {
                    // The move of this frame has started already.
                    if self.layout_transitions.remove(&node).is_some() {
                        self.engine.land_flip(node);
                    }
                }
                MotionRequest::Nudge { node, dx, dy } => self.engine.nudge(node, dx, dy),
                MotionRequest::LetGo { node } => self.engine.let_go(node),
                MotionRequest::PanMotion { node, config } => {
                    // The builder re-enqueues this every rebuild; only report a bind when the
                    // recognizer the host must attach actually changed.
                    let changed = self.pans.get(&node).is_none_or(|prev| (prev.axis, prev.start) != (config.axis, config.start));
                    self.pans.insert(node, config);
                    if changed {
                        self.pending_binds.push(GestureBind::Pan(node));
                    }
                }
                MotionRequest::ZoomMotion { node, config } => {
                    if self.zooms.get(&node) != Some(&config) {
                        self.zooms.insert(node, config);
                        self.pending_binds.push(GestureBind::Zoom(node));
                    }
                }
                MotionRequest::ScrollMotion { node, binding } => {
                    match self.scrolls.entry(node) {
                        // The web host asks for the header of a parallax after the app's own.
                        Entry::Occupied(mut known) => known.get_mut().absorb(binding),
                        Entry::Vacant(new) => {
                            new.insert(binding);
                            self.pending_binds.push(GestureBind::Scroll(node));
                        }
                    }
                }
                MotionRequest::Play(play) => {
                    for node in play.nodes() {
                        // This host's platform only runs style transitions, which the first write
                        // of the engine ends.
                        self.engine.take_back(node, |_| None);
                    }
                    self.engine.play(play);
                }
                MotionRequest::Cancel(id) => self.engine.cancel(id),
                MotionRequest::Finish(id) => self.engine.finish(id),
            }
        }
    }

    /// The plays that ended since the last call, for [`Runtime::end_plays`]. Ask after every step:
    /// the host counts as busy until it has.
    #[must_use]
    pub fn take_ended(&mut self) -> Vec<(PlayId, bool)> {
        self.engine.take_ended()
    }

    /// Moves `runtime`'s clock and every motion on by `ms` together, in frames of a sixtieth of a
    /// second, without waiting for any of it. Timers fire and plays end in the order they would on
    /// a display, so a test or an agent can go to any moment of a screen and look.
    ///
    /// Flush the runtime afterwards for what the callbacks changed. Views do not see the frames in
    /// between: read where they are from [`MotionEngine::pose`].
    ///
    /// ```
    /// use scion_core::{MotionHost, Runtime};
    /// let mut runtime = Runtime::new();
    /// let mut host = MotionHost::new();
    /// host.advance(&mut runtime, 250);
    /// assert_eq!(runtime.clock().now_ms(), 250);
    /// ```
    pub fn advance(&mut self, runtime: &mut Runtime, ms: u64) {
        const FRAME_MS: u64 = 16;
        self.steps = true;
        self.drain_requests();
        let mut left = ms;
        while left > 0 {
            let frame = left.min(FRAME_MS);
            left -= frame;
            runtime.advance_clock(frame);
            self.drain_requests();
            self.apply_samples();
            self.engine.step(frame as f32 / 1000.0);
            let settled = self.engine.take_completed_exits();
            self.pool.release(settled, &mut self.engine);
            runtime.end_plays(self.engine.take_ended());
            self.drain_requests();
        }
        self.clock.reset();
    }

    /// Hands the samples reported since the last frame to the engine.
    fn apply_samples(&mut self) {
        for sample in self.pan_samples.drain(..) {
            let Some(config) = self.pans.get(&sample.node) else {
                continue;
            };
            self.engine.take_back(sample.node, |_| None);
            self.engine.apply_pan_sample(sample, config);
        }
        for input in self.zoom_inputs.drain(..) {
            let node = input.node();
            let (Some(config), Some(rect)) = (self.zooms.get(&node), self.rects.get(&node)) else {
                continue;
            };
            self.engine.take_back(node, |_| None);
            self.engine.apply_zoom_input(input, config, (rect.2, rect.3));
        }
        for (node, x, y) in self.scroll_samples.drain(..) {
            let Some(binding) = self.scrolls.get(&node) else {
                continue;
            };
            for one in binding.each() {
                self.engine.take_back(one.target, |_| None);
            }
            self.engine.apply_scroll_offset(binding, x, y);
        }
    }

    /// Applies the samples buffered since the last step through the engine's shared gesture
    /// physics, then steps one displayed frame and encodes it into `out`.
    ///
    /// `now_secs` is the frame's own timestamp (`CACurrentMediaTime`, the `Choreographer` frame
    /// time, or `requestAnimationFrame`'s), not a wall clock.
    ///
    /// Returns `false` when nothing is animating: `out` is cleared, the clock is re-based so the
    /// next frame measures from itself, and the host may stop requesting frames entirely.
    pub fn step(&mut self, now_secs: f64, out: &mut Vec<u8>) -> bool {
        self.steps = true;
        self.apply_samples();

        if self.engine.is_idle() {
            self.clock.reset();
            out.clear();
            return false;
        }

        let dt = self.clock.tick(now_secs);
        // The batch's frames are copied out so the engine's `&mut` borrow ends before the exits
        // that completed *during this step* are taken.
        self.frames.clear();
        self.frames.extend_from_slice(self.engine.step(dt).frames());
        // A driver may stop at the frame that settles, so the next motion cannot count on an idle
        // step to re-base the clock first.
        if self.engine.is_idle() {
            self.clock.reset();
        }
        let settled = self.engine.take_completed_exits();
        let ghosts = self.pool.release(settled, &mut self.engine);
        crate::motion_wire::encode_motion(&self.frames, &ghosts, out);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::node_id_from_i32_pair;
    use crate::motion::{PanMotionAxis, PanPhase, Preset, ScrollStop};
    use crate::node::ScrollAxis;
    use crate::WidgetKind;

    fn node(n: i32) -> NodeId {
        node_id_from_i32_pair(0, n)
    }

    fn create(id: NodeId) -> MutationOp {
        MutationOp::CreateView { id, kind: WidgetKind::View }
    }

    fn frame(id: NodeId, x: f32, y: f32) -> MutationOp {
        MutationOp::SetFrame { id, x, y, width: 100.0, height: 50.0, transition: None }
    }

    /// Each test owns the thread-local request queue, so start from empty.
    fn host() -> MotionHost {
        let _ = crate::motion::drain_requests();
        MotionHost::new()
    }

    #[test]
    fn an_entrance_plays_once_per_mount_not_once_per_flush() {
        let mut h = host();
        let card = node(1);

        let mut ops = vec![create(card), frame(card, 0.0, 0.0)];
        h.observe(&mut ops);
        crate::motion::request(MotionRequest::Enter { node: card, preset: Preset::FadeIn });
        h.drain_requests();
        assert!(!h.is_idle(), "the entrance started");

        // Settle it, then re-render the same node without re-creating its view.
        let mut out = Vec::new();
        for i in 0..600 {
            if !h.step(f64::from(i) / 60.0, &mut out) {
                break;
            }
        }
        assert!(h.is_idle(), "the entrance settled");

        let mut ops = vec![frame(card, 0.0, 0.0)];
        h.observe(&mut ops);
        crate::motion::request(MotionRequest::Enter { node: card, preset: Preset::FadeIn });
        h.drain_requests();
        assert!(h.is_idle(), "a re-render must not replay the entrance");
    }

    #[test]
    fn motion_after_a_pause_starts_at_its_beginning_when_the_driver_stopped_at_the_settling_frame() {
        let mut h = host();
        let mut out = Vec::new();
        let enter = |h: &mut MotionHost, card: NodeId| {
            h.observe(&mut vec![create(card), frame(card, 0.0, 0.0)]);
            crate::motion::request(MotionRequest::Enter { node: card, preset: Preset::FadeIn });
            h.drain_requests();
        };
        enter(&mut h, node(1));
        let mut now = 0.0;
        while !h.is_idle() {
            h.step(now, &mut out);
            now += 1.0 / 60.0;
        }

        enter(&mut h, node(2));
        h.step(now + 10.0, &mut out);
        assert_eq!(h.engine.pose(node(2)).map(|pose| pose.opacity), Some(0.0), "the pause was counted as animation time");
    }

    #[test]
    fn an_exiting_node_keeps_its_view_until_the_engine_frees_it() {
        let mut h = host();
        let toast = node(2);

        let mut ops = vec![create(toast), frame(toast, 0.0, 0.0)];
        h.observe(&mut ops);
        crate::motion::request(MotionRequest::Exit { node: toast, preset: Preset::FadeOut });
        h.drain_requests();

        let mut ops = vec![MutationOp::DestroyView { id: toast }];
        let ghosts = h.observe(&mut ops);
        assert_eq!(ghosts, vec![GhostId(toast)], "the exit took ownership of the view");
        assert!(ops.is_empty(), "the destroy must not reach the platform yet");

        // Step to completion; the finished exit is reported exactly once, in the encoded frame.
        let mut out = Vec::new();
        let mut released = 0;
        for i in 0..600 {
            if !h.step(f64::from(i) / 60.0, &mut out) {
                break;
            }
            released += crate::motion_wire::decode_motion(&out).unwrap().completed_ghosts.len();
        }
        assert_eq!(released, 1, "the host is told to free the view once");
        assert!(h.is_idle());
    }

    #[test]
    fn a_destroy_without_an_exit_passes_through_and_stops_the_node() {
        let mut h = host();
        let card = node(3);

        let mut ops = vec![create(card), frame(card, 0.0, 0.0)];
        h.observe(&mut ops);
        crate::motion::request(MotionRequest::Enter { node: card, preset: Preset::FadeIn });
        h.drain_requests();
        assert!(!h.is_idle());

        let mut ops = vec![MutationOp::DestroyView { id: card }];
        let ghosts = h.observe(&mut ops);
        assert!(ghosts.is_empty(), "no exit was registered");
        assert_eq!(ops.len(), 1, "the destroy reaches the platform immediately");
        assert!(h.is_idle(), "nothing keeps driving a view that is gone");
    }

    #[test]
    fn a_resized_rectangle_starts_on_its_old_edges() {
        let mut h = host();
        let card = node(9);
        h.observe(&mut vec![create(card), MutationOp::SetFrame { id: card, x: 0.0, y: 10.0, width: 100.0, height: 60.0, transition: None }]);
        crate::motion::request(MotionRequest::LayoutTransition { node: card, spring: SpringConfig::snappy() });
        h.drain_requests();
        h.observe(&mut vec![MutationOp::SetFrame { id: card, x: 0.0, y: 10.0, width: 100.0, height: 160.0, transition: None }]);

        let mut out = Vec::new();
        assert!(h.step(0.0, &mut out));
        let decoded = crate::motion_wire::decode_motion(&out).unwrap();
        let f = decoded.frames.iter().find(|f| f.node == card).expect("the card is driven");
        // The browser and Android scale about the centre, so the top edge they show is this.
        let top = 10.0 + 80.0 + f.translate_y - 80.0 * f.scale_y;
        assert!((top - 10.0).abs() < 0.01, "the top edge never moved in layout, but it shows at {top}");
    }

    #[test]
    fn a_moved_rectangle_flips_only_when_a_transition_is_registered() {
        let mut h = host();
        let row = node(4);

        let mut ops = vec![create(row), frame(row, 0.0, 0.0)];
        h.observe(&mut ops);

        // No transition registered: a move is just a move.
        let mut ops = vec![frame(row, 0.0, 80.0)];
        h.observe(&mut ops);
        assert!(h.is_idle(), "a plain layout move must not animate");

        crate::motion::request(MotionRequest::LayoutTransition {
            node: row,
            spring: SpringConfig::default(),
        });
        h.drain_requests();
        let mut ops = vec![frame(row, 0.0, 160.0)];
        h.observe(&mut ops);
        assert!(!h.is_idle(), "the registered transition flips the move");

        // The play-back starts inverted: the view is already at its new place, so the first frame
        // must pull it back toward where it came from.
        let mut out = Vec::new();
        assert!(h.step(0.0, &mut out));
        let decoded = crate::motion_wire::decode_motion(&out).unwrap();
        let first = decoded.frames.iter().find(|f| f.node == row).expect("the row is driven");
        assert!(first.translate_y < 0.0, "inverted toward the old rectangle, got {}", first.translate_y);
    }

    #[test]
    fn a_registered_drag_reports_a_bind_once_and_then_drives_the_engine() {
        let mut h = host();
        let sheet = node(5);
        let mut ops = vec![create(sheet), frame(sheet, 0.0, 0.0)];
        h.observe(&mut ops);

        let config = PanMotionConfig::new(PanMotionAxis::Y);
        crate::motion::request(MotionRequest::PanMotion { node: sheet, config: config.clone() });
        h.drain_requests();
        assert_eq!(h.take_pending_binds(), vec![GestureBind::Pan(sheet)]);

        // Re-enqueued by the next rebuild: same recognizer, so nothing to attach again.
        crate::motion::request(MotionRequest::PanMotion { node: sheet, config });
        h.drain_requests();
        assert!(h.take_pending_binds().is_empty(), "a steady UI re-attaches nothing");

        h.push_pan_sample(PanSample {
            node: sheet,
            phase: PanPhase::Changed,
            tx: 0.0,
            ty: 40.0,
            vx: 0.0,
            vy: 0.0,
        });
        assert!(!h.is_idle(), "a buffered sample still needs a frame");
        let mut out = Vec::new();
        assert!(h.step(0.0, &mut out));
        let decoded = crate::motion_wire::decode_motion(&out).unwrap();
        let driven = decoded.frames.iter().find(|f| f.node == sheet).expect("the drag was applied");
        assert!((driven.translate_y - 40.0).abs() < 1e-4);
    }

    #[test]
    fn a_scroll_binding_drives_its_target_and_dies_with_the_container() {
        let mut h = host();
        let list = node(6);
        let header = node(7);
        let mut ops = vec![create(list), frame(list, 0.0, 0.0), create(header), frame(header, 0.0, 0.0)];
        h.observe(&mut ops);

        crate::motion::request(MotionRequest::ScrollMotion {
            node: list,
            binding: ScrollMotionBinding::new(
                header,
                ScrollAxis::Vertical,
                vec![ScrollStop::new(crate::motion::Channel::Opacity, vec![0.0, 100.0], vec![1.0, 0.0])],
            ),
        });
        h.drain_requests();
        assert_eq!(h.take_pending_binds(), vec![GestureBind::Scroll(list)]);

        h.push_scroll_offset(list, 0.0, 50.0);
        let mut out = Vec::new();
        assert!(h.step(0.0, &mut out));
        let decoded = crate::motion_wire::decode_motion(&out).unwrap();
        let driven = decoded.frames.iter().find(|f| f.node == header).expect("the header was driven");
        assert!((driven.opacity - 0.5).abs() < 1e-4);

        // Destroying the container unbinds it; later offsets are ignored rather than panicking.
        let mut ops = vec![MutationOp::DestroyView { id: list }];
        h.observe(&mut ops);
        assert!(h.scroll_binding(list).is_none());
        h.push_scroll_offset(list, 0.0, 90.0);
        assert!(!h.step(1.0, &mut out), "an unbound container drives nothing");
    }

    #[test]
    fn a_binding_that_comes_later_joins_the_ones_of_its_container() {
        let mut h = host();
        let (list, title, header) = (node(6), node(7), node(8));
        h.observe(&mut vec![create(list), create(title), create(header)]);
        for target in [title, header] {
            let fade = ScrollStop::new(crate::motion::Channel::Opacity, vec![0.0, 100.0], vec![1.0, 0.0]);
            let binding = ScrollMotionBinding::new(target, ScrollAxis::Vertical, vec![fade]);
            crate::motion::request(MotionRequest::ScrollMotion { node: list, binding });
            h.drain_requests();
        }
        assert_eq!(h.take_pending_binds(), [GestureBind::Scroll(list)], "one listener is enough");
        h.push_scroll_offset(list, 0.0, 50.0);
        h.step(0.0, &mut Vec::new());
        for target in [title, header] {
            assert_eq!(h.engine().pose(target).map(|pose| pose.opacity), Some(0.5));
        }
    }

    #[test]
    fn suspending_drops_a_half_gesture_and_rebases_the_clock() {
        let mut h = host();
        let card = node(8);
        let mut ops = vec![create(card), frame(card, 0.0, 0.0)];
        h.observe(&mut ops);
        crate::motion::request(MotionRequest::PanMotion {
            node: card,
            config: PanMotionConfig::new(PanMotionAxis::X),
        });
        h.drain_requests();

        h.push_pan_sample(PanSample {
            node: card,
            phase: PanPhase::Changed,
            tx: 30.0,
            ty: 0.0,
            vx: 0.0,
            vy: 0.0,
        });
        h.suspend();
        let mut out = Vec::new();
        assert!(!h.step(100.0, &mut out), "the backgrounded gesture was discarded, not replayed");
        assert!(h.is_idle());
    }

    /// Regression: the release the OS sends just before it pauses the app was dropped with the rest
    /// of the queue, and the card stayed between two detents for good.
    #[test]
    fn a_release_queued_as_the_app_leaves_still_sends_the_card_to_a_detent() {
        let mut h = host();
        let card = node(9);
        let mut ops = vec![create(card), frame(card, 0.0, 0.0)];
        h.observe(&mut ops);
        crate::motion::request(MotionRequest::PanMotion {
            node: card,
            config: PanMotionConfig::new(PanMotionAxis::X).snap_x(vec![0.0, 120.0]),
        });
        h.drain_requests();
        let sample = |phase, tx| PanSample { node: card, phase, tx, ty: 0.0, vx: 0.0, vy: 0.0 };
        let mut out = Vec::new();
        h.push_pan_sample(sample(PanPhase::Began, 0.0));
        h.push_pan_sample(sample(PanPhase::Changed, 100.0));
        h.step(1.0, &mut out);

        h.push_pan_sample(sample(PanPhase::Changed, 110.0));
        h.push_pan_sample(sample(PanPhase::Ended, 110.0));
        h.suspend();
        assert!(!h.is_idle(), "the host must ask for a frame on return");
        let mut now = 100.0;
        while h.step(now, &mut out) {
            now += 1.0 / 60.0;
            assert!(now < 110.0, "the release never settles");
        }
        let x = h.engine().pose(card).map(|pose| pose.translate_x);
        assert_eq!(x, Some(120.0));
    }

    #[test]
    fn a_scroll_offset_queued_as_the_app_leaves_still_applies() {
        let mut h = host();
        let (list, header) = (node(10), node(11));
        let mut ops = vec![create(list), create(header)];
        h.observe(&mut ops);
        crate::motion::request(MotionRequest::ScrollMotion {
            node: list,
            binding: ScrollMotionBinding::new(
                header,
                ScrollAxis::Vertical,
                vec![ScrollStop::new(crate::motion::Channel::TranslateY, vec![0.0, 100.0], vec![0.0, -50.0])],
            ),
        });
        h.drain_requests();
        h.push_scroll_offset(list, 0.0, 100.0);
        h.suspend();
        let mut out = Vec::new();
        h.step(100.0, &mut out);
        assert_eq!(h.engine().pose(header).map(|pose| pose.translate_y), Some(-50.0));
    }

    /// Regression: a full rebuild used to turn the outgoing tree's destroys into ghost exits.
    /// A freshly built runtime reissues the same generational ids, so when one of those exits
    /// settled it told the host to destroy an id the *new* tree was using, and whole sections of
    /// the UI vanished a few hundred milliseconds after the rebuild.
    #[test]
    fn a_rebuild_does_not_let_an_old_exit_destroy_the_new_tree() {
        let mut h = host();
        let row = node(10); // The id the rebuilt tree will reuse.

        let mut ops = vec![create(row), frame(row, 0.0, 0.0)];
        h.observe(&mut ops);
        crate::motion::request(MotionRequest::Exit { node: row, preset: Preset::FadeOut });
        h.drain_requests();

        // The rebuild: drop everything first, then replay the teardown and the new tree together.
        h.reset_for_rebuild();
        let mut ops = vec![MutationOp::DestroyView { id: row }, create(row), frame(row, 0.0, 0.0)];
        let ghosts = h.observe(&mut ops);
        assert!(ghosts.is_empty(), "a torn-down tree must not leave exits behind");
        assert_eq!(ops.len(), 3, "the host destroys and recreates the view itself");

        // Nothing may ever report this id as a finished ghost now.
        let mut out = Vec::new();
        for i in 0..600 {
            if !h.step(f64::from(i) / 60.0, &mut out) {
                break;
            }
            assert!(
                crate::motion_wire::decode_motion(&out).unwrap().completed_ghosts.is_empty(),
                "the discarded exit came back and would destroy the rebuilt node"
            );
        }
    }

    #[test]
    fn rapid_mount_and_unmount_churn_leaves_nothing_behind() {
        let mut h = host();
        let mut out = Vec::new();
        for i in 0..200 {
            let id = node(100 + (i % 7));
            let mut ops = vec![create(id), frame(id, 0.0, 0.0)];
            h.observe(&mut ops);
            crate::motion::request(MotionRequest::Enter { node: id, preset: Preset::FadeIn });
            crate::motion::request(MotionRequest::Exit { node: id, preset: Preset::FadeOut });
            h.drain_requests();
            let _ = h.step(f64::from(i) / 60.0, &mut out);
            let mut ops = vec![MutationOp::DestroyView { id }];
            h.observe(&mut ops);
            let _ = h.step(f64::from(i) / 60.0 + 0.008, &mut out);
        }
        // Everything still in flight must be reachable; nothing may have leaked a registry entry.
        assert!(h.exits.len() <= 7, "exit registry grew to {}", h.exits.len());
        assert!(h.rects.len() <= 7, "rect registry grew to {}", h.rects.len());
        for i in 0..6000 {
            if !h.step(100.0 + f64::from(i) / 60.0, &mut out) {
                break;
            }
        }
        assert!(h.is_idle(), "the churn settled");
    }

    /// A 100 by 50 card inside a 100 by 50 panel, both with a layout transition, at rest.
    fn nested_transitions(panel: NodeId, card: NodeId) -> MotionHost {
        let mut h = host();
        h.observe(&mut vec![
            create(panel),
            create(card),
            MutationOp::AttachChild {
                parent: panel,
                child: card,
                index: 0,
            },
            frame(panel, 0.0, 0.0),
            frame(card, 0.0, 10.0),
        ]);
        for node in [panel, card] {
            crate::motion::request(MotionRequest::LayoutTransition {
                node,
                spring: SpringConfig::snappy(),
            });
        }
        h.drain_requests();
        h
    }

    #[test]
    fn a_card_riding_inside_a_moving_panel_does_not_move_twice() {
        let (panel, card) = (node(1), node(2));
        let mut h = nested_transitions(panel, card);
        h.observe(&mut vec![
            frame(panel, 100.0, 0.0),
            frame(card, 100.0, 10.0),
        ]);
        h.step(0.0, &mut Vec::new());
        assert_eq!(h.engine().pose(panel).map(|p| p.translate_x), Some(-100.0));
        assert!(
            h.engine().pose(card).is_none(),
            "the panel already carries it"
        );
    }

    #[test]
    fn a_card_that_stays_put_counters_the_panel_moving_around_it() {
        let (panel, card) = (node(1), node(2));
        let mut h = nested_transitions(panel, card);
        // Only changed frames are emitted, and the card's absolute one did not change.
        h.observe(&mut vec![frame(panel, 100.0, 0.0)]);
        h.step(0.0, &mut Vec::new());
        assert_eq!(h.engine().pose(panel).map(|p| p.translate_x), Some(-100.0));
        assert_eq!(h.engine().pose(card).map(|p| p.translate_x), Some(100.0));
    }

    #[test]
    fn a_fade_respects_the_nodes_own_opacity() {
        let mut h = host();
        let card = node(1);
        h.observe(&mut vec![
            create(card),
            MutationOp::SetVisibility {
                id: card,
                hidden: false,
                opacity: 0.5,
                transition: None,
            },
            frame(card, 0.0, 0.0),
        ]);
        crate::motion::request(MotionRequest::Enter {
            node: card,
            preset: Preset::FadeIn,
        });
        crate::motion::request(MotionRequest::Exit {
            node: card,
            preset: Preset::FadeOut,
        });
        h.drain_requests();
        let mut out = Vec::new();
        let mut now = 0.0;
        while !h.is_idle() {
            h.step(now, &mut out);
            now += 1.0 / 60.0;
        }
        assert_eq!(
            h.engine().pose(card).map(|p| p.opacity),
            Some(0.5),
            "the entrance ends at the node's opacity"
        );

        h.observe(&mut vec![MutationOp::DestroyView { id: card }]);
        h.step(now, &mut out);
        assert_eq!(
            h.engine().pose(card).map(|p| p.opacity),
            Some(0.5),
            "the exit starts from it"
        );
    }
}
