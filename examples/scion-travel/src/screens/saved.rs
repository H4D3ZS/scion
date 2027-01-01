//! Screens 13–15: everything saved, the traveller's own lists, and one list.

use scion::prelude::*;

use crate::data::{PlaceKind, PlaceRef};
use crate::domain::saved::{LONGEST_LIST_NAME, grouped};
use crate::media::of_place;
use crate::routes::Route;
use crate::ui::{App, card, live, nothing_here, photo, place_row, section_heading};

use super::{Head, action};

/// 13 — everything saved, grouped by what it is, each row swipeable away.
pub fn saved(cx: &mut UiContext<'_>, app: App) {
    let router = app.router;
    let actions = vec![action("list.bullet.rectangle", "Your lists", move || router.push(Route::Lists))];
    super::root(cx, app, "Saved", actions, move |cx| {
        live(cx, app, move |cx| saved_places(cx, app));
    });
}

fn saved_places(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let groups = grouped(&store.saved());
    if groups.is_empty() {
        nothing_here(
            cx,
            "bookmark",
            "Nothing saved yet",
            "Tap the bookmark on any country, city or sight and it turns up here.",
            theme,
            Some(("Look around", Box::new(move || router.switch_tab(0)))),
        );
        return;
    }
    for (kind, places) in groups {
        let heading = match kind {
            PlaceKind::Country => "Countries",
            PlaceKind::City => "Cities",
            PlaceKind::Attraction => "Sights",
        };
        section_heading(cx, heading, theme, None);
        ResponsiveGrid::with_min_width(300.0).gap(theme.s).mount(cx, move |cx| {
            for place in places {
                saved_row(cx, app, place);
            }
        });
    }
}

/// One saved place, with a swipe that files it or takes it off. Taking it off can be taken back.
fn saved_row(cx: &mut UiContext<'_>, app: App, place: PlaceRef) {
    let (theme, store) = (app.theme, app.store);
    let (name, _) = store.describe(place);
    let line = match place.kind {
        PlaceKind::Country => store.country(place.id).map(|country| country.tagline),
        PlaceKind::City => store.city(place.id).map(|city| city.tagline),
        PlaceKind::Attraction => store.attraction(place.id).map(|sight| sight.tagline),
    };
    let actions = vec![
        SwipeAction::new("File", "folder", theme.info, move || app.filing.set(Some(place))),
        SwipeAction::delete(theme, move || {
            store.unsave(place);
            app.can_undo(format!("{name} removed"), move || {
                store.toggle_saved(place);
            });
        }),
    ];
    swipe_action_row(cx, actions, theme, move |cx| {
        cx.vstack(move |cx| place_row(cx, app, "saved", place, line.unwrap_or_default(), None))
            .background(theme.surface)
            .width(Dimension::Percent(100.0));
    })
    .corner_radius(0.0);
}

/// The name of a list, under the one rule for it, whether it is being given or changed.
fn list_name(cx: &UiContext<'_>, initial: &str) -> Field {
    Field::new(
        cx,
        initial,
        vec![Rule::required("A list needs a name"), Rule::max_len(LONGEST_LIST_NAME, "Too long for a list")],
    )
}

