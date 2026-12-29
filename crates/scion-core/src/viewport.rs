//! Responsive viewport state, orientation, size tiers, fluid scaling values,
//! theme style selection, and safe-area insets.

/// Safe-area or padding insets in logical points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Insets {
    /// Top inset in logical points (e.g., status bar / Dynamic Island).
    pub top: f32,
    /// Bottom inset in logical points (e.g., home indicator / navigation bar).
    pub bottom: f32,
    /// Left inset in logical points (e.g., landscape Dynamic Island / camera cutout).
    pub left: f32,
    /// Right inset in logical points (e.g., landscape notch / gesture area).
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

/// Horizontal reading direction, which mirrors rows, cross-axis alignment, and start/end edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LayoutDirection {
    /// Left to right.
    #[default]
    Ltr,
    /// Right to left (Arabic, Hebrew, Persian, Urdu).
    Rtl,
}

impl LayoutDirection {
    /// Returns `true` for [`LayoutDirection::Rtl`].
    #[inline]
    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }
}

/// Reading-direction-relative horizontal edges that override an [`Insets`]' physical left/right.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LogicalInsets {
    /// The edge where reading starts: left in LTR, right in RTL.
    pub start: Option<f32>,
    /// The edge where reading ends: right in LTR, left in RTL.
    pub end: Option<f32>,
}

impl LogicalInsets {
    /// Applies these edges on top of `physical` for `direction`.
    pub fn resolve(self, physical: Insets, direction: LayoutDirection) -> Insets {
        let (left, right) = match direction {
            LayoutDirection::Ltr => (self.start, self.end),
            LayoutDirection::Rtl => (self.end, self.start),
        };
        Insets {
            left: left.unwrap_or(physical.left),
            right: right.unwrap_or(physical.right),
            ..physical
        }
    }
}

/// Device screen orientation derived from logical viewport dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Orientation {
    /// Portrait orientation (`height >= width`).
    Portrait,
    /// Landscape orientation (`width > height`).
    Landscape,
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

/// Fine-grained responsive width tier distinguishing ultra-narrow screens (`< 360pt`)
/// from standard phones, foldables, and tablets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SizeTier {
    /// Ultra-narrow viewports (`width < 360pt`, e.g., mini phones and iPad 1/3 Split View).
    CompactNarrow,
    /// Standard phones (`360pt <= width < 600pt`).
    Compact,
    /// Unfolded foldables and medium Split View (`600pt <= width < 840pt`).
    Medium,
    /// Tablets and wide windows (`width >= 840pt`).
    Expanded,
}

impl SizeTier {
    /// Classifies a logical viewport width in points into a [`SizeTier`].
    #[inline]
    pub fn from_width(width: f32) -> Self {
        if width < 360.0 {
            Self::CompactNarrow
        } else if width < 600.0 {
            Self::Compact
        } else if width < 840.0 {
            Self::Medium
        } else {
            Self::Expanded
        }
    }
}

/// Smooth viewport-relative clamped value (`clamp(min, width * vw_percent / 100.0, max)`)
/// for responsive typography, padding, gaps, and radii without brittle breakpoint jumps.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FluidValue {
    /// Minimum resolved value in logical points.
    pub min: f32,
    /// Viewport-width percentage (`0.0..=100.0`, evaluated as `viewport.width * vw_percent / 100.0`).
    pub vw_percent: f32,
    /// Maximum resolved value in logical points.
    pub max: f32,
}

impl FluidValue {
    /// Constructs a new [`FluidValue`] clamping `width * vw_percent / 100.0` into `[min, max]`.
    #[inline]
    pub const fn new(min: f32, vw_percent: f32, max: f32) -> Self {
        Self {
            min,
            vw_percent,
            max,
        }
    }

    /// Resolves this fluid value against `viewport.width` using `clamp(min, width * vw_percent / 100.0, max)`.
    #[inline]
    pub fn resolve(&self, viewport: &Viewport) -> f32 {
        let lo = self.min.min(self.max);
        let hi = self.min.max(self.max);
        (viewport.width * self.vw_percent / 100.0).clamp(lo, hi)
    }
}

/// Cross-OS visual styling mode configured on [`crate::Runtime`].
///
/// Defaults to [`ThemeStyle::Unified`] for consistent cross-platform visual parity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ThemeStyle {
    /// Unified cross-OS visual parity across iOS and Android (default).
    #[default]
    Unified,
    /// Platform-native visual styling conventions per OS.
    PlatformNative,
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
    /// System safe-area insets (status bar, notch, home indicator, landscape cutouts).
    pub safe_insets: Insets,
    /// Current on-screen IME keyboard height in logical points (`0.0` when hidden).
    pub keyboard_height: f32,
    /// Reading direction of the OS language.
    #[cfg_attr(feature = "serde", serde(default))]
    pub direction: LayoutDirection,
}

/// Which appearance the app shows: the one the system has, or one the user chose in the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Appearance {
    /// Light or dark as the system is, also when that changes while the app runs.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl Appearance {
    /// Whether the app is dark under a system that is dark or not.
    #[must_use]
    pub const fn is_dark(self, system_is_dark: bool) -> bool {
        match self {
            Self::System => system_is_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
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
            direction: LayoutDirection::Ltr,
        }
    }
}

impl Viewport {
    /// Returns [`Orientation::Portrait`] when `height >= width`, or [`Orientation::Landscape`]
    /// when `width > height`.
    #[inline]
    pub fn orientation(&self) -> Orientation {
        if self.width > self.height {
            Orientation::Landscape
        } else {
            Orientation::Portrait
        }
    }

    /// Returns the responsive [`SizeClass`] for this viewport's logical width.
    #[inline]
    pub fn size_class(&self) -> SizeClass {
        SizeClass::from_width(self.width)
    }

    /// Returns the fine-grained [`SizeTier`] (`CompactNarrow`, `Compact`, `Medium`, `Expanded`).
    #[inline]
    pub fn size_tier(&self) -> SizeTier {
        SizeTier::from_width(self.width)
    }

    /// Returns the usable logical width after subtracting horizontal safe-area insets
    /// (`width - safe_insets.left - safe_insets.right`, clamped to `>= 0.0`).
    #[inline]
    pub fn usable_width(&self) -> f32 {
        (self.width - self.safe_insets.left - self.safe_insets.right).max(0.0)
    }

    /// Returns the usable logical height after subtracting top safe inset and the effective
    /// bottom inset (`safe_insets.bottom.max(keyboard_height)`), clamped to `>= 0.0`.
    #[inline]
    pub fn usable_height(&self) -> f32 {
        (self.height - self.safe_insets.top - self.effective_bottom_inset(true)).max(0.0)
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
