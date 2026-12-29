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
use objc2_ui_kit::{NSFontAttributeName, NSLineBreakMode, UIFont, UILabel, UISwitch};
use scion_core::component::Extent;
use scion_core::{FontWeight, WidgetKind};
use scion_layout::{TextMeasurer, TextTraits};

use crate::fonts::FontRegistry;
use crate::text_layout::{self, Setting};

/// Native iOS [`TextMeasurer`] backed by a reusable main-thread `UILabel::sizeThatFits`.
///
/// Measures UTF-8 text at the already Dynamic-Type-scaled `font_size` (`base * viewport.font_scale`)
/// and CSS `weight` using authentic UIKit typography metrics.
pub struct IosTextMeasurer {
    label: Retained<UILabel>,
    /// The size of a `UISwitch` on this system, once one was laid out.
    switch: Option<(f32, f32)>,
}

impl IosTextMeasurer {
    /// Allocates a scratch `UILabel` on the UIKit main thread for layout text measurement.
    pub fn new(mtm: MainThreadMarker) -> Self {
        let label = UILabel::initWithFrame(mtm.alloc(), CGRect::ZERO);
        label.setNumberOfLines(0);
        label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        Self { label, switch: None }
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
        self.measure_with_traits(text, font_size, weight, TextTraits::default(), max_width)
    }

    fn measure_with_traits(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        traits: TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        // The exact font the mounter renders, so prices and metrics never truncate.
        let size = CGFloat::from(font_size.max(1.0));
        let font = crate::fonts::font(&traits, size, weight);
        let setting = Setting::new(&traits, size, false);
        if setting.is_plain() {
            self.measure_with_font(text, &font, max_width)
        } else {
            measure_lines(text, &font, &setting, max_width)
        }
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
            size: CGFloat::from(font_size.max(1.0)),
            weight,
            color: 0x0000_00FF,
            traits,
            rtl: false,
        };
        crate::rich::show(&self.label, spans, base);
        let fitted = self.label.sizeThatFits(CGSize::new(limit(max_width), 100_000.0));
        fit(spans.iter().all(|s| s.text.is_empty()), fitted, max_width)
    }

    fn register_font(&mut self, family: &str, weight: FontWeight, bytes: &[u8]) {
        FontRegistry::shared().register(family, weight, bytes);
    }

    fn control_size(&mut self, kind: WidgetKind) -> (f32, f32) {
        match kind {
            // iOS 26 has a wider one than the systems before it.
            WidgetKind::Switch => *self.switch.get_or_insert_with(|| {
                let mtm = MainThreadMarker::from(&*self.label);
                let size = UISwitch::initWithFrame(mtm.alloc(), CGRect::ZERO).bounds().size;
                (size.width as f32, size.height as f32)
            }),
            _ => match kind.component().extent {
                Extent::Fixed(_, size) | Extent::Wide(_, size) => size,
                _ => (0.0, 0.0),
            },
        }
    }
}

/// The widest a line may get.
fn limit(max_width: Option<f32>) -> CGFloat {
    max_width.filter(|w| w.is_finite() && *w >= 0.0).map_or(10_000.0, CGFloat::from)
}

/// `size` in whole points, within `max_width`; empty text keeps its line's height only.
fn fit(empty: bool, size: CGSize, max_width: Option<f32>) -> (f32, f32) {
    let width = if empty { 0.0 } else { size.width.ceil() as f32 };
    let width = max_width.filter(|l| l.is_finite()).map_or(width, |l| width.min(l.max(0.0)));
    (width.max(0.0), size.height.ceil().max(0.0) as f32)
}

/// Measures the lines the mounter draws for text with its own line height, spacing or line limit.
fn measure_lines(text: &str, font: &UIFont, setting: &Setting, max_width: Option<f32>) -> (f32, f32) {
    let sample = if text.is_empty() { " " } else { text };
    let string = text_layout::attributed(sample, font, None, setting);
    let lines = text_layout::lay_out(&string, font, setting, limit(max_width));
    fit(text.is_empty(), CGSize::new(lines.width, lines.height), max_width)
}

impl IosTextMeasurer {
    fn measure_with_font(&mut self, text: &str, font: &UIFont, max_width: Option<f32>) -> (f32, f32) {
        let sample = if text.is_empty() { " " } else { text };
        // Rich text leaves its own line limit behind.
        self.label.setNumberOfLines(0);
        self.label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        // SAFETY: `font` is a valid retained `UIFont` on the main thread.
        unsafe {
            self.label.setFont(Some(font));
        }
        self.label.setText(Some(&NSString::from_str(sample)));
        let fitted = self.label.sizeThatFits(CGSize::new(limit(max_width), 100_000.0));
        fit(text.is_empty(), fitted, max_width)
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
        self.measure_with_traits(text, font_size, weight, TextTraits::default(), max_width)
    }

    fn measure_with_traits(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        traits: TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let size = CGFloat::from(font_size.max(1.0));
        let font = crate::fonts::font(&traits, size, weight);
        let setting = Setting::new(&traits, size, false);
        if !setting.is_plain() {
            return measure_lines(text, &font, &setting, max_width);
        }
        let sample = if text.is_empty() { " " } else { text };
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
        fit(text.is_empty(), fitted, max_width)
    }

    fn register_font(&mut self, family: &str, weight: FontWeight, bytes: &[u8]) {
        FontRegistry::shared().register(family, weight, bytes);
    }
}
