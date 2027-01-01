//! Screens 16–22: the journeys, one journey, one of its days, a stop, the form, the packing list
//! and the budget.

use std::collections::BTreeMap;

use scion::prelude::*;

use crate::data::{Attraction, Day, Journey, PlaceKind, PlaceRef, Stop};
use crate::domain::discovery::stop_candidates;
use crate::domain::sights::{on_foot, way};
use crate::domain::trip::{self, CATEGORIES, Plan, TRAVELLERS, When, can_start_on, days_between, pace_of, reckon};
use crate::format::{clock, date_range, days, distance, long_date, money, shut, weekday_short, when};
use crate::media::{of_journey, of_place};
use crate::routes::Route;
use crate::ui::{
    App, ON_MEDIA, card, eyebrow, eyebrow_style, fills, headline_style, live, nothing_here, photo, place_as_pair, place_from_pair, prose, section_heading, stage,
    stage_height,
};

use super::{Head, action};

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
    let router = app.router;
    let actions = vec![action("plus", "Plan a journey", move || router.present(Route::JourneyForm(None)))];
    super::root(cx, app, "Journeys", actions, move |cx| {
        live(cx, app, move |cx| journey_covers(cx, app));
    });
}

fn journey_covers(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let (over, all): (Vec<Journey>, Vec<Journey>) = store.journeys().into_iter().partition(|journey| matches!(store.when(journey), When::Over(_)));
    if all.is_empty() && over.is_empty() {
        nothing_here(
            cx,
            "airplane",
            "No journeys yet",
            "A journey is a name, some dates and the places you want in between.",
            theme,
            Some(("Plan a journey", Box::new(move || router.present(Route::JourneyForm(None))))),
        );
        return;
    }
    if !all.is_empty() {
        covers(cx, app, all);
    }
    // What is over is not in the way of what comes next, and is still there to be looked at.
    if !over.is_empty() {
        section_heading(cx, "Been there", theme, None);
        covers(cx, app, over);
    }
}

fn covers(cx: &mut UiContext<'_>, app: App, journeys: Vec<Journey>) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    ResponsiveGrid::with_min_width(300.0).gap(theme.l).mount(cx, move |cx| {
        for journey in journeys {
            let (id, name) = (journey.id, journey.name.clone());
            let until = when(store.when(&journey));
            let (packed, total) = journey.packed();
            let range = date_range(journey.start, journey.end(), store.today);
            let mut line = format!("{range}, {}", days(journey.days.len() as u32));
            if total > 0 {
                line = format!("{line}, {packed} of {total} packed");
            }
            let spoken = format!("{name}, {range}, {until}");
            let fit = Fit::of(cx.viewport()).within_padding(theme.l);
            let title = fills(fit, headline_style(theme).size(30.0), &name);
            let small = TextStyle::label(theme).weight(500).color(ON_MEDIA);
            let height =
                stage_height(cx.viewport(), fit.room(), 268.0, &[(&until, eyebrow_style(theme), 1), (&name, title, 2), (&line, small, 3)]);
            let picture = of_journey(&journey);
            let menu = cx.create_signal(false);
            let anchor = cx
                .vstack(move |cx| {
                    stage(cx, picture, height, theme, move |cx| {
                        eyebrow(cx, until, theme);
                        cx.text(name).text_style(title).max_lines(2);
                        cx.text(line).text_style(small).max_lines(3);
                    })
                    .corner_radius(theme.radius_card);
                })
                .width(Dimension::Percent(100.0))
                .corner_radius(theme.radius_card)
                .a11y_group()
                .a11y_label(spoken)
                .a11y_role(A11yRole::Button)
                .interactive_press()
                .on_long_press(move || menu.set(true))
                .on_tap(move || router.push(Route::Journey(id)))
                .id();
            let items = [
                MenuItem::new("Edit").icon("pencil"),
                MenuItem::new("Packing").icon("suitcase"),
                MenuItem::new("Budget").icon("wallet.pass"),
                MenuItem::new("Delete").icon("trash").destructive().separated(),
            ];
            native_context_menu(cx, "Journey", menu, anchor, &items, theme, move |choice| match choice {
                0 => router.present(Route::JourneyForm(Some(id))),
                1 => router.push(Route::Checklist(id)),
                2 => router.push(Route::Budget(id)),
                _ => throw_away(app, id),
            });
        }
    });
}

/// Deletes a journey, and offers to take it back.
fn throw_away(app: App, id: u32) {
    let Some(gone) = app.store.journey(id) else { return };
    app.store.delete_journey(id);
    app.can_undo(format!("{} deleted", gone.name), move || app.store.keep_journey(gone.clone()));
}

/// 17 — one journey, under a picture that gives way, with its days and what they add up to.
pub fn journey(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    // The head has the name and the dates, so it is built again when they change, and the days are not.
    let head = move || store.journey(id).map(|journey| (journey.name.clone(), journey.start, journey.end(), journey.days.first().map(|d| d.city)));
    super::keyed(cx, head, move |cx, head| {
        let Some(journey) = head.as_ref().and_then(|_| store.journey(id)) else {
            super::missing(cx, app, "journey");
            return;
        };
        let head = Head {
            picture: of_journey(&journey),
            over: when(store.when(&journey)),
            title: journey.name.clone(),
            line: date_range(journey.start, journey.end(), store.today),
        };
        let actions = move || {
            vec![
                action("pencil", "Edit journey", move || router.present(Route::JourneyForm(Some(id)))),
                action("trash", "Delete journey", move || {
                    router.pop();
                    throw_away(app, id);
                }),
            ]
        };
        super::hero_page(cx, app, Route::Journey(id), head, actions, move |cx| {
            super::column(cx, theme, move |cx| {
                live(cx, app, move |cx| journey_body(cx, app, id));
            });
        });
    });
}

