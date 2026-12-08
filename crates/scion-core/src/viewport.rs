//! Responsive viewport state, safe-area insets, and size-class classification.

/// Safe-area or padding insets in logical points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Insets {
    /// Top inset in logical points (e.g., status bar / Dynamic Island).
    pub top: f32,
    /// Bottom inset in logical points (e.g., home indicator / navigation bar).
    pub bottom: f32,
    /// Left inset in logical points.
    pub left: f32,
    /// Right inset in logical points.
    pub right: f32,
}

impl Insets {
    /// All-zero insets.
    pub const ZERO: Self = Self {
        top: 0.0,
        bottom: 0.0,
        left: 0.0,
        right: 0.0,
    };

    /// Creates uniform insets on all four edges.
    #[inline]
    pub const fn all(value: f32) -> Self {
        Self {
            top: value,
            bottom: value,
            left: value,
            right: value,
        }
    }

    /// Creates symmetric vertical and horizontal insets.
    #[inline]
    pub const fn symmetric(vertical: f32, horizontal: f32) -> Self {
        Self {
            top: vertical,
            bottom: vertical,
            left: horizontal,
            right: horizontal,
        }
    }
}

/// Responsive width classification used to adapt layouts across phones, foldables, and tablets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SizeClass {
    /// Narrow screens (`width < 600pt`, e.g., phones).
    Compact,
    /// Medium screens (`600pt <= width < 840pt`, e.g., foldables, iPad Split View).
    Medium,
    /// Wide screens (`width >= 840pt`, e.g., tablets, desktop Stage Manager).
    Expanded,
}

impl SizeClass {
    /// Classifies a logical viewport width in points.
    #[inline]
    pub fn from_width(width: f32) -> Self {
        if width < 600.0 {
            Self::Compact
        } else if width < 840.0 {
            Self::Medium
        } else {
            Self::Expanded
        }
    }
}

/// Live OS viewport geometry, scaling, theme, safe-area insets, and IME keyboard state.
///
/// Updated automatically by OS inset, theme, and rotation listeners before any layout pass runs.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Viewport {
    /// Logical width in points.
    pub width: f32,
    /// Logical height in points.
    pub height: f32,
    /// Physical display scale factor (e.g., `2.0` or `3.0`).
    pub scale_factor: f32,
    /// OS Dynamic Type / accessibility font scale multiplier (default `1.0`).
    pub font_scale: f32,
    /// Whether the OS is currently in dark appearance mode.
    pub dark_mode: bool,
    /// System safe-area insets (status bar, notch, home indicator).
    pub safe_insets: Insets,
    /// Current on-screen IME keyboard height in logical points (`0.0` when hidden).
    pub keyboard_height: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 375.0,
            height: 812.0,
            scale_factor: 3.0,
            font_scale: 1.0,
            dark_mode: false,
            safe_insets: Insets {
                top: 47.0,
                bottom: 34.0,
                left: 0.0,
                right: 0.0,
            },
            keyboard_height: 0.0,
        }
    }
}

impl Viewport {
    /// Returns the responsive [`SizeClass`] for this viewport's logical width.
    #[inline]
    pub fn size_class(&self) -> SizeClass {
        SizeClass::from_width(self.width)
    }

    /// Snaps a logical coordinate or dimension to the nearest physical pixel boundary.
    #[inline]
    pub fn snap(&self, value: f32) -> f32 {
        if self.scale_factor <= 0.0 {
            return value;
        }
        (value * self.scale_factor).round() / self.scale_factor
    }

    /// Computes the effective bottom inset for a screen, honoring keyboard avoidance when enabled.
    #[inline]
    pub fn effective_bottom_inset(&self, avoid_keyboard: bool) -> f32 {
        if avoid_keyboard {
            self.safe_insets.bottom.max(self.keyboard_height)
        } else {
            self.safe_insets.bottom
        }
    }
}
