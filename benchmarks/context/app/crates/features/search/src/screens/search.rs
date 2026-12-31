use scion::prelude::*;

/// Filters `products` 300 ms after the last key.
pub fn search_screen<'a>(cx: &'a mut UiContext<'_>, products: &[&str], theme: Theme) -> NodeBuilder<'a> {
    let products: Vec<String> = products.iter().map(|p| (*p).to_string()).collect();
    let typed = cx.use_state(String::new());
    let query = cx.use_state(String::new());
    cx.use_effect(move || {
        let text = typed.get();
        after_ms(300, move || {
            if typed.get_untracked() == text {
                query.set(text);
            }
        });
    });
    let found = cx.use_derived(move || {
        let query = query.get().trim().to_lowercase();
        products.iter().filter(|p| p.to_lowercase().contains(&query)).cloned().collect::<Vec<_>>()
    });
    cx.vstack(move |cx| {
        app_bar(cx, "Products", theme);
        SearchBar::new("Search products", theme).show_cancel(false).mount_native(cx, typed, || {}).test_id("search");
        cx.vstack(move |cx| {
            empty_state(cx, "magnifyingglass", "Nothing found", "Try another word.", theme, |_| {});
        })
        .test_id("nothing")
        .reactive(move |patch| patch.set_hidden(found.with(|all| !all.is_empty())));
        VirtualList::builder(move || found.with(Vec::len), 52.0).build(cx, move |cx, index| {
            cx.reactive_text(move || found.with(|all| all.get(index.get()).cloned().unwrap_or_default()))
                .text_style(TextStyle::body(theme));
        });
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
