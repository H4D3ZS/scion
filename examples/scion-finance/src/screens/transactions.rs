//! Screens 12–15: the virtualized ledger, the filter sheet, one transaction, and the form that
//! writes one. The delete confirmation lives here too, mounted once over the whole app.

use std::cell::Cell;
use std::rc::Rc;

use scion::prelude::*;

use crate::data::{Category, Cents, Day, Transaction};
use crate::domain::balance::Transfer;
use crate::domain::money as typed_money;
use crate::domain::search::Filter;
use crate::format::{edit_money, long_date, money, month_title, read_money, signed_money};
use crate::routes::Route;
use crate::store::Store;
use crate::ui::{
    App, Row, amount_rules, some_amount, begin_here, between, card, category_badge, chip_tint, choice, live, nothing_here, rows, section_heading, transaction_cell,
    transaction_cell_height, transaction_row,
};

use super::action;

/// How wide the ledger is where the transaction that is chosen stands beside it.
const LEDGER_WIDTH: f32 = 372.0;

/// 12 — every transaction the filter allows, under a header that keeps saying which month it is. On a wide window the one that
/// is chosen stands beside the list.
pub fn transactions(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    // The rows go from one edge to the other, so the screen is not a page with margins but a bar and a list.
    let margin = if is_native() { 0.0 } else { Fit::of(cx.viewport()).margin() };
    cx.screen(move |cx| {
        cx.vstack(move |cx| {
            cx.view(|_| {}).tag(SAFE_TOP_TAG);
            cx.vstack(move |cx| {
                NativeAppBar::new("Spending", theme)
                    .actions(
                        vec![
                            MenuItem::new("Filters").icon("line.3.horizontal.decrease"),
                            MenuItem::new("New transaction").icon("plus"),
                        ],
                        move |index| match index {
                            0 => router.present(Route::Filters),
                            _ => router.present(Route::TransactionForm(None)),
                        },
                    )
                    .mount(cx);
            })
            .padding(Insets::symmetric(0.0, margin))
            .width(Dimension::Percent(100.0));
            if !Fit::of(cx.viewport()).has_two_columns(theme) {
                ledger(cx, app, None);
                return;
            }
            // The application remembers it: a change of the ledger must not lose what was chosen.
            let shown = app.chosen;
            // One that has been deleted makes room for the newest, in the list as well as beside it.
            let newest = move || store.transactions(&app.filter.get()).first().map(|t| t.id);
            if shown.get_untracked().is_none_or(|id| store.transaction(id).is_none()) {
                shown.set(newest());
            }
            cx.use_effect(move || {
                let newest = newest();
                if shown.get_untracked().is_none_or(|id| store.transaction(id).is_none()) {
                    shown.set_if_changed(newest);
                }
            });
            cx.hstack(move |cx| {
                cx.vstack(move |cx| ledger(cx, app, Some(shown)))
                    .width(Dimension::Px(LEDGER_WIDTH))
                    .flex_shrink(0.0)
                    .height(Dimension::Percent(100.0));
                cx.view(|_| {}).width(Dimension::Px(theme.hairline_width)).height(Dimension::Percent(100.0)).background(theme.hairline);
                let room = (cx.viewport().usable_width() - LEDGER_WIDTH - 2.0 * theme.xl).min(640.0);
                cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                    cx.dynamic(ContainerKind::VStack, move || (shown.get(), store.revision()), move |cx, (id, _)| {
                        let chosen = id.and_then(|id| store.transaction(id));
                        cx.vstack(move |cx| in_room(cx, room, |cx| match chosen {
                            Some(t) => {
                                let id = t.id;
                                transaction_body(cx, app, t);
                                // Beside the list there is no bar that could have these.
                                row_or_column(cx, true, theme.s, move |cx| {
                                    button(cx, "Edit", ButtonVariant::Secondary, theme)
                                        .min_width(Dimension::Px(0.0))
                                        .on_tap(move || router.present(Route::TransactionForm(Some(id))));
                                    button(cx, "Delete", ButtonVariant::Destructive, theme)
                                        .min_width(Dimension::Px(0.0))
                                        .on_tap(move || app.confirm_delete.set(Some(id)));
                                });
                            }
                            None => nothing_here(cx, "hand.tap", "Nothing chosen", "Choose a transaction to see it here.", theme),
                        }))
                        .gap(theme.m)
                        .width(Dimension::Percent(100.0))
                    })
                    .width(Dimension::Percent(100.0))
                    .max_width(Dimension::Px(room))
                    .align_self(Align::Center);
                    cx.view(|_| {}).tag(SAFE_BOTTOM_TAG);
                })
                .padding(Theme::inset(theme.xl))
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .height(Dimension::Percent(100.0));
            })
            .width(Dimension::Percent(100.0))
            .flex_grow(1.0)
            .min_height(Dimension::Px(0.0));
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    })
    .tag(SAFE_SIDES_TAG)
    .background(theme.surface_elevated)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// Whether the bars here are the system's own.
fn is_native() -> bool {
    scion::scion_core::native::supports(scion::scion_core::native::NAV_BAR)
}

/// What the filter lets through, by month, recycled through a native scroll view. The month under the top edge stays there.
fn ledger(cx: &mut UiContext<'_>, app: App, shown: Option<Signal<Option<u32>>>) {
    let (theme, store) = (app.theme, app.store);
    let (viewport, filter) = (cx.viewport(), app.filter);
    let row_height = transaction_cell_height(viewport, theme);
    let head_height = 44.0 * viewport.font_scale.clamp(1.0, 2.0);
    // The rest of the window, down to its end: rows go on under a bar of glass.
    let list_height = (viewport.usable_height() - 44.0).max(240.0);

    // It reads the filter and the ledger, and everything below reads it, so the count, the empty state and the recycled cells
    // all move together.
    let lines: Lines = cx.use_derived(move || Rc::new(by_month(store, &filter.get())));
    filter_summary(cx, app, lines);

    cx.scroll_view(ScrollAxis::Vertical, move |cx| {
        cx.vstack(move |cx| {
            // Nothing at all is not the same as nothing that fits.
            cx.dynamic(ContainerKind::VStack, move || store.with(|ledger| ledger.transactions.is_empty()), move |cx, is_blank| {
                let is_blank = *is_blank;
                cx.vstack(move |cx| {
                    if is_blank {
                        let words = ("tray", "Nothing written down yet", "Every payment you add is here, newest first, with a total for each month.");
                        begin_here(cx, words, theme, ("Add a transaction", move || app.router.present(Route::TransactionForm(None))));
                    } else {
                        nothing_here(cx, "tray", "Nothing matches", "Clear the filter to see everything again.", theme);
                    }
                })
                .width(Dimension::Percent(100.0))
            })
            .width(Dimension::Percent(100.0));
        })
        .width(Dimension::Percent(100.0))
        .padding(Insets::symmetric(0.0, theme.l));
    })
    // Words that are larger than the window can be scrolled to.
    .height(Dimension::Px(list_height))
    .width(Dimension::Percent(100.0))
    .reactive(move |patch| patch.set_hidden(lines.with(|lines| !lines.is_empty())));

    // Which month is under the top edge.
    let at = cx.create_signal(0usize);
    let height_of = move |line: &Line| if matches!(line, Line::Moved(..)) { row_height } else { head_height };
    cx.zstack(move |cx| {
        scion::scion_ui::virtualize::virtual_list_scrolled(
            cx,
            move || lines.with(|lines| lines.len()),
            move |i| lines.with(|lines| lines.get(i).map_or(row_height, height_of)),
            head_height,
            list_height,
            move |y| {
                let mut top = 0.0;
                let first = lines.with(|lines| {
                    lines.iter().position(|line| {
                        top += height_of(line);
                        top > y.max(0.0)
                    })
                });
                at.set_if_changed(first.unwrap_or(0));
            },
            move |cx, index| line_cell(cx, app, lines, index, shown),
        )
        .width(Dimension::Percent(100.0));
        // The month that stays. It is drawn like the ones in the list, so nobody sees the one take over from the other.
        month_head(cx, theme, head_height, move || month_at(lines, at.get(), &store.currency()))
            .a11y_hidden(true)
            .align_self(Align::Start)
            .reactive(move |patch| patch.set_hidden(lines.with(|lines| lines.is_empty())));
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(list_height))
    .reactive(move |patch| patch.set_hidden(lines.with(|lines| lines.is_empty())));
}

/// A line of the ledger: the head of a month with what it came to, or a transaction, with what its account held after it where
/// one account is shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// The first day of the month, and everything in it added up, as far as the month has come.
    Month(Day, Cents),
    /// What is written down for a later day, and what it comes to. It is in no month yet, and in no other figure of today.
    ToCome(Cents),
    /// One transaction, and the balance after it.
    Moved(Transaction, Option<Cents>),
}

/// The lines a recycled list is reading. A signal, because everything drawn from them has to be told when the filter
/// changes them.
type Lines = Signal<Rc<Vec<Line>>>;

/// What `filter` lets through, newest first, each month under a line of its own.
fn by_month(store: Store, filter: &Filter) -> Vec<Line> {
    let moved = store.transactions(filter);
    let held = filter.account.map_or_else(Vec::new, |account| store.balances_after(account));
    let mut lines: Vec<Line> = Vec::with_capacity(moved.len() + 12);
    let mut head = None;
    for t in moved {
        let (month, is_to_come) = (t.date.first_of_month(), t.date > store.today);
        match head.and_then(|i: usize| lines.get_mut(i)) {
            Some(Line::Month(day, total)) if *day == month => *total += t.amount,
            Some(Line::ToCome(total)) if is_to_come => *total += t.amount,
            _ => {
                head = Some(lines.len());
                lines.push(if is_to_come { Line::ToCome(t.amount) } else { Line::Month(month, t.amount) });
            }
        }
        let after = held.iter().find(|(id, _)| *id == t.id).map(|(_, held)| *held);
        lines.push(Line::Moved(t, after));
    }
    lines
}

/// The month that line `index` is in, and what it came to.
fn month_at(lines: Lines, index: usize, unit: &str) -> (String, String) {
    lines.with(|lines| {
        let heads = lines.iter().take(index + 1).rev().chain(lines.first());
        let head = heads.into_iter().find_map(|line| match line {
            Line::Month(day, total) => Some((month_title(*day), *total)),
            Line::ToCome(total) => Some(("Still to come".to_string(), *total)),
            Line::Moved(..) => None,
        });
        head.map_or_else(Default::default, |(title, total)| (title, signed_money(total, unit)))
    })
}

fn month_head<'a>(
    cx: &'a mut UiContext<'_>,
    theme: Theme,
    height: f32,
    says: impl Fn() -> (String, String) + Clone + 'static,
) -> NodeBuilder<'a> {
    let total = says.clone();
    // Both share one line of a fixed height, so they grow until they fill it.
    let room = Fit::of(cx.viewport()).room().min(LEDGER_WIDTH - 2.0 * theme.l);
    let name = fixed_place(TextStyle::label(theme).weight(700).color(theme.ink), "September 2026", room * 0.56);
    let sum = fixed_place(TextStyle::label(theme).weight(600).tabular().color(theme.ink_secondary), "+$12,345.67", room * 0.42);
    cx.hstack(move |cx| {
        cx.reactive_text(move || says().0).text_style(name).max_lines(1).flex_grow(1.0);
        cx.reactive_text(move || total().1).text_style(sum).max_lines(1);
    })
    .align_items(Align::Center)
    .gap(theme.s)
    .padding(Insets::symmetric(0.0, theme.l))
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(height))
    .background(theme.surface)
}

