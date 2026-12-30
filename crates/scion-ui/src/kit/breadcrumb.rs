//! `Breadcrumb`: a hierarchy trail that collapses on phones.
//!
//! Wide viewports show every level; `Compact` ones keep the root, an ellipsis and the last two
//! levels. Ancestors are 44pt tappable links; the current page is bold and inert. The trail
//! wraps instead of scrolling sideways at large Dynamic Type. Built only from the public
//! `scion_ui` API (`scion ui eject breadcrumb`).

use std::rc::Rc;

use scion_ui::prelude::*;

/// Whether level `index` of `count` stays visible on a compact viewport.
#[must_use]
pub fn visible_when_compact(index: usize, count: usize) -> bool {
    count <= 3 || index == 0 || index + 2 >= count
}

/// A breadcrumb trail over `levels`; `on_select(i)` runs when ancestor `i` is tapped.
pub fn breadcrumb<'a>(
    cx: &'a mut UiContext<'_>,
    levels: &[&str],
    theme: Theme,
    on_select: impl Fn(usize) + 'static,
) -> NodeBuilder<'a> {
    let levels: Vec<String> = levels.iter().map(|l| (*l).to_string()).collect();
    let count = levels.len();
    let on_select: Rc<dyn Fn(usize)> = Rc::new(on_select);
    cx.hstack(move |cx| {
        for (i, level) in levels.into_iter().enumerate() {
            let compact_visible = visible_when_compact(i, count);
            if i > 0 {
                let chevron = Icon::system(chevron_forward(cx.viewport()), 12.0, theme.ink_secondary).mount(cx);
                if !compact_visible {
                    chevron.on_compact(|s| s.hidden(true));
                }
            }
            if i == 1 && count > 3 {
                cx.text("…")
                    .a11y_label("More levels")
                    .text_style(TextStyle::body(theme).color(theme.ink_secondary))
                    .hidden(true)
                    .on_compact(|s| s.hidden(false));
                Icon::system(chevron_forward(cx.viewport()), 12.0, theme.ink_secondary)
                    .mount(cx)
                    .hidden(true)
                    .on_compact(|s| s.hidden(false));
            }
            let current = i + 1 == count;
            let node = if current {
                cx.text(level).text_style(TextStyle::body(theme).weight(700)).a11y_role(A11yRole::Header)
            } else {
                let on_select = on_select.clone();
                cx.text(level)
                    .text_style(TextStyle::body(theme).color(theme.ink_secondary))
                    .a11y_role(A11yRole::Link)
                    .min_height(theme.min_hit)
                    .on_tap(move || on_select(i))
            };
            if !compact_visible {
                node.on_compact(|s| s.hidden(true));
            }
        }
    })
    .tag("breadcrumb")
    .flex_wrap(true)
    .align_items(Align::Center)
    .gap(theme.xs)
    .width(Dimension::Percent(100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_keeps_root_and_last_two() {
        let shown: Vec<bool> = (0..5).map(|i| visible_when_compact(i, 5)).collect();
        assert_eq!(shown, vec![true, false, false, true, true]);
        assert!((0..3).all(|i| visible_when_compact(i, 3)));
    }
}