/// 14 — the traveller's own lists: start one, open it, throw it away.
pub fn lists(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let naming = cx.create_signal(false);
    let fresh = list_name(cx, "");
    let form = Form::new(cx, vec![fresh]);
    let actions = vec![action("plus", "Start a list", move || naming.set(true))];
    super::pushed_with(cx, app, "Lists", actions, move |cx| super::reading(cx, theme, move |cx| {
        live(cx, app, move |cx| {
            let all = store.lists();
            if all.is_empty() {
                nothing_here(
                    cx,
                    "list.bullet.rectangle",
                    "No lists yet",
                    "A list is somewhere to put places that belong together: a winter, a coast, a honeymoon.",
                    theme,
                    Some(("Start one", Box::new(move || naming.set(true)))),
                );
                return;
            }
            for list in all {
                let (id, name) = (list.id, list.name.clone());
                let places = match list.places.len() {
                    0 => "Empty".to_string(),
                    1 => "1 place".to_string(),
                    n => format!("{n} places"),
                };
                let picture = list.places.first().map_or_else(|| crate::media::picture("c01"), |place| of_place(*place));
                let actions = vec![SwipeAction::delete(theme, move || {
                    let gone = list.clone();
                    store.delete_list(id);
                    app.can_undo(format!("{} deleted", gone.name), move || store.keep_list(gone.clone()));
                })];
                let spoken = format!("{name}, {places}");
                swipe_action_row(cx, actions, theme, move |cx| {
                    crate::ui::thumb_row(cx, app, picture, None, name, places, None)
                        .background(theme.surface)
                        .a11y_group()
                        .a11y_label(spoken)
                        .a11y_role(A11yRole::Button)
                        .interactive_press()
                        .on_tap(move || router.push(Route::ListDetail(id)));
                })
                .corner_radius(0.0);
            }
        });
    }));
    BottomSheet::new(theme).title("A new list").detents(vec![0.4, 0.75]).mount_native(cx, naming, move |cx| {
        super::say_what_was_lost(cx, theme, &[fresh]);
        fresh.mount(cx, "Name", "Next spring", theme);
        button(cx, "Create", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !form.submit() {
                return;
            }
            let id = store.add_list(fresh.value.get());
            fresh.reset("");
            naming.set(false);
            app.confirm(StatusKind::Success, "List created");
            router.push(Route::ListDetail(id));
        });
    });
}

/// 15 — one list: its cover, its places in the traveller's own order, and a rename.
pub fn list_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let renaming = cx.create_signal(false);
    let name = list_name(cx, &store.list(id).map_or_else(String::new, |list| list.name));
    let form = Form::new(cx, vec![name]);
    // Its cover and its name are at its head, which is built again when one of them changes.
    let head = move || store.list(id).map(|list| (list.name, list.places.first().map(|p| (p.kind, p.id)), list.places.len()));
    super::keyed(cx, head, move |cx, head| {
        let Some((title, cover, count)) = head.clone() else {
            super::missing(cx, app, "list");
            return;
        };
        let over = match count {
            0 => "Empty".to_string(),
            1 => "1 place".to_string(),
            n => format!("{n} places"),
        };
        let picture = cover.map_or_else(|| crate::media::picture("c01"), |(kind, id)| of_place(PlaceRef::new(kind, id)));
        let head = Head { picture, over, title, line: String::new() };
        let actions = move || vec![action("pencil", "Rename", move || renaming.set(true))];
        super::hero_page(cx, app, Route::ListDetail(id), head, actions, move |cx| {
            super::column(cx, theme, move |cx| {
                live(cx, app, move |cx| list_places(cx, app, id));
            });
        });
    });
    BottomSheet::new(theme).title("Rename the list").detents(vec![0.4, 0.75]).mount_native(cx, renaming, move |cx| {
        name.mount(cx, "Name", "Next spring", theme);
        button(cx, "Save", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !form.submit() {
                return;
            }
            store.rename_list(id, name.value.get());
            renaming.set(false);
            app.confirm(StatusKind::Success, "Renamed");
        });
    });
}

