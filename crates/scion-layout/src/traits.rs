//! Text traits and fixed-column grids carried over existing `scion-core` channels.
//!
//! `scion-core`'s `TextStyle::font_family` is a reactive string that already flows to every
//! mounter through `MutationOp::SetTextStyle`. A family beginning with [`TEXT_TRAITS_PREFIX`]
//! (`"scion:"`) is not a font name: it is a comma-separated list of typographic traits the layout
//! engine and the native mounters honor together, so measurement and rendering never disagree:
//!
//! - `tnum` — tabular (fixed-width) numerals for prices, metrics, and timers.
//! - `cap=<f32>` — caps the Dynamic Type multiplier (e.g. `cap=1.35` on display headers) so
//!   accessibility text scaling grows the text without breaking card bounds.
//! - `secure` — masks a `TextInput` (password entry); toggling it reactively reveals the text.
//! - `multiline` — a `TextInput` that wraps and grows with its content (chat composers).
//!
//! Likewise a container whose `tag` is [`GRID_COLUMNS_TAG_PREFIX`]`<compact>/<medium>/<expanded>`
//! (e.g. `scion:grid-cols=2/3/4`) lays out as a CSS grid of exactly that many equal
//! `minmax(0, 1fr)` tracks for the live size class: every cell is `(available - gaps) / cols`
//! wide with a zero minimum, so cards shrink and wrap instead of clipping or scrolling sideways.

use scion_core::{SizeClass, Viewport};

/// `font_family` prefix marking a text-traits list instead of a registered font family.
pub const TEXT_TRAITS_PREFIX: &str = "scion:";

/// `tag` prefix marking an equal-column responsive grid (`scion:grid-cols=2/3/4`).
pub const GRID_COLUMNS_TAG_PREFIX: &str = "scion:grid-cols=";

/// Typographic traits decoded from a `scion:` font-family string.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextTraits {
    /// Tabular (monospaced) numerals.
    pub tabular_numerals: bool,
    /// Maximum Dynamic Type multiplier applied to this text (`None` = uncapped).
    pub max_font_scale: Option<f32>,
    /// Masked secure text entry (`TextInput` only).
    pub secure: bool,
    /// Multi-line, auto-growing text entry (`TextInput` only; `UITextView` on iOS).
    pub multiline: bool,
    /// Content is encoded [`crate::rich::RichSpan`]s (`Text` only): mixed weights, colors,
    /// strikethrough and underlined links, measured and rendered span by span.
    pub rich: bool,
}

impl TextTraits {
    /// Decodes traits from a node's `font_family`. Returns the default (no traits) for `None`
    /// or for a real font family name.
    #[must_use]
    pub fn parse(font_family: Option<&str>) -> Self {
        let mut traits = Self::default();
        let Some(list) = font_family.and_then(|f| f.strip_prefix(TEXT_TRAITS_PREFIX)) else {
            return traits;
        };
        for item in list.split(',').map(str::trim) {
            match item {
                "tnum" => traits.tabular_numerals = true,
                "secure" => traits.secure = true,
                "multiline" => traits.multiline = true,
                "rich" => traits.rich = true,
                other => {
                    if let Some(cap) = other
                        .strip_prefix("cap=")
                        .and_then(|v| v.parse::<f32>().ok())
                        .filter(|v| v.is_finite() && *v >= 1.0)
                    {
                        traits.max_font_scale = Some(cap);
                    }
                }
            }
        }
        traits
    }

    /// Encodes these traits as a `scion:` font-family string (`None` when no trait is set).
    #[must_use]
    pub fn encode(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if self.tabular_numerals {
            parts.push("tnum".into());
        }
        if let Some(cap) = self.max_font_scale {
            parts.push(format!("cap={cap}"));
        }
        if self.secure {
            parts.push("secure".into());
        }
        if self.multiline {
            parts.push("multiline".into());
        }
        if self.rich {
            parts.push("rich".into());
        }
        if parts.is_empty() {
            None
        } else {
            Some(format!("{TEXT_TRAITS_PREFIX}{}", parts.join(",")))
        }
    }

