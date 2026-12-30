//! Screens 3–7: the editorial home, search, the filter set, one collection, and a comparison.

use scion::prelude::*;

use crate::data::{Budget, City, Interest, PlaceKind, PlaceRef, Region, Season};
use crate::domain::discovery::{self, Filter};
use crate::format::{days, money, temperature};
use crate::routes::Route;
use crate::ui::{
    App, city_card, city_line, editorial_title, eyebrow, hero_meta, hero_title, interest_row, nothing_here,
    prose, rail_card, section_heading,
};

/// 3 — the editorial home, or, once a filter is on, the places it lets through.
pub fn discover(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let unread = store.unread_alerts();
    let sheet_open = cx.create_signal(false);
    // Counts the times the sheet was opened, so its controls start from the filter as it is then:
    // it can have been changed from the search, or left half-changed the last time.
    let openings = cx.create_signal(0u32);

    super::root(cx, app, "Discover", move |cx| {
        // The search entry and the two things that sit beside it.
        cx.hstack(move |cx| {
            cx.hstack(move |cx| {
                Icon::system("magnifyingglass", 16.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
                cx.text("Where to?")
                    .text_style(TextStyle::body(theme).color(theme.ink_secondary))
                    .flex_grow(1.0);
            })
            .gap(theme.s)
            .align_items(Align::Center)
            .padding(Theme::inset_vh(theme.s, theme.m))
            .min_height(Dimension::Px(theme.min_hit))
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0))
            .corner_radius(theme.radius_pill)
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .a11y_group()
            .a11y_label("Search places")
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || router.push(Route::Search));
            super::media_button(cx, "slider.horizontal.3", "Filters", theme, move || {
                openings.update(|n| *n += 1);
                sheet_open.set(true);
            })
            .reactive(move |patch| {
                let on = app.with_filter(Filter::is_active);
                patch.set_background_color(if on { theme.accent_soft } else { theme.surface_elevated });
                patch.set_a11y_state(A11yState::selected(on));
            });
            super::media_button(cx, "bell", "Alerts", theme, move || router.push(Route::Notifications));
        })
        .gap(theme.s)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
        if unread > 0 {
            cx.text(format!("{unread} new alerts"))
                .text_style(TextStyle::caption(theme).weight(700).color(theme.accent))
                .a11y_label(format!("{unread} alerts you have not read"));
        }

        // Only what is under the search row follows the filter. The sheet that sets it is on this
        // screen, and rebuilding the whole of it would take the sheet away mid-tap.
        cx.dynamic(
            ContainerKind::VStack,
            move || app.filter.get(),
            move |cx, filter| {
                let filter = std::rc::Rc::clone(filter);
                cx.vstack(move |cx| {
                    if filter.is_active() {
                        narrowed(cx, app, &filter);
                    } else {
                        editorial(cx, app);
                    }
                })
                .gap(theme.m)
                .width(Dimension::Percent(100.0))
            },
        )
        .width(Dimension::Percent(100.0));

        // The filter sheet itself: detented, so it can be half or nearly full.
        BottomSheet::new(theme).title("Filters").detents(vec![0.55, 0.92]).mount(cx, sheet_open, move |cx| {
            cx.dynamic(
                ContainerKind::VStack,
                move || openings.get(),
                move |cx, _| {
                    cx.vstack(move |cx| filter_controls(cx, app, move || sheet_open.set(false)))
                        .gap(theme.m)
                        .width(Dimension::Percent(100.0))
                },
            )
            .width(Dimension::Percent(100.0));
        });
    });
}

