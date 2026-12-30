//! First-class native vector icons.
//!
//! [`Icon::system`] names a platform symbol — SF Symbols on iOS (`UIImage::systemImageNamed`
//! with a point-size + weight configuration, e.g. `"house.fill"`, `"magnifyingglass"`,
//! `"bag.fill"`, `"heart"`) — rendered as a template image tinted with the given color. It rides on
//! the existing `ImageSource::Asset` channel using the `sf:<name>` naming convention, so no core
//! protocol change is needed. Android and the web draw the same names from a bundled set of
//! Material Symbols ([`scion_core::SYMBOL_NAMES`]); a name outside it stays empty there, which
//! `scion check` reports.

use scion_core::{ContentMode, Dimension, ImageSource, NodeBuilder, UiContext, Viewport};

/// Says so, once per name, when a symbol only iOS can draw is asked for: everywhere else it leaves
/// an empty square, which is easy to miss in a screenshot and hard to explain in a bug report.
/// `scion check` catches the names written as literals at the call; this catches the ones that
/// arrive through a variable. Debug builds only — a shipped app says nothing.
#[cfg(debug_assertions)]
fn warn_if_unknown(name: &str) {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    thread_local! {
        static SAID: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    }
    if name.is_empty() || scion_core::has_symbol(name) {
        return;
    }
    let fresh = SAID.with(|said| said.borrow_mut().insert(name.to_string()));
    if fresh {
        eprintln!(
            "scion: the system symbol `{name}` is drawn on iOS only and stays empty on Android and the web. \
             Use a name from `scion_core::SYMBOL_NAMES`, or an image."
        );
    }
}

/// Release builds say nothing and pay nothing.
#[cfg(not(debug_assertions))]
const fn warn_if_unknown(_name: &str) {}

/// The chevron that points onward, to what a row opens or to the next month: to the right, and to the left where one reads that way.
#[must_use]
pub fn chevron_forward(viewport: Viewport) -> &'static str {
    if viewport.direction.is_rtl() { "chevron.left" } else { "chevron.right" }
}

/// The chevron that points back, to where one came from.
#[must_use]
pub fn chevron_back(viewport: Viewport) -> &'static str {
    if viewport.direction.is_rtl() { "chevron.right" } else { "chevron.left" }
}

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
        let name = name.into();
        warn_if_unknown(&name);
        Self {
            name,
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
