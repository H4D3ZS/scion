//! Screens 9–11: accounts grouped by kind, one account in detail, and the account form.

use scion::prelude::*;

use crate::data::{Account, AccountKind};
use crate::domain::{balance as balances, money as typed_money};
use crate::domain::search::Filter;
use crate::format::{money, signed_money};
use crate::routes::Route;
use crate::ui::{App, TINTS, account_row, nothing_here, section_heading, tint, transaction_row};

/// 9 — every account, grouped by kind, with the total of each group.
pub fn accounts(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let currency = store.currency();

    super::pushed_wide(cx, app, "Accounts", move |cx| {
        let total = store.net_worth();
        let unit = currency.clone();
        card(cx, theme, move |cx| {
            cx.text("Total").text_style(TextStyle::label(theme).color(theme.ink_secondary).letter_spacing(0.06));
            cx.text(money(total, &unit))
                .text_style(TextStyle::display(theme).weight(800).tabular())
                .max_lines(1);
        })
        .gap(theme.xs);

        ResponsiveGrid::with_min_width(300.0).gap(theme.m).mount(cx, move |cx| {
        for kind in AccountKind::ALL {
            let group = store.accounts_of(kind);
            if group.is_empty() {
                continue;
            }
            let sum = balances::total(&group);
            let unit = currency.clone();
            cx.vstack(move |cx| {
            section_heading(cx, kind.label(), theme, None);
            card(cx, theme, move |cx| {
                for (index, account) in group.iter().enumerate() {
                    if index > 0 {
                        divider(cx, theme);
                    }
                    account_row(cx, account, app);
                }
                divider(cx, theme);
                cx.hstack(move |cx| {
                    cx.text("Subtotal")
                        .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                        .flex_grow(1.0);
                    cx.text(money(sum, &unit))
                        .text_style(TextStyle::caption(theme).weight(700).tabular().color(theme.ink_secondary));
                })
                .flex_wrap(true)
                .align_items(Align::Center)
                .padding(Theme::inset_vh(theme.s, theme.m))
                .width(Dimension::Percent(100.0));
            })
            .gap(0.0)
            .padding(Insets::all(0.0));
            })
            .gap(theme.xs)
            .width(Dimension::Percent(100.0));
        }
        });

        button(cx, "Add an account", ButtonVariant::Secondary, theme)
            .width(Dimension::Percent(100.0))
            .max_width(Dimension::Px(420.0))
            .on_tap(move || router.push(Route::AccountForm(None)));
    });
}

/// 10 — one account: where its balance has been, and what moved through it.
pub fn account_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let Some(account) = store.account(id) else {
        super::pushed(cx, app, "Account", move |cx| {
            nothing_here(cx, "questionmark.circle", "Gone", "This account is no longer in the ledger.", theme);
        });
        return;
    };
    let currency = store.currency();
    let history = store.balance_history(account.id, 30);
    let moves = store.transactions(&Filter { account: Some(id), ..Filter::default() });
    let (name, kind, last4, balance) =
        (account.name.clone(), account.kind, account.last4.clone(), account.balance);
    let color = tint(account.tint, theme);
    let title = name.clone();
    let unit = currency.clone();

    super::pushed_wide(cx, app, &title, move |cx| {
        two_columns(
            cx,
            theme,
            move |cx| {
                card(cx, theme, move |cx| {
                    cx.hstack(move |cx| {
                        cx.zstack(move |cx| {
                            Icon::system(kind.symbol(), 22.0, color).mount(cx);
                        })
                        .width(Dimension::Px(48.0))
                        .height(Dimension::Px(48.0))
                        .justify_content(Justify::Center)
                        .align_items(Align::Center)
                        .corner_radius(16.0)
                        .background(theme.tint_on_surface(color, 0x22));
                        cx.vstack(move |cx| {
                            cx.text(name).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
                            cx.text(format!("{} · •••• {last4}", kind.label()))
                                .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        })
                        .gap(2.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                        icon_button(cx, "square.and.pencil", "Edit account", theme.ink_secondary, theme)
                            .on_tap(move || router.push(Route::AccountForm(Some(id))));
                    })
                    .gap(theme.m)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                    divider(cx, theme);
                    cx.text(money(balance, &unit))
                        .text_style(
                            TextStyle::display(theme)
                                .weight(800)
                                .tabular()
                                .color(if balance < 0 { theme.danger } else { theme.ink }),
                        )
                        .max_lines(1);
                    cx.text(if kind.is_liability() { "Owed" } else { "Available" })
                        .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                })
                .gap(theme.s);

                if history.len() > 1 {
                    section_heading(cx, "LAST 30 DAYS", theme, None);
                    let points: Vec<f32> = history.iter().map(|c| *c as f32 / 100.0).collect();
                    let series = [LineSeries {
                        label: "Balance".into(),
                        points,
                        color: Some(color),
                        fill: true,
                    }];
                    card(cx, theme, move |cx| {
                        line_chart(cx, &["30d ago", "20d", "10d", "Today"], &series, 160.0, theme);
                    });
                }

            },
            move |cx| {
                section_heading(cx, "ACTIVITY", theme, None);
                if moves.is_empty() {
                    nothing_here(cx, "tray", "Nothing through here yet", "Transactions on this account show up here.", theme);
                    return;
                }
                card(cx, theme, move |cx| {
                    for (index, t) in moves.iter().take(25).enumerate() {
                        if index > 0 {
                            divider(cx, theme);
                        }
                        transaction_row(cx, t, app, false);
                    }
                })
                .gap(0.0)
                .padding(Insets::all(0.0));
            },
        );
    });
}