/// The editorial home: a feature, what is trending, the collections, and what is near home.
fn editorial(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let vp = cx.viewport();
    let trending = store.somewhere_new(6);
    let near = store.near_home(6);
    let names = || trending.iter().chain(&near).map(|city| city.name.as_str());
    let (rail, rail_height) = crate::ui::rail_size(vp, theme, (vp.width * 0.74).clamp(220.0, 340.0), names());
    let (strip, _) = crate::ui::rail_size(vp, theme, 240.0, names());
    let collections = store.collections();
    let active = cx.create_signal(0usize);
    let currency = app.currency();
    let units = store.units();

    // The feature: one place, large, with the reason to go in its own words.
    if let Some(city) = store.feature() {
        let place = PlaceRef::new(PlaceKind::City, city.id);
        let (_, _, seed) = store.describe(place);
        let (name, tagline) = (city.name.clone(), city.tagline.clone());
        let line = city_line(&city, &currency, units);
        let spoken = format!("{name}. {tagline}");
        let height = crate::ui::stage_height(cx, theme, 320.0, &name, &[&tagline, &line]);
        cx.vstack(move |cx| {
            crate::ui::hero(cx, seed, &name.clone(), height, theme, move |cx| {
                eyebrow(cx, "The one to book", theme);
                hero_title(cx, name, theme);
                hero_meta(cx, tagline, theme);
                hero_meta(cx, line, theme);
            });
        })
        .width(Dimension::Percent(100.0))
        .corner_radius(theme.radius_card)
        .a11y_group()
        .a11y_label(spoken)
        .a11y_role(A11yRole::Button)
        .interactive_press()
        .on_tap(move || app.open(place));
    }

    // Trending: a snapping carousel, one card a page.
    if !trending.is_empty() {
        section_heading(cx, "SOMEWHERE NEW", theme, None);
        let count = trending.len();
        // From the page's margin to the edge of the window: a card that is cut there says that there is more.
        let margin = Fit::of(vp).margin();
        Carousel::new(count, rail_height, theme)
            .gap(theme.m)
            .mount(cx, active, move |cx| {
                for city in &trending {
                    rail_card(cx, app, city, rail);
                }
            })
            .width(Dimension::Auto)
            .margin(Insets { right: -margin, ..Insets::ZERO });
    }

    // The collections, as an auto-fitting grid.
    if !collections.is_empty() {
        section_heading(cx, "COLLECTIONS", theme, None);
        ResponsiveGrid::with_min_width(220.0).gap(theme.m).mount(cx, move |cx| {
            for set in collections {
                let (id, title, blurb) = (set.id, set.title.clone(), set.blurb.clone());
                let seed = 400 + id;
                let count = set.cities.len();
                let spoken = format!("{title}. {blurb}");
                let height = crate::ui::stage_height(cx, theme, 160.0, &title, &[]).max(160.0);
                cx.zstack(move |cx| {
                    crate::ui::plate(cx, seed, &title.clone(), theme);
                    cx.vstack(move |cx| {
                        eyebrow(cx, format!("{count} places"), theme);
                        cx.text(title)
                            .text_style(
                                TextStyle::title(theme)
                                    .weight(800)
                                    .family("serif")
                                    .color(crate::ui::on_media().1),
                            )
                            .max_lines(2);
                    })
                    .gap(2.0)
                    .align_self(Align::End)
                    .padding(Theme::inset(theme.m))
                    .width(Dimension::Percent(100.0))
                    .background(crate::ui::on_media().0);
                })
                .height(Dimension::Px(height))
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0))
                .justify_content(Justify::End)
                .corner_radius(theme.radius_card)
                .a11y_group()
                .a11y_label(spoken)
                .a11y_role(A11yRole::Button)
                .interactive_press()
                .on_tap(move || router.push(Route::Collection(id)));
            }
        });
    }

    // Near home: a free-scrolling strip, not a carousel. A strip says "there is more sideways"
    // without pretending each card is a page.
    if !near.is_empty() {
        section_heading(
            cx,
            "NEAR YOU",
            theme,
            Some(("Compare", Box::new(move || router.push(Route::Compare)))),
        );
        let margin = Fit::of(vp).margin();
        let near_you = cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
            for city in &near {
                rail_card(cx, app, city, strip);
            }
        })
        .gap(theme.m);
        edge_to_edge(near_you, margin);
    }
}

