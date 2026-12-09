//! Design tokens for the first-party component library.
//!
//! A [`Theme`] is a plain `Copy` bag of colors (`0xRRGGBBAA`), a type scale, a 4/8pt spacing
//! scale, radii, and touch metrics. Apps start from [`Theme::light`] / [`Theme::dark`] (or
//! [`Theme::for_mode`]) and brand it with [`Theme::with_accent`], which also derives a legible
//! on-accent ink and a soft accent tint automatically. Every component in
//! [`crate::components`] reads only from a `Theme`, so a whole app re-skins from one value.

/// Themeable design tokens consumed by every [`crate::components`] component.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Base screen background.
    pub surface: u32,
    /// Raised card / sheet / bar background.
    pub surface_elevated: u32,
    /// Soft product / media showcase stage behind artwork.
    pub stage: u32,
    /// Primary text (display, titles, prices).
    pub ink: u32,
    /// Supporting text (ratings, meta on cards).
    pub ink_muted: u32,
    /// Secondary / placeholder text and inactive icons.
    pub ink_secondary: u32,
    /// Single brand accent (primary CTAs, active tab, selection).
    pub accent: u32,
    /// Text / icon color drawn on top of `accent` (derived for legibility).
    pub accent_ink: u32,
    /// Soft accent tint (selected rings, badges, washes).
    pub accent_soft: u32,
    /// Inactive chip fill.
    pub chip_bg: u32,
    /// Inactive chip text.
    pub chip_ink: u32,
    /// Rating / star amber.
    pub star: u32,
    /// Positive / confirmation.
    pub success: u32,
    /// Error / destructive.
    pub danger: u32,
    /// Hairline borders and dividers.
    pub hairline: u32,
    /// Fully transparent (invisible hit areas, ghost buttons).
    pub transparent: u32,
    /// Oversized monogram watermark on stages (ink at ~4% alpha).
    pub watermark: u32,

    /// Display / screen heading size.
    pub title: f32,
    /// Body / primary content size.
    pub body: f32,
    /// Meta / captions / ratings size.
    pub meta: f32,
    /// Tab-bar label size.
    pub caption: f32,

    /// 4pt.
    pub xs: f32,
    /// 8pt.
    pub s: f32,
    /// 12pt.
    pub m: f32,
    /// 16pt.
    pub l: f32,
    /// 24pt.
    pub xl: f32,
    /// 32pt.
    pub xxl: f32,

    /// Corner radius for cards and grouped controls.
    pub radius_card: f32,
    /// Pill radius for chips, capsule buttons, and fields (clamped to a true capsule natively).
    pub radius_pill: f32,
    /// Hairline stroke width (0.5pt renders crisp on 2x/3x).
    pub hairline_width: f32,
    /// Minimum interactive hit target (44pt, per platform HIG).
    pub min_hit: f32,
}

impl Theme {
    /// Light theme: airy gray-50 surfaces, gray-900 ink, and an editorial ink-black accent.
    #[must_use]
    pub const fn light() -> Self {
        Self {
            surface: 0xF8F9_FAFF,
            surface_elevated: 0xFFFF_FFFF,
            stage: 0xD9DD_E3FF,
            ink: 0x1118_27FF,
            ink_muted: 0x3741_51FF,
            ink_secondary: 0x6B72_80FF,
            accent: 0x1118_27FF,
            accent_ink: 0xFFFF_FFFF,
            accent_soft: 0x1118_2733,
            chip_bg: 0xF3F4_F6FF,
            chip_ink: 0x4B55_63FF,
            star: 0xD977_06FF,
            success: 0x0478_57FF,
            danger: 0xDC26_26FF,
            hairline: 0xE5E7_EBFF,
            transparent: 0x0000_0000,
            watermark: 0x1118_270A,
            title: 26.0,
            body: 16.0,
            meta: 13.0,
            caption: 11.0,
            xs: 4.0,
            s: 8.0,
            m: 12.0,
            l: 16.0,
            xl: 24.0,
            xxl: 32.0,
            radius_card: 16.0,
            radius_pill: 24.0,
            hairline_width: 0.5,
            min_hit: 44.0,
        }
    }

    /// Dark theme: near-black surfaces, gray-100 ink, and a light accent.
    #[must_use]
    pub const fn dark() -> Self {
        Self {
            surface: 0x0B0D_12FF,
            surface_elevated: 0x161A_22FF,
            stage: 0x1F24_2EFF,
            ink: 0xF3F4_F6FF,
            ink_muted: 0xC4C7_CDFF,
            ink_secondary: 0x9CA3_AFFF,
            accent: 0xF3F4_F6FF,
            accent_ink: 0x1118_27FF,
            accent_soft: 0xF3F4_F633,
            chip_bg: 0x262B_35FF,
            chip_ink: 0xB5B8_BFFF,
            star: 0xFBBF_24FF,
            success: 0x34D3_99FF,
            danger: 0xF871_71FF,
            hairline: 0x2A30_3BFF,
            transparent: 0x0000_0000,
            watermark: 0xF3F4_F60A,
            ..Self::light()
        }
    }

    /// Resolves the theme for the given dark-mode flag.
    #[must_use]
    pub const fn for_mode(dark_mode: bool) -> Self {
        if dark_mode { Self::dark() } else { Self::light() }
    }

    /// Brands the theme with `accent` (`0xRRGGBBAA`). Derives a legible on-accent ink (white
    /// on dark accents, ink on light ones, per WCAG relative luminance) and a 20%-alpha soft tint.
    #[must_use]
    pub fn with_accent(mut self, accent: u32) -> Self {
        self.accent = accent;
        self.accent_ink = if relative_luminance(accent) > 0.4 {
            0x1118_27FF
        } else {
            0xFFFF_FFFF
        };
        self.accent_soft = (accent & 0xFFFF_FF00) | 0x33;
        self
    }

    /// Uniform insets of `value` points on all four sides.
    #[must_use]
    pub const fn inset(value: f32) -> scion_core::Insets {
        scion_core::Insets {
            top: value,
            bottom: value,
            left: value,
            right: value,
        }
    }

    /// Insets with separate vertical / horizontal values.
    #[must_use]
    pub const fn inset_vh(vertical: f32, horizontal: f32) -> scion_core::Insets {
        scion_core::Insets {
            top: vertical,
            bottom: vertical,
            left: horizontal,
            right: horizontal,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::light()
    }
}

/// WCAG 2.x relative luminance of a packed `0xRRGGBBAA` color (alpha ignored), `0.0..=1.0`.
#[must_use]
pub fn relative_luminance(rgba: u32) -> f32 {
    fn lin(c: u8) -> f32 {
        let c = f32::from(c) / 255.0;
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    let r = lin(((rgba >> 24) & 0xFF) as u8);
    let g = lin(((rgba >> 16) & 0xFF) as u8);
    let b = lin(((rgba >> 8) & 0xFF) as u8);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG contrast ratio between two packed colors (`1.0..=21.0`).
#[must_use]
pub fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}
