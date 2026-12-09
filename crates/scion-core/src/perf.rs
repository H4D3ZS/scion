//! High-refresh-rate engine support: dirty-kind classification for the GPU paint-only fast path,
//! directional pan-axis locking, shared-element hero-transition delta math, and keyboard-docked
//! inset geometry. All pure, allocation-free, and host-testable.

use crate::node::{Frame, ScrollAxis};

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

/// Which of two nested scroll containers a gesture drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScrollOwner {
    /// Movement still inside the slop threshold, so neither scrolls yet.
    Undecided,
    /// The outer container, such as a vertical feed.
    Outer,
    /// The inner container, such as a horizontal carousel inside the feed.
    Inner,
}

/// Decides once per gesture which of two nested scroll containers moves, then holds that decision
/// until the finger lifts, so a diagonal drag never moves both or switches midway.
///
/// UIKit's `directionalLockEnabled` and `ScionViewMounter`'s touch interception apply the same rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollAxisLock {
    outer: ScrollAxis,
    inner: ScrollAxis,
    slop: f32,
    owner: ScrollOwner,
    axis: PanAxis,
}

impl ScrollAxisLock {
    /// Touch slop in points before a gesture commits to an axis.
    pub const DEFAULT_SLOP: f32 = 8.0;

    /// Creates a lock for an `inner` container nested in an `outer` one.
    pub fn new(outer: ScrollAxis, inner: ScrollAxis) -> Self {
        Self {
            outer,
            inner,
            slop: Self::DEFAULT_SLOP,
            owner: ScrollOwner::Undecided,
            axis: PanAxis::Undecided,
        }
    }

    /// Overrides the touch slop in points.
    pub fn with_slop(mut self, slop: f32) -> Self {
        self.slop = slop;
        self
    }

    /// Feeds the gesture's total translation since touch-down. The first call past the slop picks
    /// the owner and later calls in the same gesture return it unchanged.
    ///
    /// `inner_can_scroll` says whether the inner container has room to move in the direction of the
    /// drag. It matters only when both containers scroll along the dragged axis: an inner container
    /// already at its edge yields to the outer one.
    pub fn update(&mut self, dx: f32, dy: f32, inner_can_scroll: bool) -> ScrollOwner {
        if self.owner != ScrollOwner::Undecided {
            return self.owner;
        }
        self.axis = lock_pan_axis(dx, dy, self.slop);
        if self.axis == PanAxis::Undecided {
            return ScrollOwner::Undecided;
        }
        let inner_moves = scrolls_along(self.inner, self.axis);
        let outer_moves = scrolls_along(self.outer, self.axis);
        self.owner = if inner_moves && (inner_can_scroll || !outer_moves) {
            ScrollOwner::Inner
        } else {
            ScrollOwner::Outer
        };
        self.owner
    }

    /// Removes the movement the locked axis forbids. Nothing moves until the lock is decided.
    pub fn constrain(&self, dx: f32, dy: f32) -> (f32, f32) {
        match self.axis {
            PanAxis::Horizontal => (dx, 0.0),
            PanAxis::Vertical => (0.0, dy),
            PanAxis::Undecided => (0.0, 0.0),
        }
    }

    /// Ends the gesture, so the next one decides afresh.
    pub fn end(&mut self) {
        self.owner = ScrollOwner::Undecided;
        self.axis = PanAxis::Undecided;
    }
}

fn scrolls_along(container: ScrollAxis, axis: PanAxis) -> bool {
    match container {
        ScrollAxis::Both => axis != PanAxis::Undecided,
        ScrollAxis::Vertical => axis == PanAxis::Vertical,
        ScrollAxis::Horizontal => axis == PanAxis::Horizontal,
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
