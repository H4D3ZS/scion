//! Screens 16–22: the journeys, one journey, one of its days, a stop, the form, the packing list
//! and the budget.

use std::collections::BTreeMap;

use scion::prelude::*;

use crate::data::{Day, PlaceKind, PlaceRef};
use crate::domain::discovery::stop_candidates;
use crate::domain::trip::{self, Plan, TRAVELLERS, at_minute, can_start_on, pace_of, reckon};
use crate::format::{clock, countdown, date_range, days, long_date, money, percent, weekday_short};
use crate::routes::Route;
use crate::ui::{
    App, eyebrow, hero_meta, hero_title, nothing_here, place_as_pair, place_from_pair, plate, prose, section_heading,
};

/// A [`Day`] as the calendar control's own date.
fn calendar(day: Day) -> CalendarDate {
    CalendarDate::new(day.year, day.month as u8, day.day as u8)
}

/// The calendar control's date as a [`Day`].
fn day_of(date: CalendarDate) -> Day {
    Day::new(date.year, u32::from(date.month), u32::from(date.day))
}

/// 16 — every journey, with its cover, its dates and how long until it starts.
pub fn journeys(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let all = store.journeys();
    let currency = app.currency();

    super::root(cx, app, "Journeys", move |cx| {
        button(cx, "Plan a journey", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .max_width(Dimension::Px(420.0))
            .haptic(HapticStyle::Medium)
            .on_tap(move || router.push(Route::JourneyForm(None)));

        if all.is_empty() {
            nothing_here(
                cx,
                "airplane",
                "No journeys yet",
                "A journey is a name, some dates and the places you want in between.",
                theme,
                None,
            );
            return;
        }
        ResponsiveGrid::with_min_width(300.0).gap(theme.l).mount(cx, move |cx| {
        for journey in all {
            let (id, name) = (journey.id, journey.name.clone());
            let until = store.days_until(&journey);
            let (packed, total) = journey.packed();
            let range = date_range(journey.start, journey.end());
            let spent = journey.spent_total();
            let budget = journey.budget;
            let cover = 600 + id;
            let alt = name.clone();
            let line = format!(
                "{range} \u{b7} {} \u{b7} {} of {}",
                days(journey.days.len() as u32),
                money(spent, &currency),
                money(budget, &currency)
            );
            let spoken = format!("{name}, {range}, {}", countdown(until));
            let height = crate::ui::stage_height(cx, theme, 200.0, &name, &[]);
            cx.vstack(move |cx| {
                cx.zstack(move |cx| {
                    plate(cx, cover, &alt, theme).a11y_hidden(true);
                    cx.vstack(move |cx| {
                        cx.view(|_| {})
                            .width(Dimension::Percent(100.0))
                            .height(Dimension::Px(72.0))
                            .gradient(Gradient::linear(
                                90.0,
                                [crate::ui::on_media().0 & 0xFFFF_FF00, crate::ui::on_media().0],
                            ))
                            .a11y_hidden(true);
                        cx.vstack(move |cx| {
                            eyebrow(cx, countdown(until), theme);
                            hero_title(cx, name, theme);
                        })
                        .gap(2.0)
                        .padding(Theme::inset(theme.m))
                        .width(Dimension::Percent(100.0))
                        .background(crate::ui::on_media().0);
                    })
                    .align_self(Align::End)
                    .justify_content(Justify::End)
                    .width(Dimension::Percent(100.0));
                })
                .height(Dimension::Px(height))
                .width(Dimension::Percent(100.0))
                .justify_content(Justify::End)
                .corner_radius(theme.radius_card);
                cx.hstack(move |cx| {
                    cx.text(line)
                        .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                        .flex_grow(1.0);
                    if total > 0 {
                        cx.text(format!("{packed}/{total} packed"))
                            .text_style(TextStyle::caption(theme).weight(700).color(theme.accent))
                            .max_lines(1);
                    }
                })
                .flex_wrap(true)
                .gap(theme.s)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0))
            .a11y_group()
            .a11y_label(spoken)
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || router.push(Route::Journey(id)));
        }
        });
    });
}

