//! Screens 23–26: documents, notifications, settings, and who is travelling.

use std::collections::BTreeMap;

use scion::prelude::*;

use crate::data::{Appearance, Pace, Units};
use crate::domain::discovery::Filter;
use crate::domain::traveller::{Badge, Tally, Validity};
use crate::domain::trip::days_planned;
use crate::format::{and_list, countdown, initials, long_date};
use crate::restart;
use crate::routes::Route;
use crate::ui::{App, InterestPicker, nothing_here, prose, section_heading};

/// 23 — passports, visas and bookings, soonest to expire first.
pub fn documents(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let all = store.documents();

    super::pushed(cx, app, "Documents", move |cx| {
        prose(
            cx,
            "What you would be stuck without, with the date it stops being any use. Reference numbers here are made up.",
            theme,
        );
        if all.is_empty() {
            nothing_here(cx, "doc.text", "No documents", "Nothing is recorded yet.", theme, None);
            return;
        }
        for document in all {
            let left = store.days_left(&document);
            let (title, kind, reference) =
                (document.title.clone(), document.kind.clone(), document.reference.clone());
            let symbol = symbol_for(&kind);
            let expires = long_date(document.expires);
            let spoken = format!("{title}, {kind}, expires {expires}");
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
                        cx.text(title).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
                        cx.text(format!("{kind} \u{b7} {reference}"))
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                    })
                    .gap(2.0)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                    status_pill(
                        cx,
                        countdown(left),
                        match Validity::with_days_left(left) {
                            Validity::Expired => Tone::Danger,
                            Validity::RenewSoon => Tone::Warning,
                            Validity::Good => Tone::Neutral,
                        },
                        theme,
                    );
                })
                .flex_wrap(true)
                .gap(theme.m)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
                cx.text(format!("Valid until {expires}"))
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
            })
            .gap(theme.s)
            .padding(Theme::inset(theme.l))
            .width(Dimension::Percent(100.0))
            .corner_radius(theme.radius_card)
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .a11y_group()
            .a11y_label(spoken);
        }
    });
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

/// 24 — price alerts, document reminders and countdowns; read, unread, and swipe to dismiss.
pub fn notifications(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let all = store.alerts();
    let unread = store.unread_alerts();

    super::pushed(cx, app, "Alerts", move |cx| {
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
            section_heading(cx, &heading.to_uppercase(), theme, None);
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
    });
}

/// The currencies settings offers, in the order the picker lists them.
const CURRENCIES: [&str; 6] = ["USD", "EUR", "GBP", "JPY", "AUD", "NZD"];

