//! Screens 8–11: a country, a city, one thing to see, and a gallery.

use scion::prelude::*;

use crate::data::{PlaceKind, PlaceRef};
use crate::format::{days, duration, entry_price, money, temperature};
use crate::media::{gallery as pictures_of, of_place};
use crate::routes::Route;
use crate::ui::{
    App, ON_MEDIA, card, city_short, fact, in_units, interest_row, live, poster, poster_size, prose, section_heading, sight_row, toggle_saved,
};

use super::map::map_card;
use super::{Action, Head, action};

/// The button that saves a place. What it says is what a touch on it does.
fn save_action(app: App, place: PlaceRef) -> Action {
    let (name, _) = app.store.describe(place);
    let run = move || toggle_saved(app, place);
    if app.store.is_saved(place) {
        action("bookmark.fill", format!("Remove {name} from saved"), run)
    } else {
        action("bookmark", format!("Save {name}"), run)
    }
}

/// 8 — a country: what it is like, the facts a visitor needs, and its cities.
pub fn country(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(country) = store.country(id) else {
        super::missing(cx, app, "country");
        return;
    };
    let place = PlaceRef::new(PlaceKind::Country, id);
    let cities = store.cities_of(id);
    let head = Head {
        picture: of_place(place),
        over: country.region.label().to_string(),
        title: country.name.clone(),
        line: country.tagline.clone(),
    };
    super::hero_page(cx, app, Route::Country(id), head, move || vec![save_action(app, place)], move |cx| {
        super::column(cx, theme, move |cx| in_units(cx, app, move |cx| {
            let (country, cities, unit) = (country.clone(), cities.clone(), app.currency());
            prose(cx, country.summary.clone(), theme);
            interest_row(cx, &country.interests, theme);
            facts(cx, theme, [
                ("text.bubble", "Language", country.language.clone()),
                ("banknote", "Currency", country.currency.clone()),
                ("calendar", "Best in", country.season.label().to_string()),
                ("wallet.pass", "A day", money(country.budget.per_day(), &unit)),
            ]);
            StatusBanner::info(country.visa.clone(), theme).title("Getting in").mount(cx);
            let been = cx.create_signal(store.traveller().visited.contains(&id));
            // The atlas has it.
            cx.never_restores(been);
            cx.use_effect(move || {
                let has_been = been.get();
                if store.traveller().visited.contains(&id) != has_been {
                    store.set_visited(id, has_been);
                    app.warn_if_unsaved();
                }
            });
            card(cx, theme, move |cx| {
                toggle_switch(cx, "I have been here", been, theme);
            })
            .padding(Theme::inset_vh(theme.xs, theme.l));
            section_heading(cx, "Where to go", theme, None);
            let fit = Fit::of(cx.viewport());
            let size = poster_size(cx.viewport(), theme, (260.0, 330.0), cities.iter().map(|city| city.name.as_str()));
            let rail = cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
                for city in &cities {
                    poster(cx, app, "country", PlaceRef::new(PlaceKind::City, city.id), size, city_short(app, city));
                }
            })
            .gap(theme.m);
            edge_to_edge(rail, fit.margin());
        }));
    });
}

/// The facts of a place in one row, between two lines, and in more rows where they need the room.
fn facts<const N: usize>(cx: &mut UiContext<'_>, theme: Theme, all: [(&str, &str, String); N]) {
    divider(cx, theme);
    cx.hstack(move |cx| {
        for (symbol, label, value) in all {
            fact(cx, symbol, label, &value, theme);
        }
    })
    .flex_wrap(true)
    .gap(theme.m)
    .align_items(Align::Start)
    .width(Dimension::Percent(100.0));
    divider(cx, theme);
}

