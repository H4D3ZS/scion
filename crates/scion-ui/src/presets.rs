//! Five curated design presets (`scion_ui::presets`), each with a light and a dark variant.
//!
//! | Preset | Character | Reference |
//! |---|---|---|
//! | [`Theme::editorial`] | high-contrast monochrome ink `#0F172A`, `0.5pt` hairlines, sharp CTAs | SNKRS / GOAT / luxury travel |
//! | [`Theme::social`] | airy feed surfaces, pill geometry, vivid story gradient rings | Instagram / Threads / Facebook |
//! | [`Theme::fintech`] | calm slate, emerald/amber/crimson status, elevated trust cards | Stripe / Revolut / Mercury |
//! | [`Theme::warm`] | soft stone/cream `#FAF8F5`, organic radii, warm charcoal ink | marketplaces / hospitality |
//! | [`Theme::midnight`] | true OLED `#000000` canvas, layered `#141416` / `#1E1E22` glass surfaces | media / pro tools |
//!
//! Every preset passes the gallery's WCAG gate: body ink and secondary ink `>= 4.5:1` on both
//! surfaces, `accent_ink` on `accent` `>= 4.5:1`, and the accent itself `>= 3:1` against the
//! canvas (it doubles as active-tab and link text). Resolve live with [`Preset::theme`] and the viewport's
//! `dark_mode`, or brand any preset with [`Theme::with_accent`].

use crate::theme::Theme;

/// A curated design preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    /// High-contrast monochrome editorial commerce.
    Editorial,
    /// Feed-first social surfaces.
    Social,
    /// Calm, dense, trustworthy numerics.
    Fintech,
    /// Soft cream lifestyle / hospitality.
    Warm,
    /// True-black OLED with glass layers.
    Midnight,
    /// shadcn/ui: neutral zinc hierarchy, crisp 1px borders, 6-8pt radii, no heavy shadows.
    Shadcn,
    /// Material 3 Expressive from the baseline seed (`#6750A4`); see [`Theme::material3`].
    Material3,
}

/// Material 3 baseline seed color.
pub const MATERIAL3_BASELINE_SEED: u32 = 0x6750_A4FF;

impl Preset {
    /// All presets in catalog order.
    pub const ALL: [Self; 7] = [
        Self::Editorial,
        Self::Social,
        Self::Fintech,
        Self::Warm,
        Self::Midnight,
        Self::Shadcn,
        Self::Material3,
    ];

    /// Display name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Editorial => "Editorial",
            Self::Social => "Social",
            Self::Fintech => "Fintech",
            Self::Warm => "Warm",
            Self::Midnight => "Midnight",
            Self::Shadcn => "Shadcn",
            Self::Material3 => "Material 3",
        }
    }

    /// The light variant.
    #[must_use]
    pub fn light(self) -> Theme {
        self.theme(false)
    }

    /// The dark variant.
    #[must_use]
    pub fn dark(self) -> Theme {
        self.theme(true)
    }

    /// One-line skin: the variant matching the viewport's appearance
    /// (`let theme = Preset::Social.resolve(cx);`). It follows the system: a switch between light and
    /// dark builds the app again with its state in place.
    #[must_use]
    pub fn resolve(self, cx: &scion_core::UiContext<'_>) -> Theme {
        self.theme(cx.viewport().dark_mode)
    }

    /// The variant for `dark_mode` (pass `cx.viewport().dark_mode`).
    #[must_use]
    pub fn theme(self, dark_mode: bool) -> Theme {
        use scion_layout::motion::FeedbackStyle;
        let feedback = match self {
            Self::Social | Self::Material3 => FeedbackStyle::Ripple,
            Self::Midnight => FeedbackStyle::Bloom,
            Self::Editorial | Self::Fintech | Self::Warm | Self::Shadcn => FeedbackStyle::Compress,
        };
        let theme = match (self, dark_mode) {
            (Self::Shadcn, dark) => shadcn(dark),
            (Self::Material3, dark) => material3(MATERIAL3_BASELINE_SEED, dark),
            (Self::Editorial, false) => editorial_light(),
            (Self::Editorial, true) => editorial_dark(),
            (Self::Social, false) => social_light(),
            (Self::Social, true) => social_dark(),
            (Self::Fintech, false) => fintech_light(),
            (Self::Fintech, true) => fintech_dark(),
            (Self::Warm, false) => warm_light(),
            (Self::Warm, true) => warm_dark(),
            (Self::Midnight, false) => midnight_light(),
            (Self::Midnight, true) => midnight_dark(),
        };
        Theme { feedback, ..theme }.with_hot_tokens()
    }
}

