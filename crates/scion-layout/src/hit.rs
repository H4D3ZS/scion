//! Deterministic hit-testing geometry (snapped frames + accessible 48pt target shapes).

use scion_core::Frame;

/// Minimum accessible touch-target extent along each axis in logical points.
pub const MIN_TOUCH_TARGET: f32 = 48.0;

/// Geometric hit-testing shape evaluated in a view's local `[0..width, 0..height]` coordinate space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HitShape {
    /// Axis-aligned rectangle.
    Rect,
    /// Circle inscribed in the expanded hit box (`radius = min(w, h) / 2`).
    Circle,
    /// Pill / capsule with semicircular ends (`radius = min(w, h) / 2`).
    Capsule,
    /// Rectangle with uniform corner `radius` in logical points.
    RoundedRect {
        /// Corner radius in logical points.
        radius: f32,
    },
}

/// Tests whether screen-space point `(x, y)` lies inside a snapped [`Frame`] (`[x, x+w] x [y, y+h]`).
#[inline]
pub fn hit_test_frame(frame: Frame, x: f32, y: f32) -> bool {
    frame.width > 0.0
        && frame.height > 0.0
        && x >= frame.x
        && x <= frame.x + frame.width
        && y >= frame.y
        && y <= frame.y + frame.height
}

/// Evaluates whether local point `(x, y)` hits a view of size `(width, height)` with optional
/// `slop` and [`HitShape`], enforcing the `48pt` minimum accessible touch target.
///
/// The hit region expands symmetrically along each axis by
/// `slop.max(((MIN_TOUCH_TARGET - extent).max(0.0)) / 2.0)` and evaluates the exact signed
/// distance field for the chosen shape.
pub fn hit_test_shape(
    width: f32,
    height: f32,
    slop: f32,
    shape: HitShape,
    x: f32,
    y: f32,
) -> bool {
    let slop = slop.max(0.0);
    let pad_x = slop.max((MIN_TOUCH_TARGET - width).max(0.0) * 0.5);
    let pad_y = slop.max((MIN_TOUCH_TARGET - height).max(0.0) * 0.5);

    let eff_w = width + 2.0 * pad_x;
    let eff_h = height + 2.0 * pad_y;
    let half_w = eff_w * 0.5;
    let half_h = eff_h * 0.5;

    // Coordinates relative to the center of the view.
    let cx = width * 0.5;
    let cy = height * 0.5;
    let dx = (x - cx).abs();
    let dy = (y - cy).abs();

    if dx > half_w || dy > half_h {
        return false;
    }

    let radius = match shape {
        HitShape::Rect => 0.0,
        HitShape::Circle | HitShape::Capsule => half_w.min(half_h),
        HitShape::RoundedRect { radius } => (radius.max(0.0) + pad_x.min(pad_y)).min(half_w.min(half_h)),
    };

    if radius <= 0.0 {
        return true;
    }

    let inner_x = (half_w - radius).max(0.0);
    let inner_y = (half_h - radius).max(0.0);

    let qx = (dx - inner_x).max(0.0);
    let qy = (dy - inner_y).max(0.0);
    qx * qx + qy * qy <= radius * radius + 1e-4
}
