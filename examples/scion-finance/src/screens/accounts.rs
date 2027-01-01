//! Screens 9–11: accounts grouped by kind, one account in detail, and the account form.

use scion::prelude::*;

use crate::data::{Account, AccountKind};
use crate::domain::balance as balances;
use crate::domain::search::Filter;
use crate::format::{edit_money, money, read_money, signed_money};
use crate::routes::Route;
use crate::ui::{
    App, TINTS, account_row, amount_rules, begin_here, digits_of, between, caption, card, figure, fills, live, nothing_here, rows, section_heading, tile_colours, tint,
    transaction_row,
};

use super::action;

/// 9 — every account, grouped by kind, with the total of each group.
pub fn accounts(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let actions = vec![action("plus", "Add an account", move || router.present(Route::AccountForm(None)))];
    super::pushed_with(cx, app, "Accounts", actions, move |cx| {
        live(cx, app, move |cx| {
            if store.with(|ledger| ledger.accounts.is_empty()) {
                let words = ("building.columns", "No accounts yet", "A bank account, a card, some cash: each has a balance of its own here.");
                begin_here(cx, words, theme, ("Add an account", move || router.present(Route::AccountForm(None))));
            }
        });
        cx.vstack(move |cx| {
            caption(cx, "Net worth", theme);
            figure(cx, theme, 40.0, move || (money(store.net_worth(), &store.currency()), theme.ink));
        })
        .gap(theme.xs)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(store.with(|ledger| ledger.accounts.is_empty())));

        live(cx, app, move |cx| {
            ResponsiveGrid::with_min_width(300.0).gap(theme.m).mount(cx, move |cx| {
                for kind in AccountKind::ALL {
                    let group = store.accounts_of(kind);
                    if group.is_empty() {
                        continue;
                    }
                    let (sum, count) = (money(balances::total(&group), &store.currency()), group.len());
                    cx.vstack(move |cx| {
                        cx.hstack(move |cx| {
                            let style = fills(Fit::of(cx.viewport()), TextStyle::title(theme).weight(700), kind.label());
                            cx.text(kind.label())
                                .text_style(style)
                                .a11y_role(A11yRole::Header)
                                .flex_grow(1.0);
                            // One account is its own total.
                            if count > 1 {
                                cx.text(sum).text_style(TextStyle::label(theme).color(theme.ink_secondary).tabular());
                            }
                        })
                        .flex_wrap(true)
                        .align_items(Align::Center)
                        .margin(Insets { top: theme.s, ..Insets::ZERO })
                        .width(Dimension::Percent(100.0));
                        rows(cx, theme, move |cx| {
                            for (index, account) in group.iter().enumerate() {
                                if index > 0 {
                                    between(cx, theme);
                                }
                                account_row(cx, account, app);
                            }
                        });
                    })
                    .gap(theme.s)
                    .width(Dimension::Percent(100.0));
                }
            });
        });
    });
}

/// 10 — one account: where its balance has been, and what moved through it.
pub fn account_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (store, router) = (app.store, app.router);
    super::about(cx, move || store.account(id).map(|a| a.name), move |cx, name| {
        let Some(name) = name else {
            super::gone(cx, app, "Account", "This account is no longer in the ledger.");
            return;
        };
        let actions = vec![action("pencil", "Edit account", move || router.present(Route::AccountForm(Some(id))))];
        super::pushed_with(cx, app, name, actions, move |cx| {
            let theme = app.theme;
            two_columns(
                cx,
                theme,
                move |cx| {
                    account_tile(cx, app, id);
                    live(cx, app, move |cx| {
                        let history = store.balance_history(id, 30);
                        let Some(account) = store.account(id).filter(|_| history.len() > 1) else { return };
                        section_heading(cx, "Last 30 days", theme, None);
                        let points: Vec<f32> = history.iter().map(|c| *c as f32 / 100.0).collect();
                        let series = [LineSeries { label: "Balance".into(), points, color: Some(tint(account.tint, theme)), fill: true }];
                        card(cx, theme, move |cx| {
                            line_chart(cx, &["30 days ago", "Today"], &series, 180.0, theme);
                        });
                    });
                },
                move |cx| {
                    live(cx, app, move |cx| {
                        let moves = store.transactions(&Filter { account: Some(id), ..Filter::default() });
                        let all = move || {
                            app.set_filter(Filter { account: Some(id), ..Filter::default() });
                            router.switch_tab(Route::LEDGER_TAB);
                        };
                        section_heading(cx, "Activity", theme, (moves.len() > ACTIVITY).then(|| ("See all", Box::new(all) as Box<dyn Fn()>)));
                        if moves.is_empty() {
                            nothing_here(cx, "tray", "Nothing through here yet", "Transactions on this account show up here.", theme);
                            return;
                        }
                        rows(cx, theme, move |cx| {
                            for (index, t) in moves.iter().take(ACTIVITY).enumerate() {
                                if index > 0 {
                                    between(cx, theme);
                                }
                                transaction_row(cx, t, app, false);
                            }
                        });
                    });
                },
            );
        });
    });
}