impl Theme {
    /// Editorial preset, light: monochrome `#0F172A` ink, `0.5pt` hairlines, sharp CTAs.
    #[must_use]
    pub fn editorial() -> Self {
        editorial_light()
    }

    /// Social preset, light: feed gray canvas, white cards, pill geometry, blue accent.
    #[must_use]
    pub fn social() -> Self {
        social_light()
    }

    /// Fintech preset, light: slate surfaces, teal trust accent, dense type scale.
    #[must_use]
    pub fn fintech() -> Self {
        fintech_light()
    }

    /// Warm preset, light: cream `#FAF8F5` canvas, organic radii, warm charcoal ink.
    #[must_use]
    pub fn warm() -> Self {
        warm_light()
    }

    /// Midnight preset: true OLED `#000000` canvas with `#141416` / `#1E1E22` glass layers.
    /// (Midnight is dark-first; [`Preset::Midnight`]`.light()` is its daylight companion.)
    #[must_use]
    pub fn midnight() -> Self {
        midnight_dark()
    }

    /// shadcn/ui, light: zinc `#09090B` ink on white, `#E4E4E7` 1px borders, 6-8pt radii.
    #[must_use]
    pub fn shadcn() -> Self {
        Preset::Shadcn.light()
    }

    /// shadcn/ui, dark: zinc `#FAFAFA` ink on `#09090B`, `#27272A` borders.
    #[must_use]
    pub fn shadcn_dark() -> Self {
        Preset::Shadcn.dark()
    }

    /// Material 3 Expressive light scheme generated from any brand `seed` (`0xRRGGBBAA`): tonal
    /// primary / secondary / tertiary / neutral palettes, a five-step `surface_container` ramp
    /// (tonal elevation, no shadows), pill geometry, ripple feedback, and WCAG-AA `on_*` inks.
    #[must_use]
    pub fn material3(seed: u32) -> Self {
        Theme { feedback: scion_layout::motion::FeedbackStyle::Ripple, ..material3(seed, false) }
    }

    /// The dark Material 3 scheme for `seed`.
    #[must_use]
    pub fn material3_dark(seed: u32) -> Self {
        Theme { feedback: scion_layout::motion::FeedbackStyle::Ripple, ..material3(seed, true) }
    }

    /// Resolves `preset` for `dark_mode`.
    #[must_use]
    pub fn preset(preset: Preset, dark_mode: bool) -> Self {
        preset.theme(dark_mode)
    }
}

/// Derives the tokens every preset computes the same way from its base colors.
const fn finish(mut t: Theme) -> Theme {
    t.accent_soft = (t.accent & 0xFFFF_FF00) | 0x33;
    t.watermark = (t.ink & 0xFFFF_FF00) | 0x0A;
    t.transparent = 0x0000_0000;
    t.popover = t.surface_elevated;
    t.border_muted = Theme::blend_over((t.hairline & 0xFFFF_FF00) | 0x80, t.surface_elevated);
    // Tonal elevation: ink washed over the canvas in growing steps.
    let ink = t.ink & 0xFFFF_FF00;
    t.surface_containers = [
        t.surface_elevated,
        Theme::blend_over(ink | 0x05, t.surface),
        Theme::blend_over(ink | 0x0B, t.surface),
        Theme::blend_over(ink | 0x12, t.surface),
        Theme::blend_over(ink | 0x1A, t.surface),
    ];
    t
}

