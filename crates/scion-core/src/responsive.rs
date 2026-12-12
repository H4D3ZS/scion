//! `scion::responsive` — responsive-by-construction layout primitives.
//!
//! Built on the canonical [`Viewport`] (the live host metrics: logical size, scale, safe-area
//! insets, keyboard inset, font scale, direction) rather than a parallel metrics type. This module
//! adds the finer Material 3 / Android 16 / iPadOS adaptive size-class model ([`WidthClass`] /
//! [`HeightClass`] / [`WindowSizeClass`]) alongside the existing coarse [`SizeClass`] and
//! [`SizeTier`], plus ergonomic helpers ([`ResponsiveValue`], [`fluid_font`],
//! [`columns_for_min_width`]) so a single build adapts cleanly from a 320pt iPhone SE to a 1600pt+
//! desktop web window.

use crate::viewport::Viewport;

/// Adaptive width buckets (logical points) matching Material 3 / Android 16 window size classes
/// and iPadOS multitasking widths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WidthClass {
    /// `width < 600.0` — phones, narrow Split View.
    Compact,
    /// `600.0 <= width < 840.0` — large phones landscape, foldables, half Split View.
    Medium,
    /// `840.0 <= width < 1200.0` — tablets, two-thirds Split View.
    Expanded,
    /// `1200.0 <= width < 1600.0` — large tablets, small desktop windows.
    Large,
    /// `width >= 1600.0` — desktop / wide web.
    ExtraLarge,
}

impl WidthClass {
    /// Classifies a logical viewport width in points.
    #[inline]
    #[must_use]
    pub fn from_width(width: f32) -> Self {
        if width < 600.0 {
            Self::Compact
        } else if width < 840.0 {
            Self::Medium
        } else if width < 1200.0 {
            Self::Expanded
        } else if width < 1600.0 {
            Self::Large
        } else {
            Self::ExtraLarge
        }
    }

    /// Whether this is the single-column phone tier.
    #[inline]
    #[must_use]
    pub fn is_compact(self) -> bool {
        self == Self::Compact
    }

    /// Whether this tier is wide enough for side-by-side panes (`Expanded` and up).
    #[inline]
    #[must_use]
    pub fn is_expanded_or_wider(self) -> bool {
        matches!(self, Self::Expanded | Self::Large | Self::ExtraLarge)
    }
}

/// Adaptive height buckets (logical points) for vertically constrained layouts (landscape phones).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum HeightClass {
    /// `height < 480.0` — landscape phones.
    Compact,
    /// `480.0 <= height < 900.0` — portrait phones, most tablets.
    Medium,
    /// `height >= 900.0` — tall tablets, desktop.
    Expanded,
}

impl HeightClass {
    /// Classifies a logical viewport height in points.
    #[inline]
    #[must_use]
    pub fn from_height(height: f32) -> Self {
        if height < 480.0 {
            Self::Compact
        } else if height < 900.0 {
            Self::Medium
        } else {
            Self::Expanded
        }
    }
}

/// The combined adaptive classification of a window: its [`WidthClass`] and [`HeightClass`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WindowSizeClass {
    /// The width bucket.
    pub width: WidthClass,
    /// The height bucket.
    pub height: HeightClass,
}

impl WindowSizeClass {
    /// Classifies a logical `(width, height)` in points.
    #[inline]
    #[must_use]
    pub fn from_size(width: f32, height: f32) -> Self {
        Self { width: WidthClass::from_width(width), height: HeightClass::from_height(height) }
    }

    /// Classifies a live [`Viewport`].
    #[inline]
    #[must_use]
    pub fn from_viewport(viewport: &Viewport) -> Self {
        Self::from_size(viewport.width, viewport.height)
    }
}

/// A value chosen by [`WidthClass`]: `compact` below `Medium`, `medium` for `Medium`, `expanded`
/// for `Expanded` and every wider tier. The ergonomic `.by_width(..)` adaptive value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResponsiveValue<T> {
    compact: T,
    medium: T,
    expanded: T,
}

impl<T: Clone> ResponsiveValue<T> {
    /// Builds a width-adaptive value: `compact` (phones), `medium` (foldables/Split View), and
    /// `expanded` (tablets and wider).
    #[inline]
    pub fn by_width(compact: T, medium: T, expanded: T) -> Self {
        Self { compact, medium, expanded }
    }

    /// A single value used at every width.
    #[inline]
    pub fn uniform(value: T) -> Self {
        Self { compact: value.clone(), medium: value.clone(), expanded: value }
    }

    /// Resolves the value for a [`WidthClass`] (`Expanded`/`Large`/`ExtraLarge` all take `expanded`).
    #[inline]
    pub fn resolve(&self, class: WidthClass) -> T {
        match class {
            WidthClass::Compact => self.compact.clone(),
            WidthClass::Medium => self.medium.clone(),
            WidthClass::Expanded | WidthClass::Large | WidthClass::ExtraLarge => self.expanded.clone(),
        }
    }

    /// Resolves the value for a live [`Viewport`].
    #[inline]
    pub fn resolve_for(&self, viewport: &Viewport) -> T {
        self.resolve(WidthClass::from_width(viewport.width))
    }
}

/// A font size (points) that honors the OS Dynamic Type / accessibility `font_scale` while staying
/// within `[min, max]` so text scales up for accessibility yet never collapses below legibility or
/// overflows its container: `clamp(base * font_scale, min, max)`.
///
/// `min`/`max` are pre-scale legibility bounds in points; `base` is the design size at
/// `font_scale == 1.0`.
#[inline]
#[must_use]
pub fn fluid_font(base: f32, min: f32, max: f32, metrics: &Viewport) -> f32 {
    let (lo, hi) = (min.min(max), min.max(max));
    (base * metrics.font_scale.max(0.0)).clamp(lo, hi)
}

