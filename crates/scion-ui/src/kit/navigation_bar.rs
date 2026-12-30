//! `NavigationBar`: the Material 3 bottom navigation bar with a sliding pill indicator.
//!
//! One capsule indicator (64x32, `secondary_container`) slides between destinations on
//! `Spring::spatial`: it sits between two spacers whose flex weights are the active index and
//! the remaining count, so layout places it exactly under the active icon at any width and the
//! native frame transition carries it there. Labels are always visible; the active one is bold.
//! Built only from the public `scion_ui` API (`scion ui eject navigation_bar`).

use std::rc::Rc;

use scion_ui::prelude::*;

/// Indicator capsule size.
pub const INDICATOR: (f32, f32) = (64.0, 32.0);

/// A navigation bar over `items` (`(symbol, label)`); `selected` is the active index.
pub fn navigation_bar<'a>(
    cx: &'a mut UiContext<'_>,
    items: &[(&str, &str)],
    selected: Signal<usize>,
    theme: Theme,
    on_select: impl Fn(usize) + 'static,
) -> NodeBuilder<'a> {
    let items: Vec<(String, String)> = items.iter().map(|(s, l)| ((*s).to_string(), (*l).to_string())).collect();
    let n = items.len().max(1);
    let on_select: Rc<dyn Fn(usize)> = Rc::new(on_select);
    let spring = Spring::spatial().transition();
    cx.zstack(move |cx| {
        // Layer 1: the sliding indicator.
        cx.hstack(move |cx| {
            cx.view(|_| {}).transition(spring).reactive(move |patch| {
                patch.set_layout(LayoutStyle { flex_grow: selected.get() as f32, ..LayoutStyle::default() });
            });
            cx.hstack(|cx| {
                cx.view(|_| {})
                    .tag("nav-indicator")
                    .width(Dimension::Px(INDICATOR.0))
                    .height(Dimension::Px(INDICATOR.1))
                    .corner_radius(INDICATOR.1 / 2.0)
                    .background(theme.accent_soft);
            })
            .justify_content(Justify::Center)
            .width(Dimension::Percent(100.0 / n as f32))
            .transition(spring);
            cx.view(|_| {}).transition(spring).reactive(move |patch| {
                patch.set_layout(LayoutStyle {
                    flex_grow: (n - 1).saturating_sub(selected.get()) as f32,
                    ..LayoutStyle::default()
                });
            });
        })
        .align_self(Align::Start)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(INDICATOR.1));
        // Layer 2: destinations.
        cx.hstack(move |cx| {
            for (i, (symbol, label)) in items.into_iter().enumerate() {
                let on_select = on_select.clone();
                let spoken = label.clone();
                cx.vstack(move |cx| {
                    cx.hstack(move |cx| {
                        Icon::system(symbol.clone(), 22.0, theme.ink).mount(cx).reactive(move |patch| {
                            patch.set_text_color(if selected.get() == i { theme.chip_ink } else { theme.ink_secondary });
                        });
                    })
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .height(Dimension::Px(INDICATOR.1));
                    cx.text(label.clone())
                        .text_style(TextStyle::caption(theme).weight(600))
                        .reactive(move |patch| {
                            let on = selected.get() == i;
                            patch.set_text_color(if on { theme.ink } else { theme.ink_secondary });
                        });
                })
                .a11y_label(spoken)
                .a11y_role(A11yRole::Tab)
                .align_items(Align::Center)
                .gap(theme.xs)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .min_height(theme.min_hit)
                .haptic(HapticStyle::Selection)
                .on_tap(move || {
                    selected.set(i);
                    on_select(i);
                });
            }
        })
        .flex_wrap(false)
        .width(Dimension::Percent(100.0));
    })
    .tag("navigation-bar")
    .padding(Insets { top: theme.m, bottom: theme.l, left: theme.s, right: theme.s })
    .background(theme.surface_container())
    .width(Dimension::Percent(100.0))
}
