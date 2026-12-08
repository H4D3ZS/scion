//! Physical DPI pixel snapping and scroll-view paging/offset snap math.

use scion_core::{Frame, Size, Viewport};

/// Snaps a logical coordinate or dimension to the nearest physical pixel boundary:
/// `(value * scale_factor).round() / scale_factor`.
#[inline]
pub fn snap_pixel(value: f32, scale_factor: f32) -> f32 {
    if scale_factor <= 0.0 || !scale_factor.is_finite() {
        return value;
    }
    (value * scale_factor).round() / scale_factor
}

/// Snaps all four components of a [`Frame`] to physical pixel boundaries using `viewport.scale_factor`.
#[inline]
pub fn snap_frame(frame: Frame, viewport: &Viewport) -> Frame {
    Frame {
        x: viewport.snap(frame.x),
        y: viewport.snap(frame.y),
        width: viewport.snap(frame.width),
        height: viewport.snap(frame.height),
    }
}

/// Snaps both dimensions of a [`Size`] to physical pixel boundaries using `viewport.scale_factor`.
#[inline]
pub fn snap_size(size: Size, viewport: &Viewport) -> Size {
    Size {
        width: viewport.snap(size.width),
        height: viewport.snap(size.height),
    }
}

/// Alignment of interval snap stops within the scroll viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollSnapAlign {
    /// Align snap stop with the leading edge of the viewport.
    #[default]
    Start,
    /// Align snap stop with the center of the viewport.
    Center,
    /// Align snap stop with the trailing edge of the viewport.
    End,
}

/// Scroll snapping configuration for `ScrollView` and `LazyList`.
#[derive(Clone, Debug, PartialEq)]
pub enum ScrollSnapTarget {
    /// Periodic snap intervals spaced by `interval` logical points.
    Interval {
        /// Distance between consecutive snap stops in logical points.
        interval: f32,
        /// Viewport alignment of each interval stop.
        align: ScrollSnapAlign,
        /// When `true`, fast flings advance at most one interval from `current`.
        next_only: bool,
    },
    /// Explicit list of snap offsets in logical points.
    Offsets {
        /// Sorted candidate snap offsets.
        offsets: Vec<f32>,
        /// Whether `0.0` is included as a snap stop before the first offset.
        snap_to_start: bool,
        /// Whether `max_offset` is included as a snap stop after the last offset.
        snap_to_end: bool,
    },
}

/// Computes the deterministic resting scroll offset for a deceleration gesture.
///
/// Shared across iOS (`UIScrollView`) and Android (`ScrollView` / `RecyclerView`) parity checks.
pub fn compute_scroll_snap(
    target: &ScrollSnapTarget,
    viewport: f32,
    max_offset: f32,
    current: f32,
    projected: f32,
    direction: i32,
) -> f32 {
    let max_offset = max_offset.max(0.0);
    match target {
        ScrollSnapTarget::Interval {
            interval,
            align,
            next_only,
        } => {
            if *interval <= 0.0 {
                return projected.clamp(0.0, max_offset);
            }
            let shift = match align {
                ScrollSnapAlign::Start => 0.0,
                ScrollSnapAlign::Center => (viewport - interval) * 0.5,
                ScrollSnapAlign::End => viewport - interval,
            };

            let index = if *next_only && direction != 0 {
                let current_idx = ((current + shift) / interval).round();
                if direction > 0 {
                    current_idx + 1.0
                } else {
                    current_idx - 1.0
                }
            } else {
                ((projected + shift) / interval).round()
            };

            (index * interval - shift).clamp(0.0, max_offset)
        }
        ScrollSnapTarget::Offsets {
            offsets,
            snap_to_start,
            snap_to_end,
        } => {
            let clamped_projected = projected.clamp(0.0, max_offset);
            if offsets.is_empty() {
                return clamped_projected;
            }

            let mut sorted = offsets.clone();
            sorted.sort_by(|a, b| a.total_cmp(b));

            let first = sorted[0];
            let last = sorted[sorted.len() - 1];

            if !*snap_to_start && projected < first {
                return clamped_projected;
            }
            if !*snap_to_end && projected > last {
                return clamped_projected;
            }

            let mut candidates = Vec::with_capacity(sorted.len() + 2);
            if *snap_to_start {
                candidates.push(0.0);
            }
            candidates.extend(sorted.into_iter().map(|v| v.clamp(0.0, max_offset)));
            if *snap_to_end {
                candidates.push(max_offset);
            }

            candidates
                .into_iter()
                .min_by(|a, b| {
                    let da = (a - clamped_projected).abs();
                    let db = (b - clamped_projected).abs();
                    da.total_cmp(&db)
                })
                .unwrap_or(clamped_projected)
        }
    }
}
