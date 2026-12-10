//! Fluid semantic typography (`scion_ui::typography`).
//!
//! A [`TextStyle`] is a semantic role (`display`, `headline`, `title`, `body`, `label`,
//! `caption`) resolved against a [`Theme`]'s type scale. Display and headline sizes are fluid
//! (they clamp between a phone and a tablet size as the viewport widens) and their Dynamic Type
//! growth is capped at [`DISPLAY_SCALE_CAP`] (`1.35x`) so accessibility text sizes enlarge
//! headers without breaking card bounds. Body copy is never capped. Prices and metrics opt into
//! tabular numerals with [`TextStyle::tabular`] so digits do not jitter as values change.
//!
//! Both traits travel through the `scion:` font-family channel decoded by `scion-layout`
//! ([`scion_layout::TextTraits`]), so layout measurement and native rendering always agree.

use scion_core::{A11yRole, FluidValue, NodeBuilder, UiContext};
use scion_layout::TextTraits;

use crate::theme::Theme;

/// Maximum Dynamic Type multiplier applied to display and headline text.
pub const DISPLAY_SCALE_CAP: f32 = 1.35;

/// Semantic text role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRole {
    /// Hero numbers and screen-opening statements (fluid, capped at 1.35x).
    Display,
    /// Screen titles and section leads (fluid, capped at 1.35x).
    Headline,
    /// Card and row titles.
    Title,
    /// Primary reading text.
    Body,
    /// Controls, meta lines, and field labels.
    Label,
    /// Timestamps, footnotes, and tab labels.
    Caption,
}

impl TextRole {
    /// Every role, largest first.
    pub const ALL: [Self; 6] = [
        Self::Display,
        Self::Headline,
        Self::Title,
        Self::Body,
        Self::Label,
        Self::Caption,
    ];

    /// Whether this role announces as a VoiceOver / TalkBack header.
    #[must_use]
    pub const fn is_header(self) -> bool {
        matches!(self, Self::Display | Self::Headline | Self::Title)
    }
}

/// A resolved semantic text style: size, weight, color, and typographic traits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Semantic role.
    pub role: TextRole,
    /// Base font size in points (before Dynamic Type).
    pub size: f32,
    /// Fluid size range `(min, vw_percent, max)`; `None` for fixed-size roles.
    pub fluid: Option<FluidValue>,
    /// CSS-style weight (`100..=900`).
    pub weight: u16,
    /// Packed `0xRRGGBBAA` color.
    pub color: u32,
    /// Tabular (fixed-width) numerals.
    pub tabular: bool,
    /// Dynamic Type cap (`None` = scales freely).
    pub max_scale: Option<f32>,
}

impl TextStyle {
    /// Resolves `role` against `theme`'s type scale, in the theme's primary ink.
    #[must_use]
    pub fn new(role: TextRole, theme: Theme) -> Self {
        let display = (theme.title * 1.3).round();
        let title = ((theme.title + theme.body) / 2.0).round();
        let (size, fluid, weight, color, max_scale) = match role {
            TextRole::Display => (
                display,
                Some(FluidValue::new((display * 0.82).round(), 8.5, (display * 1.18).round())),
                800,
                theme.ink,
                Some(DISPLAY_SCALE_CAP),
            ),
            TextRole::Headline => (
                theme.title,
                Some(FluidValue::new((theme.title * 0.85).round(), 6.5, (theme.title * 1.1).round())),
                700,
                theme.ink,
                Some(DISPLAY_SCALE_CAP),
            ),
            TextRole::Title => (title, None, 700, theme.ink, None),
            TextRole::Body => (theme.body, None, 400, theme.ink, None),
            TextRole::Label => (theme.meta, None, 600, theme.ink_secondary, None),
            TextRole::Caption => (theme.caption, None, 500, theme.ink_secondary, None),
        };
        Self {
            role,
            size,
            fluid,
            weight,
            color,
            tabular: false,
            max_scale,
        }
    }

    /// `display` role.
    #[must_use]
    pub fn display(theme: Theme) -> Self {
        Self::new(TextRole::Display, theme)
    }

    /// `headline` role.
    #[must_use]
    pub fn headline(theme: Theme) -> Self {
        Self::new(TextRole::Headline, theme)
    }

    /// `title` role.
    #[must_use]
    pub fn title(theme: Theme) -> Self {
        Self::new(TextRole::Title, theme)
    }