/// How many transactions the page of an account lists itself. The ledger has the rest.
const ACTIVITY: usize = 12;

/// The account as the card it is in the wallet, with what is on it.
fn account_tile(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    live(cx, app, move |cx| {
        let Some(account) = store.account(id) else { return };
        let (from, to) = tile_colours(account.tint);
        let (ink, kind, last4) = (0xFFFF_FFFF, account.kind, digits_of(&account).to_string());
        let owes = kind.is_liability() && account.balance <= 0;
        // The word over it says which way it is, so the figure has no sign as well.
        let held = money(if owes { -account.balance } else { account.balance }, &store.currency());
        let style = TextStyle::display(theme).size(38.0).weight(700).tabular().letter_spacing(-0.02).color(ink);
        let style = fixed_place(style, &held, Fit::of(cx.viewport()).within_padding(theme.l).room());
        cx.vstack(move |cx| {
            cx.hstack(move |cx| {
                Icon::system(kind.symbol(), 24.0, ink).mount(cx).a11y_hidden(true);
                Spacer::new(cx);
                if !last4.is_empty() {
                    cx.text(format!("\u{2022}\u{2022}\u{2022}\u{2022} {last4}")).text_style(TextStyle::label(theme).weight(600).color(ink).tabular());
                }
            })
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
            cx.view(|_| {}).height(Dimension::Px(theme.xxl));
            cx.text(if owes { "Owed" } else if kind.is_liability() { "In credit" } else { "Available" }).text_style(TextStyle::label(theme).weight(500).color(ink));
            cx.text(held).text_style(style).max_lines(1);
        })
        .gap(2.0)
        .padding(Theme::inset(theme.l))
        .width(Dimension::Percent(100.0))
        .corner_radius(theme.radius_card)
        .background(to)
        .gradient(Gradient::linear(50.0, [from, to]))
        .a11y_group();
    });
}