    /// The effective Dynamic Type multiplier for `font_scale`, honoring [`Self::max_font_scale`].
    #[must_use]
    pub fn effective_font_scale(&self, font_scale: f32) -> f32 {
        let scale = font_scale.max(0.0);
        match self.max_font_scale {
            Some(cap) => scale.min(cap),
            None => scale,
        }
    }
}

/// Returns `true` when `font_family` is a `scion:` traits list rather than a real family name.
#[must_use]
pub fn is_text_traits(font_family: Option<&str>) -> bool {
    font_family.is_some_and(|f| f.starts_with(TEXT_TRAITS_PREFIX))
}

/// Per-size-class column counts for an equal-column grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridColumns {
    /// Columns below `600pt`.
    pub compact: u16,
    /// Columns from `600pt` to `839pt`.
    pub medium: u16,
    /// Columns at `840pt` and wider.
    pub expanded: u16,
}

impl GridColumns {
    /// Builds a column spec (each count clamped to at least one column).
    #[must_use]
    pub const fn new(compact: u16, medium: u16, expanded: u16) -> Self {
        Self {
            compact: if compact == 0 { 1 } else { compact },
            medium: if medium == 0 { 1 } else { medium },
            expanded: if expanded == 0 { 1 } else { expanded },
        }
    }

    /// Encodes the spec as a grid `tag` (`scion:grid-cols=2/3/4`).
    #[must_use]
    pub fn tag(&self) -> String {
        format!(
            "{GRID_COLUMNS_TAG_PREFIX}{}/{}/{}",
            self.compact, self.medium, self.expanded
        )
    }

    /// Decodes a grid `tag`; `None` when the tag is not an equal-column grid.
    #[must_use]
    pub fn parse(tag: Option<&str>) -> Option<Self> {
        let spec = tag?.strip_prefix(GRID_COLUMNS_TAG_PREFIX)?;
        let mut it = spec.split('/').map(|s| s.trim().parse::<u16>().ok());
        let compact = it.next()??;
        let medium = it.next().flatten().unwrap_or(compact);
        let expanded = it.next().flatten().unwrap_or(medium);
        Some(Self::new(compact, medium, expanded))
    }

    /// Column count for the live viewport's size class.
    #[must_use]
    pub fn for_viewport(&self, viewport: &Viewport) -> u16 {
        match viewport.size_class() {
            SizeClass::Compact => self.compact,
            SizeClass::Medium => self.medium,
            SizeClass::Expanded => self.expanded,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traits_round_trip() {
        let t = TextTraits {
            tabular_numerals: true,
            max_font_scale: Some(1.35),
            secure: false,
            multiline: false,
            rich: false,
        };
        let encoded = t.encode();
        assert_eq!(encoded.as_deref(), Some("scion:tnum,cap=1.35"));
        assert_eq!(TextTraits::parse(encoded.as_deref()), t);
        assert_eq!(TextTraits::parse(Some("Inter")), TextTraits::default());
        assert_eq!(TextTraits::parse(None), TextTraits::default());
        assert!(TextTraits::parse(Some("scion:secure")).secure);
        assert_eq!(TextTraits::default().encode(), None);
    }

    #[test]
    fn cap_limits_scale() {
        let t = TextTraits::parse(Some("scion:cap=1.35"));
        assert!((t.effective_font_scale(2.0) - 1.35).abs() < f32::EPSILON);
        assert!((t.effective_font_scale(1.0) - 1.0).abs() < f32::EPSILON);
        // Nonsense caps below 1.0 are ignored.
        assert_eq!(TextTraits::parse(Some("scion:cap=0.5")).max_font_scale, None);
    }

    #[test]
    fn grid_columns_round_trip() {
        let g = GridColumns::new(2, 3, 4);
        assert_eq!(g.tag(), "scion:grid-cols=2/3/4");
        assert_eq!(GridColumns::parse(Some(&g.tag())), Some(g));
        assert_eq!(
            GridColumns::parse(Some("scion:grid-cols=1")),
            Some(GridColumns::new(1, 1, 1))
        );
        assert_eq!(GridColumns::parse(Some("scion:glass")), None);
        assert_eq!(GridColumns::new(0, 0, 0), GridColumns::new(1, 1, 1));
    }
}
