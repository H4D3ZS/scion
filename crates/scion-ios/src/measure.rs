//! Native text measurement.
//!
//! - [`IosTextMeasurer`] asks the same `UILabel` class that draws the text, so a measured label is
//!   never clipped. The app runtime uses it, behind a [`scion_layout::GlyphRunCache`].
//! - [`CoreTextMeasurer`] calls `CTFramesetterSuggestFrameSizeWithConstraints`, for measuring off
//!   the main thread, where `UILabel` is not available.

use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker};
use objc2_core_foundation::{CFAttributedString, CFRange, CGFloat, CGRect, CGSize};
use objc2_core_text::CTFramesetter;
use objc2_foundation::{NSAttributedString, NSDictionary, NSString};
use objc2_ui_kit::{NSFontAttributeName, NSLineBreakMode, UIFont, UILabel};
use scion_layout::{TextMeasurer, TextTraits};

use crate::common::css_weight_to_uikit_weight;

/// Native iOS [`TextMeasurer`] backed by a reusable main-thread `UILabel::sizeThatFits`.
///
/// Measures UTF-8 text at the already Dynamic-Type-scaled `font_size` (`base * viewport.font_scale`)
/// and CSS `weight` using authentic UIKit typography metrics.
pub struct IosTextMeasurer {
    label: Retained<UILabel>,
}

impl IosTextMeasurer {
    /// Allocates a scratch `UILabel` on the UIKit main thread for layout text measurement.
    pub fn new(mtm: MainThreadMarker) -> Self {
        let label = UILabel::initWithFrame(mtm.alloc(), CGRect::ZERO);
        label.setNumberOfLines(0);
        label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        Self { label }
    }
}

impl TextMeasurer for IosTextMeasurer {
    fn measure(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let ui_weight = css_weight_to_uikit_weight(weight) as CGFloat;
        let font = UIFont::systemFontOfSize_weight(font_size.max(1.0) as CGFloat, ui_weight);
        self.measure_with_font(text, &font, max_width)
    }

    fn measure_with_traits(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        traits: TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        if !traits.tabular_numerals {
            return self.measure(text, font_size, weight, max_width);
        }
        // Tabular digits are wider than proportional ones: measure with the exact font the
        // mounter renders so prices and metrics never truncate.
        let ui_weight = css_weight_to_uikit_weight(weight) as CGFloat;
        let font =
            UIFont::monospacedDigitSystemFontOfSize_weight(font_size.max(1.0) as CGFloat, ui_weight);
        self.measure_with_font(text, &font, max_width)
    }

    fn measure_rich(
        &mut self,
        spans: &[scion_layout::rich::RichSpan],
        font_size: f32,
        weight: u16,
        traits: TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        // The exact attributed string the mounter renders (color does not affect metrics).
        let base = crate::rich::BaseStyle {
            size: font_size.max(1.0) as CGFloat,
            weight,
            color: 0x0000_00FF,
            tabular: traits.tabular_numerals,
        };
        self.label.setAttributedText(Some(&crate::rich::attributed(spans, base)));
        let constraint_w = max_width
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map(f64::from)
            .unwrap_or(10_000.0);
        let fitted = self.label.sizeThatFits(CGSize::new(constraint_w as CGFloat, 100_000.0));
        let empty = spans.iter().all(|s| s.text.is_empty());
        let width = if empty {
            0.0
        } else {
            let w = fitted.width.ceil() as f32;
            max_width.filter(|l| l.is_finite()).map_or(w, |l| w.min(l.max(0.0)))
        };
        (width, fitted.height.ceil() as f32)
    }
}

impl IosTextMeasurer {
    fn measure_with_font(&mut self, text: &str, font: &UIFont, max_width: Option<f32>) -> (f32, f32) {
        let sample = if text.is_empty() { " " } else { text };
        let ns_text = NSString::from_str(sample);
        // SAFETY: `font` is a valid retained `UIFont` on the main thread.
        unsafe {
            self.label.setFont(Some(font));
        }
        self.label.setText(Some(&ns_text));

        let constraint_w = max_width
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map(f64::from)
            .unwrap_or(10_000.0);
        let fitted = self
            .label
            .sizeThatFits(CGSize::new(constraint_w as CGFloat, 100_000.0));

        let width = if text.is_empty() {
            0.0
        } else {
            let w = fitted.width.ceil() as f32;
            match max_width {
                Some(limit) if limit.is_finite() => w.min(limit.max(0.0)),
                _ => w,
            }
        };
        let height = fitted.height.ceil() as f32;
        (width.max(0.0), height.max(0.0))
    }
}

/// Thread-independent iOS [`TextMeasurer`] backed by `CTFramesetterSuggestFrameSizeWithConstraints`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CoreTextMeasurer;

impl TextMeasurer for CoreTextMeasurer {
    fn measure(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let sample = if text.is_empty() { " " } else { text };
        let font = UIFont::systemFontOfSize_weight(
            font_size.max(1.0) as CGFloat,
            css_weight_to_uikit_weight(weight) as CGFloat,
        );
        // SAFETY: `NSFontAttributeName` is a UIKit constant whose value is a `UIFont`.
        let string = unsafe {
            let attributes =
                NSDictionary::<NSString, AnyObject>::from_slices(&[NSFontAttributeName], &[font.as_ref()]);
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &NSString::from_str(sample),
                Some(&attributes),
            )
        };
        // SAFETY: `NSAttributedString` is toll-free bridged to `CFAttributedString`.
        let string = unsafe { &*Retained::as_ptr(&string).cast::<CFAttributedString>() };
        let constraints = CGSize::new(
            max_width
                .filter(|w| w.is_finite() && *w >= 0.0)
                .map_or(CGFloat::MAX, CGFloat::from),
            CGFloat::MAX,
        );
        // SAFETY: an empty range means the whole string, and a null `fit_range` is ignored.
        let fitted = unsafe {
            CTFramesetter::with_attributed_string(string).suggest_frame_size_with_constraints(
                CFRange {
                    location: 0,
                    length: 0,
                },
                None,
                constraints,
                ptr::null_mut(),
            )
        };
        let width = if text.is_empty() {
            0.0
        } else {
            let width = fitted.width.ceil() as f32;
            max_width
                .filter(|w| w.is_finite())
                .map_or(width, |limit| width.min(limit.max(0.0)))
        };
        (width, fitted.height.ceil() as f32)
    }
}
