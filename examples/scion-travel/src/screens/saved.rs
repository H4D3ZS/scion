//! Screens 13–15: everything saved, the traveller's own lists, and one list.

use scion::prelude::*;

use crate::data::{PlaceKind, PlaceRef};
use crate::domain::saved::{LONGEST_LIST_NAME, grouped};
use crate::routes::Route;
use crate::ui::{App, nothing_here, plate, section_heading};

/// 13 — everything saved, grouped by what it is, each row swipeable away.
pub fn saved(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let groups = grouped(&store.saved());
    let lists = store.lists().len();

    super::root(cx, app, "Saved", move |cx| {
        if groups.is_empty() {
            nothing_here(
                cx,
                "bookmark",
                "Nothing saved yet",
                "Tap the bookmark on any country, city or place and it turns up here.",
                theme,
                Some(("Find somewhere", Box::new(move || router.switch_tab(0)))),
            );
            return;
        }
        ListRow::new("Your lists", theme)
            .icon("list.bullet.rectangle")
            .subtitle(match lists {
                0 => "None yet".to_string(),
                1 => "1 list".to_string(),
                n => format!("{n} lists"),
            })
            .mount(cx, move || router.push(Route::Lists));

        for (kind, places) in groups {
            let heading = match kind {
                PlaceKind::Country => "COUNTRIES",
                PlaceKind::City => "CITIES",
                PlaceKind::Attraction => "PLACES",
            };
            section_heading(cx, heading, theme, None);
            ResponsiveGrid::with_min_width(280.0).gap(theme.m).mount(cx, move |cx| {
                for place in places {
                    saved_row(cx, app, place);
                }
            });
        }
    });
}