/// The places a filter lets through, how many there are, and the way back out of it.
fn narrowed(cx: &mut UiContext<'_>, app: App, filter: &Filter) {
    let theme = app.theme;
    let cities = app.store.with(|a| discovery::cities_matching(a, filter));
    let clear = move || app.set_filter(Filter::default());
    if cities.is_empty() {
        nothing_here(
            cx,
            "slider.horizontal.3",
            "Nowhere matches all of that",
            "Ask for less and more of the world comes back.",
            theme,
            Some(("Clear the filter", Box::new(clear))),
        );
        return;
    }
    let heading = match cities.len() {
        1 => "1 CITY MATCHES".to_string(),
        n => format!("{n} CITIES MATCH"),
    };
    section_heading(cx, &heading, theme, Some(("Clear the filter", Box::new(clear))));
    ResponsiveGrid::with_min_width(280.0).gap(theme.m).mount(cx, move |cx| {
        for city in &cities {
            city_card(cx, app, city);
        }
    });
}

/// 4 — search across countries, cities and attractions, with what was searched for before.
pub fn search(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let query = app.query;
    let currency = app.currency();
    let units = store.units();
    // A search is remembered when something it found is opened, not while it is being typed. The
    // keyboard's Search key would be the other moment, and `search_field` has no way to hear it.
    let open = move |route: Route| {
        store.remember_search(&query.get());
        router.push(route);
    };

    super::pushed(cx, app, "Search", move |cx| {
        search_field(cx, "Countries, cities, places", query, theme);
        cx.hstack(move |cx| {
            cx.reactive_text(move || match app.with_filter(Filter::count) {
                0 => "Narrow it down".to_string(),
                1 => "Narrowed by 1 filter".to_string(),
                n => format!("Narrowed by {n} filters"),
            })
            .text_style(TextStyle::label(theme).color(theme.ink_secondary))
            .flex_grow(1.0);
            link_button(cx, "Filters", theme).on_tap(move || router.push(Route::Filters));
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));

        // Only the results follow the box. Rebuilding the whole screen would take the keyboard
        // and the cursor with it.
        cx.dynamic(
            ContainerKind::VStack,
            move || (query.get(), store.revision(), app.filter.get()),
            move |cx, (text, _, filter)| {
                let results = store.with(|a| discovery::search(a, text, filter));
                let narrowed = filter.is_active();
                let recent = store.recent_searches();
                let text = text.clone();
                let currency = currency.clone();
                cx.vstack(move |cx| {
                    if text.trim().is_empty() && !narrowed {
                        if recent.is_empty() {
                            nothing_here(
                                cx,
                                "magnifyingglass",
                                "Look for somewhere",
                                "A country, a city, or a thing to go and see.",
                                theme,
                                None,
                            );
                        } else {
                            section_heading(cx, "RECENTLY", theme, None);
                            for past in recent {
                                let again = past.clone();
                                list_row(cx, "clock.arrow.circlepath", past, theme)
                                    .on_tap(move || query.set(again.clone()));
                            }
                        }
                        return;
                    }
                    if results.is_empty() {
                        nothing_here(
                            cx,
                            "questionmark.circle",
                            "Nothing matched",
                            &nothing_called(text.trim(), narrowed),
                            theme,
                            None,
                        );
                        return;
                    }
                    if !results.countries.is_empty() {
                        section_heading(cx, "COUNTRIES", theme, None);
                        for country in results.countries {
                            let (id, name) = (country.id, country.name.clone());
                            let line = crate::ui::country_line(&country);
                            ListRow::new(name.clone(), theme)
                                .icon(country.region.symbol())
                                .subtitle(line)
                                .mount(cx, move || open(Route::Country(id)));
                        }
                    }
                    if !results.cities.is_empty() {
                        section_heading(cx, "CITIES", theme, None);
                        for city in results.cities {
                            let id = city.id;
                            let line = city_line(&city, &currency, units);
                            ListRow::new(city.name.clone(), theme)
                                .icon("building.2")
                                .subtitle(line)
                                .mount(cx, move || open(Route::City(id)));
                        }
                    }
                    if !results.attractions.is_empty() {
                        section_heading(cx, "PLACES", theme, None);
                        for attraction in results.attractions {
                            let id = attraction.id;
                            let line = crate::ui::attraction_line(&attraction, &currency);
                            ListRow::new(attraction.name.clone(), theme)
                                .icon("mappin.and.ellipse")
                                .subtitle(line)
                                .mount(cx, move || open(Route::Attraction(id)));
                        }
                    }
                })
                .gap(theme.s)
                .width(Dimension::Percent(100.0))
            },
        )
        .width(Dimension::Percent(100.0));
    });
}