/// 9 — a city, under a picture of it that gives way as the page is scrolled.
pub fn city(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let Some(city) = store.city(id) else {
        super::missing(cx, app, "city");
        return;
    };
    let place = PlaceRef::new(PlaceKind::City, id);
    let sights = store.attractions_of(id);
    let country = store.country(city.country);
    let head =
        Head { picture: of_place(place), over: store.country_name(city.country), title: city.name.clone(), line: city.tagline.clone() };
    let actions = move || {
        vec![
            action("photo.on.rectangle", "All pictures", move || router.present(Route::Gallery(id))),
            save_action(app, place),
        ]
    };
    super::hero_page(cx, app, Route::City(id), head, actions, move |cx| {
        super::column(cx, theme, move |cx| in_units(cx, app, move |cx| {
            let (sights, country, units, unit) = (sights.clone(), country.clone(), store.units(), app.currency());
            prose(cx, city.summary.clone(), theme);
            interest_row(cx, &city.interests, theme);
            facts(cx, theme, [
                ("thermometer.medium", "At its best", temperature(city.warmth, units)),
                ("calendar", "Worth", days(city.ideal_days)),
                ("wallet.pass", "A day", money(city.day_cost, &unit)),
            ]);
            let on_map = sights.clone();
            two_columns(
                cx,
                theme,
                move |cx| {
                    section_heading(cx, "What to see", theme, None);
                    for sight in &sights {
                        sight_row(cx, app, "city", sight);
                    }
                },
                move |cx| {
                    section_heading(cx, "On the map", theme, None);
                    map_card(cx, app, id, &on_map);
                    button(cx, "Plan a journey here", ButtonVariant::Secondary, theme)
                        .width(Dimension::Percent(100.0))
                        .on_tap(move || {
                            app.planning_in.set(Some(id));
                            router.present(Route::JourneyForm(None));
                        });
                },
            );
            if let Some(country) = country {
                let country_place = PlaceRef::new(PlaceKind::Country, country.id);
                section_heading(cx, "The country", theme, None);
                crate::ui::place_row(cx, app, "of", country_place, country.tagline.clone(), Some(crate::ui::country_line(&country)));
            }
        }));
    });
}

/// 10 — one thing to go and see: what it is, what it takes, and what is near it.
pub fn attraction(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let Some(sight) = store.attraction(id) else {
        super::missing(cx, app, "place");
        return;
    };
    let place = PlaceRef::new(PlaceKind::Attraction, id);
    let city = sight.city;
    let nearby: Vec<_> = store.attractions_of(city).into_iter().filter(|a| a.id != id).collect();
    let head = Head {
        picture: of_place(place),
        over: format!("{} in {}", sight.kind, store.city_name(city)),
        title: sight.name.clone(),
        line: sight.tagline.clone(),
    };
    let actions = move || {
        vec![
            action("photo.on.rectangle", "All pictures", move || router.present(Route::Gallery(city))),
            save_action(app, place),
        ]
    };
    super::hero_page(cx, app, Route::Attraction(id), head, actions, move |cx| {
        super::column(cx, theme, move |cx| in_units(cx, app, move |cx| {
            let (sight, nearby, unit) = (sight.clone(), nearby.clone(), app.currency());
            let here = sight.clone();
            two_columns(
                cx,
                theme,
                move |cx| {
                    prose(cx, sight.summary.clone(), theme);
                    interest_row(cx, &sight.interests, theme);
                    facts(cx, theme, [
                        ("clock", "Allow", duration(sight.minutes)),
                        ("ticket", "Entry", entry_price(sight.price, &unit)),
                    ]);
                    key_value_row(cx, "Open", crate::format::hours(&sight.hours), false, theme);
                    tip(cx, sight.tip.clone(), theme);
                    button(cx, "Add to a list", ButtonVariant::Secondary, theme)
                        .width(Dimension::Percent(100.0))
                        .on_tap(move || app.filing.set(Some(place)));
                },
                move |cx| {
                    section_heading(cx, "Where it is", theme, None);
                    map_card(cx, app, city, std::slice::from_ref(&here));
                    if !nearby.is_empty() {
                        section_heading(cx, "Also in this city", theme, None);
                        for other in &nearby {
                            sight_row(cx, app, "nearby", other);
                        }
                    }
                    cx.text("Hours and prices are round figures for this demonstration. Look them up before you go.")
                        .text_style(TextStyle::caption(theme).color(theme.ink_secondary).line_height(1.4));
                },
            );
        }));
    });
}

