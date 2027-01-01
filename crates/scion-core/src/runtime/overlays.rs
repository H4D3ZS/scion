//! Where an overlay is shown.
//!
//! In the tree it stays the child of whoever called for it. That says what is private in it, and that it goes with its screen. What
//! it is drawn over is another matter: a host puts its view over everything, and the layout gives it all the room there is.

use super::{MutationOp, NodeMap, Runtime};
use crate::id::NodeId;
use crate::native;
use crate::node::{UiNode, VisibilityStyle};

/// Which child of a parent is mounted next, and how many of those before it are overlays, whose views are elsewhere.
#[derive(Clone, Copy, Default)]
pub(super) struct Place {
    at: usize,
    overlays: usize,
}

impl Runtime {
    /// The overlays in the tree, in the order they were made. Of two that show, the later one is in front.
    #[must_use]
    pub fn overlays(&self) -> &[NodeId] {
        &self.overlays
    }

    /// The view a host puts the overlay `id` into, over all that is in it: the root, or the content of a sheet of the system,
    /// because such a sheet lies in front of the root. `None` for what is no overlay, and for one that is the root itself.
    #[must_use]
    pub fn shown_in(&self, id: NodeId) -> Option<NodeId> {
        let mut shown_in = self.nodes.get(id).filter(|node| node.is_overlay)?.parent?;
        while let Some(node) = self.nodes.get(shown_in) {
            let Some(parent) = node.parent.filter(|_| !native::is_presented(node.tag.as_deref())) else { break };
            shown_in = parent;
        }
        Some(shown_in)
    }

    /// What a host is told of it. An overlay is no part of the view of its screen, so it does not vanish with that by itself.
    pub(super) fn shown_visibility(&self, node: &UiNode) -> VisibilityStyle {
        let mut shown = node.resolved_visibility(&self.viewport);
        let mut above = node.parent.filter(|_| node.is_overlay && !shown.hidden);
        while let Some(ancestor) = above.and_then(|id| self.nodes.get(id)) {
            shown.hidden |= ancestor.resolved_visibility(&self.viewport).hidden;
            above = ancestor.parent.filter(|_| !shown.hidden);
        }
        shown
    }

    /// The view that the view of `id` is put into, and where among those that are there.
    pub(super) fn native_place(&self, id: NodeId, next_places: &mut NodeMap<Place>) -> Option<(NodeId, usize)> {
        let parent_id = self.nodes.get(id)?.parent?;
        let children = &self.nodes.get(parent_id)?.children;
        let next = next_places.entry(parent_id).or_default();
        let at = super::place_among(children, id, next.at);
        if at != next.at {
            next.overlays = children[..at].iter().filter(|child| self.is_overlay(**child)).count();
        }
        next.at = at + 1;
        let index = at - next.overlays;
        let Some(shown_in) = self.shown_in(id) else { return Some((parent_id, index)) };
        next.overlays += 1;
        let own = self.nodes.get(shown_in).map_or(&[][..], |node| &node.children);
        let own = own.iter().filter(|child| self.mounted.contains_key(child) && !self.is_overlay(**child)).count();
        let over = self.overlays.iter().filter(|other| self.mounted.contains_key(other) && self.shown_in(**other) == Some(shown_in));
        Some((shown_in, own + over.count()))
    }

    /// Hides and shows the overlays whose screens were hidden and shown in this frame.
    pub(super) fn follow_their_screens(&mut self, ops: &mut Vec<MutationOp>) {
        for at in 0..self.overlays.len() {
            let id = self.overlays[at];
            let Some(node) = self.nodes.get(id) else { continue };
            let (shown, transition) = (self.shown_visibility(node), node.transition);
            if let Some(snapshot) = self.mounted.get_mut(&id).filter(|snapshot| snapshot.visibility != shown) {
                snapshot.visibility = shown;
                ops.push(MutationOp::SetVisibility { id, hidden: shown.hidden, opacity: shown.opacity, transition });
            }
        }
    }

    pub(super) fn is_overlay(&self, id: NodeId) -> bool {
        self.nodes.get(id).is_some_and(|node| node.is_overlay)
    }
}
