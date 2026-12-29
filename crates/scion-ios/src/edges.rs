//! Which chrome lies over the edge of which scroll view, so that the system can keep it legible over
//! the content that runs under it (iOS 26). `mounter/edges.rs` tells UIKit.

use scion_core::{Frame, NodeId, Runtime, ScrollAxis, WidgetKind};

use crate::navigation::on_screen;

/// An edge of a scroll view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Where the page begins.
    Top,
    /// Where it ends.
    Bottom,
}

/// Which edge of `scroller` the box `chrome` lies over: it has to overlap it, in the outer third.
/// Something that floats in the middle is over no edge.
#[must_use]
pub fn edge_under(chrome: Frame, scroller: Frame) -> Option<Edge> {
    let across = (chrome.x + chrome.width).min(scroller.x + scroller.width) - chrome.x.max(scroller.x);
    let down = (chrome.y + chrome.height).min(scroller.y + scroller.height) - chrome.y.max(scroller.y);
    // Chrome that a scroll view only touches has no content under it.
    if across < 1.0 || down < 1.0 {
        return None;
    }
    let third = scroller.height / 3.0;
    if chrome.y + chrome.height <= scroller.y + third {
        Some(Edge::Top)
    } else if chrome.y >= scroller.y + scroller.height - third {
        Some(Edge::Bottom)
    } else {
        None
    }
}

/// The vertical scroll view that runs under the chrome at `id`, and its edge there: the largest one
/// that shows, neither holds the chrome nor is inside it.
#[must_use]
pub fn scroller_under(runtime: &Runtime, id: NodeId) -> Option<(NodeId, Edge)> {
    let chrome = runtime.get_node(id)?.frame?;
    let area = |frame: Frame| frame.width * frame.height;
    let related = |a: NodeId, b: NodeId| holds(runtime, a, b) || holds(runtime, b, a);
    runtime
        .nodes()
        .filter(|(_, node)| {
            matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList)
                && node.layout.scroll_axis != ScrollAxis::Horizontal
        })
        .filter_map(|(scroller, node)| {
            let frame = node.frame?;
            Some((scroller, edge_under(chrome, frame)?, area(frame)))
        })
        .filter(|(scroller, ..)| !related(*scroller, id) && on_screen(runtime, *scroller))
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .filter(|_| on_screen(runtime, id))
        .map(|(scroller, edge, _)| (scroller, edge))
}

/// Whether `inner` is `outer`, or somewhere in it.
fn holds(runtime: &Runtime, outer: NodeId, inner: NodeId) -> bool {
    let up = |id: &NodeId| runtime.get_node(*id).and_then(|node| node.parent);
    std::iter::successors(Some(inner), up).any(|id| id == outer)
}
