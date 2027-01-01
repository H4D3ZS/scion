//! Screens 23–26: documents, notifications, settings, and who is travelling.

use std::collections::BTreeMap;

use scion::prelude::*;

use crate::data::{Appearance, Day, Document, Pace, PlaceKind, PlaceRef, Region, Units};
use crate::domain::discovery::Filter;
use crate::domain::traveller::{Badge, Tally, Validity};
use crate::domain::trip::days_planned;
use crate::format::{and_list, countdown, initials, long_date};
use crate::restart;
use crate::routes::Route;
use crate::ui::{App, InterestPicker, card, live, nothing_here, prose, section_heading};

use super::action;

/// What a row does.
type Run = Box<dyn Fn()>;

/// 23 — passports, visas and bookings, soonest to expire first.
pub fn documents(cx: &mut UiContext<'_>, app: App) {
    let adding = cx.create_signal(false);
    super::pushed_with(cx, app, "Documents", vec![action("plus", "Add a document", move || adding.set(true))], move |cx| {
        super::reading(cx, app.theme, move |cx| {
            live(cx, app, move |cx| document_list(cx, app, adding));
        });
    });
    new_document(cx, app, adding);
}

/// The sheet that writes a document down.
fn new_document(cx: &mut UiContext<'_>, app: App, adding: Signal<bool>) {
    let (theme, store) = (app.theme, app.store);
    let title = Field::new(cx, "", vec![Rule::required("What is it?"), Rule::max_len(40, "That is a long name for a paper")]);
    let reference = Field::private(cx, vec![Rule::max_len(40, "That will not fit")]);
    let form = Form::new(cx, vec![title, reference]);
    let kind = cx.create_signal(0usize);
    let calendar = |day: Day| CalendarDate::new(day.year, day.month as u8, day.day as u8);
    let usual = store.today.plus_days(365);
    let until = cx.create_signal(calendar(usual));
    cx.restores_over(until);
    let (first, last) = (calendar(store.today), calendar(store.today.plus_days(20 * 365)));
    BottomSheet::new(theme).title("Add a document").detents(vec![0.65, 0.92]).mount_native(cx, adding, move |cx| {
        super::say_what_was_lost(cx, theme, &[title, reference]);
        title.mount(cx, "What it is", "Passport", theme);
        native_select_picker(cx, "Kind", &Document::KINDS, kind, theme);
        native_date_picker(cx, "Good until, or leaves on", until, first..=last, theme);
        reference.mount(cx, "Reference, if you like", "The last four are enough", theme);
        cx.text("It is written to this phone and shown on this page.").text_style(TextStyle::label(theme).color(theme.ink_secondary));
        button(cx, "Add it", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !form.submit() {
                return;
            }
            let day = until.get();
            store.add_document(Document {
                id: 0,
                title: title.value.get().trim().to_string(),
                kind: Document::KINDS[kind.get().min(Document::KINDS.len() - 1)].to_string(),
                reference: reference.value.get().trim().to_string(),
                expires: Day::new(day.year, u32::from(day.month), u32::from(day.day)),
            });
            title.reset("");
            reference.reset("");
            adding.set(false);
            app.confirm(StatusKind::Success, "Document added");
        });
    });
}