/// One place of the recycled list. It holds the head of a month and a transaction, and shows the one that is due.
fn line_cell(cx: &mut UiContext<'_>, app: App, lines: Lines, index: Signal<usize>, shown: Option<Signal<Option<u32>>>) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let is_head = move || lines.with(|lines| matches!(lines.get(index.get()), Some(Line::Month(..) | Line::ToCome(_))));
    let moved = move || lines.with(|lines| match lines.get(index.get_untracked()) {
        Some(Line::Moved(t, _)) => Some(t.clone()),
        _ => None,
    });
    let row: Row = cx.use_derived(move || {
        lines.with(|lines| match lines.get(index.get()) {
            Some(Line::Moved(t, after)) => Some(Rc::new((t.clone(), *after))),
            _ => None,
        })
    });
    cx.zstack(move |cx| {
        let height = 44.0 * cx.viewport().font_scale.clamp(1.0, 2.0);
        month_head(cx, theme, height, move || month_at(lines, index.get(), &store.currency()))
            .reactive(move |patch| patch.set_hidden(!is_head()));
        let menu = cx.create_signal(false);
        let actions = vec![
            SwipeAction::new("Category", "tag.fill", theme.info, move || {
                if let Some(t) = moved() {
                    app.ask_where_to(&t);
                }
            }),
            SwipeAction::new("Delete", "trash.fill", theme.danger, move || {
                if let Some(t) = moved() {
                    app.confirm_delete.set(Some(t.id));
                }
            }),
        ];
        let anchor = swipe_action_row(cx, actions, theme, move |cx| {
            // On the row that is read out, so that a screen reader finds it as well.
            transaction_cell(cx, row, app, shown).on_long_press(move || menu.set(true));
        })
        .corner_radius(0.0)
        .reactive(move |patch| patch.set_hidden(is_head()))
        .id();
        let items = [
            MenuItem::new("Edit").icon("pencil"),
            MenuItem::new("Change category").icon("tag"),
            MenuItem::new("Cleared or pending").icon("checkmark.circle"),
            MenuItem::new("Delete").icon("trash").destructive().separated(),
        ];
        native_context_menu(cx, "Transaction", menu, anchor, &items, theme, move |choice| {
            let Some(t) = moved() else { return };
            match choice {
                0 => router.present(Route::TransactionForm(Some(t.id))),
                1 => app.ask_where_to(&t),
                2 => store.edit_transaction(Transaction { cleared: !t.cleared, ..t }),
                _ => app.confirm_delete.set(Some(t.id)),
            }
        });
    })
    .width(Dimension::Percent(100.0));
}

