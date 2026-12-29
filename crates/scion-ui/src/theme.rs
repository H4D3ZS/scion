//! Design tokens for the first-party component library.
//!
//! A [`Theme`] is a plain `Copy` bag of colors (`0xRRGGBBAA`), a type scale, a 4/8pt spacing
//! scale, radii, and touch metrics. Apps start from [`Theme::light`] / [`Theme::dark`] (or
//! [`Theme::for_mode`]) and brand it with [`Theme::with_accent`], which also derives a legible
//! on-accent ink and a soft accent tint automatically. Every component in
//! [`crate::components`] reads only from a `Theme`, so a whole app re-skins from one value.

use scion_core::{NodeBuilder, Shadow};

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
    /// Secondary brand hue paired with `accent` in gradients (story rings, hero washes).
    pub accent_alt: u32,
    /// Inactive chip fill.
    pub chip_bg: u32,
    /// Inactive chip text.
    pub chip_ink: u32,
    /// Rating / star amber.
    pub star: u32,
    /// Informational accent (AA-legible on surfaces).
    pub info: u32,
    /// Positive / confirmation (AA-legible on surfaces).
    pub success: u32,
    /// Warning / caution (AA-legible on surfaces).
    pub warning: u32,
    /// Error / destructive (AA-legible on surfaces).
    pub danger: u32,
    /// Hairline borders and dividers.
    pub hairline: u32,
    /// Modal / sheet dimming backdrop scrim.
    pub scrim: u32,
    /// Translucent wash for decorative layers on accent surfaces (~10%).
    pub overlay_soft: u32,
    /// Stronger translucent highlight for decorative layers on accent surfaces (~28%).
    pub overlay_strong: u32,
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

    /// Floating surface for popovers, dropdown menus and command palettes.
    pub popover: u32,
    /// Quieter border for inner dividers (table rows, accordion separators).
    pub border_muted: u32,
    /// Tonal container ramp, lowest to highest (Material 3 `surface_container_lowest`, `_low`,
    /// `surface_container`, `_high`, `_highest`): elevation by tone instead of shadow.
    pub surface_containers: [u32; 5],
    /// How controls acknowledge touches (ripple / compress / bloom).
    pub feedback: scion_layout::motion::FeedbackStyle,
    /// Color of the shadows under raised surfaces ([`Theme::elevation`]); its alpha is their
    /// strength, so a fully transparent one makes the app flat.
    pub shadow: u32,
}

