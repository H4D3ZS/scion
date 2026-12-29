use scion::prelude::*;

use super::basket::basket_screen;
use crate::order::{MENU, Order, money};

/// The menu, or the basket when it is open.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let order = cx.use_state(Order::default());
    let paid = cx.use_state(None::<i64>);
    let basket_open = cx.use_state(false);
    cx.vstack(move |cx| {
        cx.vstack(move |cx| {
            app_bar(cx, "Corner Cafe", theme);
            for (i, product) in MENU.iter().enumerate() {
                cx.hstack(move |cx| {
                    cx.vstack(move |cx| {
                        cx.text(product.name).text_style(TextStyle::body(theme));
                        cx.text(money(product.cents)).text_style(TextStyle::caption(theme));
                    })
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                    button(cx, "Add", ButtonVariant::Secondary, theme)
                        .test_id(format!("add-{}", product.slug))
                        .a11y_label(format!("Add {}", product.name))
                        .width(Dimension::Auto)
                        .on_tap(move || {
                            order.update(|o| o.0[i] += 1);
                            paid.set(None);
                        });
                })
                .align_items(Align::Center)
                .gap(theme.m)
                .width(Dimension::Percent(100.0));
            }
            button(cx, "Basket (0)", ButtonVariant::Primary, theme)
                .test_id("open-basket")
                .reactive(move |patch| patch.set_text(format!("Basket ({})", order.get().items())))
                .on_tap(move || basket_open.set(true));
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(basket_open.get()));

        basket_screen(cx, theme, order, paid, basket_open)
            .reactive(move |patch| patch.set_hidden(!basket_open.get()));
    })
    .width(Dimension::Percent(100.0))
}