fn document_list(cx: &mut UiContext<'_>, app: App, adding: Signal<bool>) {
    let (theme, store) = (app.theme, app.store);
    let all = store.documents();
        prose(
            cx,
            "What you would be stuck without, with the day it stops being any use.",
            theme,
        );
        if all.is_empty() {
            let add: Run = Box::new(move || adding.set(true));
            nothing_here(cx, "doc.text", "No documents", "A passport, a visa, a ticket: this page says when each runs out.", theme, Some(("Add a document", add)));
            return;
        }
        for document in all {
            let left = store.days_left(&document);
            let (title, kind, reference) =
                (document.title.clone(), document.kind.clone(), document.reference.clone());
            let symbol = symbol_for(&kind);
            let (id, day) = (document.id, long_date(document.expires));
            // A ticket is for a day, and is not good until it.
            let until = match (document.is_booking(), left < 0) {
                (true, false) => format!("Leaves on {day}"),
                (true, true) => format!("Left on {day}"),
                (false, false) => format!("Good until {day}"),
                (false, true) => format!("Expired on {day}"),
            };
            let spoken = format!("{title}, {kind}, {until}");
            let line = if reference.is_empty() { kind } else { format!("{kind} \u{b7} {reference}") };
            let tone = match Validity::with_days_left(left) {
                _ if document.is_booking() => Tone::Neutral,
                Validity::Expired => Tone::Danger,
                Validity::RenewSoon => Tone::Warning,
                Validity::Good => Tone::Neutral,
            };
            let named = title.clone();
            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    cx.zstack(move |cx| {
                        Icon::system(symbol, 20.0, theme.accent).mount(cx).a11y_hidden(true);
                    })
                    .width(Dimension::Px(44.0))
                    .height(Dimension::Px(44.0))
                    .flex_shrink(0.0)
                    .justify_content(Justify::Center)
                    .align_items(Align::Center)
                    .corner_radius(theme.radius_card)
                    .background(theme.accent_soft);
                    cx.vstack(move |cx| {
                        let style = crate::ui::fills(Fit::of(cx.viewport()).in_card(theme), TextStyle::body(theme).weight(700), &title);
                        cx.text(title).text_style(style).max_lines(3);
                        cx.text(line)
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                    })
                    .gap(2.0)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                    status_pill(
                        cx,
                        countdown(left),
                        tone,
                        theme,
                    );
                    icon_button(cx, "trash", format!("Take {named} off"), theme.ink_secondary, theme).on_tap(move || {
                        if let Some(gone) = store.remove_document(id) {
                            app.can_undo(format!("{} taken off", gone.title), move || store.add_document(gone.clone()));
                        }
                    });
                })
                .flex_wrap(true)
                .gap(theme.m)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
                cx.text(until)
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
            })
            .gap(theme.s)
            .padding(Theme::inset(theme.l))
            .width(Dimension::Percent(100.0))
            .corner_radius(theme.radius_card)
            .background(theme.surface_elevated)
            .a11y_label(spoken);
        }
}

/// The symbol a kind of document wears.
fn symbol_for(kind: &str) -> &'static str {
    match kind {
        "Identity" => "person.text.rectangle",
        "Visa" => "doc.text",
        "Cover" => "cross.case",
        _ => "ticket",
    }
}

/// 24 — what is true of the journeys and documents today; read, unread, and swipe to dismiss.
pub fn notifications(cx: &mut UiContext<'_>, app: App) {
    super::pushed(cx, app, "Alerts", move |cx| {
        live(cx, app, move |cx| alert_list(cx, app));
    });
}

fn alert_list(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let all = store.alerts();
    let unread = store.unread_alerts();
        if all.is_empty() {
            nothing_here(cx, "bell.slash", "Nothing to tell you", "You are up to date.", theme, None);
            return;
        }
        cx.hstack(move |cx| {
            cx.text(match unread {
                0 => "All read".to_string(),
                1 => "1 unread".to_string(),
                n => format!("{n} unread"),
            })
            .text_style(TextStyle::body(theme).weight(600))
            .flex_grow(1.0);
            if unread > 0 {
                link_button(cx, "Mark all read", theme)
                    .a11y_label("Mark all alerts read")
                    .on_tap(move || store.mark_all_read());
            }
        })
        .flex_wrap(true)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));

        let mut grouped: BTreeMap<String, Vec<crate::data::Alert>> = BTreeMap::new();
        for alert in all {
            grouped.entry(alert.group.clone()).or_default().push(alert);
        }
        for (heading, alerts) in grouped {
            section_heading(cx, &heading, theme, None);
            for alert in alerts {
                let (id, title, detail, read) =
                    (alert.id, alert.title.clone(), alert.detail.clone(), alert.read);
                let spoken = format!("{}{title}. {detail}", if read { "" } else { "Unread. " });
                let actions = vec![SwipeAction::new("Dismiss", "xmark", theme.ink_secondary, move || {
                    store.dismiss_alert(id);
                })];
                swipe_action_row(cx, actions, theme, move |cx| {
                    cx.hstack(move |cx| {
                        cx.view(|_| {})
                            .width(Dimension::Px(8.0))
                            .height(Dimension::Px(8.0))
                            .flex_shrink(0.0)
                            .corner_radius(4.0)
                            .background(if read { theme.transparent } else { theme.accent });
                        cx.vstack(move |cx| {
                            cx.text(title)
                                .text_style(TextStyle::body(theme).weight(if read { 500 } else { 700 }))
                                .max_lines(2);
                            cx.text(detail)
                                .text_style(
                                    TextStyle::caption(theme).color(theme.ink_secondary).line_height(1.4),
                                )
                                .max_lines(3);
                        })
                        .gap(theme.xs)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    })
                    .gap(theme.s)
                    .align_items(Align::Start)
                    .padding(Theme::inset(theme.l))
                    .min_height(Dimension::Px(theme.min_hit))
                    .width(Dimension::Percent(100.0))
                    .corner_radius(theme.radius_card)
                    .background(theme.surface_elevated)
                    .a11y_group()
                    .a11y_label(spoken)
                    .a11y_role(A11yRole::Button)
                    .interactive_press()
                    .on_tap(move || store.mark_read(id));
                });
            }
        }
}

