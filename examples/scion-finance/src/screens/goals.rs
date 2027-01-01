//! Screens 22–25: savings goals, one goal, the month's calendar, and the recurring bills.

use scion::motion::play;
use scion::prelude::*;

use crate::data::{Cents, Day, Goal, Pace, Period, Recurring};
use crate::domain::recurrence;
use crate::format::{compact_money, edit_money, day_in_a_sentence, long_date, money, read_money, plain_money, relative_day, short_date, signed_money};
use crate::routes::Route;
use crate::ui::{
    App, amount_row, as_one_reads, some_amount, begin_here, between, caption, card, category_badge, figure, fills, live, nothing_here, rows, section_heading, stacks,
    tint, transaction_row,
};

use super::action;

/// 22 — every savings goal, as a ring and what is still to come.
pub fn goals(cx: &mut UiContext<'_>, app: App) {
    let sheet = cx.create_signal(false);
    super::pushed_with(cx, app, "Goals", vec![action("plus", "New goal", move || sheet.set(true))], move |cx| {
        live(cx, app, move |cx| goal_list(cx, app, sheet));
    });
    new_goal_sheet(cx, app, sheet);
}

/// The sheet that begins a goal: what it is for, what it costs, and when it is wanted.
fn new_goal_sheet(cx: &mut UiContext<'_>, app: App, sheet: Signal<bool>) {
    let (theme, store) = (app.theme, app.store);
    let name = Field::new(cx, String::new(), vec![Rule::required("What is it for?"), Rule::max_len(30, "That will not fit on a card")]);
    let amount = Field::for_number(
        cx,
        String::new(),
        some_amount("How much will it cost?", &store.currency()),
    );
    let form = Form::new(cx, vec![name, amount]);
    let calendar = |day: Day| CalendarDate { year: day.year, month: day.month as u8, day: day.day as u8 };
    // Half a year is long enough to save something and short enough to want it.
    let (first, usual) = (store.today.plus_days(1), store.today.plus_days(182));
    let last = Day::new(store.today.year + 20, 12, 31);
    let due = cx.create_signal(calendar(usual));
    cx.restores_over(due);
    BottomSheet::new(theme).title("New goal").detents(vec![0.6, 0.92]).mount_native(cx, sheet, move |cx| {
        super::say_what_was_lost(cx, theme, &[name, amount]);
        name.mount(cx, "What for", "A week in Lisbon", theme);
        amount.mount(cx, "How much", edit_money(120000, &store.currency()), theme);
        native_date_picker(cx, "Wanted by", due, calendar(first)..=calendar(last), theme);
        button(cx, "Start saving", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Medium)
            .on_tap(move || {
                if !form.submit() {
                    return;
                }
                let Some(cents) = read_money(&amount.value.get()) else { return };
                let id = store.add_goal(name.value.get().trim(), cents, day_of(due.get()));
                name.reset(String::new());
                amount.reset(String::new());
                sheet.set(false);
                app.confirm("Started");
                app.router.push(Route::Goal(id));
            });
    });
}

fn goal_list(cx: &mut UiContext<'_>, app: App, sheet: Signal<bool>) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let (unit, today) = (store.currency(), store.today);
    let all = store.with(|l| l.goals.clone());
    if all.is_empty() {
        let words = ("target", "Nothing to save for yet", "A goal is a name, an amount and a date. This works out what a month has to bring.");
        begin_here(cx, words, theme, ("Start a goal", move || sheet.set(true)));
        return;
    }
    let saved: Cents = all.iter().map(|g| g.saved).sum();
    let target: Cents = all.iter().map(|g| g.target).sum();
    let summary = unit.clone();
    cx.vstack(move |cx| {
        caption(cx, "Put aside", theme);
        let says = money(saved, &summary);
        figure(cx, theme, 44.0, move || (says.clone(), theme.ink));
        cx.text(format!("of {} in all", money(target, &summary)))
            .text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary).tabular());
    })
    .gap(2.0)
    .margin(Insets { bottom: theme.s, ..Insets::ZERO })
    .width(Dimension::Percent(100.0));

    ResponsiveGrid::with_min_width(300.0).gap(theme.m).mount(cx, move |cx| {
        for (index, goal) in all.into_iter().enumerate() {
            let (id, colour) = (goal.id, tint(goal.tint, theme));
            let ring = cx.create_signal(goal.progress());
            let amounts = format!("{} of {}", money(goal.saved, &unit), money(goal.target, &unit));
            let spoken = format!("{}, {amounts}", goal.name);
            let (state, tone) = standing(&goal, today);
            let name = fills(Fit::of(cx.viewport()).in_card(theme), TextStyle::body(theme).weight(600), &goal.name);
            card(cx, theme, move |cx| {
                cx.hstack(move |cx| {
                    progress_ring(cx, ring, 64.0, "", Theme { accent: colour, ..theme }).a11y_hidden(true);
                    cx.vstack(move |cx| {
                        cx.text(goal.name).text_style(name);
                        cx.text(amounts).text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary).tabular());
                        status_pill(cx, state, tone, theme).align_self(Align::Start).margin(Insets { top: 4.0, ..Insets::ZERO });
                    })
                    .gap(2.0)
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                })
                .flex_wrap(true)
                .gap(theme.l)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
            })
            .entrance_stagger(index, DEFAULT_STAGGER_MS)
            .a11y_group()
            .a11y_label(spoken)
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || router.push(Route::Goal(id)));
        }
    });
}