/// 11 — add an account, or edit the one with this id.
pub fn account_form(cx: &mut UiContext<'_>, app: App, id: Option<u32>) {
    let (theme, store, router) = (app.theme, app.store, app.router);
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
        seed.last4.clone(),
        vec![Rule::custom(|v| v.is_empty() || (v.len() == 4 && v.chars().all(|c| c.is_ascii_digit())), "Four digits, or leave it empty")],
    );
    let balance = Field::new(
        cx,
        if existing.is_some() { typed_money::plain(seed.balance) } else { String::new() },
        vec![
            Rule::required("A starting balance, even if it is 0"),
            Rule::number("Digits only"),
            Rule::custom(typed_money::is_amount, "More than this can count"),
        ],
    );
    let form = Form::new(cx, vec![name, last4, balance]);
    let kind = cx.create_signal(AccountKind::ALL.iter().position(|k| *k == seed.kind).unwrap_or(0));
    let chosen_tint = cx.create_signal(seed.tint as usize);
    cx.restores(chosen_tint);
    let title = if id.is_some() { "Edit account" } else { "New account" };

    super::pushed(cx, app, title, move |cx| {
        card(cx, theme, move |cx| {
            name.mount(cx, "Name", "Everyday checking", theme);
            cx.text("Kind").text_style(TextStyle::label(theme).color(theme.ink_secondary));
            let labels: Vec<&str> = AccountKind::ALL.iter().map(|k| k.label()).collect();
            segmented_control(cx, &labels, kind, theme);
            last4.mount(cx, "Last four digits", "4821", theme);
            balance.mount(cx, "Balance", "0.00", theme);
        })
        .gap(theme.m);

        section_heading(cx, "TINT", theme, None);
        cx.hstack(move |cx| {
            for index in 0..TINTS {
                let color = tint(index as u8, theme);
                cx.zstack(move |cx| {
                    cx.view(|_| {})
                        .width(Dimension::Px(22.0))
                        .height(Dimension::Px(22.0))
                        .corner_radius(11.0)
                        .background(color);
                })
                .width(Dimension::Px(theme.min_hit))
                .height(Dimension::Px(theme.min_hit))
                .justify_content(Justify::Center)
                .align_items(Align::Center)
                .corner_radius(theme.min_hit / 2.0)
                .a11y_role(A11yRole::Button)
                .a11y_label(format!("Tint {}", index + 1))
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
                let Some(cents) = typed_money::parse(&balance.value.get()) else { return };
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
                router.pop();
            });

        if let Some(existing_id) = id {
            let balance_now = store.account(existing_id).map_or(0, |a| a.balance);
            let unit = store.currency();
            cx.text(format!("Balance on record: {}", signed_money(balance_now, &unit)))
                .text_style(TextStyle::caption(theme).color(theme.ink_muted));
        }
    });
}