/// The currencies settings offers, in the order the picker lists them.
const CURRENCIES: [&str; 6] = ["USD", "EUR", "GBP", "JPY", "AUD", "NZD"];

/// 25 — appearance, units, currency, the data, and what this is. What is chosen is kept at once.
pub fn settings(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let me = store.traveller();
    let appearance = cx.create_signal(Appearance::ALL.iter().position(|a| *a == me.appearance).unwrap_or(0));
    let units = cx.create_signal(Units::ALL.iter().position(|u| *u == me.units).unwrap_or(0));
    let currency = cx.create_signal(CURRENCIES.iter().position(|c| *c == me.currency).unwrap_or(0));
    // Stored as soon as they are chosen, so what is stored is right.
    for setting in [appearance, units, currency] {
        cx.never_restores(setting);
    }
    let confirming = cx.create_signal(false);
    cx.use_effect(move || {
        let look = Appearance::ALL[appearance.get().min(Appearance::ALL.len() - 1)];
        let measure = Units::ALL[units.get().min(Units::ALL.len() - 1)];
        let unit = CURRENCIES[currency.get().min(CURRENCIES.len() - 1)];
        let held = store.traveller();
        if (held.appearance, held.units, held.currency.as_str()) == (look, measure, unit) {
            return;
        }
        store.update_traveller(move |me| {
            me.appearance = look;
            me.units = measure;
            me.currency = unit.to_string();
        });
        app.warn_if_unsaved();
        // Every colour of the tree was chosen for one appearance, so another one is another tree.
        if held.appearance != look {
            request_rebuild();
        }
    });

    super::pushed(cx, app, "Settings", move |cx| {
        section_heading(cx, "How it looks", theme, None);
        let looks: Vec<&str> = Appearance::ALL.iter().map(|a| a.label()).collect();
        SegmentedControl::new(&looks, theme).mount_native(cx, "Appearance", appearance);
        section_heading(cx, "How it reads", theme, None);
        card(cx, theme, move |cx| {
            let measures: Vec<&str> = Units::ALL.iter().map(|u| u.label()).collect();
            native_select_picker(cx, "Units", &measures, units, theme);
            divider(cx, theme);
            native_select_picker(cx, "Currency", &CURRENCIES, currency, theme);
        })
        .gap(0.0)
        .padding(Theme::inset_vh(theme.xs, theme.l));

        section_heading(cx, "About", theme, None);
        card(cx, theme, move |cx| {
            key_value_row(cx, "App", "Travel Lab", false, theme);
            key_value_row(cx, "Made with", format!("Scion {}", env!("CARGO_PKG_VERSION")), false, theme);
            divider(cx, theme);
            ListRow::new("Pictures", theme)
                .subtitle("And who took them")
                .grouped(true)
                .mount(cx, move || router.push(Route::Credits));
        })
        .gap(theme.xs)
        .padding(Theme::inset_vh(theme.s, theme.l));

        section_heading(cx, "The data", theme, None);
        prose(cx, "Your saved places, lists and journeys are written to this phone, and nothing of them leaves it.", theme);
        button(cx, "Reset everything", ButtonVariant::Destructive, theme)
            .width(Dimension::Percent(100.0))
            .on_tap(move || confirming.set(true));
    });
    AlertDialog::new("Reset everything?", "Your saved places, lists and journeys go. This cannot be undone.", theme)
        .confirm_label("Reset")
        .cancel_label("Keep it")
        .destructive(true)
        .mount_native(cx, confirming, move || {
            store.reset();
            store.update_traveller(|me| me.onboarded = false);
            restart();
            router.refresh_gate();
            app.set_filter(Filter::default());
            app.confirm(StatusKind::Info, "Everything reset");
        });
}