/// How a goal is doing, in a few words and a tone: reached, on track, or behind what its date asks for.
fn standing(goal: &Goal, today: Day) -> (String, Tone) {
    match goal.pace(today) {
        Pace::Reached => ("Reached".into(), Tone::Success),
        Pace::NotBegun => (format!("Wanted by {}", short_date(goal.due)), Tone::Accent),
        Pace::OnTrack => (format!("On track for {}", short_date(goal.due)), Tone::Success),
        Pace::Behind => (format!("Behind for {}", short_date(goal.due)), Tone::Warning),
    }
}

/// 23 — one goal: how far it is, where it leads, and somewhere to pay into it.
pub fn goal_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    super::about(cx, move || store.goal(id).map(|goal| goal.name), move |cx, name| {
        let Some(name) = name else {
            super::gone(cx, app, "Goal", "This goal is no longer in the ledger.");
            return;
        };
        let sheet = cx.create_signal(false);
        let forget = action("trash", "Delete goal", move || {
            let Some(goal) = store.goal(id) else { return };
            app.router.pop();
            store.delete_goal(id);
            if !app.warn_if_unsaved() {
                app.toasts.show_with_action(StatusKind::Success, "Goal deleted", 6_000, "Undo", move || store.keep_goal(goal.clone()));
            }
        });
        super::pushed_with(cx, app, name, vec![forget], move |cx| {
            two_columns(
                cx,
                theme,
                move |cx| {
                    goal_hero(cx, app, id);
                    button(cx, "Add to this goal", ButtonVariant::Primary, theme)
                        .width(Dimension::Percent(100.0))
                        .haptic(HapticStyle::Light)
                        .on_tap(move || sheet.set(true));
                    live(cx, app, move |cx| projection(cx, app, id));
                },
                move |cx| {
                    live(cx, app, move |cx| paid_in(cx, app, id));
                },
            );
        });
        contribute_sheet(cx, app, id, sheet);
    });
}

/// The ring of one goal. It lives longer than any one payment, so that it goes on from where it was.
fn goal_hero(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(goal) = store.goal(id) else { return };
    let share = move || store.goal(id).map_or(0.0, |goal| goal.progress());
    let ring = cx.create_signal(share());
    cx.use_effect(move || {
        ring.set_if_changed(share());
    });
    let colour = tint(goal.tint, theme);
    cx.vstack(move |cx| {
        progress_ring(cx, ring, 176.0, "saved", Theme { accent: colour, ..theme });
        figure(cx, theme, 34.0, move || (money(store.goal(id).map_or(0, |goal| goal.saved), &store.currency()), theme.ink));
        let (target, unit) = (goal.target, store.currency());
        cx.text(format!("of {}", money(target, &unit)))
            .text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary).tabular());
    })
    .gap(theme.xs)
    .align_items(Align::Center)
    .padding(Theme::inset_vh(theme.s, 0.0))
    .width(Dimension::Percent(100.0));
}