/// What somebody who has been there would tell you, set apart as a quotation is.
fn tip(cx: &mut UiContext<'_>, text: String, theme: Theme) {
    let style = fills(cx, TextStyle::title(theme).size(20.0).weight(500).family("serif").line_height(1.35), &text);
    cx.hstack(move |cx| {
        cx.view(|_| {}).width(Dimension::Px(3.0)).corner_radius(1.5).background(theme.accent).align_self(Align::Stretch);
        cx.vstack(move |cx| {
            cx.text("Worth knowing").text_style(TextStyle::label(theme).weight(600).color(theme.accent));
            cx.text(text).text_style(style);
        })
        .gap(theme.xs)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .gap(theme.l)
    .padding(Theme::inset_vh(theme.s, 0.0))
    .width(Dimension::Percent(100.0))
    .a11y_group();
}

fn fills(cx: &UiContext<'_>, style: TextStyle, text: &str) -> TextStyle {
    crate::ui::fills(Fit::of(cx.viewport()).within_padding(10.0), style, text)
}

/// 11 — the pictures of a city, one to a page on black, with what is on them and who took them.
pub fn gallery(cx: &mut UiContext<'_>, app: App, id: u32) {
    const DARK: u32 = 0x0000_00FF;
    let (theme, store) = (app.theme, app.store);
    let Some(city) = store.city(id) else {
        super::missing(cx, app, "gallery");
        return;
    };
    let shots = pictures_of(id);
    let count = shots.len();
    let page = cx.create_signal(0usize);
    let never = cx.create_signal(false);
    super::clock_on_picture(cx, app, Route::Gallery(id), never);
    let viewport = cx.viewport();
    let width = viewport.width.max(280.0);
    let fit = Fit::of(viewport).within(viewport.usable_width() - 2.0 * theme.l);
    let names: Vec<String> = shots.iter().map(|shot| store.describe(*shot).0).collect();
    let (title, line) = (TextStyle::title(theme).size(24.0).weight(700).family("serif").color(ON_MEDIA), TextStyle::label(theme).color(0xD6D3_D1FF));
    // What the bar above, the dots and the words below leave of the window.
    let words = shots.iter().zip(&names).map(|(shot, name)| {
        let picture = of_place(*shot);
        fit.height(name, title, 2) + fit.height(picture.shows, line, 4) + fit.height(&picture.credit(), line, 3)
    });
    let words = words.fold(0.0, f32::max);
    let stage = (viewport.usable_height() - 44.0 - 96.0 - words).clamp(140.0, 760.0);
    let city_name = city.name;

    cx.screen(move |cx| {
        cx.zstack(move |cx| {
            cx.vstack(move |cx| {
                cx.view(|_| {}).tag(SAFE_TOP_TAG).width(Dimension::Percent(100.0));
                cx.vstack(move |cx| {
                    cx.reactive_text(move || format!("{} of {count}", page.get() + 1))
                        .text_style(fixed_place(TextStyle::body(theme).weight(600).tabular().color(ON_MEDIA), "4 of 4", 90.0))
                        .a11y_label(format!("Pictures of {city_name}"));
                })
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .height(Dimension::Px(theme.min_hit))
                .width(Dimension::Percent(100.0));
                let slides = shots.clone();
                // The dots are drawn on black, whatever the application is.
                let night = crate::ui::theme_for(true);
                Carousel::new(count, stage, night).gap(0.0).mount(cx, page, move |cx| {
                    for (i, shot) in slides.into_iter().enumerate() {
                        let picture = of_place(shot);
                        cx.zstack(move |cx| {
                            cx.image(picture.source())
                                .content_mode(ContentMode::Contain)
                                .a11y_label(picture.shows)
                                .background(DARK)
                                .width(Dimension::Percent(100.0))
                                .height(Dimension::Percent(100.0));
                        })
                        .width(Dimension::Px(width))
                        .min_width(Dimension::Px(width))
                        .flex_shrink(0.0)
                        .height(Dimension::Percent(100.0))
                        .background(DARK)
                        .a11y_group()
                        .a11y_label(format!("Picture {} of {count}", i + 1));
                    }
                });
                let (named, shown, credited) = (names, shots.clone(), shots);
                cx.vstack(move |cx| {
                    cx.reactive_text(move || named.get(page.get()).cloned().unwrap_or_default()).text_style(title).max_lines(2);
                    cx.reactive_text(move || shown.get(page.get()).map_or_else(String::new, |shot| of_place(*shot).shows.to_string()))
                        .text_style(line.color(ON_MEDIA))
                        .max_lines(4);
                    cx.reactive_text(move || credited.get(page.get()).map_or_else(String::new, |shot| of_place(*shot).credit()))
                        .text_style(line)
                        .max_lines(3);
                })
                .gap(theme.xs)
                .padding(Theme::inset_vh(theme.s, theme.l))
                .width(Dimension::Percent(100.0));
                cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).width(Dimension::Percent(100.0));
            })
            .justify_content(Justify::Center)
            .width(Dimension::Percent(100.0))
            .height(Dimension::Percent(100.0));
            super::over_picture(cx, app, ("xmark", "Close"), Vec::new());
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
        .background(DARK);
    })
    .tag(SAFE_SIDES_TAG)
    .background(DARK)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// The pictures and those who took them, all of them, because that is what most of them ask for.
pub fn credits(cx: &mut UiContext<'_>, app: App) {
    let theme = app.theme;
    super::pushed(cx, app, "Photographs", move |cx| {
        prose(cx, "Every picture here was given away, or may be used where its author is named. Thank you. They were cut and made smaller.", theme);
        live(cx, app, move |cx| {
            for picture in crate::media::PICTURES {
                crate::ui::thumb_row(cx, app, picture, None, picture.shows.to_string(), picture.credit(), None).a11y_group();
            }
        });
    });
}
