//! Adaptive navigation and density (`scion_ui::adaptive`).
//!
//! - [`adaptive_nav`] renders the frosted-glass bottom [`tab_dock`] on `Compact` / `Medium`
//!   viewports and morphs into a left [`nav_rail`] sidebar on `Expanded` viewports. Both are
//!   mounted once and toggled by live size-class rules, so rotating an iPad or resizing a Stage
//!   Manager window switches navigation with no rebuild and no lost state.
//! - [`Density`] scales spacing for compact data screens, comfortable defaults, or airy
//!   editorial layouts.
//! - [`reset_scroll_on`] scrolls a container back to `(0, 0)` whenever a key changes (root tab
//!   switch, filter change), via the `scion:scroll-reset` tag the native mounter honors.

use std::cell::Cell;
use std::rc::Rc;

use scion_core::{
    A11yRole, Align, Dimension, HapticStyle, Insets, Justify, NodeBuilder, TransitionSpec,
    UiContext,
};

use crate::components::tab_dock;
use crate::fit::fixed_place;
use crate::icon::Icon;
use crate::theme::Theme;
use crate::typography::{TextStyle, Typography};

/// Semantic tag for a scroll container that resets to `(0, 0)` when its reset key changes.
pub const SCROLL_RESET_TAG: &str = "scion:scroll-reset";

/// Width of the [`nav_rail`] sidebar on `Expanded` viewports.
pub const NAV_RAIL_WIDTH: f32 = 96.0;

/// Spacing density.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Density {
    /// Tight spacing for dense data (ledgers, dashboards): `0.75x`.
    Compact,
    /// Default spacing: `1.0x`.
    #[default]
    Comfortable,
    /// Generous spacing for editorial / showcase layouts: `1.33x`.
    Editorial,
}

impl Density {
    /// Spacing multiplier.
    #[must_use]
    pub const fn factor(self) -> f32 {
        match self {
            Self::Compact => 0.75,
            Self::Comfortable => 1.0,
            Self::Editorial => 1.33,
        }
    }

    /// Scales a spacing value, rounded to the 2pt grid (never below 2pt).
    #[must_use]
    pub fn space(self, value: f32) -> f32 {
        ((value * self.factor() / 2.0).round() * 2.0).max(2.0)
    }

    /// Returns `theme` with its spacing scale (`xs..xxl`) adjusted for this density. Hit
    /// targets (`min_hit`) are never reduced.
    #[must_use]
    pub fn apply(self, mut theme: Theme) -> Theme {
        theme.xs = self.space(theme.xs);
        theme.s = self.space(theme.s);
        theme.m = self.space(theme.m);
        theme.l = self.space(theme.l);
        theme.xl = self.space(theme.xl);
        theme.xxl = self.space(theme.xxl);
        theme
    }
}

/// Tags `scroll` as a reset-on-key scroll container: whenever `key()` returns a new value (read
/// a route `Selector` or filter `Signal` inside it), the native mounter scrolls it back to the
/// top. Works by flipping the container's opacity between `1.0` and an imperceptible `0.9999`,
/// which re-emits visibility for the `scion:scroll-reset` tag without any new mutation op.
pub fn reset_scroll_on<'a>(
    scroll: NodeBuilder<'a>,
    key: impl Fn() -> u64 + 'static,
) -> NodeBuilder<'a> {
    let last: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let parity = Rc::new(Cell::new(false));
    scroll.tag(SCROLL_RESET_TAG).reactive(move |patch| {
        let k = key();
        if last.get().is_some_and(|prev| prev != k) {
            parity.set(!parity.get());
        }
        last.set(Some(k));
        patch.set_opacity(if parity.get() { 0.9999 } else { 1.0 });
    })
}