fn journey_body(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let Some(journey) = store.journey(id) else { return };
    let (packed, total) = journey.packed();
    let currency = app.currency();
    let sum = reckon(&journey);
    let stops: usize = journey.days.iter().map(|d| d.stops.len()).sum();
    let line = format!(
        "{}, {}, {}, at a {} pace.",
        days(journey.days.len() as u32),
        if stops == 1 { "1 stop".to_string() } else { format!("{stops} stops") },
        if journey.travellers == 1 { "1 traveller".to_string() } else { format!("{} travellers", journey.travellers) },
        pace_of(&journey).label().to_lowercase()
    );
    two_columns(
        cx,
        theme,
        move |cx| {
            prose(cx, line, theme);
            meter(
                cx,
                theme,
                "wallet.pass",
                "Budget",
                format!("{} of {}", money(sum.spent, &currency), money(sum.limit, &currency)),
                sum.fraction(),
            )
            .on_tap(move || router.push(Route::Budget(id)));
            meter(
                cx,
                theme,
                "suitcase",
                "Packing",
                if total == 0 { "Nothing listed yet".to_string() } else { format!("{packed} of {total} done") },
                if total == 0 { 0.0 } else { packed as f32 / total as f32 },
            )
            .on_tap(move || router.push(Route::Checklist(id)));
        },
        move |cx| {
            section_heading(cx, "Day by day", theme, Some(("Add a day", Box::new(move || store.add_day(id)))));
            for (index, day) in journey.days.into_iter().enumerate() {
                let place = day.stops.first().map_or(PlaceRef::new(PlaceKind::City, day.city), |stop| stop.place);
                let title = format!("Day {}, {}", index + 1, store.city_name(day.city));
                let when = format!("{} {}", weekday_short(day.date), crate::format::short_date(day.date));
                let what = match day.stops.len() {
                    0 => "Nothing planned".to_string(),
                    _ => day.stops.iter().map(|stop| store.describe(stop.place).0).collect::<Vec<_>>().join(", "),
                };
                let spoken = format!("{title}, {when}, {what}");
                crate::ui::thumb_row(cx, app, of_place(place), None, title, what, Some(when))
                    .a11y_group()
                    .a11y_label(spoken)
                    .a11y_role(A11yRole::Button)
                    .interactive_press()
                    .on_tap(move || router.push(Route::Day(id, index)));
            }
        },
    );
}

/// Something that fills up, on a card that opens it: the budget, the suitcase.
fn meter<'a>(cx: &'a mut UiContext<'_>, theme: Theme, symbol: &'static str, title: &'static str, line: String, share: f32) -> NodeBuilder<'a> {
    let spoken = format!("{title}, {line}");
    card(cx, theme, move |cx| {
        cx.hstack(move |cx| {
            Icon::system(symbol, 20.0, theme.accent).mount(cx).a11y_hidden(true);
            cx.text(title).text_style(TextStyle::body(theme).weight(600)).flex_grow(1.0);
            cx.text(line).text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary).tabular());
        })
        .flex_wrap(true)
        .gap(theme.s)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
        cx.zstack(move |cx| {
            cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Px(6.0)).corner_radius(3.0).background(theme.chip_bg);
            cx.view(|_| {})
                .width(Dimension::Percent(share.clamp(0.0, 1.0) * 100.0))
                .height(Dimension::Px(6.0))
                .corner_radius(3.0)
                .background(theme.accent);
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(6.0))
        .justify_content(Justify::Start);
    })
    .gap(theme.m)
    .a11y_group()
    .a11y_label(spoken)
    .a11y_role(A11yRole::Button)
    .interactive_press()
}

