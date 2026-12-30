//! Screens 8–12: a country, a city, one thing to see, a gallery of plates, and a map.

use scion::prelude::*;

use crate::data::{PlaceKind, PlaceRef};
use crate::format::{days, duration, entry_price, money, temperature};
use crate::media::{alt_text, caption as plate_caption, plate_url};
use crate::routes::Route;
use crate::ui::{
    App, GALLERY_PLATES, attraction_line, city_card, editorial_title, eyebrow, fact, gallery_seeds,
    hero_meta, hero_title, interest_row, on_media, plate, prose, save_toggle, section_heading, stage_key,
};

/// The slot a host would register a real map under. Nothing in this repository registers one —
/// there is no MapKit or Maps SDK binding here — so [`map`] draws its own plan and says so.
pub const MAP_SLOT: &str = "travel.map";

/// Whether a platform map has been registered for [`MAP_SLOT`].
///
/// An application cannot ask the framework this: `register_platform_view` takes a factory and
/// hands nothing back, and there is no registry to query. So the decision is the application's
/// own, and in this one it is "no" — which is why the fallback is labelled rather than silent.
#[must_use]
pub const fn host_has_a_map() -> bool {
    false
}

/// 8 — a country: its hero, the facts a visitor needs, its cities, and its media.
pub fn country(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(country) = store.country(id) else {
        super::missing(cx, app, "country");
        return;
    };
    let place = PlaceRef::new(PlaceKind::Country, id);
    let cities = store.cities_of(id);
    let (name, tagline, summary) = (country.name.clone(), country.tagline.clone(), country.summary.clone());
    let (language, currency, visa) =
        (country.language.clone(), country.currency.clone(), country.visa.clone());
    let (season, budget) = (country.season, country.budget);
    let interests = country.interests.clone();
    let region = country.region;
    let seed = 100 + id;
    let unit = app.currency();
    let heading = name.clone();

    let height = crate::ui::stage_height(cx, theme, 340.0, &name, &[&tagline]);
    super::immersive(
        cx,
        app,
        move |cx| {
            save_toggle(cx, app, place);
        },
        move |cx| {
            crate::ui::hero(cx, seed, &heading, height, theme, move |cx| {
                eyebrow(cx, region.label(), theme);
                hero_title(cx, name.clone(), theme);
                hero_meta(cx, tagline, theme);
            })
            .hero(stage_key(place));
            super::column(cx, theme, move |cx| {
                two_columns(
                    cx,
                    theme,
                    move |cx| {
                        prose(cx, summary, theme);
                        card(cx, theme, move |cx| {
                            cx.hstack(move |cx| {
                                fact(cx, "text.bubble", "Language", &language, theme);
                                fact(cx, "banknote", "Currency", &currency, theme);
                            })
                            .flex_wrap(true)
                            .width(Dimension::Percent(100.0));
                            divider(cx, theme);
                            cx.hstack(move |cx| {
                                fact(cx, season.symbol(), "Best season", season.months(), theme);
                                fact(cx, "wallet.pass", "A day costs", &money(budget.per_day(), &unit), theme);
                            })
                            .flex_wrap(true)
                            .width(Dimension::Percent(100.0));
                        })
                        .gap(0.0)
                        .padding(Theme::inset(theme.xs));
                        StatusBanner::info(visa, theme).title("Getting in").mount(cx);
                        interest_row(cx, &interests, theme);

                    },
                    move |cx| {
                        if cities.is_empty() {
                            crate::ui::nothing_here(
                                cx,
                                "building.2",
                                "No cities yet",
                                "Nothing in this country has been written up.",
                                theme,
                                None,
                            );
                        } else {
                            section_heading(cx, "WHERE TO GO", theme, None);
                            for city in &cities {
                                city_card(cx, app, city);
                            }
                            section_heading(cx, "IN PICTURES", theme, None);
                            let tiles = cities.clone();
                            ResponsiveGrid::columns(2, 3, 4).gap(2.0).mount(cx, move |cx| {
                                for city in tiles {
                                    let (city_id, city_name) = (city.id, city.name.clone());
                                    let tile_seed = 200 + city_id;
                                    let spoken = alt_text(&city_name);
                                    cx.zstack(move |cx| {
                                        plate(cx, tile_seed, &city_name, theme).a11y_hidden(true);
                                    })
                                    .aspect_ratio(1.0)
                                    .width(Dimension::Percent(100.0))
                                    .min_width(Dimension::Px(0.0))
                                    .min_height(Dimension::Px(44.0))
                                    .background(theme.stage)
                                    .a11y_label(spoken)
                                    .a11y_role(A11yRole::Button)
                                    .interactive_press()
                                    .on_tap(move || app.router.push(Route::Gallery(city_id)));
                                }
                            });
                        }
                    },
                );
            });
        },
    );
}

