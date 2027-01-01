//! Screens 3–7: the editorial home, search, the filter set, one collection, and a comparison.

use scion::prelude::*;

use crate::data::{Budget, City, Interest, PlaceKind, PlaceRef, Region, Season};
use crate::domain::discovery::{self, Filter};
use crate::format::{days, money, temperature};
use crate::media::of_place;
use crate::routes::Route;
use crate::ui::{
    App, ON_MEDIA, card, city_line, city_short, eyebrow, eyebrow_style, fills, flight_key, fly_to, headline_style, interest_row,
    line_style, nothing_here, place_row, poster, poster_size, section_heading, stage, stage_height,
};

use super::{Head, action};

/// 3 — the editorial home, or, once a filter is on, the places it lets through.
pub fn discover(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let sheet_open = cx.create_signal(false);
    // Counts the times the sheet was opened, so its controls start from the filter as it is then: it can have been changed from
    // the search, or left half-changed the last time.
    let openings = cx.create_signal(0u32);
    super::keyed(cx, move || store.unread_alerts() > 0, move |cx, has_news| {
        let news = if *has_news { "bell.badge" } else { "bell" };
        let actions = vec![action(news, "Alerts", move || router.push(Route::Notifications))];
        super::root(cx, app, "Discover", actions, move |cx| {
            quick_filters(cx, app, move || {
                openings.update(|n| *n += 1);
                sheet_open.set(true);
            });
            // Only what is under the chips follows the filter.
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
        });
    });
    // The filter sheet itself, at two heights. It stands beside the page and not in it, where it is as wide as the window.
    BottomSheet::new(theme).title("Filters").detents(vec![0.6, 0.94]).mount_native(cx, sheet_open, move |cx| {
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
}

/// The way into the filters, and one tap for each part of the world, in a strip that runs from edge to edge.
fn quick_filters(cx: &mut UiContext<'_>, app: App, open: impl Fn() + 'static) {
    let (theme, margin) = (app.theme, Fit::of(cx.viewport()).margin());
    let strip = cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
        chip(cx, "Filters", false, theme)
            .a11y_label("Filters")
            .a11y_role(A11yRole::Button)
            .reactive(move |patch| {
                let is_on = app.with_filter(Filter::is_active);
                let (fill, ink) = chip_colors(theme, is_on);
                patch.set_background_color(fill);
                patch.set_text_color(ink);
                patch.set_a11y_state(A11yState::selected(is_on));
            })
            .on_tap(open);
        for region in Region::ALL {
            chip(cx, region.label(), false, theme)
                .a11y_label(format!("Only {}", region.label()))
                .a11y_role(A11yRole::Button)
                .reactive(move |patch| {
                    let is_on = app.with_filter(|filter| filter.regions.contains(&region));
                    let (fill, ink) = chip_colors(theme, is_on);
                    patch.set_background_color(fill);
                    patch.set_text_color(ink);
                    patch.set_a11y_state(A11yState::selected(is_on));
                })
                .haptic(HapticStyle::Selection)
                .on_tap(move || {
                    let mut filter = app.with_filter(Clone::clone);
                    match filter.regions.iter().position(|picked| *picked == region) {
                        Some(at) => drop(filter.regions.remove(at)),
                        None => filter.regions.push(region),
                    }
                    app.set_filter(filter);
                });
        }
    })
    .gap(theme.s);
    edge_to_edge(strip, margin);
}

