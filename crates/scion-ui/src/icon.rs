//! First-class native vector icons.
//!
//! [`Icon::system`] names a platform symbol — SF Symbols on iOS (`UIImage::systemImageNamed`
//! with a point-size + weight configuration, e.g. `"house.fill"`, `"magnifyingglass"`,
//! `"bag.fill"`, `"heart"`), Material Icons on Android — rendered as a template image tinted
//! with the given color. It rides on the existing `ImageSource::Asset` channel using the
//! `sf:<name>` naming convention, so no core protocol change is needed; on hosts without a
//! symbol provider the asset simply resolves to nothing (clean fallback, layout unaffected).

use scion_core::{ContentMode, Dimension, ImageSource, NodeBuilder, UiContext};

/// Asset-name prefix that marks a platform system symbol.
pub const SYSTEM_SYMBOL_PREFIX: &str = "sf:";

/// A native platform symbol icon, `size` points square, tinted `color_rgba` (`0xRRGGBBAA`).
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    name: String,
    size: f32,
    weight: u16,
    color_rgba: u32,
}

impl Icon {
    /// A platform system symbol by name, regular weight.
    #[must_use]
    pub fn system(name: impl Into<String>, size: f32, color_rgba: u32) -> Self {
        Self {
            name: name.into(),
            size,
            weight: 400,
            color_rgba,
        }
    }

    /// Sets the symbol weight (CSS-style `100..=900`; mapped to regular/medium/semibold/bold).
    #[must_use]
    pub fn weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }

    /// The symbol name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Mounts the icon as a native image node under the current parent and returns its builder
    /// (so callers can tag it, add `.on_tap`, or make its tint reactive via `.reactive`).
    pub fn mount<'a>(&self, cx: &'a mut UiContext<'_>) -> NodeBuilder<'a> {
        cx.image(ImageSource::Asset(format!("{SYSTEM_SYMBOL_PREFIX}{}", self.name)))
            .content_mode(ContentMode::Contain)
            .width(Dimension::Px(self.size))
            .height(Dimension::Px(self.size))
            .min_width(Dimension::Px(self.size))
            .min_height(Dimension::Px(self.size))
            .flex_shrink(0.0)
            .font_size(self.size)
            .font_weight(self.weight)
            .text_color(self.color_rgba)
    }
}