/// 17 — one journey, under a collapsing header, with its days and what they add up to.
pub fn journey(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let Some(journey) = store.journey(id) else {
        super::missing(cx, app, "journey");
        return;
    };
    let name = journey.name.clone();
    let bar_title = name.clone();
    let heading = name.clone();
    let range = date_range(journey.start, journey.end());
    let until = store.days_until(&journey);
    let (packed, total) = journey.packed();
    let (spent, budget) = (journey.spent_total(), journey.budget);
    let travellers = journey.travellers;
    let pace = pace_of(&journey);
    let day_list = journey.days.clone();
    let day_count = day_list.len();
    let stops: usize = journey.days.iter().map(|d| d.stops.len()).sum();
    let currency = app.currency();
    let cover = 600 + id;

    let height = crate::ui::stage_height(cx, theme, 300.0, &name, &[&range]);
    super::collapsing(
        cx,
        app,
        &bar_title,
        height,
        move |cx| {
            super::media_button(cx, "pencil", "Edit journey", theme, move || {
                router.push(Route::JourneyForm(Some(id)));
            });
        },
        move |cx| {
            let range = range.clone();
            crate::ui::hero(cx, cover, &heading, height, theme, move |cx| {
                eyebrow(cx, countdown(until), theme);
                hero_title(cx, name, theme);
                hero_meta(cx, range, theme);
            });
        },
        move |cx| {
            super::column(cx, theme, move |cx| {
                two_columns(
                    cx,
                    theme,
                    move |cx| {
                        cx.hstack(move |cx| {
                            for (label, figure, symbol) in
                                [("Days", day_count.to_string(), "calendar"), ("Stops", stops.to_string(), "mappin"), ("Travelling", travellers.to_string(), "person.2")]
                            {
                                StatTile::new(label, figure, theme).icon(symbol).mount(cx).width(Dimension::Auto).flex_grow(1.0);
                            }
                        })
                        .flex_wrap(true)
                        .gap(theme.s)
                        .width(Dimension::Percent(100.0));

                        ListRow::new("Budget", theme)
                            .icon("wallet.pass")
                            .subtitle(format!("{} of {}", money(spent, &currency), money(budget, &currency)))
                            .mount(cx, move || router.push(Route::Budget(id)));
                        ListRow::new("Packing", theme)
                            .icon("suitcase")
                            .subtitle(match total {
                                0 => "Nothing listed yet".to_string(),
                                n => format!("{packed} of {n} done"),
                            })
                            .mount(cx, move || router.push(Route::Checklist(id)));
                        cx.text(format!("Planned at a {} pace.", pace.label().to_lowercase()))
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));

                    },
                    move |cx| {
                        section_heading(
                            cx,
                            "THE DAYS",
                            theme,
                            Some(("Add a day", Box::new(move || store.add_day(id)))),
                        );
                        for (index, day) in day_list.into_iter().enumerate() {
                            let city = store.city_name(day.city);
                            let count = day.stops.len();
                            let title = format!("Day {} \u{b7} {}", index + 1, city);
                            let line = format!(
                                "{} {} \u{b7} {}",
                                weekday_short(day.date),
                                crate::format::short_date(day.date),
                                match count {
                                    0 => "nothing planned".to_string(),
                                    1 => "1 stop".to_string(),
                                    n => format!("{n} stops"),
                                }
                            );
                            ListRow::new(title, theme)
                                .icon("calendar")
                                .subtitle(line)
                                .mount(cx, move || router.push(Route::Day(id, index)));
                        }
                    },
                );
            });
        },
    );
}

