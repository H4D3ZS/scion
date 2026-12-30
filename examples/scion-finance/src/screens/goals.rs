//! Screens 22–25: savings goals, one goal, the month's calendar, and the recurring bills.

use scion::prelude::*;

use crate::data::Day;
use crate::domain::{money as typed_money, recurrence};
use crate::format::{compact_money, long_date, money, in_a_sentence, month_title, relative_day, short_date};
use crate::routes::Route;
use crate::ui::{App, amount_row, category_badge, nothing_here, section_heading, stacks, tint, transaction_row};

/// 22 — every savings goal, as a ring and a bar.
pub fn goals(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let currency = store.currency();
    let all = store.with(|l| l.goals.clone());
    let today = store.today;

    super::pushed_wide(cx, app, "Goals", move |cx| {
        if all.is_empty() {
            nothing_here(cx, "target", "No goals yet", "A goal is a name, an amount and a date.", theme);
            return;
        }
        let saved: i64 = all.iter().map(|g| g.saved).sum();
        let target: i64 = all.iter().map(|g| g.target).sum();
        let unit = currency.clone();
        let summary_unit = unit.clone();
        card(cx, theme, move |cx| {
            cx.text("Put aside").text_style(TextStyle::label(theme).color(theme.ink_secondary).letter_spacing(0.06));
            cx.text(format!("{} of {}", money(saved, &summary_unit), money(target, &summary_unit)))
                .text_style(TextStyle::title(theme).weight(800).tabular().max_scale(1.6));
            progress_bar(cx, if target > 0 { saved as f32 / target as f32 } else { 0.0 }, theme);
        })
        .gap(theme.s);

        ResponsiveGrid::with_min_width(300.0).gap(theme.m).mount(cx, move |cx| {
        for (index, goal) in all.iter().enumerate() {
            let (id, name, symbol, amount_saved, amount_target, due) =
                (goal.id, goal.name.clone(), goal.symbol.clone(), goal.saved, goal.target, goal.due);
            let color = tint(goal.tint, theme);
            let fraction = goal.progress();
            let ring = cx.create_signal(fraction);
            let unit = unit.clone();
            let row_label = format!("{name}, {} saved of {}", money(amount_saved, &unit), money(amount_target, &unit));
            card(cx, theme, move |cx| {
                cx.hstack(move |cx| {
                    cx.zstack(move |cx| {
                        // The ring reads its own percentage out; a second one under it says nothing more.
                        progress_ring(cx, ring, 56.0, "", theme);
                    })
                    .width(Dimension::Px(56.0))
                    .height(Dimension::Px(56.0));
                    cx.vstack(move |cx| {
                        cx.hstack(move |cx| {
                            Icon::system(symbol, 15.0, color).mount(cx);
                            cx.text(name).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
                        })
                        .gap(theme.xs)
                        .align_items(Align::Center);
                        cx.text(format!("{} of {}", money(amount_saved, &unit), money(amount_target, &unit)))
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary).tabular());
                        cx.text(format!("by {}", short_date(due)))
                            .text_style(TextStyle::caption(theme).color(theme.ink_muted));
                    })
                    .gap(3.0)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                    Icon::system(chevron_forward(cx.viewport()), 14.0, theme.ink_muted).mount(cx);
                })
                .gap(theme.m)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
            })
            .entrance_stagger(index, DEFAULT_STAGGER_MS)
            .a11y_group()
            .a11y_label(row_label)
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || router.push(Route::Goal(id)));
        }
        });
        let _ = today;
    });
}

