use scion::prelude::*;

use crate::order::{MENU, Order, money};

/// The basket.
pub fn basket_screen<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    order: Signal<Order>,
    paid: Signal<Option<i64>>,
    open: Signal<bool>,
) -> NodeBuilder<'a> {
    cx.vstack(move |cx| {
        app_bar(cx, "Your order", theme);
        button(cx, "Back to the menu", ButtonVariant::Ghost, theme).test_id("back").on_tap(move || open.set(false));
        cx.text("Your basket is empty")
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(order.get().items() > 0));
        for (i, product) in MENU.iter().enumerate() {
            cx.hstack(move |cx| {
                cx.reactive_text(move || format!("{} x {}", order.get().0[i], product.name))
                    .test_id(format!("line-{}", product.slug))
                    .text_style(TextStyle::body(theme))
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                button(cx, "Remove", ButtonVariant::Secondary, theme)
                    .test_id(format!("remove-{}", product.slug))
                    .a11y_label(format!("Remove one {}", product.name))
                    .width(Dimension::Auto)
                    .on_tap(move || order.update(|o| o.0[i] = (o.0[i] - 1).max(0)));
            })
            .align_items(Align::Center)
            .gap(theme.m)
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| patch.set_hidden(order.get().0[i] == 0));
        }
        cx.reactive_text(move || format!("Subtotal {}", money(order.get().subtotal())))
            .test_id("subtotal")
            .text_style(TextStyle::body(theme));
        cx.reactive_text(move || format!("Discount -{}", money(order.get().discount())))
            .test_id("discount")
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(order.get().discount() == 0));
        cx.reactive_text(move || format!("Total {}", money(order.get().total())))
            .test_id("total")
            .text_style(TextStyle::title(theme));
        button(cx, "Place order", ButtonVariant::Primary, theme).test_id("place-order").on_tap(move || {
            let now = order.get_untracked();
            if now.items() > 0 {
                paid.set(Some(now.total()));
                order.set(Order::default());
            }
        });
        cx.reactive_text(move || paid.get().map(|cents| format!("Thank you! You paid {}", money(cents))).unwrap_or_default())
            .test_id("receipt")
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(paid.get().is_none()));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