/// 18 — one day: its stops in order, each movable, timed and annotated.
pub fn day(cx: &mut UiContext<'_>, app: App, journey_id: u32, index: usize) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let Some(journey) = store.journey(journey_id) else {
        super::missing(cx, app, "journey");
        return;
    };
    let Some(today) = journey.days.get(index).cloned() else {
        super::missing(cx, app, "day");
        return;
    };
    let city = store.city_name(today.city);
    let title = format!("Day {}", index + 1);
    let date_line = format!("{}, {}", weekday_short(today.date), long_date(today.date));
    let stops = today.stops.clone();
    let unit = app.currency();
    // The stop whose note is open, and the note as it is being written.
    let noting = cx.create_signal(None::<u32>);
    cx.restores(noting);
    let writing = cx.create_signal(false);
    let note_field = Field::plain(cx, "");

    super::pushed(cx, app, &title, move |cx| {
        cx.vstack(move |cx| {
            crate::ui::editorial_title(cx, city.clone(), theme);
            cx.text(date_line).text_style(TextStyle::caption(theme).color(theme.ink_secondary));
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0));

        button(cx, "Add a stop", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .on_tap(move || router.push(Route::AddStop(journey_id, index)));

        if stops.is_empty() {
            nothing_here(
                cx,
                "calendar.badge.plus",
                "Nothing planned",
                "An empty day is a fine day. Add a stop when you want one.",
                theme,
                None,
            );
            return;
        }
        section_heading(cx, "IN ORDER", theme, None);
        for stop in stops {
            let (stop_id, at, note) = (stop.id, stop.at_minute, stop.note.clone());
            let written = note.clone();
            let place = stop.place;
            let (name, what, seed) = store.describe(place);
            let alt = name.clone();
            let spoken = format!("{} at {name}, {what}", clock(at));
            let line = match place.kind {
                PlaceKind::Attraction => store
                    .attraction(place.id)
                    .map_or_else(|| what.clone(), |a| crate::ui::attraction_line(&a, &unit)),
                _ => what.clone(),
            };
            let actions = vec![SwipeAction::delete(theme, move || {
                store.remove_stop(journey_id, index, stop_id);
            })];
            swipe_action_row(cx, actions, theme, move |cx| {
                cx.vstack(move |cx| {
                    cx.hstack(move |cx| {
                        cx.text(clock(at))
                            .text_style(TextStyle::body(theme).weight(800).tabular().color(theme.accent))
                            .min_width(Dimension::Px(54.0));
                        cx.zstack(move |cx| {
                            plate(cx, seed, &alt, theme).a11y_hidden(true);
                        })
                        .width(Dimension::Px(48.0))
                        .height(Dimension::Px(48.0))
                        .flex_shrink(0.0)
                        .corner_radius(theme.radius_card)
                        .background(theme.stage);
                        cx.vstack(move |cx| {
                            cx.text(name).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
                            cx.text(line)
                                .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                                .max_lines(1);
                        })
                        .gap(2.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0))
                        .min_height(Dimension::Px(theme.min_hit))
                        .justify_content(Justify::Center)
                        .a11y_group()
                        .a11y_label(spoken)
                        .a11y_role(A11yRole::Button)
                        .on_tap(move || app.open(place));
                    })
                    .gap(theme.s)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                    if !note.is_empty() {
                        cx.text(note)
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary).line_height(1.4))
                            .max_lines(3);
                    }
                    cx.hstack(move |cx| {
                        super::media_button(cx, "minus", "Half an hour earlier", theme, move || {
                            store.nudge_stop(journey_id, index, stop_id, -30);
                        });
                        super::media_button(cx, "plus", "Half an hour later", theme, move || {
                            store.nudge_stop(journey_id, index, stop_id, 30);
                        });
                        Spacer::new(cx);
                        super::media_button(cx, "square.and.pencil", "Write a note", theme, move || {
                            noting.set(Some(stop_id));
                            note_field.reset(written.clone());
                            writing.set(true);
                        });
                    })
                    .gap(theme.s)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                })
                .gap(theme.s)
                .padding(Theme::inset(theme.m))
                .width(Dimension::Percent(100.0))
                .corner_radius(theme.radius_card)
                .background(theme.surface_elevated);
            });
        }

        BottomSheet::new(theme).title("A note").detents(vec![0.4, 0.75]).mount(cx, writing, move |cx| {
            note_field.mount(cx, "Note", "Book ahead, go early\u{2026}", theme);
            button(cx, "Save the note", ButtonVariant::Primary, theme)
                .width(Dimension::Percent(100.0))
                .on_tap(move || {
                    let Some(stop) = noting.get() else { return };
                    writing.set(false);
                    store.note_stop(journey_id, index, stop, note_field.value.get().trim());
                    app.confirm(StatusKind::Success, "Note saved");
                });
        });
    });
}