/// 18 — one day: its stops along a line, each with its time, and what can be done with it.
pub fn day(cx: &mut UiContext<'_>, app: App, journey_id: u32, index: usize) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    // The stop that is being written about or moved. Each has a sheet of its own.
    let at = cx.create_signal(None::<u32>);
    cx.restores(at);
    let (writing, timing) = (cx.create_signal(false), cx.create_signal(false));
    let note = Field::plain(cx, "");
    let time = cx.create_signal(TimeOfDay::new(9, 0));
    super::keyed(cx, move || store.journey(journey_id).map(|j| j.days.len() > index), move |cx, is_there| {
        match is_there {
            None => return super::missing(cx, app, "journey"),
            Some(false) => return super::missing(cx, app, "day"),
            Some(true) => {}
        }
        let actions = vec![action("plus", "Add a stop", move || router.present(Route::AddStop(journey_id, index)))];
        super::pushed_with(cx, app, &format!("Day {}", index + 1), actions, move |cx| super::reading(cx, theme, move |cx| {
            live(cx, app, move |cx| {
                let Some(today) = store.journey_day(journey_id, index) else { return };
                let city = store.city_name(today.city);
                let style = fills(Fit::of(cx.viewport()), headline_style(theme).size(32.0).color(theme.ink), &city);
                cx.vstack(move |cx| {
                    cx.text(city).text_style(style).a11y_role(A11yRole::Header);
                    cx.text(format!("{}, {}", weekday_short(today.date), long_date(today.date)))
                        .text_style(TextStyle::body(theme).color(theme.ink_secondary));
                })
                .gap(2.0)
                .width(Dimension::Percent(100.0));
                if today.stops.is_empty() {
                    nothing_here(
                        cx,
                        "calendar.badge.plus",
                        "Nothing planned",
                        "An empty day is a fine day. Add a stop when you want one.",
                        theme,
                        Some(("Add a stop", Box::new(move || router.present(Route::AddStop(journey_id, index))))),
                    );
                    return;
                }
                let last = today.stops.len() - 1;
                let places: Vec<Option<(f64, f64)>> = today.stops.iter().map(|stop| sight_of(app, stop).map(|sight| sight.place)).collect();
                cx.vstack(move |cx| {
                    for (position, stop) in today.stops.into_iter().enumerate() {
                        // A stop that begins before another one is over says so, on the later of the two, and so does one
                        // whose door is shut.
                        let clash = store.not_over_at(journey_id, index, &stop).map(|(name, _, end)| format!("{name} takes until {}", clock(end)));
                        let closed = store.shut_at(journey_id, index, stop.place, stop.at_minute).map(shut);
                        let clash: Vec<String> = clash.into_iter().chain(closed).collect();
                        let (id, minute, written) = (stop.id, stop.at_minute, stop.note.clone());
                        stop_on_line(cx, app, (journey_id, index), stop, clash, position == last, move |what| {
                            at.set(Some(id));
                            match what {
                                Change::Note => {
                                    note.reset(written.clone());
                                    writing.set(true);
                                }
                                Change::Time => {
                                    time.set(time_at(minute));
                                    timing.set(true);
                                }
                            }
                        });
                        if let (Some(here), Some(Some(next))) = (places[position], places.get(position + 1)) {
                            way_between(cx, app, here, *next);
                        }
                    }
                })
                .margin(Insets { top: theme.s, ..Insets::ZERO })
                .width(Dimension::Percent(100.0));
            });
            live(cx, app, move |cx| map_of_the_day(cx, app, journey_id, index));
            about_the_day(cx, app, journey_id, index);
        }));
    });
    BottomSheet::new(theme).title("A note").detents(vec![0.4, 0.75]).mount_native(cx, writing, move |cx| {
        note.mount(cx, "Note", "Book ahead, go early\u{2026}", theme);
        button(cx, "Save the note", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            let Some(stop) = at.get() else { return };
            writing.set(false);
            store.note_stop(journey_id, index, stop, note.value.get().trim());
            app.confirm(StatusKind::Success, "Note saved");
        });
    });
    BottomSheet::new(theme).title("When").detents(vec![0.4, 0.75]).mount_native(cx, timing, move |cx| {
        native_time_picker(cx, "Starts at", time, theme);
        what_is_in_the_way(cx, app, (journey_id, index), move || {
            let stop = at.get()?;
            let place = store.journey_day(journey_id, index)?.stops.into_iter().find(|held| held.id == stop)?.place;
            Some((minute_of(time.get()), Some(place), Some(stop)))
        });
        button(cx, "Move it", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            let Some(stop) = at.get() else { return };
            timing.set(false);
            store.time_stop(journey_id, index, stop, minute_of(time.get()));
        });
    });
}

/// A minute of the day as the time control has it.
fn time_at(minute: u32) -> TimeOfDay {
    TimeOfDay::new((minute / 60 % 24) as u8, (minute % 60) as u8)
}

/// The minute of the day that the time control shows.
fn minute_of(time: TimeOfDay) -> u32 {
    u32::from(time.hour) * 60 + u32::from(time.minute)
}

/// The sight that a stop is at, where it is one.
fn sight_of(app: App, stop: &Stop) -> Option<Attraction> {
    (stop.place.kind == PlaceKind::Attraction).then(|| app.store.attraction(stop.place.id)).flatten()
}

/// How one gets from a stop to the next one.
fn way_between(cx: &mut UiContext<'_>, app: App, from: (f64, f64), to: (f64, f64)) {
    let theme = app.theme;
    let km = way(from, to);
    let far = distance(km, app.store.units());
    let line = match on_foot(km) {
        Some(minutes) if km >= 0.05 => format!("{far} on, about {minutes} minutes on foot"),
        Some(_) => "Next door".to_string(),
        None => format!("{far} on, which is no walk"),
    };
    cx.hstack(move |cx| {
        Icon::system("figure.walk", 14.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
        cx.text(line).text_style(TextStyle::label(theme).color(theme.ink_secondary)).flex_grow(1.0).min_width(Dimension::Px(0.0));
    })
    .gap(theme.xs)
    .align_items(Align::Center)
    .margin(Insets { bottom: theme.m, ..Insets::ZERO })
    .width(Dimension::Percent(100.0));
}

/// The sights of a day where they are, once there are two of them to see how they lie.
fn map_of_the_day(cx: &mut UiContext<'_>, app: App, journey: u32, index: usize) {
    let Some(day) = app.store.journey_day(journey, index) else { return };
    let mut sights: Vec<Attraction> = day.stops.iter().filter_map(|stop| sight_of(app, stop)).filter(|sight| sight.city == day.city).collect();
    sights.dedup_by_key(|sight| sight.id);
    if sights.len() > 1 {
        section_heading(cx, "On the map", app.theme, None);
        super::map::map_card(cx, app, day.city, &sights);
    }
}

/// What there is to say about the day as a whole: where it is, and that it can go.
fn about_the_day(cx: &mut UiContext<'_>, app: App, journey: u32, index: usize) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let cities = store.with(|atlas| atlas.cities.iter().map(|city| (city.id, city.name.clone())).collect::<Vec<_>>());
    let place_of = move |cities: &[(u32, String)]| {
        let city = store.journey_day(journey, index).map(|day| day.city);
        cities.iter().position(|(id, _)| Some(*id) == city).unwrap_or(0)
    };
    let picked = cx.create_signal(place_of(&cities));
    // The journey has it.
    cx.never_restores(picked);
    let ids: Vec<u32> = cities.iter().map(|(id, _)| *id).collect();
    cx.use_effect(move || {
        let Some(city) = ids.get(picked.get()).copied() else { return };
        if store.journey_day(journey, index).is_some_and(|day| day.city != city) {
            store.set_day_city(journey, index, city);
            app.warn_if_unsaved();
        }
    });
    section_heading(cx, "This day", theme, None);
    card(cx, theme, move |cx| {
        let names: Vec<&str> = cities.iter().map(|(_, name)| name.as_str()).collect();
        native_select_picker(cx, "City", &names, picked, theme);
    })
    .padding(Theme::inset_vh(theme.xs, theme.l));
    live(cx, app, move |cx| {
        if store.journey(journey).is_none_or(|journey| journey.days.len() < 2) {
            return;
        }
        button(cx, "Take this day out", ButtonVariant::Destructive, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            // The page goes first: the day after this one takes its place, and would be shown on it.
            router.pop();
            if let Some(gone) = store.remove_day(journey, index) {
                app.can_undo(format!("Day {} taken out", index + 1), move || store.put_day_back(journey, index, gone.clone()));
            }
        });
    });
}