/// A left navigation rail: brand mark, then one 64pt item per destination (symbol over label)
/// with an accent pill behind the active item. `items` are `(symbol, label)` pairs.
pub fn nav_rail<'a>(
    cx: &'a mut UiContext<'_>,
    brand: impl Into<String>,
    items: &[(&str, &str)],
    theme: Theme,
    is_active: impl Fn(usize) -> bool + Clone + 'static,
    on_select: impl Fn(usize) + Clone + 'static,
) -> NodeBuilder<'a> {
    let brand = brand.into();
    let items: Vec<(String, String)> = items
        .iter()
        .map(|(i, l)| ((*i).to_string(), (*l).to_string()))
        .collect();
    let brand_style = fixed_place(TextStyle::body(theme).weight(800), &brand, NAV_RAIL_WIDTH - 2.0 * theme.s);
    let longest = items.iter().map(|(_, l)| l.as_str()).max_by_key(|l| l.chars().count()).unwrap_or("");
    let label_style = fixed_place(TextStyle::caption(theme).weight(600), longest, 70.0);
    cx.vstack(move |cx| {
        // The rail has one width, so the brand and the names in it grow only until they fill it.
        cx.text(brand)
            .text_style(brand_style)
            .a11y_role(A11yRole::Header)
            .padding(Insets::symmetric(theme.m, 0.0));
        for (i, (symbol, label)) in items.into_iter().enumerate() {
            let active_bg = is_active.clone();
            let active_icon = is_active.clone();
            let active_label = is_active.clone();
            let select = on_select.clone();
            let a11y = label.clone();
            cx.vstack(move |cx| {
                Icon::system(symbol, 22.0, theme.ink_secondary)
                    .mount(cx)
                    .reactive(move |patch| {
                        patch.set_text_color(if active_icon(i) {
                            theme.accent
                        } else {
                            theme.ink_secondary
                        });
                    });
                cx.text(label)
                    .text_style(label_style)
                    .reactive(move |patch| {
                        patch.set_text_color(if active_label(i) {
                            theme.ink
                        } else {
                            theme.ink_secondary
                        });
                    });
            })
            .a11y_label(a11y)
            .a11y_role(A11yRole::Tab)
            .align_items(Align::Center)
            .justify_content(Justify::Center)
            .gap(theme.xs)
            .width(Dimension::Px(72.0))
            .min_height(64.0)
            .corner_radius(theme.radius_card.min(16.0))
            .transition(TransitionSpec::spring(320, 0.82, 0.34))
            .reactive(move |patch| {
                patch.set_background_color(if active_bg(i) {
                    theme.accent_soft
                } else {
                    theme.transparent
                });
            })
            .haptic(HapticStyle::Light)
            .on_tap(move || select(i));
        }
    })
    .tag("nav-rail")
    .align_items(Align::Center)
    .gap(theme.s)
    .padding(Insets::symmetric(theme.l, theme.s))
    .width(Dimension::Px(NAV_RAIL_WIDTH))
    .min_width(Dimension::Px(NAV_RAIL_WIDTH))
    .height(Dimension::Percent(100.0))
    .background(theme.surface_elevated)
    .flex_shrink(0.0)
}

/// Adaptive app navigation shell: the frosted-glass bottom [`tab_dock`] on `Compact` / `Medium`
/// viewports, a left [`nav_rail`] on `Expanded` ones, with `content` filling the remaining space.
///
/// Mount it as the single root under a `cx.screen(..)`; `is_active(i)` is evaluated reactively
/// (read a route `Selector` inside it) and `on_select(i)` fires from either navigation surface.
pub fn adaptive_nav<'a>(
    cx: &'a mut UiContext<'_>,
    brand: impl Into<String>,
    items: &[(&str, &str)],
    theme: Theme,
    is_active: impl Fn(usize) -> bool + Clone + 'static,
    on_select: impl Fn(usize) + Clone + 'static,
    content: impl FnOnce(&mut UiContext<'_>),
) -> NodeBuilder<'a> {
    let brand = brand.into();
    let items: Vec<(String, String)> = items
        .iter()
        .map(|(i, l)| ((*i).to_string(), (*l).to_string()))
        .collect();
    cx.hstack(move |cx| {
        let pairs: Vec<(&str, &str)> = items
            .iter()
            .map(|(i, l)| (i.as_str(), l.as_str()))
            .collect();
        nav_rail(cx, brand, &pairs, theme, is_active.clone(), on_select.clone())
            .hidden(true)
            .on_expanded(|s| s.hidden(false));
        // Hairline between rail and content (rail-only).
        cx.view(|_| {})
            .width(Dimension::Px(theme.hairline_width))
            .height(Dimension::Percent(100.0))
            .background(theme.hairline)
            .hidden(true)
            .on_expanded(|s| s.hidden(false));
        cx.vstack(move |cx| {
            cx.vstack(content)
                .tag("adaptive-nav-content")
                .flex_grow(1.0)
                .min_height(Dimension::Px(0.0))
                .width(Dimension::Percent(100.0));
            tab_dock(cx, &pairs, theme, is_active, on_select)
                .on_expanded(|s| s.hidden(true));
        })
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0))
        .height(Dimension::Percent(100.0));
    })
    .tag("adaptive-nav")
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn density_scales_spacing_but_not_hit_targets() {
        let t = Theme::light();
        let compact = Density::Compact.apply(t);
        let editorial = Density::Editorial.apply(t);
        assert!(compact.l < t.l && editorial.l > t.l);
        assert!((compact.min_hit - 44.0).abs() < f32::EPSILON);
        assert!((Density::Comfortable.space(16.0) - 16.0).abs() < f32::EPSILON);
    }
}
