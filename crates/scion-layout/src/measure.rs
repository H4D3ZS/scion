//! Native leaf text measurement trait and deterministic headless mock measurer.

use scion_core::WidgetKind;
use scion_core::component::Extent;

/// Platform-agnostic native text measurement interface wired into
/// `TaffyTree::compute_layout_with_measure`.
///
/// - On iOS (`scion-ios`), backed by `UILabel::sizeThatFits`.
/// - On Android (`scion-android`), backed by `android.text.StaticLayout`.
/// - In headless tests and `scion verify`, backed by [`MockTextMeasurer`].
pub trait TextMeasurer {
    /// Measures `text` at the already font-scaled `font_size` (in logical points) and CSS `weight`
    /// (`100..=900`), optionally wrapping within `max_width`.
    ///
    /// Returns `(width, height)` in logical points.
    fn measure(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32);

    /// Measures text honoring decoded [`crate::TextTraits`] (e.g. tabular numerals). `font_size`
    /// is already scaled by the trait-capped Dynamic Type multiplier. Defaults to [`Self::measure`];
    /// native measurers override it so fixed-width digits are measured with the font they render.
    fn measure_with_traits(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        traits: crate::TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let _ = traits;
        self.measure(text, font_size, weight, max_width)
    }

    /// Measures rich-text `spans` over a base `font_size` / `weight`. The default is a safe upper
    /// bound (the whole run at the heaviest weight and largest scale, so text never clips);
    /// native measurers override it with exact attributed-string metrics.
    fn measure_rich(
        &mut self,
        spans: &[crate::rich::RichSpan],
        font_size: f32,
        weight: u16,
        traits: crate::TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let plain: String = spans.iter().map(|s| s.text.as_str()).collect();
        let heaviest = spans.iter().filter_map(|s| s.weight).fold(weight, u16::max);
        let largest = spans.iter().map(crate::rich::RichSpan::effective_scale).fold(1.0, f32::max);
        let traits = crate::TextTraits {
            tabular_numerals: traits.tabular_numerals || spans.iter().any(|s| s.tabular),
            ..traits
        };
        self.measure_with_traits(&plain, font_size * largest, heaviest, traits, max_width)
    }

    /// Makes a bundled font known before the pass that measures text in it. The mounter registers
    /// the same font again from the frame's operations. Measurers without fonts ignore it.
    fn register_font(&mut self, family: &str, weight: scion_core::FontWeight, bytes: &[u8]) {
        let _ = (family, weight, bytes);
    }

    /// The size a native control has of its own ([`Extent`]), in logical points, as `(width, height)`; 0
    /// for one that has none. A [`Extent::Wide`] one is wider or narrower than this where its place is. iOS overrides
    /// it, because its switch changed size between versions.
    fn control_size(&mut self, kind: WidgetKind) -> (f32, f32) {
        match kind.component().extent {
            Extent::Fixed(size, _) | Extent::Wide(size, _) => size,
            _ => (0.0, 0.0),
        }
    }
}

/// Hands the fonts `ops` register to `measurer`. Hosts call it between flushing the runtime and
/// computing the layout, so the first frame is already measured in the app's own typeface.
pub fn register_fonts(ops: &[scion_core::MutationOp], measurer: &mut impl TextMeasurer) {
    for op in ops {
        if let scion_core::MutationOp::RegisterFont { family, weight, bytes } = op {
            measurer.register_font(family, *weight, bytes);
        }
    }
}

/// Deterministic headless [`TextMeasurer`] used for unit tests, `scion verify`, and benchmarks.
///
/// Models character advance width as `font_size * char_width_ratio` (with a slight bold factor
/// when `weight >= 600`) and line height as `font_size * line_height_ratio`, supporting explicit
/// `\n` line breaks and deterministic wrapping within `max_width`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MockTextMeasurer {
    /// Average character advance width as a fraction of `font_size` (default `0.6`).
    pub char_width_ratio: f32,
    /// Line height as a multiple of `font_size` (default `1.25`).
    pub line_height_ratio: f32,
    /// Width multiplier applied when `weight >= 600` (default `1.05`).
    pub bold_width_multiplier: f32,
}

impl Default for MockTextMeasurer {
    fn default() -> Self {
        Self {
            char_width_ratio: 0.6,
            line_height_ratio: 1.25,
            bold_width_multiplier: 1.05,
        }
    }
}

impl MockTextMeasurer {
    /// Creates a new [`MockTextMeasurer`] with default typography ratios.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`MockTextMeasurer`] with explicit advance and line-height ratios
    /// and no bold weight inflation.
    pub fn with_ratios(char_width_ratio: f32, line_height_ratio: f32) -> Self {
        Self {
            char_width_ratio,
            line_height_ratio,
            bold_width_multiplier: 1.0,
        }
    }
}

impl TextMeasurer for MockTextMeasurer {
    fn measure(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.measure_with_traits(text, font_size, weight, crate::TextTraits::default(), max_width)
    }

    /// Letter spacing widens each character, line height sets the line, and the line limit cuts.
    fn measure_with_traits(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        traits: crate::TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let size = font_size.max(0.0);
        let weight_factor = if weight >= 600 {
            self.bold_width_multiplier
        } else {
            1.0
        };
        let char_w = size * (self.char_width_ratio * weight_factor + traits.letter_spacing).max(0.0);
        let line_h = size * traits.line_height.unwrap_or(self.line_height_ratio);

        if text.is_empty() {
            return (0.0, line_h);
        }

        let mut max_line_w: f32 = 0.0;
        let mut total_lines: usize = 0;

        for raw_line in text.split('\n') {
            let char_count = raw_line.chars().count();
            if char_count == 0 {
                total_lines += 1;
                continue;
            }

            let natural_w = char_count as f32 * char_w;
            match max_width {
                Some(limit) if limit.is_finite() && char_w > 0.0 => {
                    if natural_w <= limit {
                        max_line_w = max_line_w.max(natural_w);
                        total_lines += 1;
                    } else {
                        let chars_per_line = (limit / char_w).floor().max(1.0) as usize;
                        let wrapped_lines = char_count.div_ceil(chars_per_line);
                        let widest_line_chars = chars_per_line.min(char_count);
                        max_line_w = max_line_w.max((widest_line_chars as f32 * char_w).min(limit));
                        total_lines += wrapped_lines;
                    }
                }
                _ => {
                    max_line_w = max_line_w.max(natural_w);
                    total_lines += 1;
                }
            }
        }

        let mut total_lines = total_lines.max(1);
        if traits.max_lines > 0 {
            total_lines = total_lines.min(usize::from(traits.max_lines));
        }
        (max_line_w, total_lines as f32 * line_h)
    }
}
