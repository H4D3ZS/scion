//! Native `UILabel::sizeThatFits` text measurement on `MainThreadMarker`.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_core_foundation::{CGFloat, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{NSLineBreakMode, UIFont, UILabel};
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
