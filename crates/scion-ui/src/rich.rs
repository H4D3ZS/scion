//! Inline rich text (`scion_ui::rich`): mixed weights, theme colors, strikethrough discount
//! prices and underlined, tappable links / hashtags inside one native text node
//! (`NSAttributedString` on iOS, `SpannableStringBuilder` on Android).
//!
//! ```ignore
//! rich_text(cx, &[
//!     Span::new("Sale ").weight(800).color(theme.danger),
//!     Span::new("$89").weight(800).tabular(),
//!     Span::new(" $129").struck().color(theme.ink_muted).scale(0.85),
//! ], TextStyle::title(theme));
//! ```
//!
//! Spans ride the node's text channel (see [`scion_layout::rich`]), so the layout engine
//! measures exactly what the mounters draw, and [`reactive_rich_text`] restyles on every signal
//! change. Screen readers and audits get the plain concatenated text as the node's label. Link
//! spans deliver a [`NavigationEvent`] (phase `Started`, `url` = the span's target) to
//! [`RichText::on_link`].

use scion_core::{NavigationEvent, NavigationPhase, NodeBuilder, UiContext};
use scion_layout::rich::{self, RichSpan};

use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// One styled run. Unset properties inherit the node's [`TextStyle`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span(RichSpan);

impl Span {
    /// A run of `text` in the base style.
    pub fn new(text: impl Into<String>) -> Self {
        Self(RichSpan::new(text))
    }

    /// Sets the CSS weight (`100..=900`).
    #[must_use]
    pub fn weight(mut self, weight: u16) -> Self {
        self.0.weight = Some(weight);
        self
    }

    /// Bold (`700`).
    #[must_use]
    pub fn bold(self) -> Self {
        self.weight(700)
    }

    /// Sets the color (`0xRRGGBBAA`).
    #[must_use]
    pub fn color(mut self, color: u32) -> Self {
        self.0.color = Some(color);
        self
    }

    /// Scales the size relative to the base style.
    #[must_use]
    pub fn scale(mut self, scale: f32) -> Self {
        self.0.scale = Some(scale);
        self
    }

    /// Strikethrough (pre-discount prices).
    #[must_use]
    pub fn struck(mut self) -> Self {
        self.0.strikethrough = true;
        self
    }

    /// Underline.
    #[must_use]
    pub fn underlined(mut self) -> Self {
        self.0.underline = true;
        self
    }

    /// Tabular numerals.
    #[must_use]
    pub fn tabular(mut self) -> Self {
        self.0.tabular = true;
        self
    }

    /// Makes the run a tap target delivering `target` to [`RichText::on_link`].
    #[must_use]
    pub fn link(mut self, target: impl Into<String>) -> Self {
        self.0.link = Some(target.into());
        self
    }

    /// The underlying wire span.
    #[must_use]
    pub fn into_raw(self) -> RichSpan {
        self.0
    }
}

fn encode(spans: &[Span]) -> String {
    let raw: Vec<RichSpan> = spans.iter().map(|s| s.0.clone()).collect();
    rich::encode(&raw)
}

fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.0.text.as_str()).collect()
}

/// Rich-text node builder extensions.
pub trait RichText<'a> {
    /// Calls `on_link(target)` when a linked span is tapped.
    fn on_link(self, on_link: impl Fn(&str) + 'static) -> Self;
}

impl<'a> RichText<'a> for NodeBuilder<'a> {
    fn on_link(self, on_link: impl Fn(&str) + 'static) -> Self {
        self.on_navigation(move |event: NavigationEvent| {
            if event.phase == NavigationPhase::Started {
                on_link(&event.url);
            }
        })
    }
}

fn styled<'a>(node: NodeBuilder<'a>, style: TextStyle) -> NodeBuilder<'a> {
    let family = scion_layout::TextTraits { rich: true, ..style.traits() }
        .encode()
        .unwrap_or_default();
    node.text_style(style).font_family(family)
}

/// Mounts one native text node rendering `spans` over `style`.
pub fn rich_text<'a>(cx: &'a mut UiContext<'_>, spans: &[Span], style: TextStyle) -> NodeBuilder<'a> {
    let label = plain(spans);
    styled(cx.text(encode(spans)), style).a11y_label(label)
}

/// Mounts a rich text node whose spans are recomputed (and re-measured) whenever a signal read
/// in `spans` changes.
pub fn reactive_rich_text<'a>(
    cx: &'a mut UiContext<'_>,
    spans: impl Fn() -> Vec<Span> + 'static,
    style: TextStyle,
) -> NodeBuilder<'a> {
    let spans = std::rc::Rc::new(spans);
    let label_spans = spans.clone();
    styled(cx.reactive_text(move || encode(&spans())), style).reactive(move |patch| {
        patch.set_a11y_label(plain(&label_spans()));
    })
}

