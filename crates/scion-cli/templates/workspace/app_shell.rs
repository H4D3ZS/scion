//! The shell of `__SCION_APP_NAME__`: the routed screen host and tab dock that compose the feature
//! crates' screens. `scion new feature <name>` adds a crate under `crates/features/` and a tab here.

#![deny(unsafe_code)]

use scion::prelude::*;

/// Symbol and label of each tab, in the order of the dock.
const TABS: &[(&str, &str)] = &[
    ("house.fill", "Home"),
    ("square.grid.2x2.fill", "Explore"),
    ("person.fill", "Profile"),
];

/// Routes of `__SCION_APP_NAME__`. Add detail or modal variants here and push them with
/// `Router::<AppRoute>::from_context(cx).push(...)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppRoute {
    /// Root screen of a bottom-dock tab (by its label in `TABS`).
    Tab(&'static str),
}

impl Route for AppRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Tab(label) => label.to_ascii_lowercase().replace(' ', "-"),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        TABS.iter()
            .find(|(_, label)| label.to_ascii_lowercase().replace(' ', "-") == id)
            .map(|(_, label)| Self::Tab(label))
    }
}

/// Constructs the root UI tree: `RouterHost` + `TabDock` around the feature screens.
pub fn build_app(rt: &mut Runtime) {
    let theme = design_tokens::theme(rt.viewport().dark_mode);
    rt.build(move |cx| {
        let roots: Vec<AppRoute> = TABS.iter().map(|(_, label)| AppRoute::Tab(label)).collect();
        let router = Router::create_with_tabs(cx, roots);
        let active_tab = router.select_tab();
        cx.vstack(move |cx| {
            RouterHost::new(router)
                .above_bar(true)
                .mount(cx, move |cx, route| {
                    PageScaffold::new(theme).mount(cx, move |cx| match route {
                        AppRoute::Tab("Home") => {
                            feature_home::home_screen(cx, theme);
                        }
                        AppRoute::Tab("Explore") => {
                            let filter_tab = cx.use_state(0usize);
                            let query = cx.use_state(String::new());
                            cx.vstack(move |cx| {
                                app_bar(cx, "Explore", theme);
                                search_field(cx, "Search items...", query, theme);
                                segmented_control(cx, &["All", "Featured", "New"], filter_tab, theme);

                                ResponsiveGrid::with_min_width(150.0).gap(theme.m).mount_items(
                                    cx,
                                    &[("Starter Kit", "$0.00"), ("Pro Pack", "$29.00")],
                                    |cx, _, (title, price)| {
                                        ProductCard::new(*title, *price, theme)
                                            .artwork_symbol("sparkles", theme.accent)
                                            .badge("SCION", theme.ink, theme.accent_ink)
                                            .mount(cx, || {}, |_| {}, |_| {});
                                    },
                                );
                            })
                            .gap(theme.m)
                            .width(Dimension::Percent(100.0));
                        }
                        AppRoute::Tab("Profile") => {
                            let alerts_enabled = cx.use_state(true);
                            cx.vstack(move |cx| {
                                app_bar(cx, "Profile", theme);
                                card(cx, theme, move |cx| {
                                    cx.hstack(move |cx| {
                                        avatar(cx, "S", 48.0, theme);
                                        cx.vstack(move |cx| {
                                            cx.text("Scion Developer").text_style(TextStyle::body(theme));
                                            cx.text("100% Safe Rust").text_style(TextStyle::caption(theme));
                                        })
                                        .gap(theme.xs)
                                        .flex_grow(1.0);
                                    })
                                    .align_items(Align::Center)
                                    .gap(theme.m)
                                    .width(Dimension::Percent(100.0));

                                    divider(cx, theme);
                                    toggle_switch(cx, "Push notifications", alerts_enabled, theme);
                                });
                                list_row(cx, "book.fill", "Documentation", theme).on_tap(|| {});
                            })
                            .gap(theme.m)
                            .width(Dimension::Percent(100.0));
                        }
                        _ => {}
                    });
                });

            tab_dock(
                cx,
                TABS,
                theme,
                move |i| active_tab.get() == i,
                move |i| {
                    if router.active_tab() == i && router.can_pop() {
                        router.pop_to_root(true);
                    } else {
                        router.switch_tab(i);
                    }
                },
            );
        })
        .background(theme.surface)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    });
}
