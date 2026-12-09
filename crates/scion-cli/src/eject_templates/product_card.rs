//! `ProductCard`: a commerce product card, standalone.
//!
//! An aspect-locked artwork stage with a top-right favorite toggle, an optional badge, title
//! and brand, a rich sale price (struck original + `-N%`, spoken as one phrase) and a quick-add
//! button. Themed entirely from your [`Theme`]; edit freely.

use scion_ui::prelude::*;

/// What a [`product_card`] shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Product {
    /// Product name.
    pub title: String,
    /// Brand / seller line.
    pub brand: String,
    /// Formatted price.
    pub price: String,
    /// Formatted pre-discount price.
    pub was: Option<String>,
    /// Platform symbol drawn on the stage.
    pub symbol: String,
    /// Optional badge (e.g. `"NEW"`).
    pub badge: Option<String>,
}

/// A product card; `on_open` fires for the stage, `on_add` for the quick-add button.
pub fn product_card<'a>(
    cx: &'a mut UiContext<'_>,
    product: &Product,
    favorite: Signal<bool>,
    theme: Theme,
    on_open: impl Fn() + 'static,
    on_add: impl Fn() + 'static,
) -> NodeBuilder<'a> {
    let p = product.clone();
    cx.vstack(move |cx| {
        let symbol = p.symbol.clone();
        let stage_label = format!("{}, view details", p.title);
        cx.zstack(move |cx| {
            cx.vstack(move |cx| {
                Icon::system(symbol, 64.0, theme.ink).mount(cx);
            })
            .a11y_label(stage_label)
            .a11y_role(A11yRole::Button)
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0))
            .touch_feedback(theme)
            .on_tap(on_open);
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    Icon::system("heart", 20.0, theme.ink_muted).mount(cx).reactive(move |p| p.set_hidden(favorite.get()));
                    Icon::system("heart.fill", 20.0, theme.danger).mount(cx).reactive(move |p| p.set_hidden(!favorite.get()));
                })
                .a11y_label("Favorite")
                .a11y_role(A11yRole::Button)
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .width(Dimension::Px(theme.min_hit))
                .height(Dimension::Px(theme.min_hit))
                .haptic(HapticStyle::Light)
                .on_tap(move || favorite.update(|f| *f = !*f));
            })
            .justify_content(Justify::End)
            .align_self(Align::Start)
            .width(Dimension::Percent(100.0));
        })
        .background(theme.stage)
        .corner_radius(theme.radius_card)
        .width(Dimension::Percent(100.0))
        .aspect_ratio(1.0);
        if let Some(badge) = p.badge.clone() {
            cx.text(badge)
                .text_style(TextStyle::caption(theme).weight(800).color(theme.chip_ink))
                .padding(Insets::symmetric(2.0, theme.s))
                .background(theme.chip_bg)
                .corner_radius(theme.radius_pill.min(6.0))
                .align_self(Align::Start);
        }
        cx.text(p.brand.clone()).text_style(TextStyle::caption(theme).weight(700));
        cx.text(p.title.clone()).text_style(TextStyle::body(theme).weight(700));
        let title = p.title.clone();
        cx.hstack(move |cx| {
            sale_price(cx, &p.price, p.was.as_deref(), TextStyle::title(theme), theme)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            cx.vstack(|cx| {
                Icon::system("plus", 16.0, theme.accent_ink).weight(700).mount(cx);
            })
            .a11y_label(format!("Add {title} to bag"))
            .a11y_role(A11yRole::Button)
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .width(Dimension::Px(theme.min_hit))
            .height(Dimension::Px(theme.min_hit))
            .corner_radius(theme.min_hit / 2.0)
            .background(theme.accent)
            .flex_shrink(0.0)
            .haptic(HapticStyle::Medium)
            .touch_feedback(theme)
            .on_tap(on_add);
        })
        .align_items(Align::Center)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
    })
    .gap(theme.s)
    .padding(Theme::inset(theme.s))
    .background(theme.surface_elevated)
    .border(theme.hairline_width, theme.hairline)
    .corner_radius(theme.radius_card)
    .width(Dimension::Percent(100.0))
    .min_width(Dimension::Px(0.0))
}