/// shadcn/ui zinc scheme (new-york tokens).
fn shadcn(dark: bool) -> Theme {
    let base = if dark { Theme::dark() } else { Theme::light() };
    let t = if dark {
        Theme {
            surface: 0x0909_0BFF,          // background
            surface_elevated: 0x0C0C_0FFF, // card
            stage: 0x2727_2AFF,            // muted
            ink: 0xFAFA_FAFF,              // foreground
            ink_muted: 0xD4D4_D8FF,
            ink_secondary: 0xA1A1_AAFF,    // muted-foreground
            accent: 0xFAFA_FAFF,           // primary
            accent_ink: 0x1818_1BFF,       // primary-foreground
            accent_alt: 0xA1A1_AAFF,
            chip_bg: 0x2727_2AFF,          // secondary
            chip_ink: 0xFAFA_FAFF,
            star: 0xFACC_15FF,
            info: 0x60A5_FAFF,
            success: 0x4ADE_80FF,
            warning: 0xFACC_15FF,
            danger: 0xF871_71FF,           // destructive
            hairline: 0x2727_2AFF,         // border
            scrim: 0x0000_00B3,
            shadow: 0x0000_0033,
            ..base
        }
    } else {
        Theme {
            surface: 0xFFFF_FFFF,
            surface_elevated: 0xFFFF_FFFF,
            stage: 0xF4F4_F5FF,
            ink: 0x0909_0BFF,
            ink_muted: 0x3F3F_46FF,
            // shadcn's zinc-500 muted-foreground (#71717A) is 4.40:1 on its muted fill, short of
            // WCAG AA; one step darker passes (4.59:1) and is visually the same zinc.
            ink_secondary: 0x6E6E_77FF,
            accent: 0x1818_1BFF,
            accent_ink: 0xFAFA_FAFF,
            accent_alt: 0x71_717AFF,
            chip_bg: 0xF4F4_F5FF,
            chip_ink: 0x1818_1BFF,
            star: 0xA162_07FF,
            info: 0x1D4E_D8FF,
            success: 0x1580_3DFF,
            warning: 0xA162_07FF,
            danger: 0xDC26_26FF,
            hairline: 0xE4E4_E7FF,
            scrim: 0x0000_0099,
            shadow: 0x0000_000D, // shadow-sm
            ..base
        }
    };
    let mut t = finish(Theme {
        title: 28.0,
        body: 15.0,
        meta: 13.0,
        caption: 11.0,
        radius_card: 8.0,
        radius_pill: 6.0,
        hairline_width: 1.0,
        ..t
    });
    // shadcn's popover equals the card; the quieter border is the muted fill.
    t.border_muted = if dark { 0x1C1C_1FFF } else { 0xF4F4_F5FF };
    t
}

/// Material 3 scheme from `seed` (see [`Theme::material3`]).
fn material3(seed: u32, dark: bool) -> Theme {
    use crate::tonal::{Palette, legible_tone, seed_chroma};
    let primary = Palette::from_seed(seed, seed_chroma(seed).max(36.0));
    let secondary = Palette::new(primary.hue, 16.0);
    let tertiary = Palette::new((primary.hue + 60.0).rem_euclid(360.0), 24.0);
    let neutral = Palette::new(primary.hue, 4.0);
    let variant = Palette::new(primary.hue, 8.0);
    let error = Palette::new(25.0, 84.0);
    let blue = Palette::new(265.0, 48.0);
    let green = Palette::new(145.0, 48.0);
    let amber = Palette::new(75.0, 56.0);
    let base = if dark { Theme::dark() } else { Theme::light() };
    // (light tone, dark tone)
    let pick = |light: f32, dk: f32| if dark { dk } else { light };
    let surface = neutral.tone(pick(98.0, 6.0));
    let containers = [
        neutral.tone(pick(100.0, 4.0)),
        neutral.tone(pick(96.0, 10.0)),
        neutral.tone(pick(94.0, 12.0)),
        neutral.tone(pick(92.0, 17.0)),
        neutral.tone(pick(90.0, 22.0)),
    ];
    let elevated = containers[1];
    let accent = legible_tone(primary, pick(40.0, 80.0), surface, 4.5);
    let accent_ink = legible_tone(primary, pick(100.0, 20.0), accent, 4.5);
    let secondary_container = secondary.tone(pick(90.0, 30.0));
    let on_surface = legible_tone(neutral, pick(10.0, 90.0), containers[4], 7.0);
    let on_variant = legible_tone(variant, pick(30.0, 80.0), containers[4], 4.5);
    let role = |p: Palette| legible_tone(p, pick(40.0, 80.0), containers[4], 4.5);
    Theme {
        surface,
        surface_elevated: elevated,
        stage: containers[4],
        ink: on_surface,
        ink_muted: on_variant,
        ink_secondary: on_variant,
        accent,
        accent_ink,
        accent_soft: secondary_container,
        accent_alt: tertiary.tone(pick(40.0, 80.0)),
        chip_bg: secondary_container,
        chip_ink: legible_tone(secondary, pick(10.0, 90.0), secondary_container, 4.5),
        star: legible_tone(amber, pick(50.0, 80.0), containers[4], 3.0),
        info: role(blue),
        success: role(green),
        warning: role(amber),
        danger: role(error),
        hairline: variant.tone(pick(80.0, 30.0)),
        scrim: 0x0000_0085,
        overlay_soft: base.overlay_soft,
        overlay_strong: base.overlay_strong,
        transparent: 0x0000_0000,
        watermark: (on_surface & 0xFFFF_FF00) | 0x0A,
        title: 28.0,
        body: 16.0,
        meta: 14.0,
        caption: 12.0,
        radius_card: 16.0,
        radius_pill: 999.0,
        hairline_width: 1.0,
        popover: containers[2],
        border_muted: containers[3],
        surface_containers: containers,
        shadow: 0x0000_0000, // elevation is by tone
        ..base
    }
}