/// 9 — a city, under a hero that collapses as the page scrolls under it.
pub fn city(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(city) = store.city(id) else {
        super::missing(cx, app, "city");
        return;
    };
    let place = PlaceRef::new(PlaceKind::City, id);
    let attractions = store.attractions_of(id);
    let country = store.country(city.country);
    let country_name = store.country_name(city.country);
    let (name, tagline, summary) = (city.name.clone(), city.tagline.clone(), city.summary.clone());
    let (warmth, cost, ideal) = (city.warmth, city.day_cost, city.ideal_days);
    let interests = city.interests.clone();
    let units = store.units();
    let unit = app.currency();
    let seed = 200 + id;
    let heading = name.clone();
    let bar_title = name.clone();
    let highlights = attractions.clone();
    let (rail_unit, row_unit) = (unit.clone(), unit.clone());
    let has_highlights = !highlights.is_empty();
    let active = cx.create_signal(0usize);
    // The stage is the card. One taller than that leaves a band of nothing between the cards and the dots.
    let usual = (cx.viewport().width * 0.70).clamp(200.0, 320.0);
    let (rail, rail_stage) =
        crate::ui::rail_size(cx.viewport(), theme, usual, attractions.iter().map(|a| a.name.as_str()));

    let height = crate::ui::stage_height(cx, theme, 360.0, &name, &[&tagline]);
    super::collapsing(
        cx,
        app,
        &bar_title,
        height,
        move |cx| {
            save_toggle(cx, app, place);
        },
        move |cx| {
            crate::ui::hero(cx, seed, &heading, height, theme, move |cx| {
                eyebrow(cx, country_name, theme);
                hero_title(cx, name.clone(), theme);
                hero_meta(cx, tagline, theme);
            })
            .hero(stage_key(place));
        },
        move |cx| {
            super::column(cx, theme, move |cx| {
                two_columns(
                    cx,
                    theme,
                    move |cx| {
                        prose(cx, summary, theme);
                    },
                    move |cx| {
                        card(cx, theme, move |cx| {
                            cx.hstack(move |cx| {
                                fact(cx, "thermometer.medium", "Warmest", &temperature(warmth, units), theme);
                                fact(cx, "calendar", "Worth", &days(ideal), theme);
                                fact(cx, "wallet.pass", "A day", &money(cost, &unit), theme);
                            })
                            .flex_wrap(true)
                            .width(Dimension::Percent(100.0));
                        })
                        .gap(0.0)
                        .padding(Theme::inset(theme.xs));
                        interest_row(cx, &interests, theme);
                        if let Some(country) = country {
                            let (country_id, label) = (country.id, format!("More of {}", country.name));
                            ListRow::new(label, theme)
                                .icon(country.region.symbol())
                                .subtitle(crate::ui::country_line(&country))
                                .mount(cx, move || app.router.push(Route::Country(country_id)));
                        }

                    },
                );
                if has_highlights {
                    section_heading(cx, "HIGHLIGHTS", theme, None);
                }
            });

            // The highlights ride a snapping carousel, edge to edge, outside the column.
            if has_highlights {
                let count = highlights.len();
                // In line with the page on the left, and to the edge of the window on the right.
                let margin = (cx.viewport().usable_width() - Fit::of(cx.viewport()).room()) / 2.0;
                Carousel::new(count, rail_stage, theme).gap(theme.m).mount(cx, active, move |cx| {
                    for attraction in &highlights {
                        let narrow = rail;
                        let place = PlaceRef::new(PlaceKind::Attraction, attraction.id);
                        let line = attraction_line(attraction, &rail_unit);
                        cx.vstack(move |cx| {
                            crate::ui::place_card(cx, app, place, move |cx| {
                                cx.text(line)
                                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                                    .max_lines(1);
                            });
                        })
                        .width(Dimension::Px(narrow))
                        .min_width(Dimension::Px(narrow))
                        .flex_shrink(0.0);
                    }
                })
                .width(Dimension::Auto)
                .padding(Insets { left: margin, ..Insets::ZERO });
            }

            super::column(cx, theme, move |cx| {
                if attractions.is_empty() {
                    crate::ui::nothing_here(
                        cx,
                        "mappin",
                        "Nothing written up yet",
                        "No places in this city have been described.",
                        theme,
                        None,
                    );
                    return;
                }
                let pins = attractions.len();
                two_columns(
                    cx,
                    theme,
                    move |cx| {
                        section_heading(cx, "EVERYTHING TO SEE", theme, None);
                        for attraction in &attractions {
                            let attraction_id = attraction.id;
                            ListRow::new(attraction.name.clone(), theme)
                                .icon("mappin.and.ellipse")
                                .subtitle(attraction_line(attraction, &row_unit))
                                .mount(cx, move || app.router.push(Route::Attraction(attraction_id)));
                        }
                    },
                    move |cx| {
                        // The map teaser: a plan of the city with its pins, as a card that opens the map.
                        section_heading(cx, "ON THE MAP", theme, None);
                        cx.hstack(move |cx| {
                            cx.zstack(move |cx| {
                                Icon::system("map", 22.0, theme.accent).mount(cx).a11y_hidden(true);
                            })
                            .width(Dimension::Px(48.0))
                            .height(Dimension::Px(48.0))
                            .justify_content(Justify::Center)
                            .align_items(Align::Center)
                            .corner_radius(theme.radius_card)
                            .background(theme.accent_soft);
                            cx.vstack(move |cx| {
                                cx.text(format!("{pins} places, plotted"))
                                    .text_style(TextStyle::body(theme).weight(700));
                                cx.text("A drawn plan, not a real map.")
                                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                            })
                            .gap(2.0)
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0));
                            Icon::system(chevron_forward(cx.viewport()), 14.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
                        })
                        .gap(theme.m)
                        .align_items(Align::Center)
                        .padding(Theme::inset(theme.l))
                        .width(Dimension::Percent(100.0))
                        .corner_radius(theme.radius_card)
                        .background(theme.surface_elevated)
                        .border(theme.hairline_width, theme.hairline)
                        .a11y_group()
                        .a11y_label(format!("Map of this city, {pins} places plotted"))
                        .a11y_role(A11yRole::Button)
                        .interactive_press()
                        .on_tap(move || app.router.push(Route::Map(id)));
                    },
                );
            });
        },
    );
}