/// A sale price: the current price bold and tabular, the struck pre-discount price muted and
/// slightly smaller, and an optional `-N%` badge in the theme's danger color. Readers hear
/// "Now $89, was $129, 31% off" instead of two bare numbers.
pub fn sale_price<'a>(
    cx: &'a mut UiContext<'_>,
    price: &str,
    was: Option<&str>,
    style: TextStyle,
    theme: Theme,
) -> NodeBuilder<'a> {
    let mut spans = vec![Span::new(price).weight(style.weight.max(700)).tabular()];
    let mut spoken = format!("Now {price}");
    if let Some(was) = was {
        spans.push(Span::new(" "));
        spans.push(Span::new(was).struck().color(theme.ink_muted).scale(0.82).weight(500).tabular());
        spoken.push_str(&format!(", was {was}"));
        if let Some(off) = percent_off(price, was) {
            spans.push(Span::new(format!("  -{off}%")).weight(800).color(theme.danger).scale(0.82));
            spoken.push_str(&format!(", {off}% off"));
        }
    }
    rich_text(cx, &spans, style).a11y_label(spoken)
}

/// Splits `text` into spans, turning `#hashtags`, `@mentions` and `https://` URLs into
/// underlined links in `link_color` (targets `tag:<name>`, `user:<name>`, or the URL).
#[must_use]
pub fn linkify(text: &str, link_color: u32) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut plain_run = String::new();
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            plain_run.push(' ');
        }
        let trimmed = word.trim_end_matches(['.', ',', '!', '?', ':', ';']);
        let tail = &word[trimmed.len()..];
        let target = if let Some(tag) = trimmed.strip_prefix('#').filter(|t| !t.is_empty()) {
            Some(format!("tag:{tag}"))
        } else if let Some(user) = trimmed.strip_prefix('@').filter(|u| !u.is_empty()) {
            Some(format!("user:{user}"))
        } else if trimmed.starts_with("https://") && trimmed.len() > 8 {
            Some(trimmed.to_string())
        } else {
            None
        };
        match target {
            Some(target) => {
                if !plain_run.is_empty() {
                    spans.push(Span::new(std::mem::take(&mut plain_run)));
                }
                spans.push(Span::new(trimmed).color(link_color).weight(600).underlined().link(target));
                plain_run.push_str(tail);
            }
            None => plain_run.push_str(word),
        }
    }
    if !plain_run.is_empty() {
        spans.push(Span::new(plain_run));
    }
    spans
}

/// Whole-number percent saved from `was` to `price` (`"$89"`, `"$129.00"` → `31`).
fn percent_off(price: &str, was: &str) -> Option<u32> {
    let parse = |s: &str| -> Option<f64> {
        let digits: String = s.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
        digits.parse().ok()
    };
    let (now, before) = (parse(price)?, parse(was)?);
    (before > now && before > 0.0).then(|| ((1.0 - now / before) * 100.0).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_core::Runtime;

    #[test]
    fn rich_text_encodes_spans_and_labels_plain_text() {
        let mut rt = Runtime::new();
        let theme = Theme::light();
        let id = rt.build(|cx| {
            rich_text(cx, &[Span::new("Hello ").bold(), Span::new("world").color(theme.accent)], TextStyle::body(theme)).id()
        });
        let node = rt.get_node(id).expect("node");
        let text = node.text.as_deref().expect("text");
        assert!(rich::is_encoded(text));
        assert_eq!(rich::plain(text), "Hello world");
        assert_eq!(node.a11y_label.as_deref(), Some("Hello world"));
        assert!(scion_layout::TextTraits::parse(node.text_style.font_family.as_deref()).rich);
    }

    #[test]
    fn sale_price_speaks_and_computes_discount() {
        assert_eq!(percent_off("$89", "$129.00"), Some(31));
        assert_eq!(percent_off("$129", "$89"), None);
        let mut rt = Runtime::new();
        let theme = Theme::light();
        let id = rt.build(|cx| sale_price(cx, "$89", Some("$129"), TextStyle::title(theme), theme).id());
        let node = rt.get_node(id).expect("node");
        assert_eq!(node.a11y_label.as_deref(), Some("Now $89, was $129, 31% off"));
        let spans = rich::decode(node.text.as_deref().unwrap_or_default());
        assert!(spans.iter().any(|s| s.strikethrough && s.text == "$129"));
    }

    #[test]
    fn linkify_finds_tags_mentions_and_urls() {
        let spans = linkify("Run with #scion and @jules: https://scion.dev!", 0x2563_EBFF);
        let links: Vec<_> = spans.iter().filter_map(|s| s.0.link.clone()).collect();
        assert_eq!(links, vec!["tag:scion", "user:jules", "https://scion.dev"]);
        assert_eq!(plain(&spans), "Run with #scion and @jules: https://scion.dev!");
    }
}