    /// `body` role.
    #[must_use]
    pub fn body(theme: Theme) -> Self {
        Self::new(TextRole::Body, theme)
    }

    /// `label` role.
    #[must_use]
    pub fn label(theme: Theme) -> Self {
        Self::new(TextRole::Label, theme)
    }

    /// `caption` role.
    #[must_use]
    pub fn caption(theme: Theme) -> Self {
        Self::new(TextRole::Caption, theme)
    }

    /// Uses tabular numerals (prices, metrics, timers, counters).
    #[must_use]
    pub const fn tabular(mut self) -> Self {
        self.tabular = true;
        self
    }

    /// Overrides the color.
    #[must_use]
    pub const fn color(mut self, color: u32) -> Self {
        self.color = color;
        self
    }

    /// Overrides the weight.
    #[must_use]
    pub const fn weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    /// Overrides the base size and drops any fluid range.
    #[must_use]
    pub const fn size(mut self, size: f32) -> Self {
        self.size = size;
        self.fluid = None;
        self
    }

    /// Caps Dynamic Type growth at `cap` (`>= 1.0`).
    #[must_use]
    pub const fn capped(mut self, cap: f32) -> Self {
        self.max_scale = Some(cap);
        self
    }

    /// The `scion:` traits family carrying tabular numerals and the Dynamic Type cap, if any.
    #[must_use]
    pub fn traits_family(&self) -> Option<String> {
        self.traits().encode()
    }

    /// The decoded text traits this style carries.
    #[must_use]
    pub fn traits(&self) -> TextTraits {
        TextTraits {
            tabular_numerals: self.tabular,
            max_font_scale: self.max_scale,
            ..TextTraits::default()
        }
    }
}

/// Applies a [`TextStyle`] to a text-bearing node.
pub trait Typography<'a> {
    /// Applies size (fluid where the role is fluid), weight, color, traits, and a header role
    /// for display / headline / title text.
    fn text_style(self, style: TextStyle) -> Self;
}

impl<'a> Typography<'a> for NodeBuilder<'a> {
    fn text_style(self, style: TextStyle) -> Self {
        let mut node = self
            .font_size(style.size)
            .font_weight(style.weight)
            .text_color(style.color);
        if let Some(fluid) = style.fluid {
            node = node.fluid_font(fluid.min, fluid.vw_percent, fluid.max);
        }
        if let Some(family) = style.traits_family() {
            node = node.font_family(family);
        }
        if style.role.is_header() {
            node = node.a11y_role(A11yRole::Header);
        }
        node
    }
}

/// A theme style as the arena stores it, for `patch.set_text_style(..)` in a reactive closure
/// (the fluid range and the header role are build-time builder settings, so they stay as set).
impl From<TextStyle> for scion_core::ResolvedTextStyle {
    fn from(style: TextStyle) -> Self {
        Self {
            font_size: style.size,
            weight: style.weight,
            color_rgba: style.color,
            font_family: style.traits_family(),
        }
    }
}

/// Mounts a static text node in `style`.
pub fn styled_text<'a>(
    cx: &'a mut UiContext<'_>,
    text: impl Into<String>,
    style: TextStyle,
) -> NodeBuilder<'a> {
    cx.text(text).text_style(style)
}

/// Mounts a reactive text node in `style` (re-renders when signals read in `text` change).
pub fn reactive_styled_text<'a>(
    cx: &'a mut UiContext<'_>,
    text: impl Fn() -> String + 'static,
    style: TextStyle,
) -> NodeBuilder<'a> {
    cx.reactive_text(text).text_style(style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_descend_in_size() {
        let theme = Theme::light();
        let sizes: Vec<f32> = TextRole::ALL
            .iter()
            .map(|r| TextStyle::new(*r, theme).size)
            .collect();
        assert!(sizes.windows(2).all(|w| w[0] > w[1]), "{sizes:?}");
    }

    #[test]
    fn display_is_capped_and_tabular_encodes() {
        let theme = Theme::light();
        let d = TextStyle::display(theme).tabular();
        assert_eq!(d.max_scale, Some(DISPLAY_SCALE_CAP));
        assert_eq!(d.traits_family().as_deref(), Some("scion:tnum,cap=1.35"));
        assert_eq!(TextStyle::body(theme).traits_family(), None);
        assert_eq!(
            TextStyle::body(theme).tabular().traits_family().as_deref(),
            Some("scion:tnum")
        );
    }
}