/// 10 — one thing to go and see: a hero gallery, what it costs, and what is nearby.
pub fn attraction(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(attraction) = store.attraction(id) else {
        super::missing(cx, app, "place");
        return;
    };
    let place = PlaceRef::new(PlaceKind::Attraction, id);
    let city_name = store.city_name(attraction.city);
    let city_id = attraction.city;
    let nearby: Vec<_> = store.attractions_of(attraction.city).into_iter().filter(|a| a.id != id).collect();
    let (name, kind, tagline) =
        (attraction.name.clone(), attraction.kind.clone(), attraction.tagline.clone());
    let (summary, hours, tip) =
        (attraction.summary.clone(), attraction.hours.clone(), attraction.tip.clone());
    let (price, minutes) = (attraction.price, attraction.minutes);
    let interests = attraction.interests.clone();
    let unit = app.currency();
    let seeds = gallery_seeds(300 + id);
    let active = cx.create_signal(0usize);
    let page_width = cx.viewport().width.max(280.0);
    let heading = name.clone();

    super::immersive(
        cx,
        app,
        move |cx| {
            super::media_button(cx, "photo.on.rectangle", "All pictures", theme, move || {
                app.router.push(Route::Gallery(city_id));
            });
            save_toggle(cx, app, place);
        },
        move |cx| {
            // The hero is itself a gallery: swipe it for more of the same place.
            Carousel::new(seeds.len(), 320.0, theme).gap(0.0).mount(cx, active, move |cx| {
                for (i, seed) in seeds.into_iter().enumerate() {
                    let shot = heading.clone();
                    cx.zstack(move |cx| {
                        plate(cx, seed, &shot, theme);
                    })
                    .width(Dimension::Px(page_width))
                    .min_width(Dimension::Px(page_width))
                    .flex_shrink(0.0)
                    .height(Dimension::Percent(100.0))
                    .a11y_label(format!("Picture {} of {}", i + 1, GALLERY_PLATES));
                }
            });
            super::column(cx, theme, move |cx| {
                two_columns(
                    cx,
                    theme,
                    move |cx| {
                        cx.vstack(move |cx| {
                            cx.text(kind.to_uppercase()).text_style(
                                TextStyle::caption(theme).weight(800).color(theme.accent).letter_spacing(0.1),
                            );
                            editorial_title(cx, name.clone(), theme);
                            cx.text(format!("{tagline} \u{b7} {city_name}"))
                                .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        })
                        .gap(theme.xs)
                        .width(Dimension::Percent(100.0));
                        prose(cx, summary, theme);
                        card(cx, theme, move |cx| {
                            cx.hstack(move |cx| {
                                fact(cx, "clock", "Allow", &duration(minutes), theme);
                                fact(cx, "ticket", "Entry", &entry_price(price, &unit), theme);
                            })
                            .flex_wrap(true)
                            .width(Dimension::Percent(100.0));
                            divider(cx, theme);
                            key_value_row(cx, "Open", hours, false, theme).padding(Theme::inset_vh(theme.s, theme.s));
                        })
                        .gap(0.0)
                        .padding(Theme::inset(theme.xs));
                    },
                    move |cx| {
                        StatusBanner::info(tip, theme).title("Worth knowing").mount(cx);
                        interest_row(cx, &interests, theme);
                        button(cx, "Add to a list", ButtonVariant::Secondary, theme)
                            .width(Dimension::Percent(100.0))
                            .on_tap(move || app.filing.set(Some(place)));

                        if !nearby.is_empty() {
                            section_heading(cx, "ALSO IN THIS CITY", theme, None);
                            for other in &nearby {
                                let other_id = other.id;
                                ListRow::new(other.name.clone(), theme)
                                    .icon("mappin.and.ellipse")
                                    .subtitle(other.tagline.clone())
                                    .mount(cx, move || app.router.push(Route::Attraction(other_id)));
                            }
                        }
                    },
                );
            });
        },
    );
}