/// How far a surface sits above the screen, and with it how large its shadow is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Elevation {
    /// Content on the screen: cards, tiles, grouped lists.
    Card,
    /// Something floating above the content: toasts, docks, floating buttons.
    Raised,
    /// Something in front of the screen: sheets, dialogs, menus.
    Overlay,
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
            accent_alt: 0x4755_69FF,
            chip_bg: 0xF3F4_F6FF,
            chip_ink: 0x4B55_63FF,
            star: 0xD977_06FF,
            info: 0x1D4E_D8FF,
            success: 0x0478_57FF,
            warning: 0x9240_0EFF,
            danger: 0xB91C_1CFF,
            hairline: 0xE5E7_EBFF,
            scrim: 0x0000_0066,
            overlay_soft: 0xFFFF_FF1A,
            overlay_strong: 0xFFFF_FF47,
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
            popover: 0xFFFF_FFFF,
            border_muted: 0xF3F4_F6FF,
            surface_containers: [0xFFFF_FFFF, 0xF8F9_FAFF, 0xF3F4_F6FF, 0xECEE_F1FF, 0xE5E7_EBFF],
            feedback: scion_layout::motion::FeedbackStyle::Compress,
            shadow: 0x1118_271F,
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
            accent_alt: 0x9CA3_AFFF,
            chip_bg: 0x262B_35FF,
            chip_ink: 0xB5B8_BFFF,
            star: 0xFBBF_24FF,
            info: 0x60A5_FAFF,
            success: 0x34D3_99FF,
            warning: 0xFBBF_24FF,
            danger: 0xF871_71FF,
            hairline: 0x2A30_3BFF,
            scrim: 0x0000_0099,
            overlay_soft: 0xFFFF_FF14,
            overlay_strong: 0xFFFF_FF3D,
            transparent: 0x0000_0000,
            watermark: 0xF3F4_F60A,
            popover: 0x161A_22FF,
            border_muted: 0x1F24_2EFF,
            surface_containers: [0x080A_0EFF, 0x1114_1AFF, 0x161A_22FF, 0x1D22_2BFF, 0x242A_35FF],
            shadow: 0x0000_0080,
            ..Self::light()
        }
    }

    /// Resolves the theme for the given dark-mode flag (`cx.viewport().dark_mode`). Take it once, where
    /// the app is built, and hand it down: when the system switches between light and dark, the app is
    /// built again with its state in place ([`scion_core::Runtime::successor`]).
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

    /// The shadow of a surface at `level`, in the theme's [`shadow`](Self::shadow) color.
    #[must_use]
    pub fn elevation(&self, level: Elevation) -> Shadow {
        let (strength, y, blur, spread) = match level {
            Elevation::Card => (0.6, 1.0, 3.0, 0.0),
            Elevation::Raised => (1.0, 4.0, 16.0, -2.0),
            Elevation::Overlay => (1.4, 16.0, 40.0, -8.0),
        };
        let alpha = ((self.shadow & 0xFF) as f32 * strength).round().min(255.0) as u32;
        Shadow::new((self.shadow & 0xFFFF_FF00) | alpha, y, blur).spread(spread)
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

    /// `surface_container_lowest` (Material 3 naming).
    #[must_use]
    pub const fn surface_container_lowest(&self) -> u32 {
        self.surface_containers[0]
    }

    /// `surface_container_low`.
    #[must_use]
    pub const fn surface_container_low(&self) -> u32 {
        self.surface_containers[1]
    }

    /// `surface_container`.
    #[must_use]
    pub const fn surface_container(&self) -> u32 {
        self.surface_containers[2]
    }

    /// `surface_container_high`.
    #[must_use]
    pub const fn surface_container_high(&self) -> u32 {
        self.surface_containers[3]
    }

    /// `surface_container_highest`.
    #[must_use]
    pub const fn surface_container_highest(&self) -> u32 {
        self.surface_containers[4]
    }

    /// Color the touch-feedback layer draws in: translucent ink for ripples, the ink-secondary
    /// ring for compression, a soft white (dark) / accent (light) highlight for bloom.
    #[must_use]
    pub const fn feedback_color(&self) -> u32 {
        match self.feedback {
            scion_layout::motion::FeedbackStyle::Ripple => (self.ink & 0xFFFF_FF00) | 0x29,
            scion_layout::motion::FeedbackStyle::Compress => self.ink_secondary,
            scion_layout::motion::FeedbackStyle::Bloom => {
                if relative_luminance_const(self.surface) < 0.2 { 0xFFFF_FF4D } else { (self.accent & 0xFFFF_FF00) | 0x40 }
            }
        }
    }

    /// Composites `fg_rgba` (using its alpha byte) over opaque `bg_rgba`, returning an opaque
    /// `0xRRGGBBFF` color. Used to derive solid tinted surfaces for status banners and badges
    /// whose WCAG contrast can be verified deterministically.
    #[must_use]
    pub const fn blend_over(fg_rgba: u32, bg_rgba: u32) -> u32 {
        let a = fg_rgba & 0xFF;
        let inv = 255 - a;
        let fr = (fg_rgba >> 24) & 0xFF;
        let fg = (fg_rgba >> 16) & 0xFF;
        let fb = (fg_rgba >> 8) & 0xFF;
        let br = (bg_rgba >> 24) & 0xFF;
        let bg = (bg_rgba >> 16) & 0xFF;
        let bb = (bg_rgba >> 8) & 0xFF;
        let r = (fr * a + br * inv + 127) / 255;
        let g = (fg * a + bg * inv + 127) / 255;
        let b = (fb * a + bb * inv + 127) / 255;
        (r << 24) | (g << 16) | (b << 8) | 0xFF
    }

    /// Produces an opaque tinted surface by blending `color` at `alpha` (`0..=255`) over
    /// `self.surface_elevated`.
    #[must_use]
    pub const fn tint_on_surface(self, color: u32, alpha: u8) -> u32 {
        Self::blend_over((color & 0xFFFF_FF00) | (alpha as u32), self.surface_elevated)
    }
}

/// Themed surfaces for any node: `cx.vstack(..).elevated(theme, Elevation::Card)`.
pub trait Elevated {
    /// Makes the node a surface of `theme` at `level`: its fill, hairline border, card radius and
    /// shadow. Later modifiers still win (`.corner_radius(..)`, `.shadow(Shadow::NONE)`).
    ///
    /// Give it padding, or round what touches its corners: a box with a shadow does not clip.
    #[must_use]
    fn elevated(self, theme: Theme, level: Elevation) -> Self;
}

impl Elevated for NodeBuilder<'_> {
    fn elevated(self, theme: Theme, level: Elevation) -> Self {
        let (fill, border) = match level {
            // Tonal themes lift what floats by tone, without an outline.
            Elevation::Overlay if crate::kit::popover::tonal_surfaces(&theme) => (theme.surface_container_high(), 0.0),
            Elevation::Overlay => (theme.popover, theme.hairline_width),
            Elevation::Card | Elevation::Raised => (theme.surface_elevated, theme.hairline_width),
        };
        self.background(fill)
            .border(border, theme.hairline)
            .corner_radius(theme.radius_card)
            .shadow(theme.elevation(level))
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::light()
    }
}