/// The number of equal columns of at least `min_item_width` points that fit in `available_width`
/// with `gap` points between them. Always at least `1` (even when a single item overflows).
///
/// Solves the largest `n` with `n * min_item_width + (n - 1) * gap <= available_width`.
#[inline]
#[must_use]
pub fn columns_for_min_width(available_width: f32, min_item_width: f32, gap: f32) -> usize {
    if min_item_width <= 0.0 || available_width <= 0.0 {
        return 1;
    }
    let n = ((available_width + gap) / (min_item_width + gap)).floor();
    (n as usize).max(1)
}

/// The resolved logical width of each column when `available_width` is divided into `columns`
/// equal tracks separated by `gap` points.
#[inline]
#[must_use]
pub fn column_width(available_width: f32, columns: usize, gap: f32) -> f32 {
    let columns = columns.max(1) as f32;
    ((available_width - gap * (columns - 1.0)) / columns).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::Viewport;

    fn vp(width: f32, height: f32, font_scale: f32) -> Viewport {
        Viewport { width, height, font_scale, ..Viewport::default() }
    }

    #[test]
    fn width_class_boundaries_are_half_open() {
        assert_eq!(WidthClass::from_width(599.9), WidthClass::Compact);
        assert_eq!(WidthClass::from_width(600.0), WidthClass::Medium);
        assert_eq!(WidthClass::from_width(839.9), WidthClass::Medium);
        assert_eq!(WidthClass::from_width(840.0), WidthClass::Expanded);
        assert_eq!(WidthClass::from_width(1199.9), WidthClass::Expanded);
        assert_eq!(WidthClass::from_width(1200.0), WidthClass::Large);
        assert_eq!(WidthClass::from_width(1599.9), WidthClass::Large);
        assert_eq!(WidthClass::from_width(1600.0), WidthClass::ExtraLarge);
    }

    #[test]
    fn height_class_boundaries_are_half_open() {
        assert_eq!(HeightClass::from_height(479.9), HeightClass::Compact);
        assert_eq!(HeightClass::from_height(480.0), HeightClass::Medium);
        assert_eq!(HeightClass::from_height(899.9), HeightClass::Medium);
        assert_eq!(HeightClass::from_height(900.0), HeightClass::Expanded);
    }

    #[test]
    fn window_size_class_from_viewport() {
        // iPad landscape (1194x834): Expanded width, Medium height.
        let land = WindowSizeClass::from_viewport(&vp(1194.0, 834.0, 1.0));
        assert_eq!(land.width, WidthClass::Expanded);
        assert_eq!(land.height, HeightClass::Medium);
        assert!(land.width.is_expanded_or_wider());
        // iPad portrait (834x1194): 834 < 840 is Medium width, Expanded height.
        let port = WindowSizeClass::from_viewport(&vp(834.0, 1194.0, 1.0));
        assert_eq!(port.width, WidthClass::Medium);
        assert_eq!(port.height, HeightClass::Expanded);
        assert!(!port.width.is_compact());
    }

    #[test]
    fn responsive_value_resolves_by_width() {
        let v = ResponsiveValue::by_width(1usize, 2, 3);
        assert_eq!(v.resolve(WidthClass::Compact), 1);
        assert_eq!(v.resolve(WidthClass::Medium), 2);
        assert_eq!(v.resolve(WidthClass::Expanded), 3);
        assert_eq!(v.resolve(WidthClass::Large), 3);
        assert_eq!(v.resolve(WidthClass::ExtraLarge), 3);
        assert_eq!(ResponsiveValue::uniform(9).resolve(WidthClass::Compact), 9);
        assert_eq!(v.resolve_for(&vp(375.0, 812.0, 1.0)), 1);
    }

    #[test]
    fn fluid_font_scales_and_clamps() {
        // At 1.0 scale returns the base (within bounds).
        assert!((fluid_font(16.0, 12.0, 28.0, &vp(375.0, 812.0, 1.0)) - 16.0).abs() < 1e-4);
        // Large accessibility scale is clamped to max, never beyond.
        assert!((fluid_font(16.0, 12.0, 28.0, &vp(375.0, 812.0, 3.0)) - 28.0).abs() < 1e-4);
        // A tiny base at a small scale is floored to min (legibility).
        assert!((fluid_font(8.0, 12.0, 28.0, &vp(375.0, 812.0, 1.0)) - 12.0).abs() < 1e-4);
    }

    #[test]
    fn columns_for_min_width_math() {
        // 375pt phone, 160pt min, 16 gap -> 2 columns (2*160+16=336 <= 375; 3 needs 512).
        assert_eq!(columns_for_min_width(375.0, 160.0, 16.0), 2);
        // 834pt tablet -> 4 columns (4*160+48=688 <= 834; 5 needs 864).
        assert_eq!(columns_for_min_width(834.0, 160.0, 16.0), 4);
        // A single oversized item still yields 1 column, never 0.
        assert_eq!(columns_for_min_width(300.0, 400.0, 16.0), 1);
        assert_eq!(columns_for_min_width(0.0, 160.0, 16.0), 1);
    }

    #[test]
    fn column_width_divides_evenly() {
        // 375 - 16 gap = 359 / 2 = 179.5
        assert!((column_width(375.0, 2, 16.0) - 179.5).abs() < 1e-4);
        assert!((column_width(375.0, 1, 16.0) - 375.0).abs() < 1e-4);
    }
}
