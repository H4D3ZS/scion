//! High-refresh-rate engine support: dirty-kind classification for the GPU paint-only fast path,
//! directional pan-axis locking and the frame budget. All pure, allocation-free, and host-testable.

use crate::node::ScrollAxis;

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

/// The P99 per-frame compute budget (milliseconds) a screen must stay under to hold a 120 FPS+
/// cadence with headroom (`scion verify` asserts the simulated frame loop stays below this).
pub const FRAME_BUDGET_P99_MS: f64 = 2.0;