/// A line under a time, there only while something else is planned for it, or the place is shut. `wanted` is when, where, and which
/// stop it is that moves.
fn what_is_in_the_way(
    cx: &mut UiContext<'_>,
    app: App,
    (journey, day): (u32, usize),
    wanted: impl Fn() -> Option<(u32, Option<PlaceRef>, Option<u32>)> + Clone + 'static,
) {
    let (theme, store) = (app.theme, app.store);
    let says = move || {
        let _ = store.revision();
        let (at, place, except) = wanted()?;
        let taken = store.in_the_way(journey, day, at, place.map_or(60, |place| store.length_of(place)), except);
        let taken = taken.map(|(name, from, to)| format!("{name} is planned from {} to {}.", clock(from), clock(to)));
        let closed = place.and_then(|place| store.shut_at(journey, day, place, at)).map(|why| format!("{}.", shut(why)));
        let all: Vec<String> = taken.into_iter().chain(closed).collect();
        (!all.is_empty()).then(|| all.join(" "))
    };
    let is_fine = says.clone();
    cx.reactive_text(move || says().unwrap_or_default())
        .text_style(TextStyle::label(theme).weight(500).color(Tone::Warning.colors(theme).1))
        .reactive(move |patch| patch.set_hidden(is_fine().is_none()));
}

/// What is to be changed about a stop, in a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Note,
    Time,
}

/// One stop: when, on a line that goes on to the next one, and what. The button at its end has all that can be done with it.
fn stop_on_line(
    cx: &mut UiContext<'_>,
    app: App,
    (journey, day): (u32, usize),
    stop: Stop,
    clash: Vec<String>,
    is_last: bool,
    change: impl Fn(Change) + Clone + 'static,
) {
    let (theme, store) = (app.theme, app.store);
    let (id, place, note, when) = (stop.id, stop.place, stop.note, clock(stop.at_minute));
    let (name, what) = store.describe(place);
    let line = match place.kind {
        PlaceKind::Attraction => store.attraction(place.id).map_or(what, |a| crate::ui::attraction_line(&a, &app.currency())),
        _ => what,
    };
    let picture = of_place(place);
    let spoken = std::iter::once(format!("{when} at {name}, {line}")).chain(clash.iter().cloned()).collect::<Vec<_>>().join(". ");
    let fit = Fit::of(cx.viewport());
    let time_style = TextStyle::body(theme).weight(700).tabular().color(theme.accent);
    let time_width = fit.line(&clock(22 * 60), time_style) + 2.0;
    // Large type leaves no room for a line at the side.
    // The words share their line with the button that has the menu, in a card.
    let words = fit.word("Restaurant", TextStyle::body(theme).weight(600)).max(110.0) + theme.min_hit + theme.s + 2.0 * theme.m;
    let is_narrow = !fit.beside(theme.m, &[time_width, 14.0, words]);
    let title = fills(fit.within_padding(theme.m), TextStyle::body(theme).weight(600), &name);
    let named = name.clone();
    let menu = cx.create_signal(false);
    let remove = move || {
        let gone = store.journey_day(journey, day).and_then(|d| d.stops.into_iter().find(|s| s.id == id));
        store.remove_stop(journey, day, id);
        if let Some(gone) = gone {
            app.can_undo(format!("{} taken off", store.describe(gone.place).0), move || {
                store.add_stop(journey, day, gone.place, gone.at_minute, gone.note.clone());
            });
        }
    };
    cx.hstack(move |cx| {
        if !is_narrow {
            cx.text(when.clone()).text_style(time_style).width(Dimension::Px(time_width)).margin(Insets { top: 14.0, ..Insets::ZERO }).max_lines(1);
            cx.vstack(move |cx| {
                cx.view(|_| {}).height(Dimension::Px(18.0));
                cx.view(|_| {}).width(Dimension::Px(12.0)).height(Dimension::Px(12.0)).corner_radius(6.0).border(3.0, theme.accent);
                if !is_last {
                    cx.view(|_| {}).width(Dimension::Px(2.0)).flex_grow(1.0).margin(Insets { top: 4.0, ..Insets::ZERO }).background(theme.hairline);
                }
            })
            .align_items(Align::Center)
            .align_self(Align::Stretch)
            .width(Dimension::Px(14.0))
            .flex_shrink(0.0)
            .a11y_hidden(true);
        }
        card(cx, theme, move |cx| {
            if is_narrow {
                cx.text(when).text_style(time_style);
            }
            cx.zstack(move |cx| {
                photo(cx, picture).a11y_hidden(true);
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(132.0))
            .corner_radius(14.0)
            .background(picture.dark);
            let anchor = std::cell::Cell::new(None);
            cx.hstack(|cx| {
                cx.vstack(move |cx| {
                    cx.text(name).text_style(title).max_lines(2);
                    cx.text(line).text_style(TextStyle::label(theme).weight(400).color(theme.ink_secondary));
                })
                .gap(2.0)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
                let more = icon_button(cx, "ellipsis", format!("Change {named}"), theme.ink_secondary, theme).on_tap(move || menu.set(true));
                anchor.set(Some(more.id()));
            })
            .gap(theme.s)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
            for clash in clash {
                status_pill(cx, clash, Tone::Warning, theme).align_self(Align::Start);
            }
            if !note.is_empty() {
                cx.text(note).text_style(TextStyle::body(theme).family("serif").color(theme.ink).line_height(1.4));
            }
            let items = [
                MenuItem::new("Half an hour earlier").icon("arrow.up"),
                MenuItem::new("Half an hour later").icon("arrow.down"),
                MenuItem::new("Set the time").icon("clock"),
                MenuItem::new("Write a note").icon("square.and.pencil"),
                MenuItem::new("Take it off").icon("trash").destructive().separated(),
            ];
            if let Some(anchor) = anchor.get() {
                native_dropdown_menu(cx, "Change this stop", menu, anchor, &items, theme, move |choice| match choice {
                    0 => store.nudge_stop(journey, day, id, -30),
                    1 => store.nudge_stop(journey, day, id, 30),
                    2 => change(Change::Time),
                    3 => change(Change::Note),
                    _ => remove(),
                });
            }
        })
        .gap(theme.s)
        .padding(Theme::inset(theme.m))
        .margin(Insets { bottom: theme.m, ..Insets::ZERO })
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0))
        .width(Dimension::Auto)
        .a11y_label(spoken)
        .a11y_role(A11yRole::Button)
        .on_tap(move || app.router.push(App::route_of(place)));
    })
    .gap(theme.m)
    .align_items(Align::Start)
    .width(Dimension::Percent(100.0));
}