/// What the list shows while something is filtered: how much it is, and the way back.
fn filter_summary(cx: &mut UiContext<'_>, app: App, lines: Lines) {
    let theme = app.theme;
    let filter = app.filter;
    cx.hstack(move |cx| {
        cx.reactive_text(move || {
            let found = lines.with(|lines| lines.iter().filter(|line| matches!(line, Line::Moved(..))).count());
            match (found, filter.with(|f| f.count())) {
                (1, _) => "1 transaction".into(),
                (n, 1) => format!("{n} transactions, 1 filter"),
                (n, filters) => format!("{n} transactions, {filters} filters"),
            }
        })
        .text_style(TextStyle::label(theme).color(theme.ink_secondary))
        .flex_grow(1.0);
        link_button(cx, "Clear filters", theme).on_tap(move || app.set_filter(Filter::default()));
    })
    .flex_wrap(true)
    .align_items(Align::Center)
    .padding(Insets::symmetric(0.0, theme.l))
    .width(Dimension::Percent(100.0))
    .reactive(move |patch| patch.set_hidden(!filter.with(|f| f.is_active())));
}

/// 13 — the filter screen: account, categories, amount band and date band.
pub fn filters(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let accounts = store.with(|l| l.accounts.clone());
    let current = app.with_filter(Clone::clone);

    let mut account_labels: Vec<String> = vec!["Any account".into()];
    account_labels.extend(accounts.iter().map(|a| a.name.clone()));
    let account_refs: Vec<&str> = account_labels.iter().map(String::as_str).collect();
    let account_pick = cx.create_signal(
        current.account.and_then(|id| accounts.iter().position(|a| a.id == id)).map_or(0, |i| i + 1),
    );

    // One bit for each category: a signal for each would be rows without a name, and those do not come back.
    let picked = cx.create_signal(
        Category::ALL.iter().enumerate().filter(|(_, c)| current.categories.contains(c)).fold(0_u32, |all, (i, _)| all | 1 << i),
    );
    cx.restores(picked);

    let min = Field::new(
        cx,
        current.min_amount.map_or_else(String::new, |cents| edit_money(cents, &store.currency())),
        amount_rules(None, &store.currency()),
    );
    let max = Field::new(
        cx,
        current.max_amount.map_or_else(String::new, |cents| edit_money(cents, &store.currency())),
        amount_rules(None, &store.currency()),
    );
    let band = Form::new(cx, vec![min, max]);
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

    super::form(cx, app, "Filters", move |cx| {
        card(cx, theme, move |cx| {
            native_select_picker(cx, "Account", &account_refs, account_pick, theme);
            text.mount(cx, "Merchant or note", "Blue Bottle", theme);
        })
        .gap(theme.m);

        section_heading(cx, "Categories", theme, None);
        cx.hstack(move |cx| {
            for (index, category) in Category::ALL.into_iter().enumerate() {
                choice(cx, category.label(), theme)
                    .reactive(move |patch| {
                        let selected = picked.get() & 1 << index != 0;
                        let (fill, ink) = chip_tint(category.color(), selected, theme);
                        patch.set_background_color(fill);
                        patch.set_text_color(ink);
                        patch.set_a11y_state(A11yState::selected(selected));
                    })
                    .a11y_role(A11yRole::Button)
                    .interactive_press()
                    .on_tap(move || picked.update(|all| *all ^= 1 << index));
            }
        })
        .gap(theme.xs)
        .wrap()
        .width(Dimension::Percent(100.0));

        section_heading(cx, "Amount", theme, None);
        card(cx, theme, move |cx| {
            cx.hstack(move |cx| {
                cx.vstack(move |cx| {
                    min.mount(cx, "At least", edit_money(0, &store.currency()), theme);
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
                cx.vstack(move |cx| {
                    max.mount(cx, "At most", edit_money(50000, &store.currency()), theme);
                })
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0));
            })
            .gap(theme.s)
            .width(Dimension::Percent(100.0));
        });

        section_heading(cx, "Period", theme, None);
        SegmentedControl::new(&["All time", "This month", "3 months", "6 months"], theme).mount_native(cx, "Period", period);

        cx.view(|_| {}).height(Dimension::Px(theme.s));
        cx.hstack(move |cx| {
            button(cx, "Reset", ButtonVariant::Secondary, theme)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .on_tap(move || {
                    app.set_filter(Filter::default());
                    super::close(app);
                });
            button(cx, "Apply", ButtonVariant::Primary, theme)
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .haptic(HapticStyle::Light)
                .on_tap(move || {
                    // What cannot be read is said, and not left out: the list would show more than was asked for.
                    if !band.submit() {
                        return;
                    }
                    let cents = |field: Field| read_money(&field.value.get());
                    if let (Some(least), Some(most)) = (cents(min), cents(max))
                        && least > most
                    {
                        max.set_error("Less than the least");
                        return;
                    }
                    let categories: Vec<Category> = Category::ALL
                        .into_iter()
                        .enumerate()
                        .filter(|(i, _)| picked.get() & 1 << i != 0)
                        .map(|(_, c)| c)
                        .collect();
                    app.set_filter(Filter {
                        account: account_pick.get().checked_sub(1).and_then(|i| account_ids.get(i).copied()),
                        categories,
                        min_amount: cents(min),
                        max_amount: cents(max),
                        from: starts.get(period.get()).copied().flatten(),
                        to: None,
                        text: text.value.get(),
                    });
                    super::close(app);
                });
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
    });
}

/// 14 — one transaction, with the things you can do to it.
pub fn transaction_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (store, router) = (app.store, app.router);
    super::about(cx, move || store.transaction(id).is_some(), move |cx, is_there| {
        if !*is_there {
            super::gone(cx, app, "Transaction", "This transaction was deleted.");
            return;
        }
        let actions = vec![
            action("pencil", "Edit", move || router.present(Route::TransactionForm(Some(id)))),
            action("trash", "Delete", move || app.confirm_delete.set(Some(id))),
        ];
        super::pushed_with(cx, app, "Transaction", actions, move |cx| super::reading(cx, app.theme, move |cx| {
            live(cx, app, move |cx| {
                if let Some(t) = store.transaction(id) {
                    transaction_body(cx, app, t);
                }
            });
        }));
    });
}

/// The amount, where it belongs, and what can be done with it: on a screen of its own or beside the list.
fn transaction_body(cx: &mut UiContext<'_>, app: App, t: Transaction) {
    let (theme, store, router, id) = (app.theme, app.store, app.router, t.id);
    let unit = store.currency();
    let account_name = store.account_name(t.account);
    let whole = t.clone();
    let Transaction { merchant, category, amount, date, note, recurring, cleared, account, .. } = t;
    let fit = Fit::of(cx.viewport());

    let figure = signed_money(amount, &unit);
    let style = TextStyle::display(theme).size(46.0).weight(700).tabular();
    let style = fixed_place(style, &figure, fit.room()).color(if amount > 0 { theme.success } else { theme.ink });
    let name = merchant.clone();
    cx.vstack(move |cx| {
        category_badge(cx, category, 68.0, theme);
        cx.text(name).text_style(TextStyle::title(theme).weight(600)).text_align(TextAlign::Center).max_lines(2);
        cx.text(figure).text_style(style).max_lines(1);
        status_pill(
            cx,
            if cleared { "Cleared" } else { "Pending" },
            if cleared { Tone::Success } else { Tone::Warning },
            theme,
        );
    })
    .gap(theme.xs)
    .align_items(Align::Center)
    .padding(Insets { top: theme.s, bottom: theme.l, ..Insets::ZERO })
    .width(Dimension::Percent(100.0));

    card(cx, theme, move |cx| {
        ListRow::new("Category", theme)
            .trailing_text(category.label())
            .grouped(true)
            .mount(cx, move || app.ask_where_to(&whole))
            .a11y_label(format!("Category, {}, change", category.label()));
        divider(cx, theme);
        ListRow::new("Account", theme)
            .trailing_text(account_name)
            .grouped(true)
            .mount(cx, move || router.push(Route::Account(account)));
        divider(cx, theme);
        key_value_row(cx, "Date", long_date(date), false, theme).min_height(theme.min_hit).padding(Insets::symmetric(0.0, theme.xs));
        divider(cx, theme);
        key_value_row(cx, "Repeats", if recurring { "Every month" } else { "No" }, false, theme)
            .min_height(theme.min_hit)
            .padding(Insets::symmetric(0.0, theme.xs));
        divider(cx, theme);
        // The specification asks for a place for both, and says that nothing goes in it yet.
        key_value_row(cx, "Receipt", "None attached", false, theme).min_height(theme.min_hit).padding(Insets::symmetric(0.0, theme.xs));
        divider(cx, theme);
        key_value_row(cx, "Split", "Not split", false, theme).min_height(theme.min_hit).padding(Insets::symmetric(0.0, theme.xs));
        if !note.is_empty() {
            divider(cx, theme);
            key_value_row(cx, "Note", note, false, theme).min_height(theme.min_hit).padding(Insets::symmetric(0.0, theme.xs));
        }
    })
    .gap(0.0)
    .padding(Theme::inset_vh(theme.xs, theme.m));

    // The others at the same place: is this what it usually costs?
    let others: Vec<Transaction> = store
        .transactions(&Filter::default())
        .into_iter()
        .filter(|other| other.merchant == merchant && other.id != id && other.category.is_spending() && other.date <= store.today)
        .collect();
    if !others.is_empty() {
        let spent: Cents = others.iter().map(|other| other.amount).sum::<Cents>() + amount;
        section_heading(cx, &merchant, theme, None);
        cx.text(format!("{} times, {} in all", others.len() + 1, money(spent.abs(), &unit)))
            .text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary));
        rows(cx, theme, move |cx| {
            for (index, other) in others.iter().take(3).enumerate() {
                if index > 0 {
                    between(cx, theme);
                }
                transaction_row(cx, other, app, false);
            }
        });
    }
}