/// 19 — add a stop: pick from what is saved or search for it, and say when.
pub fn add_stop(cx: &mut UiContext<'_>, app: App, journey_id: u32, index: usize) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    if store.journey_day(journey_id, index).is_none() {
        super::missing(cx, app, "day");
        return;
    }
    let query = cx.create_signal(String::new());
    let chosen = cx.create_signal(None::<(PlaceKind, u32)>);
    cx.restores_as(chosen, |chosen| chosen.map(place_as_pair).save(), |saved| {
        Option::<(u8, u32)>::restore(saved)?.map(place_from_pair).map_or(Some(None), |place| place.map(Some))
    });
    // The choice is a field too, so one submit decides the screen.
    let picked = Field::new(cx, "", vec![Rule::required("Choose somewhere to go")]);
    let hour = cx.create_signal(9u8);
    let half = cx.create_signal(0usize);
    let note = Field::plain(cx, "");
    let form = Form::new(cx, vec![picked]);

    super::pushed(cx, app, "Add a stop", move |cx| {
        section_heading(cx, "WHEN", theme, None);
        card(cx, theme, move |cx| {
            cx.hstack(move |cx| {
                cx.reactive_text(move || {
                    clock(at_minute(hour.get(), half.get() == 1))
                })
                .text_style(TextStyle::title(theme).weight(800).tabular())
                .flex_grow(1.0)
                .a11y_label("The time this stop starts");
                stepper(cx, hour, 0, 23, theme);
            })
            .flex_wrap(true)
            .gap(theme.s)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
            segmented_control(cx, &["On the hour", "Half past"], half, theme);
        });

        section_heading(cx, "WHERE", theme, None);
        search_field(cx, "Search for somewhere", query, theme);
        cx.dynamic(
            ContainerKind::VStack,
            move || (query.get(), chosen.get()),
            move |cx, (text, _)| {
                let candidates = store.with(|a| stop_candidates(a, text));
                cx.vstack(move |cx| {
                    if candidates.is_empty() {
                        cx.text("Nothing to choose from yet. Save a place, or search for one.")
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        return;
                    }
                    for place in candidates {
                        let (name, what, _) = store.describe(place);
                        let key = (place.kind, place.id);
                        ListRow::new(name, theme)
                            .icon(if chosen.get() == Some(key) { "checkmark.circle.fill" } else { "circle" })
                            .subtitle(what)
                            .mount(cx, move || {
                                chosen.set(Some(key));
                                picked.reset("chosen");
                            });
                    }
                })
                .gap(theme.s)
                .width(Dimension::Percent(100.0))
            },
        )
        .width(Dimension::Percent(100.0));
        cx.reactive_text(move || picked.error().unwrap_or_default())
            .text_style(TextStyle::caption(theme).color(theme.danger))
            .reactive(move |patch| patch.set_hidden(picked.error().is_none()));

        section_heading(cx, "A NOTE", theme, None);
        note.mount(cx, "Note", "Book ahead, go early\u{2026}", theme);

        button(cx, "Add it", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(
            move || {
                if !form.submit() {
                    return;
                }
                let Some((kind, id)) = chosen.get() else {
                    picked.set_error("Choose somewhere to go");
                    return;
                };
                let minute = at_minute(hour.get(), half.get() == 1);
                store.add_stop(journey_id, index, PlaceRef::new(kind, id), minute, note.value.get());
                app.confirm(StatusKind::Success, "Stop added");
                router.pop();
            },
        );
    });
}

