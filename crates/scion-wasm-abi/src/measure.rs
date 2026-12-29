//! How a guest asks the host to measure styled text through the one `host_measure_text` import.
//!
//! The import takes a text and a weight. When the text is set in a way that changes its size, the
//! weight carries [`MEASURE_STYLED`] and the text is preceded by the family string and a NUL.
//! The host also knows how large its slider, switch and spinner are: [`MEASURE_CONTROL`] asks.

use std::borrow::Cow;

use scion_core::WidgetKind;
use scion_layout::{TextMeasurer, TextTraits, rich};

use crate::codec::{widget_kind_from_u8, widget_kind_to_u8};

/// Set on `weight` when the text starts with a family string (`<family>\0<text>`).
pub const MEASURE_STYLED: u32 = 0x1_0000;

/// Set on `weight` to ask for a native control's size. The low half is then its widget code, and
/// the text is empty.
pub const MEASURE_CONTROL: u32 = 0x2_0000;

/// The weight that asks `host_measure_text` for the size of a native control of `kind`.
#[must_use]
pub fn control_measure(kind: WidgetKind) -> u32 {
    MEASURE_CONTROL | u32::from(widget_kind_to_u8(kind))
}

/// The text and weight to pass to `host_measure_text`.
#[must_use]
pub fn encode_measure<'a>(text: &'a str, weight: u16, traits: &TextTraits) -> (Cow<'a, str>, u32) {
    let family = if traits.affects_metrics() { traits.encode() } else { None };
    if family.is_none() && !rich::is_encoded(text) {
        return (Cow::Borrowed(text), u32::from(weight));
    }
    let family = family.unwrap_or_default();
    (Cow::Owned(format!("{family}\0{text}")), u32::from(weight) | MEASURE_STYLED)
}

/// Answers a guest's `host_measure_text` with the host's own `measurer`.
pub fn measure_for_guest(
    measurer: &mut dyn TextMeasurer,
    text: &str,
    font_size: f32,
    weight: u32,
    max_width: Option<f32>,
) -> (f32, f32) {
    // Everything above the low half is flags.
    let plain_weight = (weight & 0xFFFF) as u16;
    if weight & MEASURE_CONTROL != 0 {
        let kind = u8::try_from(plain_weight).ok().and_then(|code| widget_kind_from_u8(code).ok());
        return kind.map_or((0.0, 0.0), |kind| measurer.control_size(kind));
    }
    let Some((family, text)) = (weight & MEASURE_STYLED != 0).then(|| text.split_once('\0')).flatten() else {
        return measurer.measure(text, font_size, plain_weight, max_width);
    };
    let traits = TextTraits::parse(Some(family));
    if rich::is_encoded(text) {
        measurer.measure_rich(&rich::decode(text), font_size, plain_weight, traits, max_width)
    } else {
        measurer.measure_with_traits(text, font_size, plain_weight, traits, max_width)
    }
}

#[cfg(test)]
mod tests {
    use scion_layout::MockTextMeasurer;
    use scion_layout::rich::RichSpan;

    use super::*;

    fn round_trip(text: &str, weight: u16, traits: TextTraits) -> (f32, f32) {
        let (sent, flags) = encode_measure(text, weight, &traits);
        measure_for_guest(&mut MockTextMeasurer::new(), &sent, 16.0, flags, Some(100.0))
    }

    #[test]
    fn a_guest_measures_as_a_native_app_does() {
        let traits = TextTraits::parse(Some("scion:lh=2,ls=0.1,lines=2,font=Inter"));
        let text = "A line of text that wraps more than twice";
        assert_eq!(
            round_trip(text, 700, traits),
            MockTextMeasurer::new().measure_with_traits(text, 16.0, 700, traits, Some(100.0))
        );
        let spans = [RichSpan::new("small "), RichSpan { scale: Some(2.0), ..RichSpan::new("large") }];
        assert_eq!(
            round_trip(&rich::encode(&spans), 400, TextTraits::default()),
            MockTextMeasurer::new().measure_rich(&spans, 16.0, 400, TextTraits::default(), Some(100.0))
        );
    }

    #[test]
    fn a_guest_lays_out_the_hosts_own_controls() {
        for kind in [WidgetKind::Slider, WidgetKind::Switch, WidgetKind::Spinner] {
            let mut host = MockTextMeasurer::new();
            let answered = measure_for_guest(&mut host, "", 0.0, control_measure(kind), None);
            assert_eq!(answered, host.control_size(kind));
            assert!(answered.0 > 0.0);
        }
        // A guest can ask for anything.
        let odd = measure_for_guest(&mut MockTextMeasurer::new(), "text", 16.0, MEASURE_CONTROL | 0xFFFF, None);
        assert_eq!(odd, (0.0, 0.0));
    }

    #[test]
    fn plain_text_is_sent_as_it_is() {
        let centered = TextTraits::parse(Some("scion:align=center"));
        let (sent, weight) = encode_measure("a\0b", 500, &centered);
        assert!(matches!(sent, Cow::Borrowed("a\0b")));
        assert_eq!(weight, 500);
        // A flag without its separator is still only a text.
        let size = measure_for_guest(&mut MockTextMeasurer::new(), "ab", 10.0, MEASURE_STYLED | 400, None);
        assert_eq!(size, MockTextMeasurer::new().measure("ab", 10.0, 400, None));
    }
}
