use scion::prelude::*;

const CITIES: [(&str, &str); 3] = [
    ("Manila", "Capital of the Philippines"),
    ("Oslo", "Capital of Norway"),
    ("Lima", "Capital of Peru"),
];

/// City list with a detail view.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme, favourites: Signal<Vec<String>>) -> NodeBuilder<'a> {
    let open = cx.use_state(None::<usize>);
    cx.vstack(move |cx| {
        cx.vstack(move |cx| {
            app_bar(cx, "Places", theme);
            for (i, (name, _)) in CITIES.iter().enumerate() {
                list_row(cx, "mappin", *name, theme).on_tap(move || open.set(Some(i)));
            }
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(open.get().is_some()));
        cx.vstack(move |cx| {
            let city = move || open.get().and_then(|i| CITIES.get(i)).copied().unwrap_or_default();
            button(cx, "Back", ButtonVariant::Secondary, theme)
                .test_id("back")
                .on_tap(move || open.set(None));
            cx.reactive_text(move || city().1.to_string()).text_style(TextStyle::title(theme));
            button(cx, "Save", ButtonVariant::Primary, theme)
                .test_id("favourite")
                .on_tap(move || {
                    let name = city().0.to_string();
                    if !favourites.with(|f| f.contains(&name)) {
                        favourites.update(|f| f.push(name));
                    }
                });
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(open.get().is_none()));
    })
    .width(Dimension::Percent(100.0))
}