/// Where the goal is going: what has been put aside, and the way from there to its date.
fn projection(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(goal) = store.goal(id) else { return };
    let (today, unit) = (store.today, store.currency());
    let (state, tone) = standing(&goal, today);
    section_heading(cx, "Where it leads", theme, None);
    let colour = tint(goal.tint, theme);
    let start = goal.contributions.first().map_or(today, |first| first.date);
    let days = |day: Day| (day.ordinal() - start.ordinal()) as f32;
    let length = days(goal.due).max(days(today)).max(1.0);
    let height = |saved: Cents| 0.06 + 0.88 * (1.0 - (saved as f32 / goal.target.max(1) as f32).clamp(0.0, 1.0));
    // Worked back from what is there now, so the line ends on the figure over it.
    let paid: Cents = goal.contributions.iter().map(|paid| paid.amount).sum();
    let mut held = goal.saved - paid;
    let mut past: Vec<(f32, f32)> = Vec::new();
    for paid in &goal.contributions {
        held += paid.amount;
        past.push((days(paid.date) / length, height(held)));
    }
    past.push((days(today) / length, height(goal.saved)));
    let ahead = vec![(days(today) / length, height(goal.saved)), (days(goal.due) / length, height(goal.target))];
    let (past, ahead) = (as_one_reads(cx.viewport(), past), as_one_reads(cx.viewport(), ahead));
    let a_month = goal.a_month_from(today).filter(|_| goal.remaining() > 0);
    let (remaining, due) = (goal.remaining(), goal.due);
    card(cx, theme, move |cx| {
        cx.zstack(move |cx| {
            for (points, stroke, fill) in [(ahead, theme.hairline, None), (past, colour, Some((colour & 0xFFFF_FF00) | 0x1F))] {
                let layer = cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Px(120.0)).id();
                if points.len() > 1 {
                    play(layer, MotionKind::VectorPath { points, stroke, width: 3.0, fill });
                }
            }
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(120.0))
        .a11y_role(A11yRole::Image)
        .a11y_label("What has been put aside, and the way to the goal");
        cx.hstack(move |cx| {
            let ends = TextStyle::caption(theme).color(theme.ink_secondary);
            cx.text(short_date(start)).text_style(ends);
            cx.text(short_date(due)).text_style(ends);
        })
        // One at each end of the line, whichever way one reads.
        .justify_content(Justify::SpaceBetween)
        .flex_wrap(true)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));
        divider(cx, theme);
        cx.hstack(move |cx| {
            cx.text(match a_month {
                Some(a_month) => format!("{} a month gets you there", money(a_month, &unit)),
                None if remaining == 0 => "It is all there. Spend it whenever you like.".to_string(),
                None => format!("{} is still to find", money(remaining, &unit)),
            })
            .text_style(TextStyle::label(theme).weight(500).color(theme.ink))
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
            status_pill(cx, state, tone, theme);
        })
        .flex_wrap(true)
        .gap(theme.s)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
    });
    card(cx, theme, move |cx| {
        key_value_row(cx, "Still to find", money(remaining, &store.currency()), true, theme);
        divider(cx, theme);
        key_value_row(cx, "Due", long_date(due), false, theme);
    })
    .gap(theme.xs);
}

/// What has been paid into the goal, newest first.
fn paid_in(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(goal) = store.goal(id) else { return };
    section_heading(cx, "Paid in", theme, None);
    if goal.contributions.is_empty() {
        nothing_here(cx, "tray", "Nothing yet", "The first payment is the hardest one.", theme);
        return;
    }
    let unit = store.currency();
    card(cx, theme, move |cx| {
        for (index, paid) in goal.contributions.iter().rev().take(12).enumerate() {
            if index > 0 {
                divider(cx, theme);
            }
            key_value_row(cx, long_date(paid.date), signed_money(paid.amount, &unit), true, theme);
        }
    })
    .gap(theme.xs);
}

/// The sheet that pays into a goal. A few amounts are one tap away, because nobody types "50.00" for fun.
fn contribute_sheet(cx: &mut UiContext<'_>, app: App, id: u32, sheet: Signal<bool>) {
    let (theme, store) = (app.theme, app.store);
    let amount = Field::for_number(
        cx,
        String::new(),
        some_amount("How much?", &store.currency()),
    );
    let form = Form::new(cx, vec![amount]);
    BottomSheet::new(theme).title("Add to this goal").detents(vec![0.5, 0.9]).mount_native(cx, sheet, move |cx| {
        super::say_what_was_lost(cx, theme, &[amount]);
        amount.mount(cx, "Amount", edit_money(25000, &store.currency()), theme);
        cx.hstack(move |cx| {
            for quick in [25, 50, 100, 250] {
                chip(cx, plain_money(quick * 100, &store.currency()), false, theme)
                    .haptic(HapticStyle::Selection)
                    .on_tap(move || amount.reset(quick.to_string()));
            }
        })
        .gap(theme.xs)
        .wrap()
        .width(Dimension::Percent(100.0));
        button(cx, "Pay in", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Medium)
            .on_tap(move || {
                if !form.submit() {
                    return;
                }
                let Some(cents) = read_money(&amount.value.get()) else { return };
                store.contribute(id, cents);
                amount.reset(String::new());
                sheet.set(false);
                app.confirm("Paid in");
            });
    });
}