/// 26 — who is travelling: where they have been, what they are after, and their badges.
pub fn traveller(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let me = store.traveller();
    let editing = cx.create_signal(false);
    let picker = InterestPicker::new(cx, &me.interests);
    let form = Form::new(cx, vec![picker.answered]);
    let pace = cx.create_signal(Pace::ALL.iter().position(|p| *p == me.pace).unwrap_or(1));
    let naming = cx.create_signal(false);
    let name = Field::new(cx, me.name.clone(), vec![Rule::required("We need something to call you"), Rule::min_len(2, "That is too short to be a name")]);
    let name_form = Form::new(cx, vec![name]);
    let home = cx.create_signal(Region::ALL.iter().position(|region| *region == me.home).unwrap_or(0));
    let actions = vec![
        action("pencil", "Edit name and home", move || {
            let me = store.traveller();
            name.reset(me.name);
            home.set(Region::ALL.iter().position(|region| *region == me.home).unwrap_or(0));
            naming.set(true);
        }),
        action("gearshape", "Settings", move || router.push(Route::Settings)),
    ];
    super::root(cx, app, "You", actions, move |cx| {
        two_columns(
            cx,
            theme,
            move |cx| live_part(cx, app, who),
            move |cx| {
                live(cx, app, move |cx| {
                    let unread = store.unread_alerts();
                    section_heading(cx, "Yours", theme, None);
                    card(cx, theme, move |cx| {
                        let rows: [(&str, &str, String, Run); 4] = [
                            ("What you are after", "heart", "Interests and pace".into(), Box::new(move || editing.set(true))),
                            (
                                "Documents",
                                "doc.text",
                                format!("{} recorded", store.documents().len()),
                                Box::new(move || router.push(Route::Documents)),
                            ),
                            (
                                "Alerts",
                                "bell",
                                if unread == 0 { "All read".into() } else { format!("{unread} unread") },
                                Box::new(move || router.push(Route::Notifications)),
                            ),
                            ("Lists", "list.bullet.rectangle", format!("{} of them", store.lists().len()), Box::new(move || router.push(Route::Lists))),
                        ];
                        for (index, (label, symbol, line, run)) in rows.into_iter().enumerate() {
                            if index > 0 {
                                divider(cx, theme);
                            }
                            ListRow::new(label, theme).icon(symbol).subtitle(line).grouped(true).mount(cx, run);
                        }
                    })
                    .gap(0.0)
                    .padding(Theme::inset_vh(theme.xs, theme.m));
                });
            },
        );
    });
    BottomSheet::new(theme).title("What you are after").detents(vec![0.55, 0.9]).mount_native(cx, editing, move |cx| {
        picker.mount(cx, theme);
        let paces: Vec<&str> = Pace::ALL.iter().map(|p| p.label()).collect();
        SegmentedControl::new(&paces, theme).mount_native(cx, "Pace", pace);
        button(cx, "Save", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !form.submit() {
                return;
            }
            let interests = picker.interests();
            let p = Pace::ALL[pace.get().min(Pace::ALL.len() - 1)];
            store.update_traveller(move |me| {
                me.interests = interests;
                me.pace = p;
            });
            editing.set(false);
            app.confirm(StatusKind::Success, "Saved");
        });
    });
    BottomSheet::new(theme).title("You").detents(vec![0.45, 0.8]).mount_native(cx, naming, move |cx| {
        name.mount(cx, "Name", "Alex Rivera", theme);
        let regions: Vec<&str> = Region::ALL.iter().map(|region| region.label()).collect();
        native_select_picker(cx, "Where you start from", &regions, home, theme);
        button(cx, "Save", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !name_form.submit() {
                return;
            }
            let (called, from) = (name.value.get().trim().to_string(), Region::ALL[home.get().min(Region::ALL.len() - 1)]);
            store.update_traveller(move |me| {
                me.name = called;
                me.home = from;
            });
            naming.set(false);
            app.confirm(StatusKind::Success, "Saved");
        });
    });
}

fn live_part(cx: &mut UiContext<'_>, app: App, part: fn(&mut UiContext<'_>, App)) {
    live(cx, app, move |cx| part(cx, app));
}

