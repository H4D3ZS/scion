//! Inline rich-text spans carried in a node's plain `text` channel.
//!
//! A text node whose `font_family` traits include `rich` (see [`crate::TextTraits`]) stores its
//! content as encoded [`RichSpan`]s. Because the encoding rides the existing reactive `SetText`
//! channel, every consumer (the layout engine's measurement and the iOS / Android mounters
//! building `NSAttributedString` / `SpannableStringBuilder`) decodes exactly the same spans, and
//! reactive text updates restyle with no extra protocol.
//!
//! Wire form: each span is `\u{1}<attrs>\u{2}<text>`, where `attrs` is a `;`-separated list of
//! `w<weight>`, `c<RRGGBBAA hex>`, `s<scale>`, `x` (strikethrough), `u` (underline), `t`
//! (tabular numerals) and, last, `l<link target>` (the rest of the attrs). Control characters
//! `\u{1}` / `\u{2}` are stripped from span text and links, so user text cannot forge spans.

/// Start of a span header.
pub const SPAN_START: char = '\u{1}';
/// End of a span header (start of its text).
pub const SPAN_TEXT: char = '\u{2}';

/// One styled run of text. Unset fields inherit the node's base text style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichSpan {
    /// The run's text.
    pub text: String,
    /// CSS weight (`100..=900`).
    pub weight: Option<u16>,
    /// Text color (`0xRRGGBBAA`).
    pub color: Option<u32>,
    /// Font size multiplier relative to the node's size.
    pub scale: Option<f32>,
    /// Strikethrough (struck-out pre-discount prices).
    pub strikethrough: bool,
    /// Underline (links, hashtags).
    pub underline: bool,
    /// Tabular numerals.
    pub tabular: bool,
    /// Tap target: tapping the run delivers a `NavigationEvent` with this URL / route.
    pub link: Option<String>,
}

impl RichSpan {
    /// A plain run that inherits every style.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// The span's effective font size multiplier.
    #[must_use]
    pub fn effective_scale(&self) -> f32 {
        self.scale.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0)
    }
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| *c != SPAN_START && *c != SPAN_TEXT).collect()
}

/// Encodes spans into the wire form stored in a node's `text`.
#[must_use]
pub fn encode(spans: &[RichSpan]) -> String {
    let mut out = String::new();
    for span in spans {
        let mut attrs: Vec<String> = Vec::new();
        if let Some(w) = span.weight {
            attrs.push(format!("w{w}"));
        }
        if let Some(c) = span.color {
            attrs.push(format!("c{c:08X}"));
        }
        if let Some(s) = span.scale {
            attrs.push(format!("s{s}"));
        }
        if span.strikethrough {
            attrs.push("x".into());
        }
        if span.underline {
            attrs.push("u".into());
        }
        if span.tabular {
            attrs.push("t".into());
        }
        if let Some(link) = &span.link {
            attrs.push(format!("l{}", clean(link)));
        }
        out.push(SPAN_START);
        out.push_str(&attrs.join(";"));
        out.push(SPAN_TEXT);
        out.push_str(&clean(&span.text));
    }
    out
}

/// Whether `text` is in the encoded span form.
#[must_use]
pub fn is_encoded(text: &str) -> bool {
    text.starts_with(SPAN_START)
}

/// Decodes the wire form. Text that is not encoded decodes to one plain span.
#[must_use]
pub fn decode(text: &str) -> Vec<RichSpan> {
    if !is_encoded(text) {
        return vec![RichSpan::new(text)];
    }
    let mut spans = Vec::new();
    for chunk in text.split(SPAN_START).skip(1) {
        let (attrs, body) = chunk.split_once(SPAN_TEXT).unwrap_or(("", chunk));
        let mut span = RichSpan::new(body);
        let mut rest = attrs;
        while !rest.is_empty() {
            if let Some(link) = rest.strip_prefix('l') {
                span.link = Some(link.to_string());
                break;
            }
            let (item, tail) = rest.split_once(';').unwrap_or((rest, ""));
            rest = tail;
            let (key, value) = item.split_at(item.len().min(1));
            match key {
                "w" => span.weight = value.parse().ok(),
                "c" => span.color = u32::from_str_radix(value, 16).ok(),
                "s" => span.scale = value.parse().ok(),
                "x" => span.strikethrough = true,
                "u" => span.underline = true,
                "t" => span.tabular = true,
                _ => {}
            }
        }
        spans.push(span);
    }
    spans
}

/// The concatenated visible text (what screen readers read and audits inspect).
#[must_use]
pub fn plain(text: &str) -> String {
    if !is_encoded(text) {
        return text.to_string();
    }
    decode(text).into_iter().map(|s| s.text).collect()
}

/// Byte ranges `[start, end)` of each linked span within [`plain`]'s output, with its target.
#[must_use]
pub fn link_ranges(spans: &[RichSpan]) -> Vec<(usize, usize, String)> {
    let mut at = 0;
    let mut out = Vec::new();
    for span in spans {
        let end = at + span.text.len();
        if let Some(link) = &span.link {
            out.push((at, end, link.clone()));
        }
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn price() -> Vec<RichSpan> {
        vec![
            RichSpan { weight: Some(800), tabular: true, ..RichSpan::new("$89") },
            RichSpan::new(" "),
            RichSpan {
                color: Some(0x6B72_80FF),
                strikethrough: true,
                scale: Some(0.8),
                ..RichSpan::new("$129")
            },
            RichSpan::new(" by "),
            RichSpan { underline: true, link: Some("https://scion.dev/a;b?c=1".into()), ..RichSpan::new("#scion") },
        ]
    }

    #[test]
    fn round_trips_every_attribute() {
        let spans = price();
        let wire = encode(&spans);
        assert!(is_encoded(&wire));
        assert_eq!(decode(&wire), spans);
        assert_eq!(plain(&wire), "$89 $129 by #scion");
    }

    #[test]
    fn plain_text_passes_through() {
        assert!(!is_encoded("Hello"));
        assert_eq!(decode("Hello"), vec![RichSpan::new("Hello")]);
        assert_eq!(plain("Hello"), "Hello");
        assert_eq!(decode(""), vec![RichSpan::new("")]);
    }

    #[test]
    fn user_text_cannot_forge_spans() {
        let hostile = format!("a{SPAN_START}w900{SPAN_TEXT}b");
        let spans = decode(&encode(&[RichSpan::new(hostile)]));
        assert_eq!(spans, vec![RichSpan::new("aw900b")]);
    }

    #[test]
    fn link_ranges_index_the_plain_text() {
        let spans = price();
        let text = plain(&encode(&spans));
        let ranges = link_ranges(&spans);
        assert_eq!(ranges.len(), 1);
        let (start, end, target) = &ranges[0];
        assert_eq!(&text[*start..*end], "#scion");
        assert_eq!(target, "https://scion.dev/a;b?c=1");
    }
}
