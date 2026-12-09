//! Tonal palettes for [`crate::theme::Theme::material3`].
//!
//! Material 3 builds every color role from *tonal palettes*: a hue and chroma held fixed while
//! perceptual lightness (tone, `0` = black .. `100` = white) varies. This module does that in
//! CIELAB / LCh (tone = `L*`, the same lightness axis HCT uses), mapping out-of-gamut colors back
//! into sRGB by reducing chroma, so any brand seed yields a full, harmonious light and dark
//! scheme. Roles are then verified against WCAG: an `on_*` ink that falls short of its target
//! contrast is pushed toward black or white tone by tone until it passes.

use crate::theme::contrast_ratio;

/// A hue / chroma pair in CIELAB LCh space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Hue angle in degrees.
    pub hue: f32,
    /// Chroma (`0` = gray).
    pub chroma: f32,
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

const WHITE: [f32; 3] = [0.950_47, 1.0, 1.088_83];

fn lab_f(t: f32) -> f32 {
    if t > 216.0 / 24_389.0 { t.cbrt() } else { (24_389.0 / 27.0 * t + 16.0) / 116.0 }
}

fn lab_f_inv(t: f32) -> f32 {
    let t3 = t * t * t;
    if t3 > 216.0 / 24_389.0 { t3 } else { (116.0 * t - 16.0) / (24_389.0 / 27.0) }
}

/// `0xRRGGBBAA` → CIELAB `(L, a, b)`.
#[must_use]
pub fn to_lab(rgba: u32) -> (f32, f32, f32) {
    let ch = |shift: u32| srgb_to_linear(((rgba >> shift) & 0xFF) as f32 / 255.0);
    let (r, g, b) = (ch(24), ch(16), ch(8));
    let x = 0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = 0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b;
    let (fx, fy, fz) = (lab_f(x / WHITE[0]), lab_f(y / WHITE[1]), lab_f(z / WHITE[2]));
    (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

/// CIELAB → linear sRGB, or `None` when outside the sRGB gamut.
fn lab_to_linear(l: f32, a: f32, b: f32) -> Option<[f32; 3]> {
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let (x, y, z) = (lab_f_inv(fx) * WHITE[0], lab_f_inv(fy) * WHITE[1], lab_f_inv(fz) * WHITE[2]);
    let rgb = [
        3.240_454_2 * x - 1.537_138_5 * y - 0.498_531_4 * z,
        -0.969_266 * x + 1.876_010_8 * y + 0.041_556 * z,
        0.055_643_4 * x - 0.204_025_9 * y + 1.057_225_2 * z,
    ];
    rgb.iter().all(|c| (-1e-4..=1.0001).contains(c)).then_some(rgb)
}

fn pack(rgb: [f32; 3]) -> u32 {
    let ch = |c: f32| (linear_to_srgb(c.clamp(0.0, 1.0)) * 255.0).round() as u32;
    (ch(rgb[0]) << 24) | (ch(rgb[1]) << 16) | (ch(rgb[2]) << 8) | 0xFF
}

impl Palette {
    /// The palette of `seed`'s hue at `chroma`.
    #[must_use]
    pub fn from_seed(seed: u32, chroma: f32) -> Self {
        let (_, a, b) = to_lab(seed);
        Self { hue: b.atan2(a).to_degrees().rem_euclid(360.0), chroma }
    }

    /// The palette at `hue` degrees and `chroma`.
    #[must_use]
    pub const fn new(hue: f32, chroma: f32) -> Self {
        Self { hue, chroma }
    }

    /// The color at `tone` (`L*`, `0..=100`), keeping hue and reducing chroma only as far as
    /// needed to stay inside sRGB.
    #[must_use]
    pub fn tone(&self, tone: f32) -> u32 {
        let l = tone.clamp(0.0, 100.0);
        // Only black and white exist at the extremes of lightness.
        if l <= 0.0 {
            return 0x0000_00FF;
        }
        if l >= 100.0 {
            return 0xFFFF_FFFF;
        }
        let (sin, cos) = self.hue.to_radians().sin_cos();
        let at = |c: f32| lab_to_linear(l, c * cos, c * sin);
        if let Some(rgb) = at(self.chroma) {
            return pack(rgb);
        }
        let (mut lo, mut hi) = (0.0, self.chroma);
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if at(mid).is_some() { lo = mid } else { hi = mid }
        }
        pack(at(lo).unwrap_or([l / 100.0; 3]))
    }
}

/// Chroma of `seed` in LCh.
#[must_use]
pub fn seed_chroma(seed: u32) -> f32 {
    let (_, a, b) = to_lab(seed);
    a.hypot(b)
}

/// Starting at `tone` of `palette`, moves the tone toward black or white (whichever direction
/// increases contrast against `bg`) until the color reaches `min` contrast with `bg`.
#[must_use]
pub fn legible_tone(palette: Palette, tone: f32, bg: u32, min: f32) -> u32 {
    let lighter = to_lab(bg).0 < 50.0;
    let mut t = tone;
    loop {
        let c = palette.tone(t);
        if contrast_ratio(c, bg) >= min || !(0.0..=100.0).contains(&t) {
            return c;
        }
        t += if lighter { 2.0 } else { -2.0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_hit_lightness_and_extremes() {
        let p = Palette::from_seed(0x6750_A4FF, 48.0);
        assert_eq!(p.tone(100.0), 0xFFFF_FFFF);
        assert_eq!(p.tone(0.0), 0x0000_00FF);
        for t in [10.0, 40.0, 80.0, 90.0] {
            let (l, _, _) = to_lab(p.tone(t));
            assert!((l - t).abs() < 1.0, "tone {t} -> L* {l}");
        }
    }

    #[test]
    fn hue_survives_round_trip() {
        let seed = 0x0F76_6EFF;
        let p = Palette::from_seed(seed, seed_chroma(seed));
        let (_, a, b) = to_lab(p.tone(to_lab(seed).0));
        let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
        assert!((hue - p.hue).abs() < 2.0);
    }

    #[test]
    fn legible_tone_reaches_target() {
        let p = Palette::new(270.0, 30.0);
        let on_light = legible_tone(p, 60.0, 0xFFFF_FFFF, 4.5);
        assert!(contrast_ratio(on_light, 0xFFFF_FFFF) >= 4.5);
        let on_dark = legible_tone(p, 40.0, 0x1010_10FF, 4.5);
        assert!(contrast_ratio(on_dark, 0x1010_10FF) >= 4.5);
    }
}
