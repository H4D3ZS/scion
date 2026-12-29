use scion::prelude::*;

const FRUIT: [&str; 8] = ["Mango", "Banana", "Calamansi", "Durian", "Guava", "Papaya", "Pomelo", "Rambutan"];

/// Fruit search.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let query = cx.use_state(String::new());
    let found = cx.use_derived(move || {
        let needle = query.get().trim().to_lowercase();
        FRUIT.iter().copied().filter(|name| name.to_lowercase().contains(&needle)).collect::<Vec<_>>()
    });
    cx.vstack(move |cx| {
        app_bar(cx, "Fruit", theme);
        cx.text_input(query)
            .placeholder("Search")
            .a11y_label("Search fruit")
            .test_id("query")
            .min_height(theme.min_hit)
            .width(Dimension::Percent(100.0));
        cx.reactive_text(move || format!("{} results", found.with(Vec::len)))
            .test_id("count")
            .text_style(TextStyle::caption(theme));
        cx.text("No matches")
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(!found.with(Vec::is_empty)));
        for (i, _) in FRUIT.iter().enumerate() {
            cx.reactive_text(move || found.with(|names| names.get(i).copied().unwrap_or_default().to_string()))
                .text_style(TextStyle::body(theme))
                .reactive(move |patch| patch.set_hidden(found.with(Vec::len) <= i));
        }
    })
    .gap(theme.s)
    .width(Dimension::Percent(100.0))
}