fn editorial_light() -> Theme {
    finish(Theme {
        surface: 0xFFFF_FFFF,
        surface_elevated: 0xFFFF_FFFF,
        stage: 0xF1F2_F4FF,
        ink: 0x0F17_2AFF,
        ink_muted: 0x3341_55FF,
        ink_secondary: 0x4755_69FF,
        accent: 0x0F17_2AFF,
        accent_ink: 0xFFFF_FFFF,
        accent_alt: 0x6366_F1FF,
        chip_bg: 0xF1F5_F9FF,
        chip_ink: 0x3341_55FF,
        star: 0xB453_09FF,
        info: 0x1D4E_D8FF,
        success: 0x0478_57FF,
        warning: 0xB453_09FF,
        danger: 0xB91C_1CFF,
        hairline: 0xD5DB_E3FF,
        scrim: 0x0F17_2A73,
        title: 28.0,
        body: 16.0,
        meta: 13.0,
        caption: 11.0,
        radius_card: 6.0,
        radius_pill: 4.0,
        hairline_width: 0.5,
        ..Theme::light()
    })
}

fn editorial_dark() -> Theme {
    finish(Theme {
        surface: 0x0B0F_19FF,
        surface_elevated: 0x111827FF,
        stage: 0x1E29_3BFF,
        ink: 0xF8FA_FCFF,
        ink_muted: 0xCBD5_E1FF,
        ink_secondary: 0x9AA6_B8FF,
        accent: 0xF8FA_FCFF,
        accent_ink: 0x0F17_2AFF,
        accent_alt: 0xA5B4_FCFF,
        chip_bg: 0x1E29_3BFF,
        chip_ink: 0xCBD5_E1FF,
        star: 0xFBBF_24FF,
        info: 0x60A5_FAFF,
        success: 0x34D3_99FF,
        warning: 0xFBBF_24FF,
        danger: 0xF871_71FF,
        hairline: 0x2A35_48FF,
        scrim: 0x0000_00A6,
        ..editorial_light_shape(Theme::dark())
    })
}

/// Editorial geometry and type scale applied on top of another base.
const fn editorial_light_shape(base: Theme) -> Theme {
    Theme {
        title: 28.0,
        body: 16.0,
        meta: 13.0,
        caption: 11.0,
        radius_card: 6.0,
        radius_pill: 4.0,
        hairline_width: 0.5,
        ..base
    }
}

fn social_light() -> Theme {
    finish(Theme {
        surface: 0xF0F2_F5FF,
        surface_elevated: 0xFFFF_FFFF,
        stage: 0xE4E6_EBFF,
        ink: 0x0505_05FF,
        ink_muted: 0x3A3B_3CFF,
        ink_secondary: 0x5F61_65FF,
        accent: 0x0064_E0FF,
        accent_ink: 0xFFFF_FFFF,
        accent_alt: 0xE11D_74FF,
        chip_bg: 0xE4E6_EBFF,
        chip_ink: 0x0505_05FF,
        star: 0xB453_09FF,
        info: 0x0064_E0FF,
        success: 0x0466_43FF,
        warning: 0x9A4A_04FF,
        danger: 0xC0_1C28FF,
        hairline: 0xD9DB_DFFF,
        scrim: 0x0000_0080,
        radius_card: 12.0,
        radius_pill: 22.0,
        hairline_width: 0.5,
        ..Theme::light()
    })
}

