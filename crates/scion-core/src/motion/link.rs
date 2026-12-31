//! Links: a property that moves because one of another view does.
//!
//! A scroll offset moves a header through a [`ScrollMotionBinding`](super::ScrollMotionBinding). A
//! [`MotionLink`] does the same for whatever else moves a view: the backdrop that clears as its sheet
//! is dragged down, the title that shrinks while a card opens. The sheet may be under a finger, on
//! its way back or half way through a [`Play`](super::Play). What follows it is right in every
//! frame, because it has no motion of its own that could drift away.
//!
//! The engine writes a link in the same step as its source, so no host knows about links. They
//! belong to the tree that asked for them: a rebuild drops them, and the new tree asks again.

use std::cell::RefCell;

use super::{Channel, MotionEngine, ScrollStop};
use crate::id::NodeId;

/// Moves `target` along with one channel of `source`.
#[derive(Clone, Debug, PartialEq)]
pub struct MotionLink {
    /// The node that is followed.
    pub source: NodeId,
    /// The channel of it that is followed.
    pub channel: Channel,
    /// The node that follows.
    pub target: NodeId,
    /// What the followed value becomes on the target, as for a scroll offset.
    pub maps: Vec<ScrollStop>,
}

impl MotionLink {
    /// `target` follows `channel` of `source` through `maps`, whose inputs are values of `channel`.
    #[must_use]
    pub fn new(source: NodeId, channel: Channel, target: NodeId, maps: Vec<ScrollStop>) -> Self {
        Self { source, channel, target, maps }
    }

    /// Whether a new link takes the place of this one.
    fn is_replaced_by(&self, other: &Self) -> bool {
        (self.source, self.channel, self.target) == (other.source, other.channel, other.target)
    }
}

/// A link in the engine.
#[derive(Debug)]
pub(super) struct Live {
    link: MotionLink,
    /// Whether the target has to be written although its source holds still.
    waiting: bool,
}

impl Live {
    /// Whether `node` is at either end.
    pub(super) fn names(&self, node: NodeId) -> bool {
        self.link.source == node || self.link.target == node
    }

    /// Whether `node` is the one that follows.
    pub(super) fn moves(&self, node: NodeId) -> bool {
        self.link.target == node
    }
}

thread_local! {
    static ASKED: RefCell<Vec<MotionLink>> = const { RefCell::new(Vec::new()) };
}

/// Asks for `link` while a tree is built. The engine takes it with the ops of the next flush.
pub fn follow(link: MotionLink) {
    ASKED.with(|asked| asked.borrow_mut().push(link));
}

impl MotionEngine {
    /// Adds `link`, in the place of an older one between the same two nodes and from the same
    /// channel. A link that follows what another link moves has to be added after that one.
    pub fn link(&mut self, link: MotionLink) {
        self.links.retain(|live| !live.link.is_replaced_by(&link));
        self.links.push(Live { link, waiting: true });
    }

    /// Takes the links asked for with [`follow`].
    pub(crate) fn take_links(&mut self) {
        for link in ASKED.with(|asked| std::mem::take(&mut *asked.borrow_mut())) {
            self.link(link);
        }
    }

    /// Whether a link writes `node`'s `channel`.
    pub(super) fn is_linked(&self, node: NodeId, channel: Channel) -> bool {
        self.links.iter().any(|live| live.link.target == node && live.link.maps.iter().any(|map| map.channel == channel))
    }

    /// Whether a target waits for its first value.
    pub(super) fn links_waiting(&self) -> bool {
        self.links.iter().any(|live| live.waiting)
    }

    /// Has the links at `node` written again on the next step.
    pub(super) fn renew_links(&mut self, node: NodeId) {
        self.links.iter_mut().filter(|live| live.names(node)).for_each(|live| live.waiting = true);
    }

