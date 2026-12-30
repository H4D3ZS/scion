//! Screen 26: who this is, how the app looks, what it locks with, and what it keeps.

use scion::prelude::*;

use crate::data::Appearance;
use crate::format::{initials, money};
use crate::routes::Route;
use crate::ui::{App, nothing_here, section_heading};

/// The currencies the settings screen offers, matching the onboarding list.
const CURRENCIES: [&str; 5] = ["USD", "EUR", "GBP", "JPY", "AUD"];

/// 26 — profile, appearance, currency, security and data.
pub fn profile(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let saved = store.profile();
    let appearance = cx.create_signal(super::onboarding::appearance_index(saved.appearance));
    let currency_pick =
        cx.create_signal(CURRENCIES.iter().position(|c| *c == saved.currency).unwrap_or(0));
    let confirm_reset = cx.create_signal(false);
    let counts = store.with(|l| (l.transactions.len(), l.accounts.len(), l.budgets.len(), l.goals.len()));
    let net = store.net_worth();
    let unit = saved.currency.clone();
    let (name, email) = (saved.name.clone(), saved.email.clone());

    PageScaffold::new(theme).dock_clearance(96.0).mount_with_large_title(cx, "You", move |cx| {

        two_columns(
            cx,
            theme,
            move |cx| {
                card(cx, theme, move |cx| {
                    cx.hstack(move |cx| {
                        avatar(cx, initials(&name), 56.0, theme);
                        cx.vstack(move |cx| {
                            let known = if name.trim().is_empty() { "No name yet".to_string() } else { name };
                            cx.text(known).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
                            if !email.is_empty() {
                                cx.text(email)
                                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                                    .max_lines(1);
                            }
                            cx.text(format!("Net worth {}", money(net, &unit)))
                                .text_style(TextStyle::caption(theme).color(theme.ink_muted).tabular());
                        })
                        .gap(3.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    })
                    .gap(theme.m)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                });

                section_heading(cx, "APPEARANCE", theme, None);
                card(cx, theme, move |cx| {
                    let labels: Vec<&str> = Appearance::ALL.iter().map(|a| a.label()).collect();
                    segmented_control(cx, &labels, appearance, theme);
                    // The control only reports itself through its signal, so the side effect hangs off
                    // the signal: persist the choice and rebuild, because every colour in the tree was
                    // resolved for one appearance and cannot be re-tinted in place.
                    cx.use_effect(move || {
                        let picked = Appearance::ALL[appearance.get().min(Appearance::ALL.len() - 1)];
                        if store.profile().appearance != picked {
                            store.update_profile(move |p| p.appearance = picked);
                            request_rebuild();
                        }
                    });
                    cx.text("Light and dark are chosen here; System follows the phone.")
                        .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                })
                .gap(theme.s);

                section_heading(cx, "MONEY", theme, None);
                card(cx, theme, move |cx| {
                    select_picker(cx, "Currency", &CURRENCIES, currency_pick, theme);
                    button(cx, "Apply currency", ButtonVariant::Secondary, theme)
                        .width(Dimension::Percent(100.0))
                        .on_tap(move || {
                            let picked = CURRENCIES[currency_pick.get().min(CURRENCIES.len() - 1)].to_string();
                            store.update_profile(move |p| p.currency = picked);
                            app.confirm("Currency changed");
                        });
                })
                .gap(theme.s);

            },
            move |cx| {
                section_heading(cx, "SECURITY", theme, None);
                card(cx, theme, move |cx| {
                    list_row(cx, "lock.fill", "Passcode", theme)
                        .on_tap(move || router.push(Route::PinManagement));
                    divider(cx, theme);
                    list_row(cx, "bell.fill", "Alerts", theme)
                        .on_tap(move || router.push(Route::Notifications));
                    divider(cx, theme);
                    list_row(cx, "magnifyingglass", "Search everything", theme)
                        .on_tap(move || router.push(Route::Search));
                })
                .gap(0.0)
                .padding(Insets::all(0.0));

                section_heading(cx, "WHAT IS ON THIS PHONE", theme, None);
                let (transactions, accounts, budgets, goals) = counts;
                card(cx, theme, move |cx| {
                    key_value_row(cx, "Transactions", transactions.to_string(), true, theme);
                    divider(cx, theme);
                    key_value_row(cx, "Accounts", accounts.to_string(), true, theme);
                    divider(cx, theme);
                    key_value_row(cx, "Budgets", budgets.to_string(), true, theme);
                    divider(cx, theme);
                    key_value_row(cx, "Goals", goals.to_string(), true, theme);
                })
                .gap(0.0);

                cx.text("Everything above is synthetic, generated on this device, and written only to this device's own storage.")
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary).line_height(1.35));

                button(cx, "Start over with fresh data", ButtonVariant::Destructive, theme)
                    .width(Dimension::Percent(100.0))
                    .on_tap(move || confirm_reset.set(true));

            },
        );
        alert_dialog(
            cx,
            "Start over?",
            "The ledger on this phone is replaced with a newly generated one. Nothing can be recovered.",
            "Start over",
            confirm_reset,
            theme,
            move || {
                store.reset();
                app.confirm("Fresh ledger generated");
                request_rebuild();
            },
        );
    });
}

/// The settings screen with no profile at all, which only a corrupt store can produce.
pub fn unavailable(cx: &mut UiContext<'_>, app: App) {
    let theme = app.theme;
    nothing_here(cx, "person.crop.circle", "No profile", "Start over from the welcome screen.", theme);
}