fn social_dark() -> Theme {
    finish(Theme {
        surface: 0x1819_1AFF,
        surface_elevated: 0x2425_26FF,
        stage: 0x3A3B_3CFF,
        ink: 0xE4E6_EBFF,
        ink_muted: 0xCDD0_D5FF,
        ink_secondary: 0xB0B3_B8FF,
        accent: 0x4599_FFFF,
        accent_ink: 0x0505_05FF,
        accent_alt: 0xF472_B6FF,
        chip_bg: 0x3A3B_3CFF,
        chip_ink: 0xE4E6_EBFF,
        star: 0xFBBF_24FF,
        info: 0x60A5_FAFF,
        success: 0x34D3_99FF,
        warning: 0xFBBF_24FF,
        danger: 0xF871_71FF,
        hairline: 0x3A3B_3CFF,
        scrim: 0x0000_00A6,
        radius_card: 12.0,
        radius_pill: 22.0,
        hairline_width: 0.5,
        ..Theme::dark()
    })
}

fn fintech_light() -> Theme {
    finish(Theme {
        surface: 0xF8FA_FCFF,
        surface_elevated: 0xFFFF_FFFF,
        stage: 0xEEF2_F6FF,
        ink: 0x0F17_2AFF,
        ink_muted: 0x3341_55FF,
        ink_secondary: 0x5162_75FF,
        accent: 0x0F76_6EFF,
        accent_ink: 0xFFFF_FFFF,
        accent_alt: 0x2563_EBFF,
        chip_bg: 0xEEF2_F6FF,
        chip_ink: 0x3341_55FF,
        star: 0xB453_09FF,
        info: 0x1D4E_D8FF,
        success: 0x0478_57FF,
        warning: 0xA544_07FF,
        danger: 0xB91C_1CFF,
        hairline: 0xE2E8_F0FF,
        scrim: 0x0F17_2A73,
        title: 24.0,
        body: 15.0,
        meta: 12.0,
        caption: 11.0,
        radius_card: 14.0,
        radius_pill: 12.0,
        hairline_width: 0.5,
        ..Theme::light()
    })
}

fn fintech_dark() -> Theme {
    finish(Theme {
        surface: 0x0B12_20FF,
        surface_elevated: 0x111A_2EFF,
        stage: 0x1A25_40FF,
        ink: 0xE2E8_F0FF,
        ink_muted: 0xCBD5_E1FF,
        ink_secondary: 0x9AA8_BCFF,
        accent: 0x2DD4_BFFF,
        accent_ink: 0x0B12_20FF,
        accent_alt: 0x60A5_FAFF,
        chip_bg: 0x1A25_40FF,
        chip_ink: 0xCBD5_E1FF,
        star: 0xFBBF_24FF,
        info: 0x60A5_FAFF,
        success: 0x34D3_99FF,
        warning: 0xFBBF_24FF,
        danger: 0xF871_71FF,
        hairline: 0x22_3049FF,
        scrim: 0x0000_00A6,
        title: 24.0,
        body: 15.0,
        meta: 12.0,
        caption: 11.0,
        radius_card: 14.0,
        radius_pill: 12.0,
        hairline_width: 0.5,
        ..Theme::dark()
    })
}

fn warm_light() -> Theme {
    finish(Theme {
        surface: 0xFAF8_F5FF,
        surface_elevated: 0xFFFF_FFFF,
        stage: 0xF1EC_E4FF,
        ink: 0x2925_24FF,
        ink_muted: 0x4440_3CFF,
        ink_secondary: 0x655D_55FF,
        accent: 0xC241_0CFF,
        accent_ink: 0xFFFF_FFFF,
        accent_alt: 0xBE12_3CFF,
        chip_bg: 0xF3EE_E7FF,
        chip_ink: 0x4440_3CFF,
        star: 0xB453_09FF,
        info: 0x1D4E_D8FF,
        success: 0x3F62_12FF,
        warning: 0x9A4A_04FF,
        danger: 0xB423_18FF,
        hairline: 0xE7E0_D6FF,
        scrim: 0x2925_2473,
        radius_card: 20.0,
        radius_pill: 22.0,
        hairline_width: 0.5,
        ..Theme::light()
    })
}