/// The places of a list in their order, with the controls that change it.
fn list_places(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(list) = store.list(id) else { return };
    if list.places.is_empty() {
        nothing_here(
            cx,
            "tray",
            "Nothing in it",
            "Open a place and choose \u{201c}Add to a list\u{201d}.",
            theme,
            Some(("Look around", Box::new(move || app.router.switch_tab(0)))),
        );
        return;
    }
    let last = list.places.len() - 1;
    super::reading(cx, theme, move |cx| {
        for (index, place) in list.places.into_iter().enumerate() {
            let (name, what) = store.describe(place);
            let picture = of_place(place);
            let spoken = format!("{name}, {what}, {} of {}", index + 1, last + 1);
            let fit = Fit::of(cx.viewport()).in_card(theme);
            let title = crate::ui::fills(fit, TextStyle::body(theme).weight(600), &name);
            let under = !fit.beside(theme.s, &[56.0, fit.word(&name, title).max(96.0), 3.0 * theme.min_hit]);
            card(cx, theme, move |cx| {
                cx.hstack(move |cx| {
                    cx.hstack(move |cx| {
                        cx.zstack(move |cx| {
                            photo(cx, picture).a11y_hidden(true);
                        })
                        .width(Dimension::Px(56.0))
                        .height(Dimension::Px(56.0))
                        .flex_shrink(0.0)
                        .corner_radius(14.0)
                        .background(picture.dark);
                        cx.vstack(move |cx| {
                            cx.text(name).text_style(title).max_lines(2);
                            cx.text(what).text_style(TextStyle::label(theme).weight(400).color(theme.ink_secondary)).max_lines(1);
                        })
                        .gap(2.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    })
                    .flex_wrap(under)
                    .gap(theme.m)
                    .align_items(Align::Center)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0))
                    .width(if under { Dimension::Percent(100.0) } else { Dimension::Auto })
                    .a11y_label(spoken)
                    .a11y_group()
                    .a11y_role(A11yRole::Button)
                    .on_tap(move || app.router.push(App::route_of(place)));
                    cx.hstack(move |cx| {
                        for (symbol, says, by, is_end) in [("chevron.up", "Move up", -1, index == 0), ("chevron.down", "Move down", 1, index == last)] {
                            icon_button(cx, symbol, says, theme.ink_secondary, theme)
                                .haptic(HapticStyle::Selection)
                                .reactive(move |patch| {
                                    patch.set_a11y_disabled(is_end);
                                    patch.set_opacity(if is_end { 0.3 } else { 1.0 });
                                })
                                .on_tap(move || store.move_in_list(id, index, by));
                        }
                        icon_button(cx, "minus.circle", "Remove", theme.danger, theme).on_tap(move || {
                            store.remove_from_list(id, place);
                            let (name, _) = store.describe(place);
                            app.can_undo(format!("{name} taken off"), move || store.put_back_in_list(id, place, index));
                        });
                    });
                })
                .flex_wrap(under)
                .gap(theme.s)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
            })
            .padding(Theme::inset(theme.m));
        }
    });
}

/// The sheet that files a place into one of the traveller's lists.
///
/// Mounted once over the whole application, because the control that opens it is on several
/// screens and a sheet per screen would be several sheets.
pub fn filing_sheet(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let filing = app.filing;
    let open = cx.create_signal(false);
    // The sheet's own visibility follows which place is being filed, and a finger that closes it ends the filing.
    cx.use_effect(move || {
        open.set_if_changed(filing.get().is_some());
    });
    cx.use_effect(move || {
        if !open.get() && filing.get_untracked().is_some() {
            filing.set(None);
        }
    });

    BottomSheet::new(theme).title("Add to a list").detents(vec![0.5, 0.9]).mount_native(cx, open, move |cx| {
        cx.dynamic(
            ContainerKind::VStack,
            move || (filing.get().map(|p| (p.kind, p.id)), store.revision()),
            move |cx, _| {
                let place = filing.get_untracked();
                let lists = store.lists();
                cx.vstack(move |cx| {
                    let Some(place) = place else { return };
                    let (name, _) = store.describe(place);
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
                            .icon(if already { "checkmark.circle.fill" } else { "plus.circle" })
                            .subtitle(match list.places.len() {
                                _ if already => "It is in there".to_string(),
                                0 => "Nothing in it yet".to_string(),
                                1 => "1 place".to_string(),
                                places => format!("{places} places"),
                            })
                            // A touch files the place and leads nowhere.
                            .chevron(false)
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
    });
}
