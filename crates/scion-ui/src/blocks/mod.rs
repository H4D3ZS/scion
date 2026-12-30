//! Domain block kits (`scion_ui::blocks`): production-grade compositions of first-party
//! components for the four most common app shapes.
//!
//! - [`social`] — stories, posts, media collages, comment threads, reactions, profiles, composer.
//! - [`commerce`] — listing cards, hero carousel, filter rail, price breakdown, order timeline,
//!   review summary, sticky checkout bar, booking slot picker.
//! - [`chat`] — message bubbles, input dock, conversation rows, typing indicator.
//! - [`dashboard`] — metric cards with sparklines, ledger rows, data list cards, key/value rows.
//!
//! Every block is a plain function returning a concrete [`NodeBuilder`], reads only from a
//! [`Theme`], keeps interactive targets `>= 44pt` with VoiceOver names, and lays out without
//! horizontal overflow from 320pt phones to tablets.

use scion_core::{A11yRole, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder, UiContext};

use crate::physics::Tactile;
use crate::icon::Icon;
use crate::theme::{Theme, contrast_ratio};
use crate::typography::{TextStyle, Typography};

pub mod chat;
pub mod commerce;
pub mod dashboard;
pub mod social;

/// Semantic tone for status pills, deltas, and badges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    /// Neutral chip colors.
    #[default]
    Neutral,
    /// Brand accent.
    Accent,
    /// Positive / complete.
    Success,
    /// Caution / pending.
    Warning,
    /// Error / failed / destructive.
    Danger,
    /// Informational.
    Info,
}

impl Tone {
    /// `(fill, ink)` for a soft pill in this tone: a tint of the tone color over the elevated
    /// surface, with the tone color as ink (falling back to primary ink if the tint would make
    /// the pair illegible).
    #[must_use]
    pub fn colors(self, theme: Theme) -> (u32, u32) {
        let base = match self {
            Self::Neutral => return (theme.chip_bg, theme.chip_ink),
            Self::Accent => theme.accent,
            Self::Success => theme.success,
            Self::Warning => theme.warning,
            Self::Danger => theme.danger,
            Self::Info => theme.info,
        };
        let fill = theme.tint_on_surface(base, 0x24);
        let ink = if contrast_ratio(base, fill) >= 4.5 {
            base
        } else {
            theme.ink
        };
        (fill, ink)
    }

    /// The solid tone color.
    #[must_use]
    pub fn solid(self, theme: Theme) -> u32 {
        match self {
            Self::Neutral => theme.ink_secondary,
            Self::Accent => theme.accent,
            Self::Success => theme.success,
            Self::Warning => theme.warning,
            Self::Danger => theme.danger,
            Self::Info => theme.info,
        }
    }
}

/// A compact soft status pill ("Paid", "Pending", "+4.2%").
pub fn status_pill<'a>(
    cx: &'a mut UiContext<'_>,
    label: impl Into<String>,
    tone: Tone,
    theme: Theme,
) -> NodeBuilder<'a> {
    let (bg, ink) = tone.colors(theme);
    cx.text(label)
        .text_style(TextStyle::caption(theme).weight(700).color(ink).tabular())
        .background(bg)
        .corner_radius(theme.radius_pill.min(10.0))
        .padding(Insets::symmetric(3.0, theme.s))
        .flex_shrink(0.0)
        // Large type makes it wider than the screen. It goes on in a second line then.
        .max_width(Dimension::Percent(100.0))
}

/// A 44pt icon-only button announced to VoiceOver as `a11y`.
pub fn icon_button<'a>(
    cx: &'a mut UiContext<'_>,
    symbol: impl Into<String>,
    a11y: impl Into<String>,
    tint: u32,
    theme: Theme,
) -> NodeBuilder<'a> {
    let symbol = symbol.into();
    cx.vstack(move |cx| {
        Icon::system(symbol, 22.0, tint).mount(cx);
    })
    .a11y_label(a11y)
    .a11y_role(A11yRole::Button)
    .justify_content(Justify::Center)
    .align_items(Align::Center)
    .width(Dimension::Px(theme.min_hit))
    .height(Dimension::Px(theme.min_hit))
    .corner_radius(theme.min_hit / 2.0)
    .flex_shrink(0.0)
    .haptic(HapticStyle::Light)
    .touch_feedback(theme)
}

/// Picks the more legible of white and near-black ink for text drawn on `fill`.
#[must_use]
pub fn ink_on(fill: u32) -> u32 {
    const WHITE: u32 = 0xFFFF_FFFF;
    const BLACK: u32 = 0x0A0A_0BFF;
    if contrast_ratio(WHITE, fill) >= contrast_ratio(BLACK, fill) {
        WHITE
    } else {
        BLACK
    }
}

/// A full-width hairline used between rows.
pub(crate) fn hairline<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    cx.view(|_| {})
        .height(Dimension::Px(theme.hairline_width))
        .background(theme.hairline)
        .width(Dimension::Percent(100.0))
}

/// Groups large counts compactly (`1284 -> "1.3K"`, `2_400_000 -> "2.4M"`).
#[must_use]
pub fn compact_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => trim_decimal(n as f64 / 1_000.0, "K"),
        _ => trim_decimal(n as f64 / 1_000_000.0, "M"),
    }
}

fn trim_decimal(v: f64, suffix: &str) -> String {
    let s = format!("{v:.1}");
    let s = s.strip_suffix(".0").unwrap_or(&s);
    format!("{s}{suffix}")
}

/// Groups digits with commas (`1284 -> "1,284"`).
#[must_use]
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::Preset;

    #[test]
    fn counts_format() {
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1_284), "1.3K");
        assert_eq!(compact_count(2_000), "2K");
        assert_eq!(compact_count(2_400_000), "2.4M");
        assert_eq!(grouped(1_284), "1,284");
        assert_eq!(grouped(12), "12");
        assert_eq!(grouped(1_000_000), "1,000,000");
    }

    #[test]
    fn tone_pills_are_legible_in_every_preset() {
        let mut bad = Vec::new();
        for p in Preset::ALL {
            for dark in [false, true] {
                let t = p.theme(dark);
                for tone in [
                    Tone::Neutral,
                    Tone::Accent,
                    Tone::Success,
                    Tone::Warning,
                    Tone::Danger,
                    Tone::Info,
                ] {
                    let (bg, ink) = tone.colors(t);
                    let r = contrast_ratio(ink, bg);
                    if r < 4.5 {
                        bad.push(format!("{}/{dark} {tone:?} {r:.2}", p.name()));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn ink_on_picks_legible() {
        assert!(contrast_ratio(ink_on(0x0F17_2AFF), 0x0F17_2AFF) >= 4.5);
        assert!(contrast_ratio(ink_on(0xFDE0_47FF), 0xFDE0_47FF) >= 4.5);
        assert!(contrast_ratio(ink_on(0xEA58_0CFF), 0xEA58_0CFF) >= 4.5);
    }
}