fn warm_dark() -> Theme {
    finish(Theme {
        surface: 0x1C19_17FF,
        surface_elevated: 0x2622_20FF,
        stage: 0x312C_29FF,
        ink: 0xF5F0_EBFF,
        ink_muted: 0xD6CF_C7FF,
        ink_secondary: 0xB0A8_A0FF,
        accent: 0xFB92_3CFF,
        accent_ink: 0x1C19_17FF,
        accent_alt: 0xFDA4_AFFF,
        chip_bg: 0x312C_29FF,
        chip_ink: 0xD6CF_C7FF,
        star: 0xFCD3_4DFF,
        info: 0x93C5_FDFF,
        success: 0x86EF_ACFF,
        warning: 0xFCD3_4DFF,
        danger: 0xFCA5_A5FF,
        hairline: 0x3A34_30FF,
        scrim: 0x0000_00A6,
        radius_card: 20.0,
        radius_pill: 22.0,
        hairline_width: 0.5,
        ..Theme::dark()
    })
}

fn midnight_light() -> Theme {
    finish(Theme {
        surface: 0xF5F5_F7FF,
        surface_elevated: 0xFFFF_FFFF,
        stage: 0xE8E8_EDFF,
        ink: 0x0000_00FF,
        ink_muted: 0x3A3A_3CFF,
        ink_secondary: 0x6366_6BFF,
        accent: 0x0066_CCFF,
        accent_ink: 0xFFFF_FFFF,
        accent_alt: 0x8B5C_F6FF,
        chip_bg: 0xE8E8_EDFF,
        chip_ink: 0x1D1D_1FFF,
        star: 0xB453_09FF,
        info: 0x0066_CCFF,
        success: 0x1B7A_3AFF,
        warning: 0x9A4A_04FF,
        danger: 0xC81E_1EFF,
        hairline: 0xD2D2_D7FF,
        scrim: 0x0000_0080,
        radius_card: 18.0,
        radius_pill: 22.0,
        hairline_width: 0.5,
        ..Theme::light()
    })
}

