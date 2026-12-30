//! Scroll-edge effects: tells each scroll view which bars and which Liquid Glass lie over its edges.
//! The system then fades the content under them, as it does by itself only for the bars of a
//! navigation or tab bar controller. New in iOS 26; before it, a bar's own background does this.

use objc2::runtime::{AnyClass, ProtocolObject};
use objc2_ui_kit::{UIRectEdge, UIScrollEdgeElementContainerInteraction, UIScrollView};
use scion_core::{MutationOp, NodeId, Runtime, ScrollAxis, WidgetKind};

use super::IosMounter;
use crate::edges::{Edge, begins_with_a_picture, painted_behind, scroller_under};

/// Whether applying `op` can change the colour behind something, where nothing moved.
fn repaints(op: &MutationOp) -> bool {
    matches!(op, MutationOp::SetBackground { .. } | MutationOp::SetSurface { .. })
}

/// Whether applying `op` can change what lies over what.
fn moves_edges(op: &MutationOp) -> bool {
    matches!(
        op,
        MutationOp::SetFrame { .. }
            | MutationOp::SetVisibility { .. }
            | MutationOp::AttachChild { .. }
            | MutationOp::DetachChild { .. }
            | MutationOp::DestroyView { .. }
    )
}

impl IosMounter {
    pub(super) fn settle_edges(&mut self, ops: &[MutationOp], runtime: &Runtime) {
        let moved = ops.iter().any(moves_edges);
        if moved {
            let bars: Vec<NodeId> = self.native.bars().collect();
            let under = bars.into_iter().filter_map(|id| Some((id, scroller_under(runtime, id)?.0)));
            self.native.scrollers = under.collect();
        }
        if AnyClass::get(c"UIScrollEdgeElementContainerInteraction").is_none() {
            // The bars of these systems have a background of their own.
            return;
        }
        if moved || ops.iter().any(repaints) {
            let bars: Vec<NodeId> = self.native.bars().collect();
            self.native.behind = bars.into_iter().map(|id| (id, painted_behind(runtime, id))).collect();
        }
        if !moved {
            return;
        }
        let down = |node: &scion_core::UiNode| {
            matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) && node.layout.scroll_axis != ScrollAxis::Horizontal
        };
        for (id, _) in runtime.nodes().filter(|(_, node)| down(node)) {
            let Some(scroller) = self.views.get(&id).and_then(|view| view.downcast_ref::<UIScrollView>()) else { continue };
            let effect = scroller.topEdgeEffect();
            let is_hidden = begins_with_a_picture(runtime, id);
            if effect.isHidden() != is_hidden {
                effect.setHidden(is_hidden);
            }
        }
        let glass = self.glass.iter().filter(|(_, glass)| glass.is_liquid()).map(|(id, _)| *id);
        let chrome: Vec<NodeId> = glass.chain(self.native.bars()).collect();
        for id in chrome {
            if self.native.fades_itself(id) {
                self.release_edge(id);
                continue;
            }
            let Some(view) = self.views.get(&id) else { continue };
            let under = scroller_under(runtime, id).and_then(|(scroller, edge)| {
                Some((self.views.get(&scroller)?.downcast_ref::<UIScrollView>()?, edge))
            });
            let Some((scroller, edge)) = under else {
                self.release_edge(id);
                continue;
            };
            let edge = match edge {
                Edge::Top => UIRectEdge::Top,
                Edge::Bottom => UIRectEdge::Bottom,
            };
            let interaction = self.edges.entry(id).or_insert_with(|| {
                let interaction = UIScrollEdgeElementContainerInteraction::new(self.mtm);
                view.addInteraction(ProtocolObject::from_ref(&*interaction));
                interaction
            });
            // UIKit holds the scroll view weakly, so one that was made again has to be named again.
            if interaction.scrollView().as_deref() != Some(scroller) {
                interaction.setScrollView(Some(scroller));
            }
            if interaction.edge() != edge {
                interaction.setEdge(edge);
            }
        }
    }

    /// The chrome `id` lies over nothing now, or is gone.
    pub(super) fn release_edge(&mut self, id: NodeId) {
        if let Some(interaction) = self.edges.remove(&id) {
            interaction.setScrollView(None);
            if let Some(view) = self.views.get(&id) {
                view.removeInteraction(ProtocolObject::from_ref(&*interaction));
            }
        }
    }
}