/// What stands under every picture.
const GENERATED: &str = "Generated for this lab. Not a photograph of the real place.";

/// 11 — a city's plates, full screen and paged, with a caption and a counter.
pub fn gallery(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(city) = store.city(id) else {
        super::missing(cx, app, "gallery");
        return;
    };
    let name = city.name.clone();
    let seeds = gallery_seeds(200 + id);
    let count = seeds.len();
    let page = cx.create_signal(0usize);
    let vp = cx.viewport();
    let page_width = vp.width.max(280.0);
    let fit = Fit::of(vp).within(vp.usable_width() - 2.0 * theme.l);
    // What the bar above, the dots and the two lines below leave of the window.
    let words = fit.height(&plate_caption(&name, 0), TextStyle::body(theme).weight(600), 2)
        + fit.height(GENERATED, TextStyle::caption(theme), 4);
    let stage = (vp.usable_height() - 60.0 - 160.0 - words).clamp(160.0, 720.0);
    let (dark, ink) = on_media();
    let router = app.router;
    let counter_name = name.clone();

    cx.screen(move |cx| {
        cx.vstack(move |cx| {
            cx.view(|_| {}).tag(SAFE_TOP_TAG).width(Dimension::Percent(100.0));
            cx.hstack(move |cx| {
                super::media_button(cx, "xmark", "Close", theme, move || router.pop());
                Spacer::new(cx);
                cx.reactive_text(move || format!("{} of {count}", page.get() + 1))
                    .text_style(TextStyle::body(theme).weight(700).tabular().color(ink))
                    .a11y_label(format!("Pictures of {counter_name}"));
                Spacer::new(cx);
                // Keeps the counter centred: the same width as the close control, nothing in it.
                cx.view(|_| {}).width(Dimension::Px(theme.min_hit)).a11y_hidden(true);
            })
            .gap(theme.s)
            .align_items(Align::Center)
            .padding(Theme::inset_vh(theme.s, theme.m))
            .width(Dimension::Percent(100.0));

            Carousel::new(count, stage, theme).gap(0.0).mount(cx, page, move |cx| {
                for (i, seed) in seeds.into_iter().enumerate() {
                    let shot = name.clone();
                    cx.zstack(move |cx| {
                        cx.image(ImageSource::Url(plate_url(seed)))
                            .content_mode(ContentMode::Contain)
                            .a11y_label(alt_text(&shot))
                            .background(dark)
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Percent(100.0));
                    })
                    .width(Dimension::Px(page_width))
                    .min_width(Dimension::Px(page_width))
                    .flex_shrink(0.0)
                    .height(Dimension::Percent(100.0))
                    .background(dark)
                    .a11y_group()
                    .a11y_label(format!("Picture {} of {count}", i + 1));
                }
            });

            let captioned = city.name.clone();
            cx.vstack(move |cx| {
                cx.reactive_text(move || plate_caption(&captioned, page.get()))
                    .text_style(TextStyle::body(theme).weight(600).color(ink))
                    .max_lines(2);
                cx.text(GENERATED)
                    .text_style(TextStyle::caption(theme).color(ink));
            })
            .gap(theme.xs)
            .padding(Theme::inset_vh(theme.m, theme.l))
            .width(Dimension::Percent(100.0));
            cx.view(|_| {}).tag(SAFE_BOTTOM_TAG).width(Dimension::Percent(100.0));
        })
        .justify_content(Justify::Center)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0))
        .background(dark);
    })
    .tag(SAFE_SIDES_TAG)
    .background(dark)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// 12 — a city's places as pins, with a card for whichever is selected.