/// How wide the month is beside its agenda.
const MONTH_WIDTH: f32 = 340.0;

/// 24 — the month, marked with what is due, and the day's agenda under it.
pub fn calendar(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let today = store.today;
    let first_shown = CalendarDate { year: today.year, month: today.month as u8, day: today.day as u8 };
    let selected = cx.create_signal(first_shown);
    cx.restores_over(selected);
    let bills = store.with(|l| l.recurring.clone());

    super::pushed_with(cx, app, "Calendar", vec![action("repeat", "Recurring", move || app.router.push(Route::Recurring))], move |cx| {
        let month = move |cx: &mut UiContext<'_>| {
            // No card around it: the picker draws its own surface, and a second set of insets would
            // come straight off the width of the day cells.
            calendar_picker_marked(
                cx,
                selected,
                CalendarDate { year: today.year, month: today.month as u8, day: today.day as u8 },
                // A dot on the days a bill falls on, whichever month is being looked at.
                move |date| store.with(|l| !recurrence::due_on(&l.recurring, &l.transactions, day_of(date)).is_empty()),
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
            cx.dynamic(ContainerKind::VStack, move || (selected.get(), store.revision()), move |cx, (picked, _)| {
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
    section_heading(cx, &long_date(day), theme, None);
    if bills.is_empty() && moves.is_empty() {
        cx.text("No bills due and nothing spent.").text_style(TextStyle::body(theme).color(theme.ink_secondary));
        return;
    }
    let stacked = stacks(Fit::of(cx.viewport()).within_padding(theme.m), theme, "ten lettrs", "-$1,234.56");
    if !bills.is_empty() {
        rows(cx, theme, move |cx| {
            for (index, bill) in bills.iter().enumerate() {
                if index > 0 {
                    between(cx, theme);
                }
                let (name, category, amount) = (bill.name.clone(), bill.category, bill.amount);
                let unit = unit.clone();
                amount_row(
                    cx,
                    theme,
                    stacked,
                    move |cx| category_badge(cx, category, 40.0, theme),
                    move |cx| {
                        cx.text(name).text_style(TextStyle::body(theme).weight(600)).max_lines(1);
                        cx.text(if amount > 0 { "Comes in" } else { "Due" })
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                    },
                    move |cx| {
                        cx.text(signed_money(amount, &unit)).text_style(TextStyle::body(theme).weight(600).tabular()).max_lines(1);
                    },
                )
                .padding(Theme::inset_vh(theme.s, theme.m))
                .min_height(Dimension::Px(64.0));
            }
        });
    }
    if !moves.is_empty() {
        rows(cx, theme, move |cx| {
            for (index, t) in moves.iter().enumerate() {
                if index > 0 {
                    between(cx, theme);
                }
                transaction_row(cx, t, app, true);
            }
        });
    }
}

/// 25 — subscriptions and bills, with what they cost a month between them.
pub fn recurring(cx: &mut UiContext<'_>, app: App) {
    let router = app.router;
    let actions = vec![action("calendar", "Calendar", move || router.push(Route::Calendar))];
    super::pushed_with(cx, app, "Recurring", actions, move |cx| super::reading(cx, app.theme, move |cx| {
        live(cx, app, move |cx| commitments(cx, app));
    }));
}

fn commitments(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let unit = store.currency();
    let today = store.today;
    let all: Vec<Recurring> = store.bills();
    if all.is_empty() {
        let line = "Turn on \u{201c}Repeats\u{201d} for a payment, and it is here with the day it comes round again.";
        nothing_here(cx, "arrow.triangle.2.circlepath", "Nothing repeats yet", line, theme);
        return;
    }
    let (count, monthly) = recurrence::commitments(&all);
    let summary = unit.clone();
    cx.vstack(move |cx| {
        caption(cx, "Goes out every month", theme);
        let says = money(monthly.abs(), &summary);
        figure(cx, theme, 44.0, move || (says.clone(), theme.ink));
        cx.text(format!("in {count} bills and subscriptions"))
            .text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary));
    })
    .gap(2.0)
    .width(Dimension::Percent(100.0));

    let stacked = stacks(Fit::of(cx.viewport()).within_padding(theme.m), theme, "Harbour Lofts", "-$1,234.56");
    // What comes in, what goes out, and what is waiting, each on its own.
    let group_of = |bill: &Recurring| if bill.paused { "Paused" } else if bill.amount > 0 { "Comes in" } else { "Goes out" };
    for title in ["Comes in", "Goes out", "Paused"] {
        let mut group: Vec<Recurring> = all.iter().filter(|bill| group_of(bill) == title).cloned().collect();
        if group.is_empty() {
            continue;
        }
        group.sort_by_key(|r| r.next.ordinal());
        section_heading(cx, title, theme, None);
        let unit = unit.clone();
        rows(cx, theme, move |cx| {
            for (index, item) in group.into_iter().enumerate() {
                if index > 0 {
                    between(cx, theme);
                }
                commitment(cx, app, item, &unit, today, stacked);
            }
        });
    }
}

/// One bill. A swipe or a long press pauses it or forgets it, and forgetting can be taken back.
fn commitment(cx: &mut UiContext<'_>, app: App, item: Recurring, unit: &str, today: Day, stacked: bool) {
    let (theme, store) = (app.theme, app.store);
    let (id, category, amount, period, next, paused) = (item.id, item.category, item.amount, item.period, item.next, item.paused);
    let (name, figure, a_month) = (item.name.clone(), signed_money(amount, unit), compact_money(period.per_month(amount), unit));
    let spoken = format!("{name}, {figure} {}, {}", period.label(), relative_day(next, today));
    let forget = move || {
        // As it is written down, and not with the day that is shown.
        let Some(item) = store.recurring(id) else { return };
        store.delete_recurring(id);
        if !app.warn_if_unsaved() {
            app.toasts.show_with_action(StatusKind::Success, "Removed", 6_000, "Undo", move || store.keep_recurring(item.clone()));
        }
    };
    let pay = move || match store.pay_bill(id) {
        Some(day) if day > today => app.confirm(format!("Written down for {}", short_date(day))),
        Some(_) => app.confirm("Paid"),
        None => app.toasts.show(StatusKind::Danger, "Add an account to pay it from first"),
    };
    // What comes in is marked in the same way, and is not called paid.
    let done = if amount > 0 { "It came in" } else { "Mark as paid" };
    let actions = vec![
        SwipeAction::new(if paused { "Resume" } else { "Pause" }, if paused { "play.fill" } else { "pause.fill" }, theme.info, move || {
            store.toggle_recurring(id);
        }),
        SwipeAction::new("Delete", "trash.fill", theme.danger, forget),
    ];
    let menu = cx.create_signal(false);
    let anchor = swipe_action_row(cx, actions, theme, move |cx| {
        amount_row(
            cx,
            theme,
            stacked,
            move |cx| category_badge(cx, category, 40.0, theme),
            move |cx| {
                cx.text(name).text_style(TextStyle::body(theme).weight(600)).max_lines(1);
                let (when, ink) = match (paused, next < today) {
                    (true, _) => (period.label().to_string(), theme.ink_secondary),
                    (_, true) => (format!("Was due {}", day_in_a_sentence(next, today)), theme.danger),
                    _ => (format!("Next {}", day_in_a_sentence(next, today)), theme.ink_secondary),
                };
                cx.text(when).text_style(TextStyle::caption(theme).color(ink));
            },
            move |cx| {
                let ink = if amount > 0 { theme.success } else { theme.ink };
                cx.text(figure).text_style(TextStyle::body(theme).weight(600).tabular().color(ink)).max_lines(1);
                // What is paid once a month is its own share of a month.
                let share = if period == Period::Monthly { "a month".to_string() } else { format!("{a_month} a month") };
                cx.text(share).text_style(TextStyle::caption(theme).color(theme.ink_secondary).tabular());
            },
        )
        .padding(Theme::inset_vh(theme.s, theme.m))
        .min_height(Dimension::Px(64.0))
        .opacity(if paused { 0.6 } else { 1.0 })
        .a11y_group()
        .a11y_label(spoken)
        .a11y_role(A11yRole::Button)
        .interactive_press()
        // A tap opens the same menu: nobody finds what only a long press shows.
        .on_tap(move || menu.set(true))
        .on_long_press(move || menu.set(true));
    })
    .corner_radius(0.0)
    .width(Dimension::Percent(100.0))
    .id();
    let items = [
        MenuItem::new(done).icon("checkmark.circle"),
        MenuItem::new(if paused { "Resume" } else { "Pause" }).icon(if paused { "play" } else { "pause" }),
        MenuItem::new("Delete").icon("trash").destructive().separated(),
    ];
    native_context_menu(cx, "Bill", menu, anchor, &items, theme, move |choice| match choice {
        0 => pay(),
        1 => store.toggle_recurring(id),
        _ => forget(),
    });
}
