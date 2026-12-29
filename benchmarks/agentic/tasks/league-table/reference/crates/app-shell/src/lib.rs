//! The shell of `app`: the page scaffold and the dock with the two tabs.

#![deny(unsafe_code)]

use scion::prelude::*;

/// Constructs the root UI tree: `PageScaffold` + `TabDock` around the feature screens.
pub fn build_app(rt: &mut Runtime) {
    let theme = design_tokens::theme(rt.viewport().dark_mode);
    rt.build(move |cx| {
        let active_tab = cx.use_state(0usize);
        let scores: feature_home::league::Scores =
            std::array::from_fn(|_| std::array::from_fn(|_| cx.use_state(String::new())));
        PageScaffold::new(theme).mount_with_footer(
            cx,
            move |cx| {
                feature_home::home_screen(cx, theme, scores)
                    .reactive(move |patch| patch.set_hidden(active_tab.get() != 0));
                feature_home::table_screen(cx, theme, scores)
                    .reactive(move |patch| patch.set_hidden(active_tab.get() != 1));
            },
            move |cx| {
                tab_dock(
                    cx,
                    &[("pencil", "Results"), ("list.number", "Table")],
                    theme,
                    move |i| active_tab.get() == i,
                    move |i| active_tab.set(i),
                );
            },
        );
    });
}