fn midnight_dark() -> Theme {
    finish(Theme {
        surface: 0x0000_00FF,
        surface_elevated: 0x1414_16FF,
        stage: 0x1E1E_22FF,
        ink: 0xF5F5_F7FF,
        ink_muted: 0xD1D1_D6FF,
        ink_secondary: 0xA1A1_AAFF,
        accent: 0x64D2_FFFF,
        accent_ink: 0x0000_00FF,
        accent_alt: 0xBF5A_F2FF,
        chip_bg: 0x1E1E_22FF,
        chip_ink: 0xD1D1_D6FF,
        star: 0xFFD6_0AFF,
        info: 0x64D2_FFFF,
        success: 0x30D1_58FF,
        warning: 0xFFD6_0AFF,
        danger: 0xFF6B_6BFF,
        hairline: 0x2C2C_31FF,
        scrim: 0x0000_00B3,
        radius_card: 18.0,
        radius_pill: 22.0,
        hairline_width: 0.5,
        ..Theme::dark()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::contrast_ratio;

    /// WCAG gate for every preset in both modes.
    #[test]
    fn every_preset_is_wcag_legible() {
        let mut failures = Vec::new();
        for preset in Preset::ALL {
            for dark in [false, true] {
                let t = preset.theme(dark);
                let name = format!("{}/{}", preset.name(), if dark { "dark" } else { "light" });
                let mut check = |what: &str, fg: u32, bg: u32, min: f32| {
                    let r = contrast_ratio(fg, bg);
                    if r < min {
                        failures.push(format!("{name}: {what} {r:.2} < {min}"));
                    }
                };
                for (bg_name, bg) in [("surface", t.surface), ("elevated", t.surface_elevated)] {
                    check(&format!("ink/{bg_name}"), t.ink, bg, 7.0);
                    check(&format!("ink_muted/{bg_name}"), t.ink_muted, bg, 4.5);
                    check(&format!("ink_secondary/{bg_name}"), t.ink_secondary, bg, 4.5);
                    check(&format!("success/{bg_name}"), t.success, bg, 4.5);
                    check(&format!("danger/{bg_name}"), t.danger, bg, 4.5);
                    check(&format!("warning/{bg_name}"), t.warning, bg, 4.5);
                    check(&format!("info/{bg_name}"), t.info, bg, 4.5);
                    // Accent doubles as active-tab / link text, so it must read as body text too.
                    check(&format!("accent/{bg_name}"), t.accent, bg, 4.5);
                    check(&format!("star/{bg_name} (UI)"), t.star, bg, 3.0);
                }
                check("accent_ink/accent", t.accent_ink, t.accent, 4.5);
                // Gradient ring stops read as UI graphics against the canvas.
                check("accent_alt/surface (UI)", t.accent_alt, t.surface, 3.0);
                check("chip_ink/chip_bg", t.chip_ink, t.chip_bg, 4.5);
                // Placeholder / meta text sits on muted fills (composer, slot pickers).
                check("ink_secondary/chip_bg", t.ink_secondary, t.chip_bg, 4.5);
                check("ink_secondary/stage", t.ink_secondary, t.stage, 3.0);
                for selected in [false, true] {
                    let (fill, label) = crate::components::chip_colors(t, selected);
                    check(&format!("chip label, selected {selected}"), label, fill, 4.5);
                }
            }
        }
        assert!(failures.is_empty(), "WCAG failures:\n{}", failures.join("\n"));
    }

    #[test]
    fn material3_is_legible_for_any_seed() {
        use crate::theme::contrast_ratio;
        for seed in [
            0x6750_A4FF, 0x0061_A4FF, 0xB3_261EFF, 0x006E_1CFF, 0xFFD6_0AFF, 0x00_0000FF, 0xFFFF_FFFF,
            0xE91E_63FF, 0x0097_A7FF, 0x8D6E_63FF,
        ] {
            for dark in [false, true] {
                let t = if dark { Theme::material3_dark(seed) } else { Theme::material3(seed) };
                let what = format!("{seed:08X}/{}", if dark { "dark" } else { "light" });
                for bg in t.surface_containers.iter().copied().chain([t.surface]) {
                    assert!(contrast_ratio(t.ink, bg) >= 7.0, "{what}: on_surface {bg:08X}");
                    assert!(contrast_ratio(t.ink_muted, bg) >= 4.5, "{what}: on_surface_variant {bg:08X}");
                    assert!(contrast_ratio(t.danger, bg) >= 4.5, "{what}: error {bg:08X}");
                }
                assert!(contrast_ratio(t.accent_ink, t.accent) >= 4.5, "{what}: on_primary");
                assert!(contrast_ratio(t.chip_ink, t.chip_bg) >= 4.5, "{what}: on_secondary_container");
                assert!(contrast_ratio(t.accent, t.surface) >= 4.5, "{what}: primary/surface");
            }
        }
    }

    #[test]
    fn material3_ramp_steps_monotonically_away_from_the_canvas() {
        use crate::theme::relative_luminance;
        let light = Theme::material3(0x6750_A4FF);
        let l: Vec<f32> = light.surface_containers.iter().map(|c| relative_luminance(*c)).collect();
        assert!(l.windows(2).all(|w| w[0] > w[1]), "light: lowest is brightest {l:?}");
        let dark = Theme::material3_dark(0x6750_A4FF);
        let d: Vec<f32> = dark.surface_containers.iter().map(|c| relative_luminance(*c)).collect();
        assert!(d.windows(2).all(|w| w[0] < w[1]), "dark: highest is brightest {d:?}");
        // Different seeds give different schemes; the same seed is deterministic.
        assert_ne!(Theme::material3(0x0061_A4FF).accent, light.accent);
        assert_eq!(Theme::material3(0x6750_A4FF), light);
    }

    #[test]
    fn shadcn_is_crisp_and_flat() {
        for t in [Theme::shadcn(), Theme::shadcn_dark()] {
            assert!((t.hairline_width - 1.0).abs() < f32::EPSILON, "1px borders");
            assert!((6.0..=8.0).contains(&t.radius_card) && (6.0..=8.0).contains(&t.radius_pill));
            assert_eq!(t.feedback, scion_layout::motion::FeedbackStyle::Compress);
        }
        assert_eq!(Theme::shadcn().ink, 0x0909_0BFF);
        assert_eq!(Theme::shadcn_dark().surface, 0x0909_0BFF);
    }

    #[test]
    fn presets_are_distinct_and_resolve_by_mode() {
        assert_eq!(Theme::midnight().surface, 0x0000_00FF);
        assert_eq!(Theme::warm().surface, 0xFAF8_F5FF);
        assert_eq!(Theme::editorial().ink, 0x0F17_2AFF);
        assert!((Theme::editorial().hairline_width - 0.5).abs() < f32::EPSILON);
        assert_eq!(Preset::Fintech.theme(true), Preset::Fintech.dark());
        let surfaces: std::collections::BTreeSet<u32> =
            Preset::ALL.iter().map(|p| p.light().surface).collect();
        assert!(surfaces.len() >= 4, "light presets should not all share a canvas");
    }
}