/// 11 — add an account, or edit the one with this id.
pub fn account_form(cx: &mut UiContext<'_>, app: App, id: Option<u32>) {
    let (theme, store) = (app.theme, app.store);
    let existing = id.and_then(|id| store.account(id));
    let seed = existing.clone().unwrap_or(Account {
        id: 0,
        name: String::new(),
        kind: AccountKind::Checking,
        last4: String::new(),
        balance: 0,
        tint: 0,
    });

    let name = Field::new(
        cx,
        seed.name.clone(),
        vec![Rule::required("An account needs a name"), Rule::max_len(28, "Too long for a card")],
    );
    let last4 = Field::new(
        cx,
        digits_of(&seed).to_string(),
        vec![Rule::custom(|v| v.is_empty() || (v.len() == 4 && v.chars().all(|c| c.is_ascii_digit())), "Four digits, or leave it empty")],
    );
    let balance = Field::for_number(
        cx,
        if existing.is_some() { edit_money(seed.balance, &store.currency()) } else { String::new() },
        amount_rules(Some("A starting balance, even if it is 0"), &store.currency()),
    );
    let form = Form::new(cx, vec![name, last4, balance]);
    let kind = cx.create_signal(AccountKind::ALL.iter().position(|k| *k == seed.kind).unwrap_or(0));
    let chosen_tint = cx.create_signal(seed.tint as usize);
    cx.restores(chosen_tint);
    let title = if id.is_some() { "Edit account" } else { "New account" };

    let deleting = cx.create_signal(false);
    super::form(cx, app, title, vec![name, last4, balance], move |cx| {
        card(cx, theme, move |cx| {
            name.mount(cx, "Name", "Everyday checking", theme);
            let labels: Vec<&str> = AccountKind::ALL.iter().map(|k| k.label()).collect();
            native_select_picker(cx, "Kind", &labels, kind, theme);
            last4.mount(cx, "Last four digits", "4821", theme);
            balance.mount(cx, "Balance", edit_money(0, &store.currency()), theme);
        })
        .gap(theme.m);

        section_heading(cx, "Colour", theme, None);
        cx.hstack(move |cx| {
            for index in 0..TINTS {
                let color = tile_colours(index as u8).0;
                cx.zstack(move |cx| {
                    cx.view(|_| {})
                        .width(Dimension::Px(28.0))
                        .height(Dimension::Px(28.0))
                        .corner_radius(14.0)
                        .background(color);
                })
                .width(Dimension::Px(theme.min_hit))
                .height(Dimension::Px(theme.min_hit))
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .corner_radius(theme.min_hit / 2.0)
                .a11y_role(A11yRole::Button)
                .a11y_label(format!("Colour {}", index + 1))
                .reactive(move |patch| {
                    let on = chosen_tint.get() == index;
                    patch.set_a11y_state(A11yState::selected(on));
                    patch.set_background_color(if on {
                        theme.tint_on_surface(color, 0x33)
                    } else {
                        theme.transparent
                    });
                })
                .interactive_press()
                .on_tap(move || chosen_tint.set(index));
            }
        })
        .gap(theme.xs)
        .wrap()
        .width(Dimension::Percent(100.0));

        button(cx, "Save", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Light)
            .on_tap(move || {
                if !form.submit() {
                    return;
                }
                let Some(cents) = read_money(&balance.value.get()) else { return };
                let picked_kind = AccountKind::ALL[kind.get().min(AccountKind::ALL.len() - 1)];
                let account = Account {
                    id: id.unwrap_or(0),
                    name: name.value.get(),
                    kind: picked_kind,
                    last4: last4.value.get(),
                    balance: balances::entered(picked_kind, cents, existing.as_ref()),
                    tint: (chosen_tint.get() % TINTS) as u8,
                };
                store.save_account(account);
                app.confirm(if id.is_some() { "Account saved" } else { "Account added" });
                super::close(app);
            });

        if let Some(existing_id) = id {
            if store.with(|l| l.accounts.first().is_some_and(|first| first.id != existing_id)) {
                button(cx, "Put it first", ButtonVariant::Secondary, theme).width(Dimension::Percent(100.0)).on_tap(move || {
                    store.put_account_first(existing_id);
                    app.confirm("It stands before the others now");
                    super::close(app);
                });
            }
            button(cx, "Delete account", ButtonVariant::Destructive, theme)
                .width(Dimension::Percent(100.0))
                .on_tap(move || deleting.set(true));
            let balance_now = store.account(existing_id).map_or(0, |a| a.balance);
            let unit = store.currency();
            cx.text(format!("Balance on record: {}. Another one is written into the ledger as a correction of today.", signed_money(balance_now, &unit)))
                .text_style(TextStyle::caption(theme).color(theme.ink_muted));
        }
    });
    if let Some(id) = id {
        let count = store.with(|l| l.transactions.iter().filter(|t| t.account == id).count());
        let goes = match count {
            0 => "Nothing went through it.".to_string(),
            1 => "The one transaction on it goes with it.".to_string(),
            count => format!("The {count} transactions on it go with it, and out of every total they were counted in."),
        };
        AlertDialog::new("Delete this account?", format!("{goes} This cannot be undone."), theme)
            .confirm_label("Delete it")
            .cancel_label("Keep it")
            .destructive(true)
            .mount_native(cx, deleting, move || {
                super::close(app);
                // Its own page is under the form, and has nothing left to show.
                if app.router.current() == Route::Account(id) {
                    app.router.pop();
                }
                store.delete_account(id);
                app.confirm("Account deleted");
            });
    }
}