/// 25 — appearance, units, currency, the data, and what this is.
pub fn settings(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let me = store.traveller();
    let appearance = cx.create_signal(Appearance::ALL.iter().position(|a| *a == me.appearance).unwrap_or(0));
    let units = cx.create_signal(Units::ALL.iter().position(|u| *u == me.units).unwrap_or(0));
    let currency = cx.create_signal(CURRENCIES.iter().position(|c| *c == me.currency).unwrap_or(0));
    let confirming = cx.create_signal(false);
    let appearances: Vec<&str> = Appearance::ALL.iter().map(|a| a.label()).collect();
    let unit_labels: Vec<&str> = Units::ALL.iter().map(|u| u.label()).collect();

    super::pushed(cx, app, "Settings", move |cx| {
        section_heading(cx, "HOW IT LOOKS", theme, None);
        card(cx, theme, move |cx| {
            segmented_control(cx, &appearances, appearance, theme);
            cx.text("Light and dark are both drawn from the same tokens; the whole screen is built for whichever is on.")
                .text_style(TextStyle::caption(theme).color(theme.ink_secondary).line_height(1.4));
        });
        section_heading(cx, "HOW IT READS", theme, None);
        card(cx, theme, move |cx| {
            segmented_control(cx, &unit_labels, units, theme);
            divider(cx, theme);
            select_picker(cx, "Currency", &CURRENCIES, currency, theme);
        });
        button(cx, "Save", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(
            move || {
                let look = Appearance::ALL[appearance.get().min(Appearance::ALL.len() - 1)];
                let measure = Units::ALL[units.get().min(Units::ALL.len() - 1)];
                let money = CURRENCIES[currency.get().min(CURRENCIES.len() - 1)].to_string();
                store.update_traveller(move |me| {
                    me.appearance = look;
                    me.units = measure;
                    me.currency = money;
                });
                app.confirm(StatusKind::Success, "Saved. The appearance applies from the next launch.");
            },
        );

        section_heading(cx, "THE DATA", theme, None);
        card(cx, theme, move |cx| {
            cx.text("Everything is written to this phone, and nothing leaves it. Resetting throws away your saved places, lists and journeys and writes a fresh world.")
                .text_style(TextStyle::caption(theme).color(theme.ink_secondary).line_height(1.4));
            button(cx, "Reset everything", ButtonVariant::Destructive, theme)
                .width(Dimension::Percent(100.0))
                .on_tap(move || confirming.set(true));
        });

        section_heading(cx, "ABOUT", theme, None);
        card(cx, theme, move |cx| {
            key_value_row(cx, "Application", "Scion Travel Lab", false, theme);
            key_value_row(cx, "Framework", format!("Scion {}", env!("CARGO_PKG_VERSION")), false, theme);
            key_value_row(cx, "Pictures", "Generated on this device", false, theme);
            key_value_row(cx, "Network", "None", false, theme);
        });

        AlertDialog::new(
            "Reset everything?",
            "Your saved places, lists and journeys go. This cannot be undone.",
            theme,
        )
        .confirm_label("Reset")
        .cancel_label("Keep it")
        .mount(cx, confirming, move || {
            store.reset();
            store.update_traveller(|me| me.onboarded = false);
            restart();
            router.refresh_gate();
            app.set_filter(Filter::default());
            app.confirm(StatusKind::Info, "Everything reset");
        });
    });
}

/// 26 — who is travelling: where they have been, what they are after, and their badges.
pub fn traveller(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let me = store.traveller();
    let countries = store.countries();
    let visited: Vec<_> = countries.iter().filter(|c| me.visited.contains(&c.id)).cloned().collect();
    let visited_count = visited.len();
    let saved = store.saved().len();
    let lists = store.lists().len();
    let journeys = store.journeys();
    let planned_days = days_planned(&journeys);
    let tally = Tally { visited: visited_count, saved, lists, journeys: journeys.len() };
    let regions: Vec<String> = {
        let mut seen: Vec<String> = visited.iter().map(|c| c.region.label().to_string()).collect();
        seen.sort_unstable();
        seen.dedup();
        seen
    };
    let name = if me.name.trim().is_empty() { "Traveller".to_string() } else { me.name.clone() };
    let editing = cx.create_signal(false);
    let picker = InterestPicker::new(cx, &me.interests);
    let form = Form::new(cx, vec![picker.answered]);
    let pace = cx.create_signal(Pace::ALL.iter().position(|p| *p == me.pace).unwrap_or(1));
    let paces: Vec<&str> = Pace::ALL.iter().map(|p| p.label()).collect();
    let interests = and_list(&me.interests.iter().map(|i| i.label()).collect::<Vec<_>>());
    let unread = store.unread_alerts();

    super::root(cx, app, "You", move |cx| {
        two_columns(
            cx,
            theme,
            move |cx| {
                cx.hstack(move |cx| {
                    avatar(cx, initials(&name), 64.0, theme);
                    cx.vstack(move |cx| {
                        cx.text(name.clone()).text_style(TextStyle::title(theme).weight(800)).max_lines(1);
                        cx.text(if interests.is_empty() {
                            "Nothing picked yet".to_string()
                        } else {
                            format!("{interests} \u{b7} {} pace", me.pace.label().to_lowercase())
                        })
                        .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                        .max_lines(2);
                    })
                    .gap(theme.xs)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                })
                .gap(theme.m)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));

                cx.hstack(move |cx| {
                    for (label, figure, symbol) in
                        [("Countries", visited_count.to_string(), "globe"), ("Saved", saved.to_string(), "bookmark"), ("Days planned", planned_days.to_string(), "calendar")]
                    {
                        StatTile::new(label, figure, theme).icon(symbol).mount(cx).width(Dimension::Auto).flex_grow(1.0);
                    }
                })
                .flex_wrap(true)
                .gap(theme.s)
                .width(Dimension::Percent(100.0));

                if !regions.is_empty() {
                    section_heading(cx, "WHERE YOU HAVE BEEN", theme, None);
                    cx.hstack(move |cx| {
                        for region in regions {
                            status_pill(cx, region, Tone::Accent, theme);
                        }
                    })
                    .gap(theme.xs)
                    .flex_wrap(true)
                    .width(Dimension::Percent(100.0));
                }

                section_heading(cx, "BADGES", theme, None);
                cx.hstack(move |cx| {
                    for badge in Badge::ALL {
                        badge_tile(cx, badge, badge.is_earned(tally), theme);
                    }
                })
                .gap(theme.s)
                .flex_wrap(true)
                .width(Dimension::Percent(100.0));

            },
            move |cx| {
                section_heading(cx, "SETTINGS", theme, None);
                ListRow::new("What you are after", theme)
                    .icon("heart")
                    .subtitle("Interests and pace")
                    .mount(cx, move || editing.set(true));
                ListRow::new("Documents", theme)
                    .icon("doc.text")
                    .subtitle(format!("{} recorded", store.documents().len()))
                    .mount(cx, move || router.push(Route::Documents));
                ListRow::new("Alerts", theme)
                    .icon("bell")
                    .subtitle(match unread {
                        0 => "All read".to_string(),
                        n => format!("{n} unread"),
                    })
                    .mount(cx, move || router.push(Route::Notifications));
                ListRow::new("Lists", theme)
                    .icon("list.bullet.rectangle")
                    .subtitle(format!("{lists} of them"))
                    .mount(cx, move || router.push(Route::Lists));
                ListRow::new("Settings", theme)
                    .icon("gearshape")
                    .subtitle("Appearance, units, data")
                    .mount(cx, move || router.push(Route::Settings));

            },
        );
        BottomSheet::new(theme).title("What you are after").detents(vec![0.5, 0.85]).mount(
            cx,
            editing,
            move |cx| {
                picker.mount(cx, theme);
                segmented_control(cx, &paces, pace, theme);
                button(cx, "Save", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(
                    move || {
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
                    },
                );
            },
        );
    });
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
    .background(if earned { theme.accent_soft } else { theme.surface_elevated })
    .border(theme.hairline_width, theme.hairline)
    .a11y_group()
    .a11y_label(spoken);
}
