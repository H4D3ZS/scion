//! Screens 12–15: the virtualized ledger, the filter sheet, one transaction, and the form that
//! writes one. The delete confirmation lives here too, mounted once over the whole app.

use std::rc::Rc;

use scion::prelude::*;

use crate::data::{Category, Day, Transaction};
use crate::domain::money as typed_money;
use crate::domain::search::Filter;
use crate::format::{long_date, money, short_date, signed_money};
use crate::routes::Route;
use crate::ui::{
    App, Rows, category_badge, chip_tint, nothing_here, section_heading, transaction_cell, transaction_cell_height,
};

/// How wide the ledger is where the transaction that is chosen stands beside it.
const LEDGER_WIDTH: f32 = 340.0;
/// The row of tabs under the page.
const TAB_DOCK: f32 = 60.0;

/// 12 — every transaction the filter allows. On a wide window the one that is chosen stands beside the list.
pub fn transactions(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    if !Fit::of(cx.viewport()).has_two_columns(theme) {
        PageScaffold::new(theme).scrollable(false).gap(theme.s).mount(cx, move |cx| ledger(cx, app, None));
        return;
    }
    // The app remembers it: this screen is built again after each change of the ledger.
    let shown = app.chosen;
    if shown.get_untracked().is_none_or(|id| store.transaction(id).is_none()) {
        shown.set(store.transactions(&app.with_filter(Clone::clone)).first().map(|t| t.id));
    }
    // Down to the dock, as the page on a phone is.
    let height = cx.viewport().usable_height() - TAB_DOCK - 2.0 * theme.l;
    PageScaffold::new(theme).scrollable(false).max_content_width(1200.0).mount(cx, move |cx| {
        MasterDetail::new(theme).split_at(Breakpoint::COMPACT_MAX_EXCLUSIVE).master_width(LEDGER_WIDTH).gap(theme.xl).mount(
            cx,
            move |cx| {
                cx.vstack(move |cx| ledger(cx, app, Some(shown)))
                    .gap(theme.s)
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Px(height));
            },
            move |cx| {
                let room = Fit::of(cx.viewport()).room();
                cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                    cx.dynamic(ContainerKind::VStack, move || (shown.get(), store.revision()), move |cx, (id, _)| {
                        let chosen = id.and_then(|id| store.transaction(id));
                        cx.vstack(move |cx| in_room(cx, room, |cx| match chosen {
                            Some(t) => transaction_body(cx, app, t),
                            None => nothing_here(cx, "hand.tap", "Nothing chosen", "Choose a transaction to see it here.", theme),
                        }))
                        .gap(theme.m)
                        .width(Dimension::Percent(100.0))
                    })
                    .width(Dimension::Percent(100.0));
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(height));
            },
        );
    });
}

/// The heading, what the filter lets through, and the rows, recycled through a native scroll view.
fn ledger(cx: &mut UiContext<'_>, app: App, shown: Option<Signal<Option<u32>>>) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let filter = app.filter;
    // Row height (64) plus the gap, times the rows that fit under the header and over the dock.
    let list_height = (cx.viewport().height - 200.0).max(240.0);
    let row_height = transaction_cell_height(cx.viewport(), theme);

    cx.hstack(move |cx| {
        cx.text("Spending")
            .text_style(TextStyle::display(theme).weight(800))
            .a11y_role(A11yRole::Header)
            .flex_grow(1.0);
        icon_button(cx, "line.3.horizontal.decrease", "Filters", theme.ink, theme)
            .on_tap(move || router.push(Route::Filters));
        icon_button(cx, "plus", "New transaction", theme.accent, theme)
            .on_tap(move || router.push(Route::TransactionForm(None)));
    })
    .gap(theme.xs)
    .align_items(Align::Center)
    .width(Dimension::Percent(100.0));

    // What the filter lets through. It reads the filter and the ledger, and everything below reads
    // it, so the count, the empty state and the recycled cells all move together.
    let rows: Rows = cx.use_derived(move || Rc::new(filter.with(|f| store.transactions(f))));

    filter_summary(cx, app);

    cx.reactive_text(move || {
        match rows.with(|rows| rows.len()) {
            0 => "No transactions".into(),
            1 => "1 transaction".into(),
            n => format!("{n} transactions"),
        }
    })
    .text_style(TextStyle::caption(theme).color(theme.ink_secondary));

    cx.vstack(move |cx| {
        nothing_here(
            cx,
            "tray",
            "Nothing matches",
            "Clear the filter, or add the first transaction.",
            theme,
        );
    })
    .width(Dimension::Percent(100.0))
    .reactive(move |patch| patch.set_hidden(rows.with(|rows| !rows.is_empty())));

    virtual_list(
        cx,
        move || rows.with(|rows| rows.len()),
        row_height,
        theme.xs,
        list_height,
        move |cx, index| {
            let swiped = move || rows.with(|rows| rows.get(index.get_untracked()).cloned());
            let actions = vec![
                SwipeAction::new("Delete", "trash.fill", theme.danger, move || {
                    if let Some(t) = swiped() {
                        app.confirm_delete.set(Some(t.id));
                    }
                }),
                SwipeAction::new("Clear", "checkmark.circle.fill", theme.success, move || {
                    if let Some(mut t) = swiped() {
                        t.cleared = !t.cleared;
                        store.edit_transaction(t);
                    }
                }),
            ];
            swipe_action_row(cx, actions, theme, move |cx| {
                transaction_cell(cx, index, rows, app, shown);
            })
            .width(Dimension::Percent(100.0));
        },
    )
    .width(Dimension::Percent(100.0));
}