/// Rough luminance usable in `const` contexts (Rec. 709 weights on gamma-encoded channels).
const fn relative_luminance_const(rgba: u32) -> f32 {
    let r = ((rgba >> 24) & 0xFF) as f32;
    let g = ((rgba >> 16) & 0xFF) as f32;
    let b = ((rgba >> 8) & 0xFF) as f32;
    (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0
}

/// Every design token [`Theme::set_token`] accepts: colors first, then sizes.
pub const TOKEN_NAMES: [&str; 40] = ["surface", "surface_elevated", "stage", "ink", "ink_muted", "ink_secondary", "accent", "accent_ink", "accent_soft", "accent_alt", "chip_bg", "chip_ink", "star", "info", "success", "warning", "danger", "hairline", "scrim", "overlay_soft", "overlay_strong", "transparent", "watermark", "popover", "border_muted", "shadow", "title", "body", "meta", "caption", "xs", "s", "m", "l", "xl", "xxl", "radius_card", "radius_pill", "hairline_width", "min_hit"];

impl Theme {
    /// Sets design token `name` (a field name: `accent`, `radius_card`, `l`, ...) from text:
    /// colors as `#RRGGBB`, `#RRGGBBAA` or `0xRRGGBBAA`, sizes as numbers in points.
    ///
    /// # Errors
    /// An unknown token, or a value that does not parse.
    pub fn set_token(&mut self, name: &str, value: &str) -> Result<(), String> {
        match name {
            "surface" => self.surface = parse_color(value)?,
            "surface_elevated" => self.surface_elevated = parse_color(value)?,
            "stage" => self.stage = parse_color(value)?,
            "ink" => self.ink = parse_color(value)?,
            "ink_muted" => self.ink_muted = parse_color(value)?,
            "ink_secondary" => self.ink_secondary = parse_color(value)?,
            "accent" => self.accent = parse_color(value)?,
            "accent_ink" => self.accent_ink = parse_color(value)?,
            "accent_soft" => self.accent_soft = parse_color(value)?,
            "accent_alt" => self.accent_alt = parse_color(value)?,
            "chip_bg" => self.chip_bg = parse_color(value)?,
            "chip_ink" => self.chip_ink = parse_color(value)?,
            "star" => self.star = parse_color(value)?,
            "info" => self.info = parse_color(value)?,
            "success" => self.success = parse_color(value)?,
            "warning" => self.warning = parse_color(value)?,
            "danger" => self.danger = parse_color(value)?,
            "hairline" => self.hairline = parse_color(value)?,
            "scrim" => self.scrim = parse_color(value)?,
            "overlay_soft" => self.overlay_soft = parse_color(value)?,
            "overlay_strong" => self.overlay_strong = parse_color(value)?,
            "transparent" => self.transparent = parse_color(value)?,
            "watermark" => self.watermark = parse_color(value)?,
            "popover" => self.popover = parse_color(value)?,
            "border_muted" => self.border_muted = parse_color(value)?,
            "shadow" => self.shadow = parse_color(value)?,
            "title" => self.title = parse_number(value)?,
            "body" => self.body = parse_number(value)?,
            "meta" => self.meta = parse_number(value)?,
            "caption" => self.caption = parse_number(value)?,
            "xs" => self.xs = parse_number(value)?,
            "s" => self.s = parse_number(value)?,
            "m" => self.m = parse_number(value)?,
            "l" => self.l = parse_number(value)?,
            "xl" => self.xl = parse_number(value)?,
            "xxl" => self.xxl = parse_number(value)?,
            "radius_card" => self.radius_card = parse_number(value)?,
            "radius_pill" => self.radius_pill = parse_number(value)?,
            "hairline_width" => self.hairline_width = parse_number(value)?,
            "min_hit" => self.min_hit = parse_number(value)?,
            _ => return Err(format!("unknown design token `{name}`")),
        }
        Ok(())
    }

    /// Applies the live `scion dev` design-token overrides (debug builds; returns `self`
    /// unchanged in release). [`crate::presets::Preset::theme`] applies them already; call this on
    /// themes built from [`Theme::light`] / [`Theme::dark`] so token edits hot-patch them too.
    #[must_use]
    #[cfg_attr(not(any(debug_assertions, feature = "devtools")), allow(unused_mut))]
    pub fn with_hot_tokens(mut self) -> Self {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        for (name, value) in scion_core::hot::token_overrides() {
            // A bad value was already reported when the token file was sent.
            let _ = self.set_token(&name, &value);
        }
        self
    }
}

fn parse_color(value: &str) -> Result<u32, String> {
    let v = value.trim();
    let hex = v.strip_prefix('#').or_else(|| v.strip_prefix("0x")).ok_or_else(|| format!("`{value}` is not a color (#RRGGBB[AA] or 0xRRGGBBAA)"))?;
    let n = u32::from_str_radix(hex, 16).map_err(|_| format!("`{value}` is not hexadecimal"))?;
    match (v.starts_with('#'), hex.len()) {
        (true, 6) => Ok((n << 8) | 0xFF),
        (_, 8) => Ok(n),
        _ => Err(format!("`{value}` needs 6 or 8 hex digits")),
    }
}

fn parse_number(value: &str) -> Result<f32, String> {
    value.trim().parse::<f32>().ok().filter(|n| n.is_finite() && *n >= 0.0).ok_or_else(|| format!("`{value}` is not a size in points"))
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

#[cfg(test)]
mod token_tests {
    use super::*;

    #[test]
    fn tokens_parse_colors_and_sizes() {
        let mut t = Theme::light();
        t.set_token("accent", "#FF5A5F").unwrap();
        assert_eq!(t.accent, 0xFF5A_5FFF);
        t.set_token("scrim", "0x00000080").unwrap();
        assert_eq!(t.scrim, 0x0000_0080);
        t.set_token("radius_card", "18").unwrap();
        assert!((t.radius_card - 18.0).abs() < f32::EPSILON);
        assert!(t.set_token("accent", "red").is_err());
        assert!(t.set_token("nope", "1").is_err());
        assert!(t.set_token("l", "-4").is_err());
    }

    #[test]
    fn higher_surfaces_cast_larger_shadows_and_a_clear_token_none() {
        for theme in [Theme::light(), Theme::dark()] {
            let [card, raised, overlay] = [Elevation::Card, Elevation::Raised, Elevation::Overlay].map(|l| theme.elevation(l));
            assert!(card.is_visible() && card.blur < raised.blur && raised.blur < overlay.blur);
            assert!((card.color_rgba & 0xFF) < (raised.color_rgba & 0xFF) && (raised.color_rgba & 0xFF) < (overlay.color_rgba & 0xFF));
        }
        assert!(!Theme { shadow: 0, ..Theme::light() }.elevation(Elevation::Overlay).is_visible());
        let strong = Theme { shadow: 0x0000_00FF, ..Theme::light() };
        assert_eq!(strong.elevation(Elevation::Overlay).color_rgba, 0x0000_00FF);
    }

    #[test]
    fn an_elevated_box_takes_everything_from_the_theme_and_later_modifiers_win() {
        let mut rt = scion_core::Runtime::new();
        let (mut plain, mut own, mut tonal) = (None, None, None);
        rt.build(|cx| {
            cx.vstack(|cx| {
                plain = Some(cx.view(|_| {}).elevated(Theme::light(), Elevation::Card).id());
                own = Some(cx.view(|_| {}).elevated(Theme::light(), Elevation::Card).corner_radius(3.0).shadow(Shadow::NONE).id());
                tonal = Some(cx.view(|_| {}).elevated(Theme::material3(0x6750_A4FF), Elevation::Overlay).id());
            });
        });
        let look = |id: Option<scion_core::NodeId>| {
            let node = rt.get_node(id.unwrap()).unwrap();
            (node.background, node.surface.as_ref().and_then(|s| s.shadow).unwrap())
        };
        let theme = Theme::light();
        let (background, shadow) = look(plain);
        assert_eq!((background.color_rgba, background.border_rgba), (theme.surface_elevated, theme.hairline));
        assert!((background.corner_radius - theme.radius_card).abs() < f32::EPSILON);
        assert_eq!(shadow, theme.elevation(Elevation::Card));
        assert!((look(own).0.corner_radius - 3.0).abs() < f32::EPSILON && look(own).1 == Shadow::NONE);
        let (background, shadow) = look(tonal);
        assert!(background.border_width == 0.0 && !shadow.is_visible());
        assert_eq!(background.color_rgba, Theme::material3(0x6750_A4FF).surface_container_high());
    }

    #[test]
    fn every_listed_token_is_settable() {
        let mut t = Theme::light();
        for name in TOKEN_NAMES {
            let value = if t.set_token(name, "#112233").is_ok() { continue } else { "12" };
            t.set_token(name, value).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn hot_overrides_apply_to_presets() {
        scion_core::hot::set_token_overrides([("accent".to_string(), "#00FF00".to_string())]);
        let theme = crate::presets::Preset::Editorial.theme(false);
        scion_core::hot::set_token_overrides([]);
        assert_eq!(theme.accent, 0x00FF_00FF);
    }
}