/// The traveller, what they have done, and the countries they have been to, as the pictures of them.
fn who(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let me = store.traveller();
    let visited: Vec<_> = store.countries().into_iter().filter(|c| me.visited.contains(&c.id)).collect();
    let journeys = store.journeys();
    let tally = Tally { visited: visited.len(), saved: store.saved().len(), lists: store.lists().len(), journeys: journeys.len() };
    let planned = days_planned(&journeys);
    let name = if me.name.trim().is_empty() { "Traveller".to_string() } else { me.name.clone() };
    let interests = and_list(&me.interests.iter().map(|i| i.label()).collect::<Vec<_>>());
    let line = if interests.is_empty() { "Nothing picked yet".to_string() } else { format!("{interests}, at a {} pace", me.pace.label().to_lowercase()) };
    let style = crate::ui::fills(Fit::of(cx.viewport()), crate::ui::headline_style(theme).size(28.0).color(theme.ink), &name);
    let is_large = cx.viewport().font_scale > 1.4;
    cx.hstack(move |cx| {
        avatar(cx, initials(&name), 72.0, theme);
        cx.vstack(move |cx| {
            cx.text(name).text_style(style).max_lines(2);
            cx.text(line).text_style(TextStyle::label(theme).weight(400).color(theme.ink_secondary));
        })
        .gap(2.0)
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .flex_wrap(is_large)
    .gap(theme.l)
    .align_items(Align::Center)
    .width(Dimension::Percent(100.0));

    divider(cx, theme);
    cx.hstack(move |cx| {
        for (symbol, label, figure) in
            [("globe", "Countries", tally.visited), ("bookmark", "Saved", tally.saved), ("calendar", "Days planned", planned as usize)]
        {
            crate::ui::fact(cx, symbol, label, &figure.to_string(), theme);
        }
    })
    .flex_wrap(true)
    .gap(theme.m)
    .width(Dimension::Percent(100.0));
    divider(cx, theme);

    if !visited.is_empty() {
        section_heading(cx, "Where you have been", theme, None);
        let size = crate::ui::poster_size(cx.viewport(), theme, (132.0, 164.0), visited.iter().map(|c| c.name.as_str()));
        let margin = Fit::of(cx.viewport()).margin();
        let strip = cx
            .scroll_view(ScrollAxis::Horizontal, move |cx| {
                for country in visited {
                    let place = PlaceRef::new(PlaceKind::Country, country.id);
                    crate::ui::poster(cx, app, "been", place, size, country.region.label().to_string());
                }
            })
            .gap(theme.s);
        edge_to_edge(strip, margin);
    }

    section_heading(cx, "Badges", theme, None);
    cx.hstack(move |cx| {
        for badge in Badge::ALL {
            badge_tile(cx, badge, badge.is_earned(tally), theme);
        }
    })
    .gap(theme.s)
    .flex_wrap(true)
    .width(Dimension::Percent(100.0));
}

/// One badge: earned or not, and said either way rather than only coloured.
fn badge_tile(cx: &mut UiContext<'_>, badge: Badge, earned: bool, theme: Theme) {
    let (symbol, label) = match badge {
        Badge::Continental => ("globe.americas", "Continental"),
        Badge::Collector => ("bookmark.fill", "Collector"),
        Badge::Organised => ("list.bullet", "Organised"),
        Badge::Planner => ("airplane", "Planner"),
    };
    let spoken = format!("{label}: {}", if earned { "earned" } else { "not yet" });
    let ink = if earned { theme.accent } else { theme.ink_secondary };
    cx.vstack(move |cx| {
        Icon::system(symbol, 22.0, ink).mount(cx).a11y_hidden(true);
        cx.text(label).text_style(TextStyle::caption(theme).weight(700).color(theme.ink)).max_lines(2);
        cx.text(if earned { "Earned" } else { "Not yet" })
            .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
            .max_lines(1);
    })
    .gap(theme.xs)
    .align_items(Align::Center)
    .justify_content(Justify::Center)
    .padding(Theme::inset(theme.m))
    .flex_grow(1.0)
    .min_width(Dimension::Px(0.0))
    .corner_radius(theme.radius_card)
    .background(if earned { theme.tint_on_surface(theme.accent, 0x24) } else { theme.surface_elevated })
    .a11y_group()
    .a11y_label(spoken);
}