/// The editorial home: a feature, what is new, the collections, and what is near home.
fn editorial(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let viewport = cx.viewport();
    let fit = Fit::of(viewport);
    let fresh = store.somewhere_new(6);
    let near = store.near_home(6);
    let names = || fresh.iter().chain(&near).map(|city| city.name.as_str());
    let rail = poster_size(viewport, theme, (248.0, 330.0), names());
    let strip = poster_size(viewport, theme, (188.0, 232.0), names());
    let collections = store.collections();
    let active = cx.create_signal(0usize);

    // The feature: one place, large, with the reason to go in its own words.
    if let Some(city) = store.feature() {
        feature(cx, app, &city);
    }

    if !fresh.is_empty() {
        section_heading(cx, "Somewhere new", theme, None);
        // From the page's margin to the edge of the window: a poster that is cut there says that there is more.
        let margin = fit.margin();
        Carousel::new(fresh.len(), rail.1, theme)
            .gap(theme.m)
            .mount(cx, active, move |cx| {
                for city in &fresh {
                    poster(cx, app, "new", PlaceRef::new(PlaceKind::City, city.id), rail, city_short(app, city));
                }
            })
            .width(Dimension::Auto)
            .margin(Insets { right: -margin, ..Insets::ZERO });
    }

    if !collections.is_empty() {
        section_heading(cx, "Collections", theme, None);
        ResponsiveGrid::with_min_width(300.0).gap(theme.m).mount(cx, move |cx| {
            for set in collections {
                let (id, title, blurb) = (set.id, set.title.clone(), set.blurb.clone());
                let picture = of_place(PlaceRef::new(PlaceKind::City, set.cities.first().copied().unwrap_or(1)));
                let count = format!("{} places", set.cities.len());
                let spoken = format!("{title}. {blurb}");
                let fit = Fit::of(cx.viewport()).within_padding(theme.l);
                let style = fills(fit, TextStyle::title(theme).size(24.0).weight(700).family("serif").color(ON_MEDIA), &title);
                let height = stage_height(cx.viewport(), fit.room(), 176.0, &[(&count, eyebrow_style(theme), 1), (&title, style, 2)]);
                cx.vstack(move |cx| {
                    stage(cx, picture, height, theme, move |cx| {
                        eyebrow(cx, count, theme);
                        cx.text(title).text_style(style).max_lines(2);
                    })
                    .corner_radius(theme.radius_card);
                })
                .width(Dimension::Percent(100.0))
                .min_width(Dimension::Px(0.0))
                .corner_radius(theme.radius_card)
                .a11y_group()
                .a11y_label(spoken)
                .a11y_role(A11yRole::Button)
                .interactive_press()
                .on_tap(move || router.push(Route::Collection(id)));
            }
        });
    }

    // Near home: a free-scrolling strip, not a carousel. A strip says "there is more sideways" without pretending that each
    // poster is a page.
    if !near.is_empty() {
        section_heading(cx, "Near you", theme, Some(("Compare two", Box::new(move || router.push(Route::Compare)))));
        let near_you = cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
            for city in &near {
                poster(cx, app, "near", PlaceRef::new(PlaceKind::City, city.id), strip, city_short(app, city));
            }
        })
        .gap(theme.m);
        edge_to_edge(near_you, fit.margin());
    }
}

/// The one place the home page begins with.
fn feature(cx: &mut UiContext<'_>, app: App, city: &City) {
    const OVER: &str = "The one to book";
    let theme = app.theme;
    let place = PlaceRef::new(PlaceKind::City, city.id);
    let (name, tagline) = (city.name.clone(), city.tagline.clone());
    let line = city_line(city, &app.currency(), app.store.units());
    let spoken = format!("{name}. {tagline}");
    let viewport = cx.viewport();
    let fit = Fit::of(viewport).within_padding(theme.l);
    let title = fills(fit, headline_style(theme), &name);
    // On a phone it is as high as the hand is, and on a tablet no higher than the window allows.
    let usual = (fit.room() * 1.22).clamp(320.0, (viewport.height * 0.6).max(320.0));
    let small = TextStyle::label(theme).weight(500).color(ON_MEDIA);
    let height = stage_height(
        viewport,
        fit.room(),
        usual,
        &[(OVER, eyebrow_style(theme), 1), (&name, title, 2), (&tagline, line_style(theme), 3), (&line, small, 3)],
    );
    let key = flight_key("feature", place);
    let picture_key = key.clone();
    cx.vstack(move |cx| {
        stage(cx, of_place(place), height, theme, move |cx| {
            eyebrow(cx, OVER, theme);
            cx.text(name).text_style(title).max_lines(2);
            cx.text(tagline).text_style(line_style(theme)).max_lines(3);
            cx.text(line).text_style(small).max_lines(3).margin(Insets { top: 4.0, ..Insets::ZERO });
        })
        .corner_radius(theme.radius_card)
        .hero(picture_key);
    })
    .width(Dimension::Percent(100.0))
    .corner_radius(theme.radius_card)
    .a11y_group()
    .a11y_label(spoken)
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .on_tap(move || fly_to(app, key.clone(), place));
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
        1 => "1 city matches".to_string(),
        n => format!("{n} cities match"),
    };
    section_heading(cx, &heading, theme, Some(("Clear the filter", Box::new(clear))));
    city_grid(cx, app, "found", &cities);
}

/// Cities as posters, as many beside each other as there is room for.
fn city_grid(cx: &mut UiContext<'_>, app: App, spot: &'static str, cities: &[City]) {
    let theme = app.theme;
    let viewport = cx.viewport();
    let fit = Fit::of(viewport);
    let (least, _) = poster_size(viewport, theme, (158.0, 200.0), cities.iter().map(|city| city.name.as_str()));
    let columns = (((fit.room() + theme.m) / (least + theme.m)).floor() as usize).clamp(1, 4);
    let width = (fit.room() - theme.m * (columns - 1) as f32) / columns as f32;
    let (_, height) = poster_size(viewport, theme, (width, width * 1.25), cities.iter().map(|city| city.name.as_str()));
    cx.hstack(move |cx| {
        for city in cities {
            poster(cx, app, spot, PlaceRef::new(PlaceKind::City, city.id), (width, height), city_short(app, city));
        }
    })
    .flex_wrap(true)
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
}