/// The categories one transaction can be moved to, in a sheet over whatever screen asked. Mounted once over the whole
/// application, where it is as wide as the window.
pub fn move_sheet(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let moving = app.moving;
    let open = cx.create_signal(false);
    cx.use_effect(move || {
        open.set_if_changed(moving.get().is_some());
    });
    // It is also closed by a finger, and then nothing is being moved any more.
    cx.use_effect(move || {
        if !open.get() && moving.get_untracked().is_some() {
            moving.set(None);
        }
    });
    BottomSheet::new(theme).title("Move to").detents(vec![0.55, 0.92]).mount_native(cx, open, move |cx| {
        cx.dynamic(ContainerKind::VStack, move || (moving.get(), store.revision()), move |cx, (id, _)| {
            let t = id.and_then(|id| store.transaction(id));
            let held = t.as_ref().map(|t| t.category);
            // Only what came in can be income. In any other category it is a refund.
            let came_in = t.is_some_and(|t| t.amount > 0);
            let id = *id;
            cx.vstack(move |cx| {
                for category in Category::SPENDING.into_iter().chain(came_in.then_some(Category::Income)) {
                    let is_held = held == Some(category);
                    cx.hstack(move |cx| {
                        category_badge(cx, category, 36.0, theme);
                        cx.text(category.label()).text_style(TextStyle::body(theme).weight(500)).flex_grow(1.0).min_width(Dimension::Px(0.0));
                        Icon::system("checkmark", 16.0, theme.accent).mount(cx).a11y_hidden(true).hidden(!is_held);
                    })
                    .gap(theme.m)
                    .align_items(Align::Center)
                    .min_height(Dimension::Px(52.0))
                    .width(Dimension::Percent(100.0))
                    .a11y_group()
                    .a11y_label(category.label())
                    .a11y_role(A11yRole::Button)
                    .a11y_state(A11yState::selected(is_held))
                    .haptic(HapticStyle::Selection)
                    .interactive_press()
                    .on_tap(move || {
                        let Some(id) = id else { return };
                        store.recategorize(id, category);
                        moving.set(None);
                        app.confirm(format!("Moved to {}", category.label()));
                    });
                }
            })
            .width(Dimension::Percent(100.0))
        })
        .width(Dimension::Percent(100.0));
    });
}