/// The chips that say what the list is currently showing, with a way to drop each one.
fn filter_summary(cx: &mut UiContext<'_>, app: App) {
    let theme = app.theme;
    let filter = app.filter;
    cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
        chip(cx, "Clear filters", true, theme)
            .reactive(move |patch| patch.set_hidden(!filter.with(|f| f.is_active())))
            .a11y_role(A11yRole::Button)
            .on_tap(move || app.set_filter(Filter::default()));
        cx.reactive_text(move || {
            let n = filter.with(|f| f.count());
            if n == 0 { String::new() } else { format!("{n} active") }
        })
        .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
        .align_self(Align::Center)
        .reactive(move |patch| patch.set_hidden(!filter.with(|f| f.is_active())));
    })
    .gap(theme.xs)
    .align_items(Align::Center)
    .width(Dimension::Percent(100.0))
    // Without a filter there is nothing to say and nothing to take back.
    .reactive(move |patch| patch.set_hidden(!filter.with(|f| f.is_active())));
}

/// 13 — the filter screen: account, categories, amount band and date band.
pub fn filters(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let accounts = store.with(|l| l.accounts.clone());
    let current = app.with_filter(Clone::clone);

    let mut account_labels: Vec<String> = vec!["Any account".into()];
    account_labels.extend(accounts.iter().map(|a| a.name.clone()));
    let account_refs: Vec<&str> = account_labels.iter().map(String::as_str).collect();
    let account_pick = cx.create_signal(
        current.account.and_then(|id| accounts.iter().position(|a| a.id == id)).map_or(0, |i| i + 1),
    );

    let picked: Vec<Signal<bool>> = Category::SPENDING
        .iter()
        .map(|c| cx.create_signal(current.categories.contains(c)))
        .collect();
    picked.iter().for_each(|on| cx.restores(*on));
    let chosen = picked.clone();

    let min = Field::new(
        cx,
        current.min_amount.map_or(String::new(), typed_money::plain),
        vec![Rule::number("Digits only")],
    );
    let max = Field::new(
        cx,
        current.max_amount.map_or(String::new(), typed_money::plain),
        vec![Rule::number("Digits only")],
    );
    // Where each choice of period starts, in the order the control lists them.
    let starts = [
        None,
        Some(store.today.first_of_month()),
        Some(store.today.months_ago(2).first_of_month()),
        Some(store.today.months_ago(5).first_of_month()),
    ];
    let period = cx.create_signal(starts.iter().position(|start| *start == current.from).unwrap_or(0));
    let text = Field::plain(cx, current.text.clone());
    let account_ids: Vec<u32> = accounts.iter().map(|a| a.id).collect();

    super::pushed(cx, app, "Filters", move |cx| {
        card(cx, theme, move |cx| {
            select_picker(cx, "Account", &account_refs, account_pick, theme);
            text.mount(cx, "Merchant or note", "Blue Bottle", theme);
        })
        .gap(theme.m);

        section_heading(cx, "CATEGORIES", theme, None);
        cx.hstack(move |cx| {
            for (index, category) in Category::SPENDING.into_iter().enumerate() {
                let on = picked[index];
                chip(cx, category.label(), false, theme)
                    .reactive(move |patch| {
                        let selected = on.get();
                        let (fill, ink) = chip_tint(category.color(), selected, theme);
                        patch.set_background_color(fill);
                        patch.set_text_color(ink);
                        patch.set_a11y_state(A11yState::selected(selected));
                    })
                    .a11y_role(A11yRole::Button)
                    .interactive_press()
                    .on_tap(move || on.update(|v| *v = !*v));
            }
        })
        .gap(theme.xs)
        .wrap()
        .width(Dimension::Percent(100.0));

        section_heading(cx, "AMOUNT", theme, None);
        card(cx, theme, move |cx| {
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    min.mount(cx, "At least", "0.00", theme);
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
                cx.vstack(move |cx| {
                    max.mount(cx, "At most", "500.00", theme);
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        });

        section_heading(cx, "PERIOD", theme, None);
        segmented_control(cx, &["All time", "This month", "Last 3", "Last 6"], period, theme);

        cx.view(|_| {}).height(Dimension::Px(theme.s));
        cx.hstack(move |cx| {
            button(cx, "Reset", ButtonVariant::Secondary, theme)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .on_tap(move || {
                    app.set_filter(Filter::default());
                    router.pop();
                });
            button(cx, "Apply", ButtonVariant::Primary, theme)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .haptic(HapticStyle::Light)
                .on_tap(move || {
                    let categories: Vec<Category> = Category::SPENDING
                        .into_iter()
                        .enumerate()
                        .filter(|(i, _)| chosen[*i].get())
                        .map(|(_, c)| c)
                        .collect();
                    let cents = |field: Field| typed_money::parse(&field.value.get());
                    app.set_filter(Filter {
                        account: account_pick.get().checked_sub(1).and_then(|i| account_ids.get(i).copied()),
                        categories,
                        min_amount: cents(min),
                        max_amount: cents(max),
                        from: starts.get(period.get()).copied().flatten(),
                        to: None,
                        text: text.value.get(),
                    });
                    router.pop();
                });
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
    });
}

/// 14 — one transaction, with the things you can do to it.
pub fn transaction_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(t) = store.transaction(id) else {
        super::pushed(cx, app, "Transaction", move |cx| {
            nothing_here(cx, "questionmark.circle", "Gone", "This transaction was deleted.", theme);
        });
        return;
    };
    let title = t.merchant.clone();
    super::pushed(cx, app, &title, move |cx| transaction_body(cx, app, t));
}

/// The amount, where it belongs, and what can be done with it: on a screen of its own or beside the list.
fn transaction_body(cx: &mut UiContext<'_>, app: App, t: Transaction) {
    let (theme, store, router, id) = (app.theme, app.store, app.router, t.id);
    let currency = store.currency();
    let account_name = store.account_name(t.account);
    let picker = cx.create_signal(false);
    let Transaction { merchant, category, amount, date, note, recurring, cleared, .. } = t;
    let unit = currency;

    let fit = Fit::of(cx.viewport());
    let half = fit.line("Recategorize", TextStyle::body(theme).weight(700)) + 2.0 * theme.l;
    let beside = fit.beside(theme.s, &[half, half]);
    cx.vstack(move |cx| {
        category_badge(cx, category, 72.0, theme);
        cx.text(signed_money(amount, &unit))
            .text_style(
                TextStyle::display(theme)
                    .weight(800)
                    .tabular()
                    .color(if amount > 0 { theme.success } else { theme.ink }),
            )
            .max_lines(1);
        cx.text(merchant).text_style(TextStyle::title(theme).weight(700)).max_lines(2);
        status_pill(
            cx,
            if cleared { "Cleared" } else { "Pending" },
            if cleared { Tone::Success } else { Tone::Warning },
            theme,
        );
    })
    .gap(theme.s)
    .align_items(Align::Center)
    .padding(Theme::inset_vh(theme.l, 0.0))
    .width(Dimension::Percent(100.0));

    card(cx, theme, move |cx| {
        key_value_row(cx, "Category", category.label(), false, theme);
        divider(cx, theme);
        key_value_row(cx, "Account", account_name, false, theme);
        divider(cx, theme);
        key_value_row(cx, "Date", long_date(date), false, theme);
        if recurring {
            divider(cx, theme);
            key_value_row(cx, "Repeats", "Yes", false, theme);
        }
        if !note.is_empty() {
            divider(cx, theme);
            key_value_row(cx, "Note", note, false, theme);
        }
    })
    .gap(0.0);

    row_or_column(cx, beside, theme.s, move |cx| {
        button(cx, "Edit", ButtonVariant::Secondary, theme)
            .min_width(Dimension::Px(0.0))
            .on_tap(move || router.push(Route::TransactionForm(Some(id))));
        button(cx, "Recategorize", ButtonVariant::Secondary, theme)
            .min_width(Dimension::Px(0.0))
            .on_tap(move || picker.set(true));
    });

    button(cx, "Delete", ButtonVariant::Destructive, theme)
        .width(Dimension::Percent(100.0))
        .on_tap(move || app.confirm_delete.set(Some(id)));

    bottom_sheet(cx, "Move to", picker, theme, move |cx| {
        for category in Category::SPENDING {
            cx.hstack(move |cx| {
                category_badge(cx, category, 34.0, theme);
                cx.text(category.label())
                    .text_style(TextStyle::body(theme))
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                Icon::system("checkmark", 16.0, theme.accent)
                    .mount(cx)
                    .hidden(category != category_of(store, id));
            })
            .gap(theme.s)
            .align_items(Align::Center)
            .min_height(Dimension::Px(theme.min_hit))
            .width(Dimension::Percent(100.0))
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || {
                store.recategorize(id, category);
                picker.set(false);
                app.confirm(format!("Moved to {}", category.label()));
            });
        }
    });
}

/// The category a transaction is in right now, for the tick in the move sheet.
fn category_of(store: crate::store::Store, id: u32) -> Category {
    store.transaction(id).map_or(Category::Groceries, |t| t.category)
}

/// 15 — add a transaction, or edit the one with this id.
pub fn transaction_form(cx: &mut UiContext<'_>, app: App, id: Option<u32>) {
    let (theme, store, router, toasts) = (app.theme, app.store, app.router, app.toasts);
    let existing = id.and_then(|id| store.transaction(id));
    let accounts = store.with(|l| l.accounts.clone());
    let account_labels: Vec<String> = accounts.iter().map(|a| a.name.clone()).collect();
    let account_refs: Vec<&str> = account_labels.iter().map(String::as_str).collect();
    let account_ids: Vec<u32> = accounts.iter().map(|a| a.id).collect();

    let seed_date = existing.as_ref().map_or(store.today, |t| t.date);
    let merchant = Field::new(
        cx,
        existing.as_ref().map_or(String::new(), |t| t.merchant.clone()),
        vec![Rule::required("Who was paid?"), Rule::max_len(40, "That will not fit on a row")],
    );
    let amount = Field::new(
        cx,
        existing.as_ref().map_or(String::new(), |t| typed_money::plain(t.amount.abs())),
        vec![
            Rule::required("How much?"),
            Rule::number("Digits only"),
            Rule::min(0.01, "More than nothing"),
            Rule::custom(typed_money::is_amount, "More than this can count"),
        ],
    );
    let note = Field::plain(cx, existing.as_ref().map_or(String::new(), |t| t.note.clone()));
    let form = Form::new(cx, vec![merchant, amount]);
    let category = cx.create_signal(
        existing
            .as_ref()
            .and_then(|t| Category::ALL.iter().position(|c| *c == t.category))
            .unwrap_or(0),
    );
    cx.restores(category);
    let account_pick = cx.create_signal(
        existing
            .as_ref()
            .and_then(|t| accounts.iter().position(|a| a.id == t.account))
            .unwrap_or(0),
    );
    // The segmented control owns the index; the sign of the amount is derived from it on save.
    let kind = cx.create_signal(usize::from(existing.as_ref().is_some_and(|t| t.amount > 0)));
    let date = cx.create_signal(CalendarDate {
        year: seed_date.year,
        month: seed_date.month as u8,
        day: seed_date.day as u8,
    });
    let cleared = cx.create_signal(existing.as_ref().is_none_or(|t| t.cleared));
    let repeats = cx.create_signal(existing.as_ref().is_some_and(|t| t.recurring));
    let title = if id.is_some() { "Edit transaction" } else { "New transaction" };
    let today = store.today;

    super::pushed(cx, app, title, move |cx| {
        card(cx, theme, move |cx| {
            merchant.mount(cx, "Merchant", "Blue Bottle Coffee", theme);
            amount.mount(cx, "Amount", "6.50", theme);
            segmented_control(cx, &["Expense", "Income"], kind, theme);
        })
        .gap(theme.m);

        section_heading(cx, "CATEGORY", theme, None);
        cx.hstack(move |cx| {
            for (index, option) in Category::ALL.into_iter().enumerate() {
                chip(cx, option.label(), false, theme)
                    .reactive(move |patch| {
                        let on = category.get() == index;
                        let (fill, ink) = chip_tint(option.color(), on, theme);
                        patch.set_background_color(fill);
                        patch.set_text_color(ink);
                        patch.set_a11y_state(A11yState::selected(on));
                    })
                    .a11y_role(A11yRole::Button)
                    .interactive_press()
                    .on_tap(move || category.set(index));
            }
        })
        .gap(theme.xs)
        .wrap()
        .width(Dimension::Percent(100.0));

        card(cx, theme, move |cx| {
            select_picker(cx, "Account", &account_refs, account_pick, theme);
            date_picker_row(
                cx,
                "Date",
                date,
                CalendarDate { year: today.year - 1, month: 1, day: 1 },
                theme,
            );
            toggle_switch(cx, "Repeats", repeats, theme);
            toggle_switch(cx, "Cleared", cleared, theme);
            note.mount(cx, "Note", "Optional", theme);
        })
        .gap(theme.m);

        button(cx, "Save", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Light)
            .on_tap(move || {
                if !form.submit() {
                    return;
                }
                let Some(cents) = typed_money::parse(&amount.value.get()) else { return };
                let Some(account) = account_ids.get(account_pick.get()).copied() else {
                    toasts.show(StatusKind::Danger, "Add an account for it to go through first");
                    return;
                };
                let picked = date.get();
                let written = Transaction {
                    id: id.unwrap_or(0),
                    account,
                    merchant: merchant.value.get(),
                    category: Category::ALL[category.get().min(Category::ALL.len() - 1)],
                    amount: typed_money::signed(cents, kind.get() == 1),
                    date: Day::new(picked.year, u32::from(picked.month), u32::from(picked.day)),
                    note: note.value.get(),
                    recurring: repeats.get(),
                    cleared: cleared.get(),
                };
                if id.is_some() {
                    store.edit_transaction(written);
                    app.confirm("Saved");
                } else {
                    store.add_transaction(written);
                    app.confirm("Added");
                }
                router.pop();
            });
    });
}

/// 15b — the confirmation a delete waits on, mounted once over the whole app.
pub fn delete_confirmation(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let pending = app.confirm_delete;
    let visible = cx.create_signal(false);
    // One-way: a pending id opens the dialog. The dialog clears `visible` itself on either button,
    // and a second ask for the same id writes `pending` again, which re-opens it.
    cx.use_effect(move || {
        let wanted = pending.get().is_some();
        if visible.get_untracked() != wanted {
            visible.set(wanted);
        }
    });
    alert_dialog(
        cx,
        "Delete this transaction?",
        "It is removed from the ledger and from every total it was counted in.",
        "Delete",
        visible,
        theme,
        move || {
            if let Some(id) = pending.get_untracked() {
                store.delete_transaction(id);
                app.confirm("Deleted");
            }
            pending.set(None);
        },
    );
}

/// A merchant's first line in the detail header, kept short enough for one row.
#[must_use]
pub fn headline(t: &Transaction, currency: &str) -> String {
    format!("{} · {} · {}", t.merchant, money(t.amount.abs(), currency), short_date(t.date))
}