/// 23 — one goal, with somewhere to pay into it.
pub fn goal_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(goal) = store.goal(id) else {
        super::pushed(cx, app, "Goal", move |cx| {
            nothing_here(cx, "questionmark.circle", "Gone", "This goal is no longer in the ledger.", theme);
        });
        return;
    };
    let currency = store.currency();
    let today = store.today;
    let (title, symbol, target) = (goal.name.clone(), goal.symbol.clone(), goal.target);
    let color = tint(goal.tint, theme);
    let contributions = goal.contributions.clone();
    let sheet = cx.create_signal(false);
    let amount = Field::new(
        cx,
        String::new(),
        vec![
            Rule::required("How much?"),
            Rule::number("Digits only"),
            Rule::min(1.0, "At least one"),
            Rule::custom(typed_money::is_amount, "More than this can count"),
        ],
    );
    let form = Form::new(cx, vec![amount]);
    let a_month = goal.a_month_from(today);

    super::pushed_wide(cx, app, &title, move |cx| {
        let live = store.goal(id).unwrap_or_else(|| goal.clone());
        let ring = cx.create_signal(live.progress());
        let due_on = live.due;
        let unit = currency.clone();
        let (hero_unit, ledger_unit) = (unit.clone(), unit.clone());
        let (saved_now, remaining) = (live.saved, live.remaining());
        two_columns(
            cx,
            theme,
            move |cx| {
                card(cx, theme, move |cx| {
                    cx.vstack(move |cx| {
                        cx.zstack(move |cx| {
                            progress_ring(cx, ring, 132.0, "saved", theme);
                        })
                        .width(Dimension::Px(132.0))
                        .height(Dimension::Px(132.0));
                        // The bar above has the name of the goal, and this its symbol.
                        cx.hstack(move |cx| {
                            Icon::system(symbol, 18.0, color).mount(cx).a11y_hidden(true);
                            cx.text(format!("{} of {}", money(saved_now, &hero_unit), money(target, &hero_unit)))
                                .text_style(TextStyle::body(theme).color(theme.ink_secondary).tabular());
                        })
                        .flex_wrap(true)
                        .justify_content(Justify::Center)
                        .align_items(Align::Center)
                        .gap(theme.xs)
                        .width(Dimension::Percent(100.0));
                    })
                    .gap(theme.s)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                })
                .gap(theme.s);

                let plan_unit = unit.clone();
                card(cx, theme, move |cx| {
                    key_value_row(cx, "Still to find", money(remaining, &plan_unit), true, theme);
                    divider(cx, theme);
                    key_value_row(cx, "Due", long_date(due_on), false, theme);
                    if let Some(a_month) = a_month {
                        divider(cx, theme);
                        key_value_row(
                            cx,
                            "Per month from here",
                            money(a_month, &plan_unit),
                            true,
                            theme,
                        );
                    }
                })
                .gap(0.0);

                button(cx, "Add to this goal", ButtonVariant::Primary, theme)
                    .width(Dimension::Percent(100.0))
                    .haptic(HapticStyle::Light)
                    .on_tap(move || sheet.set(true));

            },
            move |cx| {
                if !contributions.is_empty() {
                    section_heading(cx, "PAID IN", theme, None);
                    card(cx, theme, move |cx| {
                        for (index, contribution) in contributions.iter().rev().take(12).enumerate() {
                            if index > 0 {
                                divider(cx, theme);
                            }
                            key_value_row(
                                cx,
                                short_date(contribution.date),
                                money(contribution.amount, &ledger_unit),
                                true,
                                theme,
                            );
                        }
                    })
                    .gap(0.0);
                }

            },
        );
        bottom_sheet(cx, "Add to this goal", sheet, theme, move |cx| {
            amount.mount(cx, "Amount", "250.00", theme);
            button(cx, "Pay in", ButtonVariant::Primary, theme)
                .width(Dimension::Percent(100.0))
                .haptic(HapticStyle::Medium)
                .on_tap(move || {
                    if !form.submit() {
                        return;
                    }
                    let Some(cents) = typed_money::parse(&amount.value.get()) else { return };
                    store.contribute(id, cents);
                    amount.reset(String::new());
                    sheet.set(false);
                    app.confirm("Paid in");
                });
        });
    });
}

/// How wide the month is beside its agenda.
const MONTH_WIDTH: f32 = 340.0;

/// 24 — the month, marked with what is due, and the day's agenda under it.
pub fn calendar(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let today = store.today;
    let selected = cx.create_signal(CalendarDate {
        year: today.year,
        month: today.month as u8,
        day: today.day as u8,
    });
    let bills = store.with(|l| l.recurring.clone());

    super::pushed_wide(cx, app, "Calendar", move |cx| {
        let month = move |cx: &mut UiContext<'_>| {
            // No card around it: the picker draws its own surface, and a second set of insets would
            // come straight off the width of the day cells.
            let marked = bills.clone();
            calendar_picker_marked(
                cx,
                selected,
                CalendarDate { year: today.year, month: today.month as u8, day: today.day as u8 },
                // A dot on the days a bill falls on, whichever month is being looked at.
                move |date| marked.iter().any(|bill| recurrence::falls_on(bill, day_of(date))),
                theme,
            );

            if bills.iter().any(|bill| !bill.paused) {
                cx.text("A dot marks a day a bill falls due.")
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
            }
        };
        let day = move |cx: &mut UiContext<'_>| {
            // Worked out again for each day that is picked. The calendar above is not, so it keeps the
            // month it is showing.
            cx.dynamic(ContainerKind::VStack, move || selected.get(), move |cx, picked| {
                let day = day_of(*picked);
                cx.vstack(move |cx| agenda(cx, app, day)).gap(theme.s).width(Dimension::Percent(100.0))
            })
            .width(Dimension::Percent(100.0));
        };
        // Seven days of 44 points and their margins are as wide on a tablet as on a phone. The rest is for the day.
        if Fit::of(cx.viewport()).has_two_columns(theme) {
            MasterDetail::new(theme).split_at(Breakpoint::COMPACT_MAX_EXCLUSIVE).master_width(MONTH_WIDTH).mount(cx, month, day);
        } else {
            month(cx);
            day(cx);
        }
    });
}

/// The day a calendar cell stands for.
fn day_of(date: CalendarDate) -> Day {
    Day::new(date.year, u32::from(date.month), u32::from(date.day))
}