/// 20 — start a journey, or change the one with this id.
pub fn journey_form(cx: &mut UiContext<'_>, app: App, id: Option<u32>) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let existing = id.and_then(|id| store.journey(id));
    if id.is_some() && existing.is_none() {
        super::missing(cx, app, "journey");
        return;
    }
    let today = store.today;
    let already = existing.as_ref().map(|j| j.start);
    let start = existing.as_ref().map_or_else(|| today.plus_days(30), |j| j.start);

    let name = Field::new(
        cx,
        existing.as_ref().map_or_else(String::new, |j| j.name.clone()),
        vec![Rule::required("A journey needs a name"), Rule::max_len(trip::LONGEST_NAME, "That is a long name for a trip")],
    );
    let budget = Field::new(
        cx,
        existing.as_ref().map_or_else(|| "1500".to_string(), |j| j.budget.to_string()),
        vec![
            Rule::required("A budget, even a rough one"),
            Rule::number("Figures only, please"),
            Rule::min(f64::from(*trip::BUDGET.start()), "A journey costs something"),
            Rule::max(f64::from(*trip::BUDGET.end()), "That is more than this app can hold"),
            // "nan" is a number to the parser, and neither too small nor too large.
            Rule::custom(|text| trip::parse_budget(text).is_some(), "Figures only, please"),
        ],
    );
    let form = Form::new(cx, vec![name, budget]);
    let (fewest, most) = (*TRAVELLERS.start(), *TRAVELLERS.end());
    let going = existing.as_ref().map_or(2, |j| j.travellers.clamp(fewest, most));
    let travellers = cx.create_signal(going as u8);
    let when = cx.create_signal(calendar(start));
    let has_gone = move || !can_start_on(day_of(when.get()), today, already);
    let title = if id.is_some() { "Edit journey" } else { "New journey" };
    let editing = id;

    super::pushed(cx, app, title, move |cx| {
        prose(cx, "A name, a date, how many of you, and roughly what it is worth.", theme);
        card(cx, theme, move |cx| {
            name.mount(cx, "Name", "Coastal Portugal", theme);
            budget.mount(cx, "Budget", "1500", theme);
            cx.hstack(move |cx| {
                cx.text("Travelling").text_style(TextStyle::body(theme).weight(600)).flex_grow(1.0);
                stepper(cx, travellers, fewest as u8, most as u8, theme);
            })
            .flex_wrap(true)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
        });
        section_heading(cx, "LEAVING ON", theme, None);
        calendar_picker(cx, when, calendar(today), theme);
        cx.text("That day has gone. Pick today or later.")
            .text_style(TextStyle::caption(theme).color(theme.danger))
            .reactive(move |patch| patch.set_hidden(!has_gone()));
        button(cx, if editing.is_some() { "Save" } else { "Create" }, ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Medium)
            .on_tap(move || {
                if !form.submit() || has_gone() {
                    return;
                }
                let Some(amount) = trip::parse_budget(&budget.value.get()) else { return };
                let plan = Plan {
                    name: name.value.get(),
                    start: day_of(when.get()),
                    travellers: u32::from(travellers.get()),
                    budget: amount,
                };
                match editing {
                    Some(existing) => {
                        store.update_journey(existing, |j| plan.apply(j));
                        app.confirm(StatusKind::Success, "Journey saved");
                        router.pop();
                    }
                    None => {
                        let fresh = store.add_journey(plan.name, plan.start, plan.travellers, plan.budget);
                        app.confirm(StatusKind::Success, "Journey created");
                        router.replace(Route::Journey(fresh));
                    }
                }
            });
    });
}

/// 21 — what to pack, grouped, with its own progress.
pub fn checklist(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(journey) = store.journey(id) else {
        super::missing(cx, app, "journey");
        return;
    };
    let (done, total) = journey.packed();
    let fraction = if total == 0 { 0.0 } else { done as f32 / total as f32 };
    let items = journey.checklist.clone();
    let packed_fraction = cx.create_signal(fraction);
    let adding = cx.create_signal(false);
    let fresh = Field::new(cx, "", vec![Rule::required("Something to pack")]);
    let group = cx.create_signal(0usize);
    let form = Form::new(cx, vec![fresh]);
    const GROUPS: [&str; 4] = ["Documents", "Clothes", "Kit", "Health"];

    super::pushed(cx, app, "Packing", move |cx| {
        card(cx, theme, move |cx| {
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    cx.text(format!("{done} of {total} packed"))
                        .text_style(TextStyle::title(theme).weight(800));
                    cx.text(if total == 0 {
                        "Nothing on the list yet".to_string()
                    } else {
                        percent(fraction)
                    })
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                })
                .gap(2.0)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
                progress_ring(cx, packed_fraction, 72.0, "packed", theme);
            })
            .flex_wrap(true)
            .gap(theme.m)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
            ProgressBar::determinate(fraction, theme).label("Packed").mount(cx);
        });
        button(cx, "Add something", ButtonVariant::Secondary, theme)
            .width(Dimension::Percent(100.0))
            .on_tap(move || adding.set(true));

        if items.is_empty() {
            nothing_here(
                cx,
                "suitcase",
                "Nothing listed",
                "Write down what you would hate to forget.",
                theme,
                None,
            );
        } else {
            // Grouped, in a stable order, with the index each item has in the journey itself.
            let mut grouped: BTreeMap<String, Vec<(usize, String, bool)>> = BTreeMap::new();
            for (index, item) in items.iter().enumerate() {
                grouped.entry(item.group.clone()).or_default().push((index, item.name.clone(), item.done));
            }
            for (heading, rows) in grouped {
                section_heading(cx, &heading.to_uppercase(), theme, None);
                card(cx, theme, move |cx| {
                    for (index, label, packed) in rows {
                        // `checkbox` flips its own signal on tap; the journey follows it.
                        let ticked = cx.create_signal(packed);
                        checkbox(cx, label, ticked, theme).on_tap(move || {
                            ticked.update(|v| *v = !*v);
                            store.toggle_packed(id, index);
                        });
                    }
                })
                .gap(theme.s);
            }
        }

        BottomSheet::new(theme).title("Add something").detents(vec![0.45, 0.8]).mount(
            cx,
            adding,
            move |cx| {
                fresh.mount(cx, "What", "Walking shoes", theme);
                select_picker(cx, "Group", &GROUPS, group, theme);
                button(cx, "Add", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(
                    move || {
                        if !form.submit() {
                            return;
                        }
                        store.add_packing_item(id, fresh.value.get(), GROUPS[group.get().min(3)]);
                        fresh.reset("");
                        adding.set(false);
                    },
                );
            },
        );
    });
}