///
/// Where a host has registered a real map ([`MAP_SLOT`]) this mounts it. Nothing in this
/// repository does, so what is drawn is the application's own plan — and the screen says so,
/// rather than letting a plan pass for a map.
pub fn map(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(city) = store.city(id) else {
        super::missing(cx, app, "map");
        return;
    };
    let attractions = store.attractions_of(id);
    if attractions.is_empty() {
        super::pushed(cx, app, "Map", move |cx| {
            crate::ui::nothing_here(
                cx,
                "mappin",
                "Nothing to plot",
                "No places in this city have been written up.",
                theme,
                None,
            );
        });
        return;
    }
    let selected = cx.create_signal(0usize);
    cx.restores(selected);
    let plan_w = cx.viewport().width.max(280.0);
    let is_rtl = cx.viewport().direction.is_rtl();
    let plan_h = 420.0f32;
    let pins = attractions.clone();
    let pin_count = pins.len();
    let cards = attractions.clone();
    let city_name = city.name.clone();
    let unit = app.currency();

    super::immersive(
        cx,
        app,
        |_| {},
        move |cx| {
            cx.zstack(move |cx| {
                if host_has_a_map() {
                    cx.platform_view(MAP_SLOT)
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Percent(100.0))
                        .a11y_label(format!("Map of {city_name}"));
                } else {
                    // The plan: a paper ground, a grid, and a pin per place.
                    cx.vstack(move |cx| {
                        for row in 0..6 {
                            cx.view(|_| {})
                                .width(Dimension::Percent(100.0))
                                .height(Dimension::Px(1.0))
                                .margin(Insets { top: if row == 0 { 0.0 } else { 69.0 }, ..Insets::all(0.0) })
                                .background(theme.hairline);
                        }
                    })
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
                    .background(theme.stage)
                    .a11y_hidden(true);
                }
                for (i, attraction) in pins.into_iter().enumerate() {
                    let (x, y) = attraction.at;
                    let (left, top) = ((x * plan_w - 22.0).max(4.0), (y * plan_h - 22.0).max(4.0));
                    // A map is not mirrored. Where one reads from the right, a pin is placed from the right edge, so as far from the left.
                    let at = if is_rtl {
                        Insets { top, right: (plan_w - left - theme.min_hit).max(4.0), ..Insets::ZERO }
                    } else {
                        Insets { top, left, ..Insets::ZERO }
                    };
                    let label = format!("{}, pin {} of {pin_count}", attraction.name, i + 1);
                    cx.zstack(move |cx| {
                        Icon::system("mappin.circle.fill", 22.0, theme.accent_ink)
                            .mount(cx)
                            .a11y_hidden(true);
                    })
                    .width(Dimension::Px(theme.min_hit))
                    .height(Dimension::Px(theme.min_hit))
                    .align_self(Align::Start)
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .margin(at)
                    .corner_radius(theme.min_hit / 2.0)
                    .background(theme.accent)
                    .border(2.0, theme.surface_elevated)
                    .a11y_label(label)
                    .a11y_role(A11yRole::Button)
                    .reactive(move |patch| {
                        let on = selected.get() == i;
                        patch.set_background_color(if on { theme.accent } else { theme.ink_secondary });
                        patch.set_a11y_state(A11yState::selected(on));
                    })
                    .haptic(HapticStyle::Selection)
                    .interactive_press()
                    .on_tap(move || selected.set(i));
                }
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(plan_h))
            .justify_content(Justify::Start);

            super::column(cx, theme, move |cx| {
                if !host_has_a_map() {
                    StatusBanner::warning("This is a drawn plan of where things are, not a map.", theme)
                        .title("Not a map")
                        .mount(cx);
                }
                section_heading(cx, "WHAT IS PINNED", theme, None);
                // One card, for whichever pin is selected.
                let list = cards.clone();
                cx.dynamic(
                    ContainerKind::VStack,
                    move || selected.get(),
                    move |cx, index| {
                        let attraction = list.get(*index).cloned();
                        let unit = unit.clone();
                        cx.vstack(move |cx| {
                            let Some(attraction) = attraction else { return };
                            let attraction_id = attraction.id;
                            ListRow::new(attraction.name.clone(), theme)
                                .icon("mappin.and.ellipse")
                                .subtitle(attraction_line(&attraction, &unit))
                                .mount(cx, move || app.router.push(Route::Attraction(attraction_id)));
                            cx.text(attraction.tip.clone()).text_style(
                                TextStyle::caption(theme).color(theme.ink_secondary).line_height(1.4),
                            );
                        })
                        .gap(theme.s)
                        .width(Dimension::Percent(100.0))
                    },
                )
                .width(Dimension::Percent(100.0));
            });
        },
    );
}
