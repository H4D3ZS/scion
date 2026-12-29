use scion::prelude::*;

/// A product on the menu: `test_id` suffix, display name and price in cents.
const PRODUCTS: [(&str, &str, i64); 3] = [
    ("flat-white", "Flat white", 320),
    ("cinnamon-bun", "Cinnamon bun", 280),
    ("toastie", "Toastie", 655),
];

/// Subtotal (in cents) from which the ten percent discount applies.
const DISCOUNT_FROM: i64 = 2000;

fn money(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

fn subtotal_of(counts: [i64; 3]) -> i64 {
    PRODUCTS
        .iter()
        .zip(counts)
        .fold(0i64, |sum, ((_, _, price), n)| {
            n.checked_mul(*price).and_then(|c| sum.checked_add(c)).unwrap_or(sum)
        })
}

fn discount_of(subtotal: i64) -> i64 {
    if subtotal >= DISCOUNT_FROM {
        subtotal / 10
    } else {
        0
    }
}

/// The Home tab: a cafe menu and a basket, one visible at a time. Returns the
/// screen's root so the shell can show or hide it.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let counts = [cx.use_state(0i64), cx.use_state(0i64), cx.use_state(0i64)];
    let in_basket = cx.use_state(false);
    // Amount paid in cents once an order is placed; cleared when something is added.
    let paid = cx.use_state(None::<i64>);

    let read = move || [counts[0].get(), counts[1].get(), counts[2].get()];
    let items = cx.use_derived(move || read().iter().sum::<i64>());
    let subtotal = cx.use_derived(move || subtotal_of(read()));
    let discount = cx.use_derived(move || discount_of(subtotal.get()));

    cx.vstack(move |cx| {
        app_bar(cx, "Cafe", theme);

        cx.vstack(move |cx| {
            for (i, (id, name, price)) in PRODUCTS.iter().enumerate() {
                cx.hstack(move |cx| {
                    cx.text(format!("{name} {}", money(*price)))
                        .text_style(TextStyle::body(theme))
                        .flex_grow(1.0);
                    button(cx, "Add", ButtonVariant::Secondary, theme)
                        .test_id(format!("add-{id}"))
                        .a11y_label(format!("Add {name}"))
                        .width(Dimension::Auto)
                        .min_height(theme.min_hit)
                        .on_tap(move || {
                            counts[i].update(|n| *n += 1);
                            paid.set(None);
                        });
                })
                .align_items(Align::Center)
                .gap(theme.s)
                .width(Dimension::Percent(100.0));
            }
            button(cx, "Basket (0)", ButtonVariant::Primary, theme)
                .test_id("open-basket")
                .reactive(move |patch| patch.set_text(format!("Basket ({})", items.get())))
                .on_tap(move || in_basket.set(true));
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(in_basket.get()));

        cx.vstack(move |cx| {
            button(cx, "Back", ButtonVariant::Ghost, theme)
                .test_id("back")
                .on_tap(move || in_basket.set(false));

            cx.text("Your basket is empty")
                .text_style(TextStyle::body(theme))
                .reactive(move |patch| {
                    patch.set_hidden(items.get() > 0 || paid.get().is_some());
                });
            cx.reactive_text(move || {
                paid.get().map(|c| format!("Thank you! You paid {}", money(c))).unwrap_or_default()
            })
            .text_style(TextStyle::headline(theme))
            .reactive(move |patch| patch.set_hidden(paid.get().is_none()));

            for (i, (id, name, _)) in PRODUCTS.iter().enumerate() {
                cx.hstack(move |cx| {
                    cx.reactive_text(move || format!("{} x {name}", counts[i].get()))
                        .test_id(format!("line-{id}"))
                        .text_style(TextStyle::body(theme))
                        .flex_grow(1.0)
                        .reactive(move |patch| patch.set_hidden(counts[i].get() == 0));
                    button(cx, "Remove", ButtonVariant::Secondary, theme)
                        .test_id(format!("remove-{id}"))
                        .a11y_label(format!("Remove {name}"))
                        .width(Dimension::Auto)
                        .min_height(theme.min_hit)
                        .reactive(move |patch| patch.set_hidden(counts[i].get() == 0))
                        .on_tap(move || counts[i].update(|n| *n = (*n - 1).max(0)));
                })
                .align_items(Align::Center)
                .gap(theme.s)
                .width(Dimension::Percent(100.0));
            }

            cx.reactive_text(move || format!("Subtotal {}", money(subtotal.get())))
                .test_id("subtotal")
                .text_style(TextStyle::body(theme));
            cx.reactive_text(move || format!("Discount -{}", money(discount.get())))
                .test_id("discount")
                .text_style(TextStyle::body(theme))
                .reactive(move |patch| patch.set_hidden(discount.get() == 0));
            cx.reactive_text(move || format!("Total {}", money(subtotal.get() - discount.get())))
                .test_id("total")
                .text_style(TextStyle::title(theme).tabular());

            button(cx, "Place order", ButtonVariant::Primary, theme)
                .test_id("place-order")
                .on_tap(move || {
                    if items.get_untracked() > 0 {
                        let total = subtotal.get_untracked() - discount.get_untracked();
                        counts.iter().for_each(|c| c.set(0));
                        paid.set(Some(total));
                    }
                });
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(!in_basket.get()));
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
