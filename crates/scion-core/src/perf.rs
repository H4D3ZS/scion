//! High-refresh-rate engine support: dirty-kind classification for the GPU paint-only fast path,
//! directional pan-axis locking, shared-element hero-transition delta math, and keyboard-docked
//! inset geometry. All pure, allocation-free, and host-testable.

use crate::node::Frame;

/// Classifies how a node changed this frame, so transform/opacity/color-only updates can skip the
/// `taffy` layout pass entirely (the GPU compositor fast path).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DirtyKind {
    /// Only compositor properties changed (transform, opacity, color) — emit `SetTransform` and
    /// skip `taffy::compute_layout`.
    PaintOnly,
    /// Box geometry changed (size, flex, text content) — a layout pass is required.
    Layout,
}

/// Axis a pan/scroll gesture locks onto once it passes the initial touch slop, so horizontal
/// carousels nested in vertical lists never steal or drop touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanAxis {
    /// Horizontal lock (`dx.abs() > dy.abs()`).
    Horizontal,
    /// Vertical lock (`dy.abs() >= dx.abs()`).
    Vertical,
    /// Movement still inside the slop threshold — undecided.
    Undecided,
}

/// Deterministically locks a gesture's axis from the initial translation past `slop` points.
/// Returns [`PanAxis::Undecided`] until the movement exceeds `slop`, then [`PanAxis::Horizontal`]
/// when `dx.abs() > dy.abs()` else [`PanAxis::Vertical`].
pub fn lock_pan_axis(dx: f32, dy: f32, slop: f32) -> PanAxis {
    if dx.abs().max(dy.abs()) < slop {
        return PanAxis::Undecided;
    }
    if dx.abs() > dy.abs() {
        PanAxis::Horizontal
    } else {
        PanAxis::Vertical
    }
}

/// Source-to-destination deltas for a shared-element (hero) transition, animated on an elevated
/// GPU snapshot layer while content cross-fades.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SharedElementDelta {
    /// Horizontal translation from source to destination (points).
    pub translate_x: f32,
    /// Vertical translation from source to destination (points).
    pub translate_y: f32,
    /// Horizontal scale from source to destination.
    pub scale_x: f32,
    /// Vertical scale from source to destination.
    pub scale_y: f32,
    /// Corner-radius delta from source to destination (points).
    pub corner_radius_delta: f32,
}

/// Computes the frame/corner-radius delta to animate a shared element from its `source` frame
/// (and radius) to its `destination` frame (and radius).
pub fn shared_element_delta(
    source: Frame,
    source_corner_radius: f32,
    destination: Frame,
    destination_corner_radius: f32,
) -> SharedElementDelta {
    let safe = |v: f32| if v.abs() < f32::EPSILON { f32::EPSILON } else { v };
    SharedElementDelta {
        translate_x: destination.x - source.x,
        translate_y: destination.y - source.y,
        scale_x: destination.width / safe(source.width),
        scale_y: destination.height / safe(source.height),
        corner_radius_delta: destination_corner_radius - source_corner_radius,
    }
}

/// Computes the upward offset (points) a keyboard-docked bar must rise so it sits flush on top of
/// the software keyboard, tracking the IME animation frame-for-frame.
///
/// A docked bar rests just above the bottom safe-area inset; when the keyboard (whose height
/// already spans the safe-area region) appears, the bar rises by `keyboard_height - safe_bottom`.
/// Returns `0.0` when the keyboard is hidden.
pub fn keyboard_docked_offset(keyboard_height: f32, safe_bottom_inset: f32) -> f32 {
    if keyboard_height <= 0.0 {
        return 0.0;
    }
    (keyboard_height - safe_bottom_inset).max(0.0)
}

/// The P99 per-frame compute budget (milliseconds) a screen must stay under to hold a 120 FPS+
/// cadence with headroom (`scion verify` asserts the simulated frame loop stays below this).
pub const FRAME_BUDGET_P99_MS: f64 = 2.0;
