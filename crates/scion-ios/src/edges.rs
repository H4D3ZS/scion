//! Which chrome lies over the edge of which scroll view, so that the system can keep it legible over
//! the content that runs under it (iOS 26), and whether what lies under it is light or dark.
//! `mounter/edges.rs` tells UIKit.

use scion_core::{Frame, NodeId, Runtime, ScrollAxis, UiNode, Viewport, WidgetKind};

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

/// Whether what scrolls in `scroller` begins with a picture as wide as itself. Such a picture is meant to be seen to the
/// top edge of the window, and the pale fade that the system lays under a status bar would lie over it like fog.
#[must_use]
pub fn begins_with_a_picture(runtime: &Runtime, scroller: NodeId) -> bool {
    fn first_is_one(runtime: &Runtime, id: NodeId, top: f32, width: f32) -> bool {
        let Some(node) = runtime.get_node(id) else { return false };
        node.children.iter().filter_map(|&child| Some((child, runtime.get_node(child)?))).any(|(child, shown)| {
            let Some(frame) = shown.frame.filter(|_| !shown.resolved_visibility(&runtime.viewport()).hidden) else { return false };
            let top = top + frame.y;
            let starts_there = top.abs() < 1.0 && frame.width >= width * 0.9;
            starts_there && (shown.kind == WidgetKind::Image || first_is_one(runtime, child, top, width))
        })
    }
    let width = runtime.get_node(scroller).and_then(|node| node.frame).map_or(0.0, |frame| frame.width);
    width > 0.0 && first_is_one(runtime, scroller, 0.0, width)
}

/// How light `rgba` is to the eye, from 0 to 1 (WCAG 2.1, "relative luminance"). Its alpha does not count.
#[must_use]
pub fn luminance(rgba: u32) -> f32 {
    let [r, g, b, _] = rgba.to_be_bytes().map(|part| {
        let part = f32::from(part) / 255.0;
        if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// How well `a` can be told from `b`, from 1 to 21.
#[must_use]
pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The colour behind the chrome at `id`, where the app painted a plain one there. `None` over a picture, a
/// gradient or a native view, whose colours nobody here knows, and where one end of the chrome lies over
/// something light and the other over something dark: the system's own choice is the best one then.
///
/// Liquid Glass follows what is behind it, and the title of a bar does not: a light app has black titles,
/// over black content too. Only the app knows that it painted black there.
#[must_use]
pub fn painted_behind(runtime: &Runtime, id: NodeId) -> Option<u32> {
    let chrome = runtime.get_node(id)?.frame?;
    let middle = chrome.y + chrome.height / 2.0;
    let across = [0.1, 0.5, 0.9].map(|part| colour_at(runtime, id, chrome.x + chrome.width * part, middle));
    let [Some(start), Some(centre), Some(end)] = across else { return None };
    let dark = |rgba| luminance(rgba) < MIDDLE;
    (dark(start) == dark(centre) && dark(centre) == dark(end)).then_some(centre)
}

/// White and black can be read equally well on a colour this light.
const MIDDLE: f32 = 0.179;

/// Whether white text belongs on `rgba`.
#[must_use]
pub fn is_dark(rgba: u32) -> bool {
    luminance(rgba) < MIDDLE
}

/// What has been painted at a point when `until` is about to be drawn over it.
fn colour_at(runtime: &Runtime, until: NodeId, x: f32, y: f32) -> Option<u32> {
    /// The colour so far; `None` when it cannot be known.
    struct Paint {
        under: Option<[f32; 3]>,
    }

    /// Goes through `id` in the order it is painted. `false` once `until` has been reached.
    fn walk(runtime: &Runtime, viewport: &Viewport, id: NodeId, until: NodeId, at: (f32, f32), paint: &mut Paint) -> bool {
        if id == until {
            return false;
        }
        let Some(node) = runtime.get_node(id) else { return true };
        let seen = node.resolved_visibility(viewport);
        if seen.hidden {
            return true;
        }
        if node.frame.is_some_and(|frame| holds_point(frame, at)) && seen.opacity > 0.0 {
            cover(node, seen.opacity, paint);
        }
        // What is in a scroll view is somewhere else once it has been scrolled, and the arena is not told.
        if matches!(node.kind, WidgetKind::ScrollView | WidgetKind::LazyList) && !holds(runtime, id, until) {
            return true;
        }
        node.children.iter().all(|&child| walk(runtime, viewport, child, until, at, paint))
    }

    fn cover(node: &UiNode, opacity: f32, paint: &mut Paint) {
        let drawn = matches!(
            node.kind,
            WidgetKind::Image | WidgetKind::MetalSurface | WidgetKind::PlatformView | WidgetKind::WebView | WidgetKind::Shimmer
        );
        let gradient = node.surface.as_ref().is_some_and(|surface| surface.gradient.is_some());
        let glass = node.tag.as_deref().is_some_and(|tag| tag.starts_with(scion_core::native::GLASS));
        if drawn || gradient || glass {
            paint.under = None;
            return;
        }
        let [r, g, b, a] = node.background.color_rgba.to_be_bytes().map(|part| f32::from(part) / 255.0);
        let alpha = a * opacity;
        if alpha >= 0.99 {
            paint.under = Some([r, g, b]);
        } else if let Some(under) = &mut paint.under {
            for (under, over) in under.iter_mut().zip([r, g, b]) {
                *under += (over - *under) * alpha;
            }
        }
    }

    let mut paint = Paint { under: None };
    walk(runtime, &runtime.viewport(), runtime.root()?, until, (x, y), &mut paint);
    let part = |v: f32| (v * 255.0).round() as u8;
    paint.under.map(|[r, g, b]| u32::from_be_bytes([part(r), part(g), part(b), 255]))
}

fn holds_point(frame: Frame, (x, y): (f32, f32)) -> bool {
    x >= frame.x && x < frame.x + frame.width && y >= frame.y && y < frame.y + frame.height
}
