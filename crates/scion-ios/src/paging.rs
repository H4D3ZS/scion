//! Where a paged scroller stops (`scion:paged`). UIKit's paging turns by the width of the scroll view. That is a
//! page only where a card is as wide as that: narrower ones, with the next one looking in at the side, would stop
//! somewhere between two cards.

use scion_core::{Frame, NodeId, Runtime};

/// The offsets at which each card of the scroller `id` stands where the first one does at rest, lowest first. Empty
/// where the cards are pages of UIKit's own: as wide as the scroller and with nothing between them.
#[must_use]
pub fn stops(runtime: &Runtime, id: NodeId) -> Vec<f32> {
    let Some(node) = runtime.get_node(id) else { return Vec::new() };
    let (Some(frame), Some(content)) = (node.frame, node.content_size) else { return Vec::new() };
    let viewport = runtime.viewport();
    // The cards themselves, or the one row they are in.
    let mut cards = node.children.as_slice();
    if let [row] = cards
        && let Some(row) = runtime.get_node(*row)
    {
        cards = &row.children;
    }
    let shown = cards.iter().filter_map(|&card| runtime.get_node(card));
    let frames: Vec<Frame> =
        shown.filter(|card| !card.resolved_visibility(&viewport).hidden).filter_map(|card| card.frame).collect();
    let last = (content.width - frame.width).max(0.0);
    let Some(first) = frames.first().filter(|_| frames.len() > 1 && last > 0.0) else { return Vec::new() };
    let mut stops: Vec<f32> = frames
        .iter()
        // From right to left the first card is at the end of what scrolls.
        .map(|card| if viewport.direction.is_rtl() { last + (card.x + card.width) - (first.x + first.width) } else { card.x - first.x })
        .map(|stop| stop.clamp(0.0, last))
        .collect();
    stops.sort_by(f32::total_cmp);
    stops.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    let is_page = |stop: &f32| {
        let pages = stop / frame.width.max(1.0);
        (pages - pages.round()).abs() * frame.width < 1.0
    };
    if stops.iter().all(is_page) { Vec::new() } else { stops }
}

/// Where a drag from `from` comes to rest that a finger let go at `at`, moving at `velocity` (below zero towards
/// the start): the next card in that direction and never one further, or the nearest one when it was let go still.
#[must_use]
pub fn rest(stops: &[f32], from: f32, at: f32, velocity: f32) -> f32 {
    /// In points per millisecond, as UIKit reports it. Slower is not a flick.
    const FLICK: f32 = 0.2;
    let nearest = |to: f32| stops.iter().copied().min_by(|a, b| (a - to).abs().total_cmp(&(b - to).abs())).unwrap_or(at);
    let start = nearest(from);
    if velocity > FLICK {
        stops.iter().copied().find(|stop| *stop > start + 1.0).unwrap_or(start)
    } else if velocity < -FLICK {
        stops.iter().copied().rev().find(|stop| *stop < start - 1.0).unwrap_or(start)
    } else {
        nearest(at)
    }
}