/// Why a search found nothing, which is not always the word that was typed.
fn nothing_called(text: &str, narrowed: bool) -> String {
    match (text.is_empty(), narrowed) {
        (true, _) => "Nowhere matches the filters that are on.".to_string(),
        (false, true) => {
            format!("Nothing the filters let through is called \u{201c}{text}\u{201d}. Clear them to look everywhere.")
        }
        (false, false) => format!("No country, city or place is called \u{201c}{text}\u{201d}."),
    }
}

/// 5 — the filter set, as its own screen. The same controls are mounted in the detented sheet on
/// [`discover`]; this is the addressable form of them, so a deep link and the back gesture work.
pub fn filters(cx: &mut UiContext<'_>, app: App) {
    let router = app.router;
    super::pushed(cx, app, "Filters", move |cx| {
        filter_controls(cx, app, move || router.pop());
    });
}

/// The controls themselves, shared by the sheet and the screen.
pub fn filter_controls(cx: &mut UiContext<'_>, app: App, done: impl Fn() + Clone + 'static) {
    let theme = app.theme;
    let store = app.store;
    let start = app.with_filter(Clone::clone);
    let regions = cx.create_signal(mask_of(&Region::ALL, &start.regions));
    let seasons = cx.create_signal(mask_of(&Season::ALL, &start.seasons));
    let budgets = cx.create_signal(mask_of(&Budget::ALL, &start.budgets));
    let interests = cx.create_signal(crate::data::interest_mask(&start.interests));
    let min_days = cx.create_signal(start.min_days as u8);

    let read = move || Filter {
        regions: picked(&Region::ALL, regions.get()),
        seasons: picked(&Season::ALL, seasons.get()),
        budgets: picked(&Budget::ALL, budgets.get()),
        interests: crate::data::interests_of(interests.get()),
        min_days: u32::from(min_days.get()),
    };

    chip_group(cx, "REGION", &Region::ALL.map(|r| r.label()), regions, theme);
    chip_group(cx, "BEST SEASON", &Season::ALL.map(|s| s.label()), seasons, theme);
    chip_group(cx, "A DAY COSTS", &Budget::ALL.map(|b| b.label()), budgets, theme);
    chip_group(cx, "WHAT FOR", &Interest::ALL.map(|i| i.label()), interests, theme);

    cx.vstack(move |cx| {
        section_heading(cx, "AT LEAST THIS LONG", theme, None);
        cx.hstack(move |cx| {
            cx.reactive_text(move || match min_days.get() {
                0 => "Any length".to_string(),
                n => days(u32::from(n)),
            })
            .text_style(TextStyle::body(theme).weight(600))
            .flex_grow(1.0);
            stepper(cx, min_days, 0, 7, theme);
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
    })
    .gap(theme.s)
    .width(Dimension::Percent(100.0));

    cx.reactive_text(move || {
        let found = store.with(|a| discovery::cities_matching(a, &read()).len());
        match found {
            0 => "Nothing matches that".to_string(),
            1 => "1 city matches".to_string(),
            n => format!("{n} cities match"),
        }
    })
    .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
    .width(Dimension::Percent(100.0));

    let close = done.clone();
    let fit = Fit::of(cx.viewport()).in_card(theme);
    let half = fit.line("Show places", TextStyle::body(theme).weight(700)) + 2.0 * theme.l;
    row_or_column(cx, fit.beside(theme.s, &[half, half]), theme.s, move |cx| {
        button(cx, "Clear", ButtonVariant::Secondary, theme).on_tap(move || {
            regions.set(0);
            seasons.set(0);
            budgets.set(0);
            interests.set(0);
            min_days.set(0);
            app.set_filter(Filter::default());
        });
        button(cx, "Show places", ButtonVariant::Primary, theme).on_tap(move || {
            app.set_filter(read());
            close();
        });
    });
}

/// A heading over a row of chips bound to one bit of `mask` each.
fn chip_group(cx: &mut UiContext<'_>, title: &str, labels: &[&str], mask: Signal<u32>, theme: Theme) {
    cx.restores(mask);
    let labels: Vec<String> = labels.iter().map(|s| (*s).to_string()).collect();
    let title = title.to_string();
    cx.vstack(move |cx| {
        section_heading(cx, &title, theme, None);
        cx.hstack(move |cx| {
            for (bit, label) in labels.into_iter().enumerate() {
                let flag = 1u32 << bit;
                let name = label.clone();
                chip(cx, label, false, theme)
                    .a11y_label(name)
                    .reactive(move |patch| {
                        let on = mask.get() & flag != 0;
                        let (bg, ink) = chip_colors(theme, on);
                        patch.set_background_color(bg);
                        patch.set_text_color(ink);
                        patch.set_a11y_state(A11yState::selected(on));
                    })
                    .on_tap(move || mask.update(|m| *m ^= flag));
            }
        })
        .gap(theme.xs)
        .flex_wrap(true)
        .width(Dimension::Percent(100.0));
    })
    .gap(theme.s)
    .width(Dimension::Percent(100.0));
}

/// The bits of `all` that `chosen` holds.
pub fn mask_of<T: PartialEq>(all: &[T], chosen: &[T]) -> u32 {
    all.iter().enumerate().filter(|(_, v)| chosen.contains(v)).map(|(bit, _)| 1u32 << bit).sum()
}

/// The values of `all` that `mask` stands for.
pub fn picked<T: Copy>(all: &[T], mask: u32) -> Vec<T> {
    all.iter().enumerate().filter(|(bit, _)| mask & (1 << bit) != 0).map(|(_, v)| *v).collect()
}

/// 6 — one curated set, as an editorial list.
pub fn collection(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(set) = store.collection(id) else {
        super::missing(cx, app, "collection");
        return;
    };
    let cities: Vec<_> = set.cities.iter().filter_map(|c| store.city(*c)).collect();
    let (title, blurb) = (set.title.clone(), set.blurb.clone());
    let count = cities.len();
    let seed = 400 + id;
    let height = crate::ui::stage_height(cx, theme, 280.0, &title, &[&blurb]);

    super::immersive(
        cx,
        app,
        |_| {},
        move |cx| {
            let heading = title.clone();
            crate::ui::hero(cx, seed, &title.clone(), height, theme, move |cx| {
                eyebrow(cx, format!("{count} places"), theme);
                hero_title(cx, heading, theme);
                hero_meta(cx, blurb, theme);
            });
            super::column(cx, theme, move |cx| {
                for city in &cities {
                    city_card(cx, app, city);
                }
            });
        },
    );
}

/// 7 — two cities side by side. One column on a phone, two from 768pt.
pub fn compare(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let pair = app.compare;
    let cities = store.with(|a| a.cities.clone());
    let names: Vec<String> = cities.iter().map(|c| c.name.clone()).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let (first, second) = pair.get_untracked();
    let left = cx.create_signal(cities.iter().position(|c| c.id == first).unwrap_or(0));
    let right = cx.create_signal(cities.iter().position(|c| c.id == second).unwrap_or(1));
    let two_up = cx.viewport().width >= 768.0;
    let ids: Vec<u32> = cities.iter().map(|c| c.id).collect();
    let (a_cities, b_cities) = (cities.clone(), cities);

    super::pushed(cx, app, "Compare", move |cx| {
        prose(cx, "Two cities, the same questions asked of both.", theme);
        card(cx, theme, move |cx| {
            select_picker(cx, "First", &refs, left, theme);
            divider(cx, theme);
            select_picker(cx, "Second", &refs, right, theme);
        });
        // The comparison itself outlives this screen, so coming back to it finds the same two
        // cities. Nothing here reads `pair`, so writing it cannot feed back into this closure.
        cx.view(|_| {})
            .height(Dimension::Px(0.0))
            .width(Dimension::Percent(100.0))
            .a11y_hidden(true)
            .reactive(move |_| {
                let at = |i: usize| ids.get(i).copied().unwrap_or(1);
                pair.set((at(left.get()), at(right.get())));
            });

        if two_up {
            cx.hstack(move |cx| {
                comparison_side(cx, app, left, a_cities);
                comparison_side(cx, app, right, b_cities);
            })
            .gap(theme.l)
            .align_items(Align::Start)
            .width(Dimension::Percent(100.0));
        } else {
            cx.vstack(move |cx| {
                comparison_side(cx, app, left, a_cities);
                divider(cx, theme);
                comparison_side(cx, app, right, b_cities);
            })
            .gap(theme.l)
            .width(Dimension::Percent(100.0));
        }
    });
}

/// One column of the comparison, rebuilt when its picker moves.
fn comparison_side(cx: &mut UiContext<'_>, app: App, which: Signal<usize>, cities: Vec<City>) {
    let (theme, store) = (app.theme, app.store);
    let currency = app.currency();
    let units = store.units();
    cx.dynamic(
        ContainerKind::VStack,
        move || which.get(),
        move |cx, index| {
            let city = cities.get(*index).cloned();
            let country = city.as_ref().and_then(|c| store.country(c.country));
            let currency = currency.clone();
            cx.vstack(move |cx| {
                let Some(city) = city else {
                    cx.text("Nothing picked").text_style(TextStyle::body(theme).color(theme.ink_secondary));
                    return;
                };
                let (name, tagline) = (city.name.clone(), city.tagline.clone());
                let seed = 200 + city.id;
                let id = city.id;
                cx.zstack(move |cx| {
                    crate::ui::plate(cx, seed, &name, theme);
                })
                .height(Dimension::Px(140.0))
                .width(Dimension::Percent(100.0))
                .corner_radius(theme.radius_card);
                editorial_title(cx, city.name.clone(), theme);
                cx.text(tagline)
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                    .max_lines(2);
                let interests = city.interests.clone();
                card(cx, theme, move |cx| {
                    let season = country
                        .as_ref()
                        .map_or_else(|| "\u{2014}".to_string(), |k| k.season.label().to_string());
                    let band = country
                        .as_ref()
                        .map_or_else(|| "\u{2014}".to_string(), |k| k.budget.label().to_string());
                    key_value_row(cx, "Warmest", temperature(city.warmth, units), true, theme);
                    key_value_row(
                        cx,
                        "A day costs",
                        format!("{}/day", money(city.day_cost, &currency)),
                        true,
                        theme,
                    );
                    key_value_row(cx, "Best season", season, false, theme);
                    key_value_row(cx, "Budget band", band, false, theme);
                    key_value_row(cx, "Worth", days(city.ideal_days), false, theme);
                });
                interest_row(cx, &interests, theme);
                button(cx, "Open", ButtonVariant::Secondary, theme)
                    .width(Dimension::Percent(100.0))
                    .on_tap(move || app.router.push(Route::City(id)));
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0))
        },
    )
    .flex_grow(1.0)
    .min_width(Dimension::Px(0.0));
}
