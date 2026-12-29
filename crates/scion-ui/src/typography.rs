//! Fluid semantic typography (`scion_ui::typography`).
//!
//! A [`TextStyle`] is a semantic role (`display`, `headline`, `title`, `body`, `label`,
//! `caption`) resolved against a [`Theme`]'s type scale. Display and headline sizes are fluid
//! (they clamp between a phone and a tablet size as the viewport widens) and their Dynamic Type
//! growth is capped at [`DISPLAY_SCALE_CAP`] (`1.35x`) so accessibility text sizes enlarge
//! headers without breaking card bounds. Body copy is never capped. Prices and metrics opt into
//! tabular numerals with [`TextStyle::tabular`] so digits do not jitter as values change.
//!
//! Large roles are set tighter than reading text: line height and letter spacing come with the role
//! and can be overridden, as can the typeface ([`TextStyle::family`]).
//!
//! These traits travel through the `scion:` font-family channel decoded by `scion-layout`
//! ([`scion_layout::TextTraits`]), so layout measurement and native rendering always agree.

use scion_core::{A11yRole, FluidValue, NodeBuilder, UiContext};
use scion_layout::{FontFamily, TextTraits};

use crate::theme::Theme;

/// Maximum Dynamic Type multiplier applied to display and headline text.
pub const DISPLAY_SCALE_CAP: f32 = 1.35;

/// More than the largest text either system offers (iOS takes the caption style to 3.6x), and less
/// than any font size. It is what tells a multiplier from a size in points.
const LARGEST_SCALE: f32 = 4.0;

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
    /// Largest Dynamic Type multiplier (`None` = scales freely).
    pub max_scale: Option<f32>,
    /// Typeface (`None` = the app's default font).
    pub family: Option<FontFamily>,
    /// Line height as a multiple of the font size (`None` = what the font asks for).
    pub line_height: Option<f32>,
    /// Extra space between letters, in ems.
    pub letter_spacing: f32,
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
        let (line_height, letter_spacing) = match role {
            TextRole::Display => (Some(1.1), -0.022),
            TextRole::Headline => (Some(1.15), -0.018),
            TextRole::Title => (Some(1.25), -0.01),
            TextRole::Body | TextRole::Label | TextRole::Caption => (None, 0.0),
        };
        Self {
            role,
            size,
            fluid,
            weight,
            color,
            tabular: false,
            max_scale,
            family: None,
            line_height,
            letter_spacing,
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

    /// Lets Dynamic Type enlarge the text up to `multiplier` times its size and no further: `1.3` lets
    /// a 10 pt badge grow to 13 pt. Display and headline text already stops at [`DISPLAY_SCALE_CAP`].
    ///
    /// It is a multiplier, not a size in points. Anything outside `1.0..=4.0` panics in debug builds;
    /// in a release build it changes nothing, so the role keeps the limit it has.
    ///
    /// ```
    /// # use scion_ui::prelude::*;
    /// let badge = TextStyle::caption(Theme::light()).size(10.0).max_scale(1.3);
    /// assert_eq!(badge.max_scale, Some(1.3));
    /// ```
    #[must_use]
    pub const fn max_scale(mut self, multiplier: f32) -> Self {
        let is_multiplier = multiplier >= 1.0 && multiplier <= LARGEST_SCALE;
        debug_assert!(is_multiplier, "max_scale takes a Dynamic Type multiplier such as 1.35, not a size in points");
        if is_multiplier {
            self.max_scale = Some(multiplier);
        }
        self
    }

    /// Sets the typeface: a registered or installed family, or `"rounded"`, `"serif"`,
    /// `"monospace"`.
    #[must_use]
    pub fn family(mut self, name: &str) -> Self {
        self.family = FontFamily::new(name);
        self
    }

    /// Overrides the line height, as a multiple of the font size (`1.5` for long reading text).
    #[must_use]
    pub const fn line_height(mut self, multiple: f32) -> Self {
        self.line_height = Some(multiple);
        self
    }

    /// Overrides the letter spacing, as a fraction of the font size: `0.06` opens an uppercase
    /// label up a little, `-0.02` tightens a large headline. A whole em is the width of a
    /// character, so values outside roughly `-0.05..=0.2` pull a word apart.
    #[must_use]
    pub const fn letter_spacing(mut self, em: f32) -> Self {
        self.letter_spacing = em;
        self
    }

    /// The `scion:` family string carrying every trait this style sets, if any.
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
            family: self.family,
            line_height: self.line_height,
            letter_spacing: self.letter_spacing,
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
    fn a_scale_in_range_replaces_the_one_of_the_role() {
        let theme = Theme::light();
        assert_eq!(TextStyle::display(theme).max_scale(2.0).max_scale, Some(2.0));
        assert_eq!(TextStyle::caption(theme).max_scale(1.0).max_scale, Some(1.0));
    }

    /// What six screens once did: they asked for 44 points and got text that grew without a limit.
    #[test]
    fn a_size_in_points_is_refused_and_takes_no_limit_away() {
        for points in [44.0, 36.0, 11.0, 0.5] {
            let style = std::panic::catch_unwind(|| TextStyle::display(Theme::light()).max_scale(points));
            // A debug build stops; in a release build the role keeps its limit.
            let limit = if cfg!(debug_assertions) { None } else { Some(Some(DISPLAY_SCALE_CAP)) };
            assert_eq!(style.ok().map(|style| style.max_scale), limit, "{points}");
        }
    }

    #[test]
    fn display_is_capped_and_tabular_encodes() {
        let theme = Theme::light();
        let d = TextStyle::display(theme).tabular();
        assert_eq!(d.max_scale, Some(DISPLAY_SCALE_CAP));
        assert_eq!(d.traits_family().as_deref(), Some("scion:tnum,cap=1.35,lh=1.1,ls=-0.022"));
        assert_eq!(
            TextStyle::body(theme).family("Inter").line_height(1.5).traits_family().as_deref(),
            Some("scion:lh=1.5,font=Inter")
        );
        assert_eq!(TextStyle::body(theme).traits_family(), None);
        assert_eq!(
            TextStyle::body(theme).tabular().traits_family().as_deref(),
            Some("scion:tnum")
        );
    }
}
