use scion::prelude::*;

const CATEGORIES: [&str; 4] = ["All", "Shoes", "Home", "Books"];

/// Products of `(name, category, dollars)`, filtered in a sheet.
pub fn filters_screen<'a>(cx: &'a mut UiContext<'_>, products: &[(&str, &str, i64)], theme: Theme) -> NodeBuilder<'a> {
    let products: Vec<(String, String, i64)> = products.iter().map(|(n, c, p)| ((*n).into(), (*c).into(), *p)).collect();
    let open = cx.use_state(false);
    let most = cx.use_state(200.0f32);
    let category = cx.use_state(0usize);
    let shown = cx.use_derived(move || {
        let wanted = CATEGORIES[category.get()];
        let most = most.get().round() as i64;
        products
            .iter()
            .filter(|(_, c, price)| (wanted == "All" || c == wanted) && *price <= most)
            .map(|(name, _, price)| format!("{name}, ${price}"))
            .collect::<Vec<_>>()
    });
    cx.vstack(move |cx| {
        app_bar(cx, "Products", theme);
        button(cx, "Filter", ButtonVariant::Secondary, theme).test_id("filter").on_tap(move || open.set(true));
        VirtualList::builder(move || shown.with(Vec::len), 52.0).build(cx, move |cx, index| {
            cx.reactive_text(move || shown.with(|all| all.get(index.get()).cloned().unwrap_or_default()))
                .text_style(TextStyle::body(theme));
        });
        BottomSheet::new(theme).title("Filter").mount(cx, open, move |cx| {
            cx.reactive_text(move || format!("Up to ${}", most.get().round() as i64)).text_style(TextStyle::label(theme));
            cx.slider(most, 0.0..=200.0).step(10.0).a11y_label("Highest price").test_id("price");
            select_picker(cx, "Category", &CATEGORIES, category, theme);
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