/// One saved place: a plate, its name, what it is, and a swipe that removes it.
fn saved_row(cx: &mut UiContext<'_>, app: App, place: PlaceRef) {
    let (theme, store) = (app.theme, app.store);
    let (name, what, seed) = store.describe(place);
    let gone = name.clone();
    let alt = name.clone();
    let spoken = format!("{name}, {what}");
    let actions = vec![
        SwipeAction::new("File", "folder", theme.info, move || app.filing.set(Some(place))),
        SwipeAction::delete(theme, move || {
            store.unsave(place);
            app.confirm(StatusKind::Info, format!("{gone} removed"));
        }),
    ];
    swipe_action_row(cx, actions, theme, move |cx| {
        cx.hstack(move |cx| {
            cx.zstack(move |cx| {
                plate(cx, seed, &alt, theme).a11y_hidden(true);
            })
            .width(Dimension::Px(64.0))
            .height(Dimension::Px(64.0))
            .flex_shrink(0.0)
            .corner_radius(theme.radius_card)
            .background(theme.stage);
            cx.vstack(move |cx| {
                cx.text(name.clone()).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
                cx.text(what).text_style(TextStyle::caption(theme).color(theme.ink_secondary)).max_lines(1);
            })
            .gap(2.0)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
            Icon::system(chevron_forward(cx.viewport()), 14.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
        })
        .gap(theme.m)
        .align_items(Align::Center)
        .padding(Theme::inset_vh(theme.s, theme.m))
        .min_height(Dimension::Px(80.0))
        .width(Dimension::Percent(100.0))
        .background(theme.surface_elevated)
        .corner_radius(theme.radius_card)
        .a11y_group()
        .a11y_label(spoken)
        .a11y_role(A11yRole::Button)
        .interactive_press()
        .on_tap(move || app.open(place));
    });
}

/// The name of a list, under the one rule for it, whether it is being given or changed.
fn list_name(cx: &UiContext<'_>, initial: &str) -> Field {
    Field::new(
        cx,
        initial,
        vec![Rule::required("A list needs a name"), Rule::max_len(LONGEST_LIST_NAME, "Too long for a list")],
    )
}

/// 14 — the traveller's own lists: start one, rename it, throw it away.
pub fn lists(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let all = store.lists();
    let naming = cx.create_signal(false);
    let fresh = list_name(cx, "");
    let form = Form::new(cx, vec![fresh]);

    super::pushed(cx, app, "Lists", move |cx| {
        button(cx, "Start a list", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .on_tap(move || naming.set(true));
        if all.is_empty() {
            nothing_here(
                cx,
                "list.bullet.rectangle",
                "No lists yet",
                "A list is somewhere to put places that belong together: a winter, a coast, a honeymoon.",
                theme,
                None,
            );
        } else {
            for list in all {
                let (id, name) = (list.id, list.name.clone());
                let count = list.places.len();
                let gone = name.clone();
                let actions = vec![SwipeAction::delete(theme, move || {
                    store.delete_list(id);
                    app.confirm(StatusKind::Info, format!("{gone} deleted"));
                })];
                swipe_action_row(cx, actions, theme, move |cx| {
                    ListRow::new(name, theme)
                        .icon("list.bullet")
                        .subtitle(match count {
                            0 => "Empty".to_string(),
                            1 => "1 place".to_string(),
                            n => format!("{n} places"),
                        })
                        .mount(cx, move || router.push(Route::ListDetail(id)));
                });
            }
        }

        BottomSheet::new(theme).title("A new list").detents(vec![0.4, 0.75]).mount(cx, naming, move |cx| {
            fresh.mount(cx, "Name", "Next spring", theme);
            button(cx, "Create", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(
                move || {
                    if !form.submit() {
                        return;
                    }
                    let id = store.add_list(fresh.value.get());
                    fresh.reset("");
                    naming.set(false);
                    app.confirm(StatusKind::Success, "List created");
                    router.push(Route::ListDetail(id));
                },
            );
        });
    });
}

/// 15 — one list: its cover, its places in the traveller's own order, and a rename.
pub fn list_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(list) = store.list(id) else {
        super::missing(cx, app, "list");
        return;
    };
    let places = list.places.clone();
    let count = places.len();
    let cover = places.first().map_or(500 + id, |p| store.describe(*p).2);
    let name = list_name(cx, &list.name);
    let form = Form::new(cx, vec![name]);
    let heading = list.name.clone();
    let title = heading.clone();
    let height = crate::ui::stage_height(cx, theme, 240.0, &title, &[]);

    super::immersive(
        cx,
        app,
        |_| {},
        move |cx| {
            crate::ui::hero(cx, cover, &title, height, theme, move |cx| {
                crate::ui::eyebrow(
                    cx,
                    match count {
                        0 => "Empty".to_string(),
                        1 => "1 place".to_string(),
                        n => format!("{n} places"),
                    },
                    theme,
                );
                crate::ui::hero_title(cx, heading.clone(), theme);
            });
            super::column(cx, theme, move |cx| {
                card(cx, theme, move |cx| {
                    name.mount(cx, "Name", "Next spring", theme);
                    button(cx, "Rename", ButtonVariant::Secondary, theme)
                        .width(Dimension::Percent(100.0))
                        .on_tap(move || {
                            if !form.submit() {
                                return;
                            }
                            store.rename_list(id, name.value.get());
                            app.confirm(StatusKind::Success, "Renamed");
                        });
                });
                if places.is_empty() {
                    nothing_here(
                        cx,
                        "tray",
                        "Nothing in it",
                        "Open a place and choose \u{201c}Add to a list\u{201d}.",
                        theme,
                        None,
                    );
                    return;
                }
                section_heading(cx, "IN ORDER", theme, None);
                let last = places.len() - 1;
                for (index, place) in places.into_iter().enumerate() {
                    let (place_name, what, seed) = store.describe(place);
                    let alt = place_name.clone();
                    let spoken = format!("{place_name}, {what}, {} of {}", index + 1, last + 1);
                    cx.hstack(move |cx| {
                        cx.zstack(move |cx| {
                            plate(cx, seed, &alt, theme).a11y_hidden(true);
                        })
                        .width(Dimension::Px(56.0))
                        .height(Dimension::Px(56.0))
                        .flex_shrink(0.0)
                        .corner_radius(theme.radius_card)
                        .background(theme.stage);
                        cx.vstack(move |cx| {
                            cx.text(place_name).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
                            cx.text(what)
                                .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                                .max_lines(1);
                        })
                        .gap(2.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                        .min_height(Dimension::Px(theme.min_hit))
                        .justify_content(Justify::Center)
                        .a11y_label(spoken)
                        .a11y_group()
                        .a11y_role(A11yRole::Button)
                        .on_tap(move || app.open(place));
                        super::media_button(cx, "chevron.up", "Move up", theme, move || {
                            store.move_in_list(id, index, -1);
                        })
                        .opacity(if index == 0 { 0.35 } else { 1.0 });
                        super::media_button(cx, "chevron.down", "Move down", theme, move || {
                            store.move_in_list(id, index, 1);
                        })
                        .opacity(if index == last { 0.35 } else { 1.0 });
                        super::media_button(cx, "minus.circle", "Remove", theme, move || {
                            store.remove_from_list(id, place);
                        });
                    })
                    .gap(theme.s)
                    .align_items(Align::Center)
                    .padding(Theme::inset_vh(theme.s, theme.s))
                    .width(Dimension::Percent(100.0))
                    .corner_radius(theme.radius_card)
                    .background(theme.surface_elevated);
                }
            });
        },
    );
}

/// The sheet that files a place into one of the traveller's lists.
///
/// Mounted once over the whole application, because the control that opens it is on several
/// screens and a sheet per screen would be several sheets.
pub fn filing_sheet(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let filing = app.filing;
    let open = cx.create_signal(false);
    // The sheet's own visibility follows which place is being filed.
    cx.view(|_| {})
        .height(Dimension::Px(0.0))
        .a11y_hidden(true)
        .reactive(move |_| open.set(filing.get().is_some()));

    BottomSheet::new(theme).title("Add to a list").detents(vec![0.4, 0.8]).mount(cx, open, move |cx| {
        cx.dynamic(
            ContainerKind::VStack,
            move || (filing.get().map(|p| (p.kind, p.id)), store.revision()),
            move |cx, _| {
                let place = filing.get_untracked();
                let lists = store.lists();
                cx.vstack(move |cx| {
                    let Some(place) = place else { return };
                    let (name, _, _) = store.describe(place);
                    cx.text(format!("Where does {name} go?"))
                        .text_style(TextStyle::body(theme).color(theme.ink_secondary))
                        .max_lines(2);
                    if lists.is_empty() {
                        cx.text("You have no lists yet.")
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        return;
                    }
                    for list in lists {
                        let (id, label) = (list.id, list.name.clone());
                        let already = list.places.contains(&place);
                        ListRow::new(label.clone(), theme)
                            .icon(if already { "checkmark.circle.fill" } else { "list.bullet" })
                            .subtitle(if already { "Already in it" } else { "Tap to add" })
                            .mount(cx, move || {
                                if already {
                                    app.toasts.show(StatusKind::Info, format!("Already in {label}"));
                                } else {
                                    store.add_to_list(id, place);
                                    app.confirm(StatusKind::Success, format!("Added to {label}"));
                                }
                                filing.set(None);
                            });
                    }
                })
                .gap(theme.s)
                .width(Dimension::Percent(100.0))
            },
        )
        .width(Dimension::Percent(100.0));
        button(cx, "Done", ButtonVariant::Secondary, theme)
            .width(Dimension::Percent(100.0))
            .on_tap(move || filing.set(None));
    });
}
