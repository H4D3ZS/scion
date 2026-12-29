//! Two tabs: a city list with a detail view, and favourites.

#![deny(unsafe_code)]

use scion::prelude::*;

/// Constructs the root UI tree.
pub fn build_app(rt: &mut Runtime) {
    let theme = design_tokens::theme(rt.viewport().dark_mode);
    rt.build(move |cx| {
        let tab = cx.use_state(0usize);
        let favourites = cx.use_state(Vec::<String>::new());
        PageScaffold::new(theme).mount_with_footer(
            cx,
            move |cx| {
                feature_home::home_screen(cx, theme, favourites)
                    .reactive(move |patch| patch.set_hidden(tab.get() != 0));
                cx.vstack(move |cx| {
                    app_bar(cx, "Saved", theme);
                    cx.reactive_text(move || {
                        favourites.with(|f| if f.is_empty() { "Nothing saved".to_string() } else { f.join(", ") })
                    })
                    .text_style(TextStyle::body(theme));
                })
                .gap(theme.m)
                .width(Dimension::Percent(100.0))
                .reactive(move |patch| patch.set_hidden(tab.get() != 1));
            },
            move |cx| {
                tab_dock(
                    cx,
                    &[("map.fill", "Cities"), ("heart.fill", "Favourites")],
                    theme,
                    move |i| tab.get() == i,
                    move |i| tab.set(i),
                );
            },
        );
    });
}