/// 19 — add a stop: pick from what is saved or search for it, and say when.
pub fn add_stop(cx: &mut UiContext<'_>, app: App, journey_id: u32, index: usize) {
    let (theme, store) = (app.theme, app.store);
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
    // It begins at the first time that is free for as long as the place takes, until somebody says another one.
    let place = move || chosen.get().map(|(kind, id)| PlaceRef::new(kind, id));
    let offered = cx.create_signal(time_at(store.first_free(journey_id, index, place())));
    let time = cx.create_signal(offered.get_untracked());
    cx.restores_over(time);
    cx.use_effect(move || {
        let free = time_at(store.first_free(journey_id, index, place()));
        if time.get_untracked() == offered.get_untracked() {
            time.set_if_changed(free);
        }
        offered.set_if_changed(free);
    });
    let note = Field::plain(cx, "");
    let form = Form::new(cx, vec![picked]);

    super::form(cx, app, "Add a stop", vec![note], move |cx| {
        card(cx, theme, move |cx| {
            native_time_picker(cx, "Starts at", time, theme);
            what_is_in_the_way(cx, app, (journey_id, index), move || Some((minute_of(time.get()), place(), None)));
        })
        .padding(Theme::inset_vh(theme.xs, theme.l));

        section_heading(cx, "Where", theme, None);
        crate::screens::discover::search_box(cx, query, theme, || {});
        cx.dynamic(
            ContainerKind::VStack,
            move || (query.get(), chosen.get()),
            move |cx, (text, held)| {
                let candidates = store.with(|a| stop_candidates(a, text));
                let (held, is_large) = (*held, cx.viewport().font_scale > 1.4);
                cx.vstack(move |cx| {
                    if candidates.is_empty() {
                        cx.text("Nothing to choose from yet. Save a place, or search for one.")
                            .text_style(TextStyle::body(theme).color(theme.ink_secondary));
                        return;
                    }
                    for place in candidates {
                        let (name, what) = store.describe(place);
                        let key = (place.kind, place.id);
                        let is_held = held == Some(key);
                        let spoken = format!("{name}, {what}");
                        let picture = of_place(place);
                        let title = fills(Fit::of(cx.viewport()), TextStyle::body(theme).weight(600), &name);
                        cx.hstack(move |cx| {
                            cx.zstack(move |cx| {
                                photo(cx, picture).a11y_hidden(true);
                            })
                            .width(Dimension::Px(52.0))
                            .height(Dimension::Px(52.0))
                            .flex_shrink(0.0)
                            .corner_radius(12.0)
                            .background(picture.dark);
                            cx.vstack(move |cx| {
                                cx.text(name).text_style(title).max_lines(2);
                                cx.text(what).text_style(TextStyle::label(theme).weight(400).color(theme.ink_secondary)).max_lines(1);
                            })
                            .gap(2.0)
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0));
                            let (symbol, ink) = if is_held { ("checkmark.circle.fill", theme.accent) } else { ("circle", theme.ink_secondary) };
                            Icon::system(symbol, 22.0, ink).mount(cx).a11y_hidden(true);
                        })
                        .flex_wrap(is_large)
                        .gap(theme.m)
                        .align_items(Align::Center)
                        .min_height(Dimension::Px(60.0))
                        .width(Dimension::Percent(100.0))
                        .a11y_group()
                        .a11y_label(spoken)
                        .a11y_role(A11yRole::Button)
                        .a11y_state(A11yState::selected(is_held))
                        .haptic(HapticStyle::Selection)
                        .interactive_press()
                        .on_tap(move || {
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
            .text_style(TextStyle::label(theme).color(theme.danger))
            .reactive(move |patch| patch.set_hidden(picked.error().is_none()));

        note.mount(cx, "Note", "Book ahead, go early\u{2026}", theme);

        button(cx, "Add it", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Medium)
            .on_tap(move || {
                if !form.submit() {
                    return;
                }
                let Some((kind, id)) = chosen.get() else {
                    picked.set_error("Choose somewhere to go");
                    return;
                };
                let minute = minute_of(time.get());
                store.add_stop(journey_id, index, PlaceRef::new(kind, id), minute, note.value.get());
                app.confirm(StatusKind::Success, "Stop added");
                super::close(app);
            });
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
            Rule::custom(|text| trip::parse_budget(text).is_some(), "Figures only, please, and no more than a million"),
        ],
    );
    let form = Form::new(cx, vec![name, budget]);
    let (fewest, most) = (*TRAVELLERS.start(), *TRAVELLERS.end());
    let going = existing.as_ref().map_or(2, |j| j.travellers.clamp(fewest, most));
    let travellers = cx.create_signal(going as u8);
    let when = cx.create_signal(calendar(start));
    if existing.is_none() {
        cx.restores_over(when);
    }
    let has_gone = move || !can_start_on(day_of(when.get()), today, already);
    // A journey keeps its length when it is moved, and has the one that is said when that is.
    let held = existing.as_ref().map_or(3, |j| j.days.len() as u32);
    let back = cx.create_signal(calendar(start.plus_days(i64::from(held) - 1)));
    if existing.is_none() {
        cx.restores_over(back);
    }
    let is_backwards = move || day_of(back.get()) < day_of(when.get());
    // What goes with the days that a shorter journey does not have.
    let planned: Vec<usize> = existing.as_ref().map_or_else(Vec::new, |j| j.days.iter().map(|day| day.stops.len()).collect());
    let lost = move || -> usize { planned.iter().skip(days_between(day_of(when.get()), day_of(back.get())) as usize).sum() };
    // Where it goes: the city whose page the form was opened from, or somewhere new.
    let cities = store.with(|atlas| atlas.cities.iter().map(|city| (city.id, city.name.clone())).collect::<Vec<_>>());
    let place_of = |wanted: Option<u32>| cities.iter().position(|(id, _)| Some(*id) == wanted);
    let new = place_of(store.feature().map(|city| city.id)).unwrap_or(0);
    let city = cx.create_signal(new);
    cx.restores_over(city);
    if let Some(asked) = place_of(app.planning_in.get_untracked()) {
        city.set(asked);
        app.planning_in.set(None);
    }
    let title = if id.is_some() { "Edit journey" } else { "New journey" };
    let editing = id;

    super::form(cx, app, title, vec![name, budget], move |cx| {
        prose(cx, "A name, a place, some dates, how many of you, and roughly what it is worth.", theme);
        let names: Vec<String> = cities.iter().map(|(_, name)| name.clone()).collect();
        card(cx, theme, move |cx| {
            name.mount(cx, "Name", "Coastal Portugal", theme);
            if editing.is_none() {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                native_select_picker(cx, "Where", &names, city, theme);
            }
            budget.mount(cx, "Budget", "1500", theme);
            native_stepper(cx, "Travelling", travellers, fewest as u8, most as u8, theme);
        });
        section_heading(cx, "Leaving on", theme, None);
        let last = calendar(today.plus_days(730).max(start));
        native_calendar_picker(cx, "Leaving on", when, calendar(start.min(today))..=last, theme);
        let was = std::cell::Cell::new(day_of(when.get_untracked()));
        cx.use_effect(move || {
            let now = day_of(when.get());
            let moved = was.replace(now).days_until(now);
            if moved != 0 {
                back.set(calendar(day_of(back.get_untracked()).plus_days(i64::from(moved)).max(now)));
            }
        });
        cx.text("That day has gone. Pick today or later.")
            .text_style(TextStyle::caption(theme).color(theme.danger))
            .reactive(move |patch| patch.set_hidden(!has_gone()));
        card(cx, theme, move |cx| {
            native_date_picker(cx, "Last day", back, calendar(start.min(today))..=calendar(today.plus_days(790).max(start.plus_days(60))), theme);
            cx.reactive_text(move || {
                let (from, to) = (day_of(when.get()), day_of(back.get()));
                if to < from { "It cannot end before it begins.".to_string() } else { format!("{} in all.", days(days_between(from, to))) }
            })
            .text_style(TextStyle::label(theme).color(theme.ink_secondary))
            .reactive(move |patch| patch.set_text_color(if is_backwards() { theme.danger } else { theme.ink_secondary }));
        })
        .padding(Theme::inset_vh(theme.s, theme.l));
        let is_lost = lost.clone();
        cx.reactive_text(move || match lost() {
            1 => "1 stop is on a day that goes.".to_string(),
            stops => format!("{stops} stops are on days that go."),
        })
        .text_style(TextStyle::label(theme).weight(500).color(Tone::Warning.colors(theme).1))
        .reactive(move |patch| patch.set_hidden(is_lost() == 0));
        button(cx, if editing.is_some() { "Save" } else { "Create" }, ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Medium)
            .on_tap(move || {
                if !form.submit() || has_gone() || is_backwards() {
                    return;
                }
                let Some(amount) = trip::parse_budget(&budget.value.get()) else { return };
                let plan = Plan {
                    name: name.value.get(),
                    start: day_of(when.get()),
                    end: day_of(back.get()),
                    // Another day of a journey is where the one before it is, until somebody says where.
                    city: if editing.is_none() { cities.get(city.get()).map(|(id, _)| *id) } else { None },
                    travellers: u32::from(travellers.get()),
                    budget: amount,
                };
                match editing {
                    Some(existing) => {
                        store.update_journey(existing, |j| plan.apply(j));
                        app.confirm(StatusKind::Success, "Journey saved");
                        super::close(app);
                    }
                    None => {
                        let fresh = store.plan_journey(plan);
                        app.confirm(StatusKind::Success, "Journey created");
                        // The form was laid over a page. It goes, and what it made comes.
                        super::close(app);
                        router.push(Route::Journey(fresh));
                    }
                }
            });
    });
}

/// 21 — what to pack, grouped, with its own progress.
pub fn checklist(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    if store.journey(id).is_none() {
        super::missing(cx, app, "journey");
        return;
    }
    let adding = cx.create_signal(false);
    let fresh = Field::new(cx, "", vec![Rule::required("Something to pack")]);
    let group = cx.create_signal(0usize);
    let form = Form::new(cx, vec![fresh]);
    const GROUPS: [&str; 4] = ["Documents", "Clothes", "Kit", "Health"];
    let share = move || {
        let (done, total) = store.journey(id).map_or((0, 0), |journey| journey.packed());
        if total == 0 { 0.0 } else { done as f32 / total as f32 }
    };
    // The ring lives longer than any one tick, so it goes on from where it was.
    let ring = cx.create_signal(share());
    cx.use_effect(move || {
        ring.set_if_changed(share());
    });

    let actions = vec![action("plus", "Add something", move || adding.set(true))];
    super::pushed_with(cx, app, "Packing", actions, move |cx| super::reading(cx, theme, move |cx| {
        cx.vstack(move |cx| {
            progress_ring(cx, ring, 132.0, "packed", theme);
            cx.reactive_text(move || match store.journey(id).map_or((0, 0), |journey| journey.packed()) {
                (_, 0) => "Nothing on the list yet".to_string(),
                (done, total) if done == total => "All packed. Close the bag.".to_string(),
                (done, total) => format!("{done} of {total} packed"),
            })
            .text_style(TextStyle::body(theme).weight(600));
        })
        .gap(theme.s)
        .align_items(Align::Center)
        .padding(Theme::inset_vh(theme.s, 0.0))
        .width(Dimension::Percent(100.0));
        live(cx, app, move |cx| {
            let items = store.journey(id).map_or_else(Vec::new, |journey| journey.checklist);
            if items.is_empty() {
                nothing_here(
                    cx,
                    "suitcase",
                    "Nothing listed",
                    "Write down what you would hate to forget.",
                    theme,
                    Some(("Add an item", Box::new(move || adding.set(true)))),
                );
                return;
            }
            // Grouped, in a stable order, with the index each item has in the journey itself.
            let mut grouped: BTreeMap<String, Vec<(usize, String, bool)>> = BTreeMap::new();
            for (index, item) in items.iter().enumerate() {
                grouped.entry(item.group.clone()).or_default().push((index, item.name.clone(), item.done));
            }
            for (heading, rows) in grouped {
                section_heading(cx, &heading, theme, None);
                card(cx, theme, move |cx| {
                    for (index, label, packed) in rows {
                        // `checkbox` flips its own signal on tap; the journey follows it.
                        let ticked = cx.create_signal(packed);
                        // The journey has it.
                        cx.never_restores(ticked);
                        checkbox(cx, label, ticked, theme).haptic(HapticStyle::Selection).on_tap(move || {
                            ticked.update(|v| *v = !*v);
                            store.toggle_packed(id, index);
                        });
                    }
                })
                .gap(theme.xs)
                .padding(Theme::inset_vh(theme.s, theme.l));
            }
        });
    }));
    BottomSheet::new(theme).title("Add something").detents(vec![0.5, 0.85]).mount_native(cx, adding, move |cx| {
        super::say_what_was_lost(cx, theme, &[fresh]);
        fresh.mount(cx, "What", "Walking shoes", theme);
        native_select_picker(cx, "Group", &GROUPS, group, theme);
        button(cx, "Add", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !form.submit() {
                return;
            }
            store.add_packing_item(id, fresh.value.get(), GROUPS[group.get().min(3)]);
            fresh.reset("");
            adding.set(false);
        });
    });
}

/// 22 — planned against spent, by category, with what is left, and where both are written down.
pub fn budget(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    if store.journey(id).is_none() {
        super::missing(cx, app, "journey");
        return;
    }
    // Which category is written about, in a sheet that plans for it and in one that spends on it.
    let category = cx.create_signal(0usize);
    let (planning, spending) = (cx.create_signal(false), cx.create_signal(false));
    let figure = || vec![Rule::required("How much?"), Rule::custom(|text| trip::parse_budget(text).is_some(), "Figures only, please")];
    let expense = Field::new(cx, "", figure());
    // Nothing is a plan as well: it takes the category out.
    let plan = Field::new(cx, "", vec![Rule::custom(|text| is_nothing(text) || trip::parse_budget(text).is_some(), "Figures only, please")]);
    let (expense_form, plan_form) = (Form::new(cx, vec![expense]), Form::new(cx, vec![plan]));
    let spend = move || {
        expense.reset("");
        spending.set(true);
    };
    super::pushed_with(cx, app, "Budget", vec![action("plus", "Add an expense", spend)], move |cx| super::reading(cx, theme, move |cx| {
        live(cx, app, move |cx| {
            let Some(journey) = store.journey(id) else { return };
            left_of(cx, app, &journey);
            section_heading(cx, "What it goes on", theme, None);
            by_category(cx, app, &journey, move |name, planned| {
                category.set(CATEGORIES.iter().position(|known| *known == name).unwrap_or(0));
                plan.reset(if planned == 0 { String::new() } else { planned.to_string() });
                planning.set(true);
            });
            section_heading(cx, "Written down", theme, Some(("Add an expense", Box::new(spend))));
            expenses(cx, app, id, &journey);
        });
    }));
    BottomSheet::new(theme).title("Add an expense").detents(vec![0.5, 0.85]).mount_native(cx, spending, move |cx| {
        super::say_what_was_lost(cx, theme, &[expense]);
        expense.mount(cx, "How much", "45", theme);
        native_select_picker(cx, "For", &CATEGORIES, category, theme);
        button(cx, "Write it down", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !expense_form.submit() {
                return;
            }
            let Some(amount) = trip::parse_budget(&expense.value.get()) else { return };
            store.update_journey(id, |journey| trip::spend(journey, CATEGORIES[category.get().min(CATEGORIES.len() - 1)], amount));
            spending.set(false);
            app.confirm(StatusKind::Success, "Written down");
        });
    });
    BottomSheet::new(theme).title("Plan").detents(vec![0.45, 0.8]).mount_native(cx, planning, move |cx| {
        cx.reactive_text(move || format!("What do you want to spend on {}?", CATEGORIES[category.get().min(CATEGORIES.len() - 1)].to_lowercase()))
            .text_style(TextStyle::body(theme).color(theme.ink_secondary));
        plan.mount(cx, "Planned", "500", theme);
        button(cx, "Save", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !plan_form.submit() {
                return;
            }
            let amount = trip::parse_budget(&plan.value.get()).unwrap_or(0);
            store.update_journey(id, |journey| trip::plan_for(journey, CATEGORIES[category.get().min(CATEGORIES.len() - 1)], amount));
            planning.set(false);
            app.confirm(StatusKind::Success, "Saved");
        });
    });
}

/// Whether nothing was typed, or a nought.
fn is_nothing(text: &str) -> bool {
    text.trim().chars().all(|c| c == '0')
}

/// What is left of the budget, or how far over it the journey is.
fn left_of(cx: &mut UiContext<'_>, app: App, journey: &Journey) {
    let (theme, unit) = (app.theme, app.currency());
    let sum = reckon(journey);
    let (left, travellers) = (sum.left(), journey.travellers);
    let says = money(left.unwrap_or(sum.over_by()), &unit);
    let mut line = format!("{} spent of {}", money(sum.spent, &unit), money(sum.limit, &unit));
    if travellers > 1 {
        line = format!("{line}, which is {} for each of {travellers}", money(sum.each, &unit));
    }
    card(cx, theme, move |cx| {
        cx.vstack(move |cx| {
            cx.text(if left.is_none() { "Over budget" } else { "Still to spend" })
                .text_style(TextStyle::caption(theme).weight(700).color(theme.ink_secondary));
            let style = TextStyle::display(theme).weight(700).tabular();
            let style = fixed_place(style, &says, Fit::of(cx.viewport()).in_card(theme).room());
            cx.text(says).text_style(style.color(if left.is_none() { theme.danger } else { theme.ink })).max_lines(1);
            cx.text(line).text_style(TextStyle::label(theme).color(theme.ink_secondary));
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0));
        ProgressBar::determinate(sum.fraction(), theme).label("Of the budget").mount(cx);
    });
}

/// Every category with what is planned for it and what went on it, over a bar. A tap plans for it.
fn by_category(cx: &mut UiContext<'_>, app: App, journey: &Journey, plan: impl Fn(&str, u32) + Clone + 'static) {
    let (theme, currency) = (app.theme, app.currency());
    let sum = reckon(journey);
    let (biggest, unplanned) = (sum.largest(), sum.unplanned);
    let untouched = CATEGORIES.iter().filter(|name| sum.categories.iter().all(|c| c.name != **name));
    let untouched = untouched.map(|name| trip::Category { name: (*name).to_string(), planned: 0, spent: 0 });
    let all: Vec<trip::Category> = sum.categories.iter().cloned().chain(untouched).collect();
    let unit = currency.clone();
    card(cx, theme, move |cx| {
        for category in all {
            let over = category.is_over() && category.planned > 0;
            let (name, planned, spent) = (category.name, category.planned, category.spent);
            let share = spent as f32 / biggest as f32;
            let plan_share = planned as f32 / biggest as f32;
            let line = match (spent, planned) {
                (0, 0) => "Not planned".to_string(),
                (_, 0) => format!("{}, not planned", money(spent, &currency)),
                _ => format!("{} of {}", money(spent, &currency), money(planned, &currency)),
            };
            let spoken = format!("{name}, {line}, plan");
            let (plan, about) = (plan.clone(), name.clone());
            let style = fills(Fit::of(cx.viewport()).in_card(theme), TextStyle::body(theme).weight(600), &name);
            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    cx.text(name).text_style(style).flex_grow(1.0).min_width(Dimension::Px(0.0));
                    cx.text(line).text_style(TextStyle::label(theme).tabular().color(theme.ink_secondary));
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
            .min_height(Dimension::Px(theme.min_hit))
            .width(Dimension::Percent(100.0))
            .a11y_group()
            .a11y_label(spoken)
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || plan(&about, planned));
        }
        if unplanned != 0 {
            let amount = money(unplanned.unsigned_abs() as u32, &unit);
            let line = if unplanned > 0 { format!("{amount} of the budget is not planned for anything yet.") } else { format!("The plans come to {amount} more than the budget.") };
            cx.text(line).text_style(TextStyle::label(theme).color(if unplanned > 0 { theme.ink_secondary } else { theme.danger }));
        }
    })
    .gap(theme.m);
}

/// What was written down, newest first. Each can be taken off again.
fn expenses(cx: &mut UiContext<'_>, app: App, id: u32, journey: &Journey) {
    let (theme, store, unit) = (app.theme, app.store, app.currency());
    let written: Vec<(usize, (String, u32))> = journey.spent.iter().cloned().enumerate().filter(|(_, (_, amount))| *amount > 0).collect();
    if written.is_empty() {
        cx.text("Nothing spent yet. Write it down as it happens, and this page keeps count.")
            .text_style(TextStyle::body(theme).color(theme.ink_secondary));
        return;
    }
    card(cx, theme, move |cx| {
        for (index, (name, amount)) in written.into_iter().rev() {
            let (what, spoken) = (name.clone(), format!("Take off {name}, {}", money(amount, &unit)));
            let figure = money(amount, &unit);
            cx.hstack(move |cx| {
                cx.text(name).text_style(TextStyle::body(theme)).flex_grow(1.0).min_width(Dimension::Px(0.0));
                cx.text(figure).text_style(TextStyle::body(theme).weight(600).tabular());
                icon_button(cx, "minus.circle", spoken, theme.ink_secondary, theme).on_tap(move || {
                    store.update_journey(id, |journey| {
                        if index < journey.spent.len() {
                            journey.spent.remove(index);
                        }
                    });
                    let what = what.clone();
                    app.can_undo("Taken off", move || {
                        let what = what.clone();
                        store.update_journey(id, move |journey| journey.spent.insert(index.min(journey.spent.len()), (what, amount)));
                    });
                });
            })
            .flex_wrap(true)
            .gap(theme.s)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
        }
    })
    .gap(theme.xs)
    .padding(Theme::inset_vh(theme.xs, theme.l));
}