/// The three things a transaction can be, as the control at the top of its form counts them.
const GOES_OUT: usize = 0;
const COMES_IN: usize = 1;
const TRANSFER: usize = 2;

/// 15 — add a transaction, or edit the one with this id.
pub fn transaction_form(cx: &mut UiContext<'_>, app: App, id: Option<u32>) {
    let (theme, store, toasts) = (app.theme, app.store, app.toasts);
    let existing = id.and_then(|id| store.transaction(id));
    let accounts = store.with(|l| l.accounts.clone());
    let account_labels: Vec<String> = accounts.iter().map(|a| a.name.clone()).collect();
    let account_refs: Vec<&str> = account_labels.iter().map(String::as_str).collect();
    let account_ids: Vec<u32> = accounts.iter().map(|a| a.id).collect();
    let place_of = |id: u32| accounts.iter().position(|a| a.id == id);

    let seed_date = existing.as_ref().map_or(store.today, |t| t.date);
    let merchant = Field::new(
        cx,
        existing.as_ref().map_or(String::new(), |t| t.merchant.clone()),
        vec![Rule::required("Who was paid?"), Rule::max_len(40, "That will not fit on a row")],
    );
    let amount = Field::new(
        cx,
        existing.as_ref().map_or(String::new(), |t| edit_money(t.amount.abs(), &store.currency())),
        some_amount("How much?", &store.currency()),
    );
    let note = Field::plain(cx, existing.as_ref().map_or(String::new(), |t| t.note.clone()));
    // A transfer has no merchant: each side of it is named after the other account.
    let (form, transfer_form) = (Form::new(cx, vec![merchant, amount]), Form::new(cx, vec![amount]));
    let transfer = id.and_then(|id| store.transfer_of(id));
    // A correction stays one unless it is given a category, and nothing new is written down as one.
    let is_correction = existing.as_ref().is_some_and(|t| t.category == Category::Adjustment);
    let choices: Rc<Vec<Category>> =
        Rc::new(Category::SPENDING.into_iter().chain([Category::Income]).chain(is_correction.then_some(Category::Adjustment)).collect());
    let category = cx.create_signal(
        existing
            .as_ref()
            .and_then(|t| choices.iter().position(|c| *c == t.category))
            .unwrap_or(0),
    );
    cx.restores(category);
    let account_pick = cx.create_signal(
        existing
            .as_ref()
            .and_then(|t| place_of(transfer.as_ref().map_or(t.account, |moved| moved.from)))
            .unwrap_or(0),
    );
    // Somewhere else, so that a transfer is one from the start.
    let to_pick = cx.create_signal(transfer.as_ref().and_then(|moved| place_of(moved.to)).unwrap_or(usize::from(account_pick.get_untracked() == 0)));
    // The segmented control owns the index; the sign of the amount is derived from it on save.
    let begins = if transfer.is_some() { TRANSFER } else { usize::from(existing.as_ref().is_some_and(|t| t.amount > 0)) };
    let kind = cx.create_signal(begins);
    let calendar = |day: Day| CalendarDate { year: day.year, month: day.month as u8, day: day.day as u8 };
    let date = cx.create_signal(calendar(seed_date));
    if existing.is_none() {
        // The form of yesterday evening is as good after midnight.
        cx.restores_over(date);
    }
    let cleared = cx.create_signal(existing.as_ref().is_none_or(|t| t.cleared));
    let repeats = cx.create_signal(existing.as_ref().is_some_and(|t| t.recurring));
    let title = if id.is_some() { "Edit transaction" } else { "New transaction" };
    // A bill can be written down before it is due, and nothing here is older than two years.
    let (earliest, latest) = (Day::new(store.today.year - 2, 1, 1), Day::new(store.today.year + 1, 12, 31));
    let (earliest, latest) = (calendar(earliest.min(seed_date)), calendar(latest.max(seed_date)));
    let unit = store.currency();

    if account_ids.is_empty() {
        super::form(cx, app, title, move |cx| {
            let words = ("building.columns", "An account comes first", "Money goes out of an account, or into one. Add the one you use most.");
            begin_here(cx, words, theme, ("Add an account", move || {
                app.router.dismiss_animated(false);
                app.router.present(Route::AccountForm(None));
            }));
        });
        return;
    }
    let chosen = Rc::clone(&choices);
    let incomes = Category::SPENDING.len();
    super::form(cx, app, title, move |cx| {
        SegmentedControl::new(&["Expense", "Income", "Transfer"], theme).mount_native(cx, "What it is", kind);
        // What comes in is income until something else is said, and what goes out never is. Only from here on: the control has put
        // back what it was, and that is no change.
        let last_kind = Cell::new(kind.get_untracked());
        cx.use_effect(move || {
            let now = kind.get();
            if last_kind.replace(now) == now {
                return;
            }
            match (now, category.get_untracked()) {
                (COMES_IN, spent_on) if spent_on < incomes => category.set(incomes),
                (GOES_OUT, earned) if earned == incomes => category.set(0),
                _ => {}
            }
        });
        amount_entry(cx, amount, &unit, theme);
        let is_transfer = move || kind.get() == TRANSFER;
        let offered = Rc::clone(&choices);
        cx.vstack(move |cx| {
            card(cx, theme, move |cx| {
                merchant.mount(cx, "Merchant", "Blue Bottle Coffee", theme);
            })
            .gap(theme.m);

            section_heading(cx, "Category", theme, None);
            cx.hstack(move |cx| {
                for (index, option) in offered.iter().copied().enumerate() {
                    choice(cx, option.label(), theme)
                        .reactive(move |patch| {
                            let on = category.get() == index;
                            let (fill, ink) = chip_tint(option.color(), on, theme);
                            patch.set_background_color(fill);
                            patch.set_text_color(ink);
                            patch.set_a11y_state(A11yState::selected(on));
                        })
                        .a11y_role(A11yRole::Button)
                        .interactive_press()
                        .on_tap(move || {
                            category.set(index);
                            // Income comes in, whatever the control over it says.
                            if option == Category::Income {
                                kind.set(COMES_IN);
                            }
                        });
                }
            })
            .gap(theme.xs)
            .wrap()
            .width(Dimension::Percent(100.0));
            cx.reactive_text(move || {
                let of = choices.get(category.get()).copied().unwrap_or_default();
                format!("A refund: it takes this off what you spent on {}.", of.label())
            })
            .text_style(TextStyle::label(theme).color(theme.ink_secondary))
            .reactive(move |patch| patch.set_hidden(kind.get() != COMES_IN || category.get() >= incomes));
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        .reactive(move |patch| patch.set_hidden(is_transfer()));

        card(cx, theme, move |cx| {
            let (one, other): (Vec<&str>, Vec<&str>) = (account_refs.clone(), account_refs.clone());
            cx.vstack(move |cx| {
                native_select_picker(cx, "Account", &account_refs, account_pick, theme);
            })
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| patch.set_hidden(is_transfer()));
            cx.vstack(move |cx| {
                native_select_picker(cx, "From", &one, account_pick, theme);
                native_select_picker(cx, "To", &other, to_pick, theme);
            })
            .gap(theme.m)
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| patch.set_hidden(!is_transfer()));
            native_date_picker(cx, "Date", date, earliest..=latest, theme);
            cx.vstack(move |cx| {
                toggle_switch(cx, "Repeats", repeats, theme);
            })
            .width(Dimension::Percent(100.0))
            .reactive(move |patch| patch.set_hidden(is_transfer()));
            toggle_switch(cx, "Cleared", cleared, theme);
            note.mount(cx, "Note", "Optional", theme);
        })
        .gap(theme.m);

        button(cx, "Save", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Light)
            .on_tap(move || {
                let is_transfer = kind.get() == TRANSFER;
                if !(if is_transfer { transfer_form.submit() } else { form.submit() }) {
                    return;
                }
                let Some(cents) = read_money(&amount.value.get()) else { return };
                let picked = date.get();
                let day = Day::new(picked.year, u32::from(picked.month), u32::from(picked.day));
                if is_transfer {
                    let at = |pick: Signal<usize>| account_ids.get(pick.get()).copied().unwrap_or(0);
                    let moved = Transfer { from: at(account_pick), to: at(to_pick), amount: cents, date: day, note: note.value.get(), cleared: cleared.get() };
                    if account_ids.len() < 2 {
                        toasts.show(StatusKind::Danger, "A transfer needs a second account");
                    } else if store.transfer(id, moved) {
                        app.confirm(if id.is_some() { "Saved" } else { "Moved" });
                        super::close(app);
                    } else {
                        toasts.show(StatusKind::Danger, "Choose two different accounts");
                    }
                    return;
                }
                let Some(account) = account_ids.get(account_pick.get()).copied() else {
                    toasts.show(StatusKind::Danger, "Add an account for it to go through first");
                    return;
                };
                let written = Transaction {
                    id: id.unwrap_or(0),
                    account,
                    merchant: merchant.value.get(),
                    category: chosen.get(category.get()).copied().unwrap_or_default(),
                    amount: typed_money::signed(cents, kind.get() == COMES_IN),
                    date: day,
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
                super::close(app);
            });
    });
}

/// The amount, as large as it is important, over the keyboard with figures. The text is the field, and there is no box.
fn amount_entry(cx: &mut UiContext<'_>, amount: Field, unit: &str, theme: Theme) {
    let sign = crate::format::symbol(unit).to_string();
    let fit = Fit::of(cx.viewport());
    // "$12,345.67" fills the line, and type grows until it does.
    let size = TextStyle::display(theme).size(46.0).weight(700).tabular();
    let size = 46.0 * fixed_place(size, "$ 12345.67", fit.room()).max_scale.unwrap_or(1.0).min(cx.viewport().font_scale.max(1.0));
    let style = TextStyle::display(theme).size(size).weight(700).tabular().max_scale(1.0);
    // As wide as what is written, so that the sign stays beside the first figure, and no wider than the line.
    let around = fit.line(&sign, style) + theme.xs;
    let nothing = edit_money(0, unit);
    let shown = nothing.clone();
    let wide = move |typed: &str| {
        let typed = if typed.is_empty() { &nothing } else { typed };
        (fit.line(typed, style) + 2.0 * theme.xl).min(fit.room() - around)
    };
    cx.vstack(move |cx| {
        cx.hstack(move |cx| {
            cx.text(sign).text_style(style.color(theme.ink_secondary)).a11y_hidden(true);
            cx.text_input(amount.value)
                .placeholder(shown)
                .placeholder_color(theme.ink_secondary)
                .a11y_label("Amount")
                .keyboard(Keyboard::Decimal)
                .text_style(style)
                .min_width(Dimension::Px(wide(&amount.value.get_untracked())))
                .reactive(move |patch| patch.set_min_width(Dimension::Px(wide(&amount.value.get()))))
                .min_height(Dimension::Px((size * 1.3).max(theme.min_hit)))
                .on_event(EventKind::FocusChanged, move |payload| {
                    if matches!(payload, EventPayload::Focus(false)) {
                        amount.show_error();
                    }
                });
        })
        .gap(theme.xs)
        .justify_content(Justify::Center)
        .align_items(Align::Center);
        cx.reactive_text(move || amount.error().unwrap_or_default())
            .text_style(TextStyle::label(theme).weight(500).color(theme.danger))
            .text_align(TextAlign::Center)
            .reactive(move |patch| patch.set_hidden(amount.error().is_none()));
    })
    .align_items(Align::Center)
    .padding(Theme::inset_vh(theme.s, 0.0))
    .width(Dimension::Percent(100.0));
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
    AlertDialog::new("Delete this transaction?", "It goes from the ledger and from every total it was counted in.", theme)
        .confirm_label("Delete")
        .cancel_label("Keep it")
        .destructive(true)
        .mount_native(cx, visible, move || {
            let Some(gone) = pending.get_untracked().and_then(|id| store.transaction(id)) else { return };
            pending.set(None);
            // Its own page has nothing left to show.
            if app.router.current() == Route::Transaction(gone.id) {
                app.router.pop();
            }
            let Some(removed) = store.delete_transaction(gone.id) else { return };
            // Deleting is the one change that a slip of the finger makes, so it can be taken back.
            if !app.warn_if_unsaved() {
                app.toasts.show_with_action(StatusKind::Success, "Deleted", 6_000, "Undo", move || {
                    store.restore_transaction(removed.clone());
                });
            }
        });
}
