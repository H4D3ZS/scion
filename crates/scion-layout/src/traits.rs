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
//! - `font=<name>` — the typeface (`.font_family(..)`), when other traits stand beside it.
//! - `lh=<f32>` — line height as a multiple of the font size.
//! - `ls=<f32>` — letter spacing in ems.
//! - `align=start|center|end` — alignment inside the frame.
//! - `lines=<n>` — at most `n` lines, the last ending in an ellipsis.
//!
//! Likewise a container whose `tag` is [`GRID_COLUMNS_TAG_PREFIX`]`<compact>/<medium>/<expanded>`
//! (e.g. `scion:grid-cols=2/3/4`) lays out as a CSS grid of exactly that many equal
//! `minmax(0, 1fr)` tracks for the live size class: every cell is `(available - gaps) / cols`
//! wide with a zero minimum, so cards shrink and wrap instead of clipping or scrolling sideways.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

pub use scion_core::TEXT_TRAITS_PREFIX;
use scion_core::{SizeClass, TextAlign, Viewport};

/// `tag` prefix marking an equal-column responsive grid (`scion:grid-cols=2/3/4`).
pub const GRID_COLUMNS_TAG_PREFIX: &str = "scion:grid-cols=";

/// A font family name, interned so traits stay `Copy` and cheap to compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontFamily(&'static str);

impl FontFamily {
    /// Names kept for the life of the process, and the longest one. A name past either limit is
    /// treated as unknown (the system font), so a guest cannot grow the table without end.
    const MAX_NAMES: usize = 512;
    const MAX_LEN: usize = 128;

    /// Interns `name`; `None` for an empty name or `system`, which is the default font.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
        if name.is_empty() || name == "system" || name.len() > Self::MAX_LEN {
            return None;
        }
        let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
        let names = names.get_or_insert_default();
        if let Some(known) = names.get(name) {
            return Some(Self(known));
        }
        if names.len() >= Self::MAX_NAMES {
            return None;
        }
        let name: &'static str = Box::leak(name.into());
        names.insert(name);
        Some(Self(name))
    }

    /// The family name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.0
    }
}

/// How a text run is set, decoded from a node's `font_family` string.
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
    /// Typeface (`None` = the system font).
    pub family: Option<FontFamily>,
    /// Line height as a multiple of the font size (`None` = what the font asks for).
    pub line_height: Option<f32>,
    /// Extra space between letters, in ems.
    pub letter_spacing: f32,
    /// Alignment inside the frame.
    pub align: TextAlign,
    /// Most lines shown (`0` = all of them).
    pub max_lines: u16,
}

impl TextTraits {
    /// Decodes a node's `font_family`: a traits list, or a plain family name.
    #[must_use]
    pub fn parse(font_family: Option<&str>) -> Self {
        let mut traits = Self::default();
        let Some(family) = font_family else {
            return traits;
        };
        let Some(list) = family.strip_prefix(TEXT_TRAITS_PREFIX) else {
            traits.family = FontFamily::new(family);
            return traits;
        };
        for item in list.split(',').map(str::trim) {
            match item {
                "tnum" => traits.tabular_numerals = true,
                "secure" => traits.secure = true,
                "multiline" => traits.multiline = true,
                "rich" => traits.rich = true,
                other => {
                    let Some((key, value)) = other.split_once('=') else { continue };
                    let number = || value.parse::<f32>().ok().filter(|v| v.is_finite());
                    match key {
                        "cap" => {
                            if let Some(cap) = number().filter(|v| *v >= 1.0) {
                                traits.max_font_scale = Some(cap);
                            }
                        }
                        "font" => traits.family = FontFamily::new(value),
                        "lh" => traits.line_height = number().filter(|v| *v > 0.0).map(|v| v.clamp(0.5, 5.0)),
                        "ls" => traits.letter_spacing = number().unwrap_or(0.0).clamp(-0.5, 2.0),
                        "align" => traits.align = TextAlign::from_name(value).unwrap_or_default(),
                        "lines" => traits.max_lines = value.parse().unwrap_or(0),
                        _ => {}
                    }
                }
            }
        }
        traits
    }

    /// Encodes these traits as a `font_family` string: `None` when nothing is set, the plain name
    /// when only the typeface is.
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
        if let Some(multiple) = self.line_height {
            parts.push(format!("lh={multiple}"));
        }
        if self.letter_spacing != 0.0 {
            parts.push(format!("ls={}", self.letter_spacing));
        }
        if self.align != TextAlign::Start {
            parts.push(format!("align={}", self.align.name()));
        }
        if self.max_lines > 0 {
            parts.push(format!("lines={}", self.max_lines));
        }
        if let Some(family) = self.family {
            if parts.is_empty() {
                return Some(family.name().to_string());
            }
            parts.push(format!("font={}", family.name()));
        }
        if parts.is_empty() {
            None
        } else {
            Some(format!("{TEXT_TRAITS_PREFIX}{}", parts.join(",")))
        }
    }

    /// These traits as a text field shows them: native fields keep the font's own spacing, and
    /// scroll instead of cutting lines.
    #[must_use]
    pub const fn for_input(mut self) -> Self {
        self.line_height = None;
        self.letter_spacing = 0.0;
        self.max_lines = 0;
        self
    }

    /// Whether the run is anything but plain system text, so its size needs [`Self`] to be measured.
    #[must_use]
    pub fn affects_metrics(&self) -> bool {
        self.tabular_numerals || self.family.is_some() || self.has_spacing() || self.max_lines > 0
    }

    /// Whether line height or letter spacing differ from the font's own.
    #[must_use]
    pub fn has_spacing(&self) -> bool {
        self.line_height.is_some() || self.letter_spacing != 0.0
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
            ..TextTraits::default()
        };
        let encoded = t.encode();
        assert_eq!(encoded.as_deref(), Some("scion:tnum,cap=1.35"));
        assert_eq!(TextTraits::parse(encoded.as_deref()), t);
        let inter = TextTraits::parse(Some("Inter"));
        assert_eq!(inter.family.map(FontFamily::name), Some("Inter"));
        assert_eq!(inter.encode().as_deref(), Some("Inter"));
        assert_eq!(TextTraits::parse(Some("system")), TextTraits::default());
        assert_eq!(TextTraits::parse(None), TextTraits::default());
        assert!(TextTraits::parse(Some("scion:secure")).secure);
        assert_eq!(TextTraits::default().encode(), None);
    }

    #[test]
    fn typography_round_trips() {
        let t = TextTraits {
            family: FontFamily::new("Inter"),
            line_height: Some(1.4),
            letter_spacing: -0.02,
            align: TextAlign::Center,
            max_lines: 2,
            ..TextTraits::default()
        };
        let encoded = t.encode();
        assert_eq!(encoded.as_deref(), Some("scion:lh=1.4,ls=-0.02,align=center,lines=2,font=Inter"));
        assert_eq!(TextTraits::parse(encoded.as_deref()), t);
        // `lh=0` is how a style goes back to the font's own line height.
        assert_eq!(TextTraits::parse(Some("scion:lh=0,ls=nope,align=up,lines=x")), TextTraits::default());
        assert!(!TextTraits::parse(Some("scion:align=end,cap=2")).affects_metrics());
    }

    #[test]
    fn families_are_interned() {
        let (a, b) = (FontFamily::new("Lora"), FontFamily::new("Lora"));
        assert_eq!(a, b);
        assert_eq!(FontFamily::new(&"x".repeat(200)), None);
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
