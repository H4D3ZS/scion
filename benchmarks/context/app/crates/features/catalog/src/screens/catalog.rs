use scion::prelude::*;

/// Products beside the details on a tablet. On a phone the details take the place of the list.
pub fn catalog_screen<'a>(cx: &'a mut UiContext<'_>, products: &[(&str, &str)], theme: Theme) -> NodeBuilder<'a> {
    let products: Vec<(String, String)> = products.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
    let names: Vec<String> = products.iter().map(|(name, _)| name.clone()).collect();
    let chosen = cx.use_state(None::<usize>);
    let wide = cx.viewport().size_class() == SizeClass::Expanded;
    cx.vstack(move |cx| {
        MasterDetail::new(theme).mount(
            cx,
            move |cx| {
                cx.vstack(move |cx| {
                    app_bar(cx, "Products", theme);
                    for (i, name) in names.into_iter().enumerate() {
                        list_row(cx, "bag", name, theme).test_id(format!("product-{i}")).on_tap(move || chosen.set(Some(i)));
                    }
                })
                .test_id("list")
                .reactive(move |patch| patch.set_hidden(!wide && chosen.get().is_some()));
            },
            move |cx| {
                cx.vstack(move |cx| {
                    if !wide {
                        app_bar_with_back(cx, "Product", theme, move || chosen.set(None));
                    }
                    cx.reactive_text(move || chosen.get().and_then(|i| products.get(i).map(|(_, about)| about.clone())).unwrap_or_else(|| "Choose a product".into()))
                        .text_style(TextStyle::body(theme));
                })
                .test_id("detail")
                .reactive(move |patch| patch.set_hidden(!wide && chosen.get().is_none()));
            },
        );
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