/// 22 — planned against spent, by category, with what is left.
pub fn budget(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(journey) = store.journey(id) else {
        super::missing(cx, app, "journey");
        return;
    };
    let currency = app.currency();
    let sum = reckon(&journey);
    let biggest = sum.largest();
    let bars: Vec<ChartBar> =
        sum.categories.iter().map(|c| ChartBar::new(c.name.clone(), c.spent as f32)).collect();

    super::pushed(cx, app, "Budget", move |cx| {
        let head = currency.clone();
        let (left, over_by, fraction) = (sum.left(), sum.over_by(), sum.fraction());
        let (spent, limit, each) = (sum.spent, sum.limit, sum.each);
        card(cx, theme, move |cx| {
            cx.vstack(move |cx| {
                cx.text(if left.is_none() { "Over budget" } else { "Still to spend" })
                    .text_style(TextStyle::caption(theme).weight(700).color(theme.ink_secondary));
                cx.text(money(left.unwrap_or(over_by), &head)).text_style(
                    TextStyle::display(theme).weight(800).tabular().color(if left.is_none() {
                        theme.danger
                    } else {
                        theme.ink
                    }),
                );
                cx.text(format!(
                    "{} spent of {} \u{b7} {} each",
                    money(spent, &head),
                    money(limit, &head),
                    money(each, &head)
                ))
                .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
            })
            .gap(theme.xs)
            .width(Dimension::Percent(100.0));
            ProgressBar::determinate(fraction, theme).label("Of the budget").mount(cx);
        });

        section_heading(cx, "BY CATEGORY", theme, None);
        if sum.categories.is_empty() {
            nothing_here(cx, "chart.bar", "Nothing budgeted", "Plan what you expect to spend.", theme, None);
            return;
        }
        card(cx, theme, move |cx| {
            for category in sum.categories {
                let over = category.is_over();
                let (name, planned, spent) = (category.name, category.planned, category.spent);
                let share = spent as f32 / biggest as f32;
                let plan_share = planned as f32 / biggest as f32;
                let line = format!("{} of {}", money(spent, &currency), money(planned, &currency));
                let spoken = format!("{name}: {line}");
                cx.vstack(move |cx| {
                    cx.hstack(move |cx| {
                        cx.text(name)
                            .text_style(TextStyle::body(theme).weight(600))
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0))
                            .max_lines(1);
                        cx.text(line)
                            .text_style(TextStyle::caption(theme).tabular().color(theme.ink_secondary))
                            .max_lines(1);
                    })
                    .flex_wrap(true)
                    .gap(theme.s)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                    // The planned amount is the trough; what is spent is the fill over it.
                    cx.zstack(move |cx| {
                        cx.view(|_| {})
                            .width(Dimension::Percent((plan_share * 100.0).clamp(1.0, 100.0)))
                            .height(Dimension::Px(10.0))
                            .corner_radius(5.0)
                            .background(theme.chip_bg);
                        cx.view(|_| {})
                            .width(Dimension::Percent((share * 100.0).clamp(0.0, 100.0)))
                            .height(Dimension::Px(10.0))
                            .corner_radius(5.0)
                            .background(if over { theme.danger } else { theme.accent });
                    })
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Px(10.0))
                    .justify_content(Justify::Start)
                    .align_items(Align::Start);
                })
                .gap(theme.xs)
                .width(Dimension::Percent(100.0))
                .a11y_group()
                .a11y_label(spoken);
            }
        });

        section_heading(cx, "WHAT IT LOOKS LIKE", theme, None);
        bar_chart(cx, &bars, 200.0, theme);
    });
}