    /// Writes the targets of every link whose source moved in this step into the batch. A target
    /// that a finger or a motion of its own has is left to that.
    pub(super) fn move_links(&mut self) {
        for i in 0..self.links.len() {
            let Live { link, waiting } = &self.links[i];
            let moved = self.batch.frame(link.source).filter(|f| f.has(link.channel));
            let at = match moved {
                Some(frame) => frame.value(link.channel),
                None if *waiting => self.at_rest(link.source).value(link.channel),
                None => continue,
            };
            for map in &link.maps {
                let taken = self.is_held(link.target, map.channel)
                    || self.driving(link.target, map.channel).is_some();
                if !taken {
                    self.batch
                        .frame_mut(link.target, &self.poses, &self.declared)
                        .write(map.channel, map.resolve(at));
                }
            }
            self.links[i].waiting = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{
        Curve, Driver, MotionPriority, PanMotionAxis, PanMotionConfig, PanPhase, PanSample, SpringConfig, Timing,
    };
    use crate::mutation::MutationOp;

    const DT: f32 = 1.0 / 60.0;
    const Y: Channel = Channel::TranslateY;

    fn node(n: u64) -> NodeId {
        crate::id::node_id_from_u64(n)
    }

    /// The backdrop 2 clears while the sheet 1 goes down by 400 points.
    fn backdrop() -> MotionLink {
        MotionLink::new(node(1), Y, node(2), vec![ScrollStop::new(Channel::Opacity, vec![0.0, 400.0], vec![1.0, 0.0])])
    }

    fn sheet_goes(e: &mut MotionEngine, to: f32) {
        let line = Driver::Timing(Timing::new(0.5, Curve::linear()));
        let from = e.pose(node(1)).map_or(0.0, |pose| pose.translate_y);
        e.start_scalar(node(1), Y, from, 0.0, to, line, MotionPriority::HighImpact);
    }

    #[track_caller]
    fn in_step(e: &MotionEngine) {
        let sheet = e.pose(node(1)).map_or(0.0, |pose| pose.translate_y);
        let shown = e.pose(node(2)).expect("the backdrop follows").opacity;
        assert!((shown - (1.0 - sheet / 400.0).clamp(0.0, 1.0)).abs() < 1e-4, "sheet at {sheet}, backdrop at {shown}");
    }

    #[test]
    fn a_link_is_right_in_the_same_frame_whatever_moves_its_source() {
        let mut e = MotionEngine::new();
        e.link(backdrop());
        let config = PanMotionConfig::new(PanMotionAxis::Y).bounds_y(0.0, 400.0).snap_y(vec![0.0, 400.0]);
        let sample = |phase, ty, vy| PanSample { node: node(1), phase, tx: 0.0, ty, vx: 0.0, vy };

        // Under a finger, on the spring after it, caught again, and moved by code.
        e.apply_pan_sample(sample(PanPhase::Began, 0.0, 0.0), &config);
        for ty in [40.0, 120.0, 260.0] {
            e.apply_pan_sample(sample(PanPhase::Changed, ty, 0.0), &config);
            e.step(DT);
            in_step(&e);
        }
        e.apply_pan_sample(sample(PanPhase::Ended, 260.0, 900.0), &config);
        for _ in 0..6 {
            e.step(DT);
            in_step(&e);
        }
        e.apply_pan_sample(sample(PanPhase::Began, 0.0, 0.0), &config);
        e.apply_pan_sample(sample(PanPhase::Cancelled, 0.0, 0.0), &config);
        sheet_goes(&mut e, 100.0);
        while !e.is_idle() {
            e.step(DT);
            in_step(&e);
        }
        assert!((e.pose(node(2)).unwrap().opacity - 0.75).abs() < 1e-3);
    }

    #[test]
    fn a_new_link_shows_where_its_source_is_and_then_lets_the_display_sleep() {
        let mut e = MotionEngine::new();
        e.reconcile(&mut [MutationOp::SetTransform {
            id: node(1),
            translate_x: 0.0,
            translate_y: 300.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_rad: 0.0,
            opacity: 1.0,
        }]);
        e.link(backdrop());
        assert!(!e.is_idle(), "the backdrop has not been written yet");
        e.step(DT);
        assert!((e.pose(node(2)).unwrap().opacity - 0.25).abs() < 1e-4, "it follows from the declared place");
        assert!(e.is_idle(), "a source that holds still costs no frames");
        assert!(e.step(DT).is_empty());
    }

    #[test]
    fn a_restyled_target_is_put_back_where_its_source_has_it() {
        let mut e = MotionEngine::new();
        e.link(backdrop());
        sheet_goes(&mut e, 200.0);
        while !e.is_idle() {
            e.step(DT);
        }
        e.reconcile(&mut [MutationOp::SetVisibility { id: node(2), hidden: false, opacity: 1.0, transition: None }]);
        e.step(DT);
        in_step(&e);
    }

    #[test]
    fn a_target_with_a_motion_of_its_own_follows_again_afterwards() {
        let mut e = MotionEngine::new();
        e.link(backdrop());
        e.step(DT);
        let flash = Driver::Timing(Timing::new(0.2, Curve::linear()));
        e.start_scalar(node(2), Channel::Opacity, 1.0, 0.0, 0.0, flash, MotionPriority::Standard);
        sheet_goes(&mut e, 40.0);
        for _ in 0..6 {
            e.step(DT);
        }
        assert!(e.pose(node(2)).unwrap().opacity < 0.7, "its own motion has it");
        while !e.is_idle() {
            e.step(DT);
        }
        in_step(&e);
    }

    #[test]
    fn a_link_can_follow_what_an_earlier_one_moves() {
        let mut e = MotionEngine::new();
        e.link(backdrop());
        let grows = ScrollStop::new(Channel::ScaleX, vec![0.0, 1.0], vec![1.0, 0.9]);
        e.link(MotionLink::new(node(2), Channel::Opacity, node(3), vec![grows]));
        sheet_goes(&mut e, 200.0);
        for _ in 0..10 {
            e.step(DT);
            let (backdrop, page) = (e.pose(node(2)).unwrap().opacity, e.pose(node(3)).unwrap().scale_x);
            assert!((page - (1.0 - backdrop * 0.1)).abs() < 1e-4, "a frame behind: {backdrop}, {page}");
        }
    }

    #[test]
    fn a_link_ends_with_either_of_its_views_and_when_it_leaves() {
        for gone in [1, 2] {
            let mut e = MotionEngine::new();
            e.link(backdrop());
            e.step(DT);
            e.stop_node(node(gone));
            sheet_goes(&mut e, 200.0);
            e.step(DT);
            assert!(e.pose(node(2)).is_none_or(|pose| pose.opacity == 1.0), "{gone} is gone and it still follows");
        }
        // One on its way out fades by itself.
        let mut e = MotionEngine::new();
        e.link(backdrop());
        e.step(DT);
        e.exit(node(2), &crate::motion::Preset::FadeOut, (100.0, 100.0));
        sheet_goes(&mut e, 0.0);
        while !e.is_idle() {
            e.step(DT);
            let _ = e.take_completed_exits();
        }
        assert!(e.links.is_empty());
    }

    #[test]
    fn a_rebuilt_tree_starts_without_the_old_links() {
        let mut e = MotionEngine::new();
        e.link(backdrop());
        e.step(DT);
        // The new tree gives the ids to other views.
        e.rekey(|_| None);
        e.start_scalar(node(1), Y, 0.0, 0.0, 400.0, Driver::Spring(SpringConfig::snappy()), MotionPriority::Standard);
        for _ in 0..10 {
            assert!(e.step(DT).frames().iter().all(|f| f.node == node(1)));
        }
    }

    #[test]
    fn asking_again_replaces_a_link() {
        let mut e = MotionEngine::new();
        follow(backdrop());
        follow(backdrop());
        e.reconcile(&mut []);
        e.reconcile(&mut []);
        assert_eq!(e.links.len(), 1);
    }
}
