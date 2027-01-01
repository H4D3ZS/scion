//! Screen 26: who this is, how the app looks, what it locks with, and what it keeps.

use scion::prelude::*;

use crate::data::Appearance;
use crate::format::initials;
use crate::routes::Route;
use crate::security;
use crate::ui::{App, card, fills, live, section_heading};

use super::action;

/// The currencies the settings screen offers, matching the onboarding list.
const CURRENCIES: [&str; 5] = ["USD", "EUR", "GBP", "JPY", "AUD"];

/// 26 — profile, appearance, currency, security and data.
pub fn profile(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let saved = store.profile();
    let appearance = cx.create_signal(super::onboarding::appearance_index(saved.appearance));
    let currency = cx.create_signal(CURRENCIES.iter().position(|c| *c == saved.currency).unwrap_or(0));
    // Stored as soon as they are chosen, so what is stored is right.
    cx.never_restores(appearance);
    cx.never_restores(currency);
    let (confirm_reset, confirm_empty, editing) = (cx.create_signal(false), cx.create_signal(false), cx.create_signal(false));
    let name = Field::new(cx, saved.name.clone(), vec![Rule::required("We need something to call you"), Rule::max_len(40, "That will not fit")]);
    let email = Field::new(cx, saved.email.clone(), vec![Rule::email("That is not an email address")]);
    let who_form = Form::new(cx, vec![name, email]);
    let edit = action("pencil", "Edit name and email", move || {
        let now = store.profile();
        name.reset(now.name);
        email.reset(now.email);
        editing.set(true);
    });
    // Both controls only report themselves through their signals, so what they do hangs off those. The appearance builds the
    // tree again, because every colour in it was resolved for one appearance.
    cx.use_effect(move || {
        let picked = Appearance::ALL[appearance.get().min(Appearance::ALL.len() - 1)];
        if store.profile().appearance != picked {
            store.update_profile(move |p| p.appearance = picked);
            request_rebuild();
        }
    });
    cx.use_effect(move || {
        let picked = CURRENCIES[currency.get().min(CURRENCIES.len() - 1)];
        if store.currency() != picked {
            store.update_profile(move |p| p.currency = picked.to_string());
            app.warn_if_unsaved();
        }
    });

    super::pushed_with(cx, app, "You", vec![edit], move |cx| {
        two_columns(
            cx,
            theme,
            move |cx| {
                live(cx, app, move |cx| who(cx, app));

                section_heading(cx, "Appearance", theme, None);
                let labels: Vec<&str> = Appearance::ALL.iter().map(|a| a.label()).collect();
                SegmentedControl::new(&labels, theme).mount_native(cx, "Appearance", appearance);

                section_heading(cx, "Money", theme, None);
                card(cx, theme, move |cx| {
                    native_select_picker(cx, "Currency", &CURRENCIES, currency, theme);
                })
                .padding(Theme::inset_vh(theme.xs, theme.l));
                cx.text("This changes the sign in front of every amount. Nothing is converted.")
                    .text_style(TextStyle::label(theme).color(theme.ink_secondary).line_height(1.4));
            },
            move |cx| {
                section_heading(cx, "Security and news", theme, None);
                card(cx, theme, move |cx| {
                    let locked = store.profile().lock;
                    ListRow::new("Passcode", theme)
                        .icon("lock")
                        .trailing_text(if locked { "On" } else { "Off" })
                        .grouped(true)
                        .mount(cx, move || router.present(Route::PinManagement));
                    if let Some(sensor) = security::recognises_by().filter(|_| locked) {
                        let by_face = cx.create_signal(store.profile().recognise);
                        cx.never_restores(by_face);
                        cx.use_effect(move || {
                            let wanted = by_face.get();
                            if store.profile().recognise != wanted {
                                store.update_profile(|p| p.recognise = wanted);
                            }
                        });
                        divider(cx, theme);
                        // In line with the rows around it, which keep a little room of their own.
                        toggle_switch(cx, format!("Open with {sensor}"), by_face, theme).padding(Insets::symmetric(0.0, theme.xs));
                    }
                    divider(cx, theme);
                    ListRow::new("Alerts", theme)
                        .icon("bell")
                        .grouped(true)
                        .mount(cx, move || router.push(Route::Notifications));
                })
                .gap(0.0)
                .padding(Theme::inset_vh(theme.xs, theme.m));

                section_heading(cx, "On this phone", theme, None);
                live(cx, app, move |cx| {
                    let counts = store.with(|l| {
                        [("Transactions", l.transactions.len()), ("Accounts", l.accounts.len()), ("Budgets", l.budgets.len()), ("Goals", l.goals.len())]
                    });
                    card(cx, theme, move |cx| {
                        for (label, count) in counts {
                            key_value_row(cx, label, count.to_string(), true, theme);
                            divider(cx, theme);
                        }
                        key_value_row(cx, "Made with", format!("Scion {}", env!("CARGO_PKG_VERSION")), false, theme);
                    })
                    .gap(theme.xs);
                });
                cx.text("The ledger is on this phone and nowhere else. An export is a table of every transaction, for a spreadsheet.")
                    .text_style(TextStyle::label(theme).weight(400).color(theme.ink_secondary).line_height(1.4));
                button(cx, "Export the ledger", ButtonVariant::Secondary, theme).width(Dimension::Percent(100.0)).on_tap(move || export(app));
                button(cx, "Empty the ledger", ButtonVariant::Destructive, theme)
                    .width(Dimension::Percent(100.0))
                    .on_tap(move || confirm_empty.set(true));
                button(cx, "Start over with an example year", ButtonVariant::Destructive, theme)
                    .width(Dimension::Percent(100.0))
                    .on_tap(move || confirm_reset.set(true));
            },
        );
    });
    BottomSheet::new(theme).title("You").detents(vec![0.5, 0.9]).mount_native(cx, editing, move |cx| {
        name.mount(cx, "Name", "Alex Mercer", theme);
        email.mount(cx, "Email, if you like", "alex@example.com", theme);
        button(cx, "Save", ButtonVariant::Primary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
            if !who_form.submit() {
                return;
            }
            store.update_profile(|p| {
                p.name = name.value.get().trim().to_string();
                p.email = email.value.get().trim().to_string();
            });
            editing.set(false);
            app.confirm("Saved");
        });
    });
    AlertDialog::new("Empty the ledger?", "Every account, payment, budget and goal on this phone goes. Nothing can be recovered.", theme)
        .confirm_label("Empty it")
        .cancel_label("Keep it")
        .destructive(true)
        .mount_native(cx, confirm_empty, move || {
            store.reset_to_nothing();
            app.confirm("The ledger is empty");
            request_rebuild();
        });
    AlertDialog::new(
        "Start over?",
        "The ledger on this phone is replaced with a newly generated one. Nothing can be recovered.",
        theme,
    )
    .confirm_label("Start over")
    .cancel_label("Keep it")
    .destructive(true)
    .mount_native(cx, confirm_reset, move || {
        store.reset();
        if !app.warn_if_unsaved() {
            crate::start_over();
        }
    });
}

/// Writes the ledger into a file, and asks where it should go.
fn export(app: App) {
    let sent = app.store.export().map_err(|error| error.to_string()).and_then(|file| {
        scion::sdk::share::share_file(&file.to_string_lossy(), "text/csv", "Finance Lab ledger").map_err(|error| error.to_string())
    });
    if let Err(why) = sent {
        app.toasts.show(StatusKind::Danger, format!("It could not be exported: {why}"));
    }
}

/// Who this is.
fn who(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let saved = store.profile();
    let known = if saved.name.trim().is_empty() { "No name yet".to_string() } else { saved.name.clone() };
    let style = fills(Fit::of(cx.viewport()), TextStyle::title(theme).weight(700), &known);
    cx.vstack(move |cx| {
        avatar(cx, initials(&saved.name), 88.0, theme);
        cx.text(known).text_style(style).text_align(TextAlign::Center);
        if !saved.email.is_empty() {
            cx.text(saved.email).text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary)).text_align(TextAlign::Center);
        }
    })
    .gap(theme.xs)
    .align_items(Align::Center)
    .padding(Theme::inset_vh(theme.s, 0.0))
    .width(Dimension::Percent(100.0));
}