/// 4 — search across countries, cities and attractions, with what was searched for before.
pub fn search(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let query = app.query;
    let actions = vec![action("slider.horizontal.3", "Filters", move || router.present(Route::Filters))];
    super::root(cx, app, "Search", actions, move |cx| {
        search_box(cx, query, theme, move || store.remember_search(&query.get()));
        cx.hstack(move |cx| {
            cx.reactive_text(move || match app.with_filter(Filter::count) {
                1 => "Narrowed by 1 filter".to_string(),
                n => format!("Narrowed by {n} filters"),
            })
            .text_style(TextStyle::label(theme).color(theme.ink_secondary))
            .flex_grow(1.0);
            link_button(cx, "Clear", theme).on_tap(move || app.set_filter(Filter::default()));
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(!app.with_filter(Filter::is_active)));

        // Only the results follow the box. Rebuilding the whole screen would take the keyboard and the cursor with it.
        cx.dynamic(
            ContainerKind::VStack,
            move || (query.get(), store.revision(), app.filter.get()),
            move |cx, (text, _, filter)| {
                let (text, filter) = (text.clone(), std::rc::Rc::clone(filter));
                cx.vstack(move |cx| found(cx, app, &text, &filter)).gap(theme.m).width(Dimension::Percent(100.0))
            },
        )
        .width(Dimension::Percent(100.0));
    });
}

/// The system's own search field where there is one, and otherwise the one that is drawn.
pub fn search_box(cx: &mut UiContext<'_>, query: Signal<String>, theme: Theme, on_submit: impl Fn() + 'static) {
    const HINT: &str = "Countries, cities, sights";
    if scion::scion_core::native::supports(scion::scion_core::native::SEARCH) {
        cx.text_input(query)
            .tag(scion::scion_core::native::SEARCH)
            .a11y_label(HINT)
            .placeholder(HINT)
            .text_color(theme.ink)
            .return_key_type(ReturnKeyType::Search)
            .min_height(theme.min_hit)
            .width(Dimension::Percent(100.0))
            .on_submit(on_submit);
    } else {
        search_field_submitting(cx, HINT, query, theme, on_submit);
    }
}

/// What `text` and the filter find, or what there is to begin with.
fn found(cx: &mut UiContext<'_>, app: App, text: &str, filter: &Filter) {
    let (theme, store) = (app.theme, app.store);
    let is_narrowed = filter.is_active();
    if text.trim().is_empty() && !is_narrowed {
        begin_with(cx, app);
        return;
    }
    let results = store.with(|a| discovery::search(a, text, filter));
    if results.is_empty() {
        nothing_here(cx, "magnifyingglass", "Nothing matched", &nothing_called(text.trim(), is_narrowed), theme, None);
        return;
    }
    if !results.countries.is_empty() {
        section_heading(cx, "Countries", theme, None);
        for country in results.countries {
            let line = crate::ui::country_line(&country);
            place_row(cx, app, "search", PlaceRef::new(PlaceKind::Country, country.id), line, None);
        }
    }
    if !results.cities.is_empty() {
        section_heading(cx, "Cities", theme, None);
        for city in results.cities {
            let line = city_line(&city, &app.currency(), store.units());
            place_row(cx, app, "search", PlaceRef::new(PlaceKind::City, city.id), city.tagline.clone(), Some(line));
        }
    }
    if !results.attractions.is_empty() {
        section_heading(cx, "Sights", theme, None);
        for sight in results.attractions {
            crate::ui::sight_row(cx, app, "search", &sight);
        }
    }
}

/// An empty search: what was looked for before, and the countries, because looking around is how most people search.
fn begin_with(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let recent = store.recent_searches();
    if !recent.is_empty() {
        section_heading(cx, "Recent", theme, None);
        cx.hstack(move |cx| {
            for past in recent {
                let again = past.clone();
                chip(cx, past, false, theme).a11y_role(A11yRole::Button).on_tap(move || app.query.set(again.clone()));
            }
        })
        .gap(theme.s)
        .flex_wrap(true)
        .width(Dimension::Percent(100.0));
    }
    section_heading(cx, "By country", theme, None);
    let countries = store.countries();
    let fit = Fit::of(cx.viewport());
    let name = TextStyle::body(theme).weight(600).color(ON_MEDIA);
    let word = countries.iter().map(|country| fit.word(&country.name, name)).fold(0.0, f32::max) + 2.0 * theme.m;
    let columns = ((fit.room() + theme.s) / (word.max(150.0) + theme.s)).floor().clamp(1.0, 4.0);
    let width = (fit.room() - theme.s * (columns - 1.0)) / columns;
    cx.hstack(move |cx| {
        for country in countries {
            let place = PlaceRef::new(PlaceKind::Country, country.id);
            let picture = of_place(place);
            let key = flight_key("browse", place);
            let picture_key = key.clone();
            let spoken = country.name.clone();
            let style = fills(Fit::of(cx.viewport()).within(width - 2.0 * theme.m), name, &country.name);
            let height = stage_height(cx.viewport(), width - 2.0 * theme.m, 104.0, &[(&country.name, style, 2)]);
            cx.vstack(move |cx| {
                stage(cx, picture, height, Theme { l: theme.m, ..theme }, move |cx| {
                    cx.text(country.name).text_style(style).max_lines(2);
                })
                .corner_radius(16.0)
                .hero(picture_key);
            })
            .width(Dimension::Px(width))
            .corner_radius(16.0)
            .a11y_label(spoken)
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || fly_to(app, key.clone(), place));
        }
    })
    .flex_wrap(true)
    .gap(theme.s)
    .width(Dimension::Percent(100.0));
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
    super::form(cx, app, "Filters", Vec::new(), move |cx| {
        filter_controls(cx, app, move || super::close(app));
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

    chip_group(cx, "Where", &Region::ALL.map(|r| r.label()), regions, theme);
    chip_group(cx, "When it is best", &Season::ALL.map(|s| s.label()), seasons, theme);
    chip_group(cx, "What a day costs", &Budget::ALL.map(|b| b.label()), budgets, theme);
    chip_group(cx, "What for", &Interest::ALL.map(|i| i.label()), interests, theme);

    native_stepper(cx, "At least this many days", min_days, 0, 7, theme);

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
    let cities: Vec<City> = set.cities.iter().filter_map(|c| store.city(*c)).collect();
    let head = Head {
        picture: of_place(PlaceRef::new(PlaceKind::City, set.cities.first().copied().unwrap_or(1))),
        over: format!("{} places", cities.len()),
        title: set.title.clone(),
        line: set.blurb.clone(),
    };
    super::hero_page(cx, app, Route::Collection(id), head, Vec::new, move |cx| {
        super::column(cx, theme, move |cx| city_grid(cx, app, "collection", &cities));
    });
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
    let ids: Vec<u32> = cities.iter().map(|c| c.id).collect();
    // The comparison itself outlives this screen, so coming back to it finds the same two cities.
    cx.use_effect(move || {
        let at = |i: usize| ids.get(i).copied().unwrap_or(1);
        pair.set_if_changed((at(left.get()), at(right.get())));
    });

    super::pushed_with(cx, app, "Compare", Vec::new(), move |cx| {
        card(cx, theme, move |cx| {
            native_select_picker(cx, "One city", &refs, left, theme);
            divider(cx, theme);
            native_select_picker(cx, "The other", &refs, right, theme);
        })
        .gap(0.0)
        .padding(Theme::inset_vh(theme.xs, theme.l));
        let (one, other) = (cities.clone(), cities);
        two_columns(cx, theme, move |cx| comparison_side(cx, app, left, one), move |cx| comparison_side(cx, app, right, other));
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
                let place = PlaceRef::new(PlaceKind::City, city.id);
                let (name, tagline) = (city.name.clone(), city.tagline.clone());
                let fit = Fit::of(cx.viewport()).within_padding(theme.l);
                let title = fills(fit, headline_style(theme).size(30.0), &name);
                let height = stage_height(cx.viewport(), fit.room(), 220.0, &[(&name, title, 2), (&tagline, line_style(theme), 3)]);
                stage(cx, of_place(place), height, theme, move |cx| {
                    cx.text(name).text_style(title).max_lines(2).a11y_role(A11yRole::Header);
                    cx.text(tagline).text_style(line_style(theme)).max_lines(3);
                })
                .corner_radius(theme.radius_card);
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
                    key_value_row(cx, "At its best", season, false, theme);
                    key_value_row(cx, "Budget band", band, false, theme);
                    key_value_row(cx, "Worth", days(city.ideal_days), false, theme);
                });
                interest_row(cx, &interests, theme);
                let open = format!("Open {}", city.name);
                button(cx, open, ButtonVariant::Secondary, theme)
                    .width(Dimension::Percent(100.0))
                    .on_tap(move || app.router.push(App::route_of(place)));
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0))
            .min_width(Dimension::Px(0.0))
        },
    )
    .width(Dimension::Percent(100.0));
}