/// What is due on `day`, and what moved.
fn agenda(cx: &mut UiContext<'_>, app: App, day: Day) {
    let (theme, store) = (app.theme, app.store);
    let (bills, moves) = store.day_agenda(day);
    let unit = store.currency();
    section_heading(cx, "THAT DAY", theme, None);
    if bills.is_empty() && moves.is_empty() {
        nothing_here(cx, "calendar", "Nothing on", "No bills due and nothing spent.", theme);
        return;
    }
    let stacked = stacks(Fit::of(cx.viewport()).within_padding(theme.m), theme, "ten lettrs", "-$1,234.56");
    if !bills.is_empty() {
        card(cx, theme, move |cx| {
            for (index, bill) in bills.iter().enumerate() {
                if index > 0 {
                    divider(cx, theme);
                }
                let (name, category, amount) = (bill.name.clone(), bill.category, bill.amount);
                let unit = unit.clone();
                amount_row(
                    cx,
                    theme,
                    stacked,
                    move |cx| category_badge(cx, category, 34.0, theme),
                    move |cx| {
                        cx.text(name).text_style(TextStyle::body(theme).weight(600)).max_lines(1);
                        cx.text("due").text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                    },
                    move |cx| {
                        cx.text(money(amount, &unit)).text_style(TextStyle::body(theme).weight(700).tabular()).max_lines(1);
                    },
                )
                .padding(Theme::inset_vh(theme.s, theme.m))
                .min_height(Dimension::Px(52.0));
            }
        })
        .gap(0.0)
        .padding(Insets::all(0.0));
    }
    if !moves.is_empty() {
        card(cx, theme, move |cx| {
            for (index, t) in moves.iter().enumerate() {
                if index > 0 {
                    divider(cx, theme);
                }
                transaction_row(cx, t, app, true);
            }
        })
        .gap(0.0)
        .padding(Insets::all(0.0));
    }
}

/// 25 — subscriptions and bills, with what they cost a month between them.
pub fn recurring(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let currency = store.currency();
    let all = store.with(|l| l.recurring.clone());
    let today = store.today;
    let (live_count, monthly) = recurrence::commitments(&all);
    let nothing_recurring = all.is_empty();

    super::pushed(cx, app, "Recurring", move |cx| {
        let unit = currency.clone();
        let summary_unit = unit.clone();
        card(cx, theme, move |cx| {
            cx.text("Every month").text_style(TextStyle::label(theme).color(theme.ink_secondary).letter_spacing(0.06));
            cx.text(money(monthly, &summary_unit))
                .text_style(TextStyle::display(theme).weight(800).tabular())
                .max_lines(1);
            cx.text(format!("across {live_count} commitments"))
                .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
        })
        .gap(theme.xs);

        if nothing_recurring {
            nothing_here(cx, "arrow.triangle.2.circlepath", "Nothing recurring", "Subscriptions and bills live here.", theme);
            return;
        }

        section_heading(cx, "COMMITMENTS", theme, None);
        let stacked = stacks(Fit::of(cx.viewport()).in_card(theme), theme, "Harbour Lofts", "-$1,234.56");
        for (index, item) in all.iter().enumerate() {
            let (id, name, category, amount, period, next, paused) = (
                item.id,
                item.name.clone(),
                item.category,
                item.amount,
                item.period,
                item.next,
                item.paused,
            );
            let unit = unit.clone();
            let actions = vec![
                SwipeAction::new(
                    if paused { "Resume" } else { "Pause" },
                    if paused { "play.fill" } else { "pause.fill" },
                    theme.warning,
                    move || {
                        store.toggle_recurring(id);
                    },
                ),
                SwipeAction::new("Delete", "trash.fill", theme.danger, move || {
                    store.delete_recurring(id);
                    app.confirm("Removed");
                }),
            ];
            let label = format!("{name}, {} {}", money(amount, &unit), period.label());
            swipe_action_row(cx, actions, theme, move |cx| {
                card(cx, theme, move |cx| {
                    amount_row(
                        cx,
                        theme,
                        stacked,
                        move |cx| category_badge(cx, category, 40.0, theme),
                        move |cx| {
                            cx.text(name).text_style(TextStyle::body(theme).weight(700)).max_lines(1);
                            cx.text(if paused {
                                "paused".to_string()
                            } else {
                                format!("{} · next {}", period.label(), in_a_sentence(&relative_day(next, today)))
                            })
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        },
                        move |cx| {
                            cx.text(money(amount, &unit)).text_style(TextStyle::body(theme).weight(800).tabular()).max_lines(1);
                            cx.text(format!("{} / mo", compact_money(period.per_month(amount), &unit)))
                                .text_style(TextStyle::caption(theme).color(theme.ink_muted).tabular());
                        },
                    );
                })
                .opacity(if paused { 0.55 } else { 1.0 })
                .entrance_stagger(index, DEFAULT_STAGGER_MS)
                .a11y_group()
                .a11y_label(label);
            })
            .width(Dimension::Percent(100.0));
        }

        cx.text(format!("Shown for {}", month_title(today)))
            .text_style(TextStyle::caption(theme).color(theme.ink_muted));
    });
}
