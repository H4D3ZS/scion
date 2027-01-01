//! Screens 6–8: the dashboard a returning user opens on, the alert centre, and global search.

use std::rc::Rc;

use scion::motion::play;
use scion::prelude::*;

use crate::data::{AlertKind, Category, Cents, Day};
use crate::domain::search::Filter;
use crate::format::{delta_percent, day_in_a_sentence, money, month_title, plain_money, relative_day, short_date, signed_money, whole_money};
use crate::routes::Route;
use crate::ui::{
    App, account_row, amount_row, as_one_reads, begin_here, between, budget_bar, choice, caption, card, date_tile, digits_of, drawn_from_the_start, fills, live,
    nothing_here, rows, section_heading, stacks, tile_colours, transaction_row,
};

use super::action;

/// How far back the line of the net worth can go: what the control says, and the days.
const SPANS: [(&str, usize); 4] = [("1M", 30), ("3M", 91), ("6M", 182), ("1Y", 365)];

/// 6 — what there is, where it is going, and what comes next.
pub fn dashboard(cx: &mut UiContext<'_>, app: App) {
    let (store, router) = (app.store, app.router);
    // The bell in the bar says that something is new, so the bar is built again when that changes.
    super::about(cx, move || store.unread_alerts() > 0, move |cx, has_news| {
        let actions = vec![
            action(if *has_news { "bell.badge" } else { "bell" }, "Alerts", move || router.push(Route::Notifications)),
            action("person.crop.circle", "You", move || router.push(Route::Profile)),
        ];
        super::root(cx, app, "Overview", actions, move |cx| {
            // Without an account there is nothing to give an overview of, and only one thing to do.
            cx.dynamic(ContainerKind::VStack, move || store.with(|ledger| ledger.accounts.is_empty()), move |cx, is_blank| {
                let is_blank = *is_blank;
                cx.vstack(move |cx| {
                    if is_blank {
                        let words = ("wallet.pass", "Start with an account", "Write down what is in it, and this page fills up from there.");
                        begin_here(cx, words, app.theme, ("Add an account", move || router.present(Route::AccountForm(None))));
                    } else {
                        overview(cx, app);
                    }
                })
                .gap(app.theme.m)
                .width(Dimension::Percent(100.0))
            })
            .width(Dimension::Percent(100.0));
        });
    });
}

/// The overview of a ledger with something in it.
fn overview(cx: &mut UiContext<'_>, app: App) {
    two_columns(
        cx,
        app.theme,
        move |cx| {
            net_worth(cx, app);
            month_so_far(cx, app);
            live(cx, app, move |cx| accounts_strip(cx, app));
        },
        move |cx| {
            live(cx, app, move |cx| {
                upcoming(cx, app);
                budgets_glance(cx, app);
                recent_activity(cx, app);
            });
        },
    );
}

/// The figure the application is about, on the page itself and not in a box: it rolls to its new value, and the line under
/// it says how it came to be.
fn net_worth(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let fit = Fit::of(cx.viewport());
    let figure = TextStyle::display(theme).size(44.0).weight(700).tabular().letter_spacing(-0.03);
    let figure = fixed_place(figure, &money(store.net_worth(), &store.currency()), fit.room());
    cx.vstack(move |cx| {
        caption(cx, "Net worth", theme);
        animated_counter(cx, move || store.net_worth() as f64, move |v| money(v as Cents, &store.currency()), figure).max_lines(1);
        live(cx, app, move |cx| {
            let month = store.today.first_of_month();
            let kept = store.earned_in(month) - store.spent_in(month);
            status_pill(
                cx,
                format!("{} this month", signed_money(kept, &store.currency())),
                if kept >= 0 { Tone::Success } else { Tone::Danger },
                theme,
            )
            .align_self(Align::Start);
        });
    })
    .gap(theme.xs)
    .width(Dimension::Percent(100.0));

    // The line stands between the margins of the page, as everything on it does. Only the dot on its end reaches over them.
    const DOT: f32 = 8.0;
    let (span, height, room) = (app.span, 148.0, fit.room());
    // The day of the line that is read, counted from its beginning.
    let read = cx.create_signal(None::<usize>);
    cx.never_restores(read);
    let is_rtl = cx.viewport().direction.is_rtl();
    let line = cx.vstack(move |cx| {
        cx.dynamic(ContainerKind::VStack, move || (span.get(), store.revision()), move |cx, (span, _)| {
            let (_, days) = SPANS[(*span).min(SPANS.len() - 1)];
            let history = store.worth_history(days);
            read.set_if_changed(None);
            let unit = store.currency();
            let (first, last) = (history.first().copied().unwrap_or(0), history.last().copied().unwrap_or(0));
            let spoken = format!("Net worth over {days} days, from {} to {}", money(first, &unit), money(last, &unit));
            let (held, scale) = (Rc::new(history.clone()), Rc::new(history.clone()));
            cx.vstack(move |cx| {
                let end = room / (room + DOT);
                cx.zstack(move |cx| {
                    cx.vstack(move |cx| {
                        drawn_from_the_start(cx, app, room + DOT, theme.surface, move |cx| worth_line(cx, &history, height, end, theme));
                    })
                    .a11y_group()
                    .a11y_role(A11yRole::Image)
                    .a11y_label(spoken)
                    .width(Dimension::Percent(100.0));
                    touched_day(cx, read, held.len(), height, end, theme);
                    places_to_touch(cx, app, read, &held, height, room);
                })
                .width(Dimension::Percent(100.0))
                .height(Dimension::Px(height));
                day_that_is_read(cx, app, read, Rc::clone(&scale), room);
            })
            .gap(theme.xs)
            .width(Dimension::Percent(100.0))
        })
        .width(Dimension::Percent(100.0));
    });
    let beyond = if is_rtl { Insets { left: -DOT, ..Insets::ZERO } } else { Insets { right: -DOT, ..Insets::ZERO } };
    line.width(Dimension::Px(room + DOT)).margin(beyond);

    let labels = SPANS.map(|(label, _)| label);
    SegmentedControl::new(&labels, theme).mount_native(cx, "How far back", span);
}

/// The places of the line that can be touched, each as wide as a finger and read out with its day and its amount. A second touch
/// lets go of it.
fn places_to_touch(cx: &mut UiContext<'_>, app: App, read: Signal<Option<usize>>, history: &[Cents], height: f32, room: f32) {
    let (store, theme) = (app.store, app.theme);
    let count = ((room / theme.min_hit) as usize).clamp(1, history.len().max(1));
    let last = history.len().saturating_sub(1);
    let places: Vec<(usize, String)> = (0..count)
        .map(|place| {
            // The first and the last one are the ends of the line, and not somewhere near them.
            let day = if count < 2 { last } else { place * last / (count - 1) };
            let label = format!("{}, {}", day_of_line(app, day, history.len()), money(history.get(day).copied().unwrap_or(0), &store.currency()));
            (day, label)
        })
        .collect();
    cx.hstack(move |cx| {
        for (day, label) in places {
            cx.view(|_| {})
                .flex_grow(1.0)
                .min_width(Dimension::Px(0.0))
                .height(Dimension::Px(height))
                .a11y_label(label)
                .a11y_role(A11yRole::Button)
                .haptic(HapticStyle::Selection)
                .on_tap(move || read.update(|now| *now = if *now == Some(day) { None } else { Some(day) }));
        }
    })
    .width(Dimension::Px(room));
}

/// What day `index` of a line of `days` days is called.
fn day_of_line(app: App, index: usize, days: usize) -> String {
    let back = days.saturating_sub(index + 1);
    if back == 0 { "Today".to_string() } else { short_date(Day::from_ordinal(app.store.today.ordinal() - back as i64)) }
}

/// A line down through the day that is read.
fn touched_day(cx: &mut UiContext<'_>, read: Signal<Option<usize>>, days: usize, height: f32, end: f32, theme: Theme) {
    cx.dynamic(ContainerKind::VStack, move || read.get(), move |cx, day| {
        let day = *day;
        cx.hstack(move |cx| {
            let Some(day) = day else { return };
            let share = day as f32 / days.saturating_sub(1).max(1) as f32;
            cx.view(|_| {}).width(Dimension::Percent(share * end * 100.0)).flex_shrink(1.0);
            cx.view(|_| {}).width(Dimension::Px(1.5)).height(Dimension::Px(height)).flex_shrink(0.0).background(theme.ink_secondary);
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(height))
    })
    .a11y_hidden(true)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(height));
}

/// Under the line: how far it goes and between which amounts, or the day that is read, with a step to the one before and after it.
fn day_that_is_read(cx: &mut UiContext<'_>, app: App, read: Signal<Option<usize>>, history: Rc<Vec<Cents>>, room: f32) {
    let (theme, store) = (app.theme, app.store);
    cx.dynamic(ContainerKind::VStack, move || read.get(), move |cx, day| {
        let (day, history, unit) = (*day, Rc::clone(&history), store.currency());
        let small = TextStyle::label(theme).weight(500).color(theme.ink_secondary).tabular();
        cx.hstack(move |cx| {
            let last = history.len().saturating_sub(1);
            let Some(day) = day.map(|day| day.min(last)) else {
                let (low, high) = (history.iter().min().copied().unwrap_or(0), history.iter().max().copied().unwrap_or(0));
                cx.text(format!("From {}", day_of_line(app, 0, history.len()))).text_style(small);
                cx.text(format!("{} to {}", whole_money(low, &unit), whole_money(high, &unit))).text_style(small);
                return;
            };
            let vp = cx.viewport();
            for (symbol, name, to) in [(chevron_back(vp), "The day before", day.checked_sub(1)), (chevron_forward(vp), "The day after", Some(day + 1).filter(|day| *day <= last))] {
                if name == "The day after" {
                    let says = format!("{}: {}", day_of_line(app, day, history.len()), money(history[day], &unit));
                    cx.text(says)
                        .text_style(TextStyle::body(theme).weight(600).tabular())
                        .text_align(TextAlign::Center)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                }
                icon_button(cx, symbol, name, theme.accent, theme)
                    .reactive(move |patch| {
                        patch.set_a11y_disabled(to.is_none());
                        patch.set_opacity(if to.is_none() { 0.3 } else { 1.0 });
                    })
                    .on_tap(move || {
                        if to.is_some() {
                            read.set(to);
                        }
                    });
            }
        })
        .justify_content(Justify::SpaceBetween)
        .flex_wrap(day.is_none())
        .gap(theme.s)
        .align_items(Align::Center)
        // As high with a day in it as without one, so that nothing under it moves.
        .min_height(Dimension::Px(theme.min_hit))
        .width(Dimension::Percent(100.0))
    })
    .width(Dimension::Px(room));
}

/// The line of a balance, which ends at `end` of the width with a dot on today.
fn worth_line(cx: &mut UiContext<'_>, history: &[Cents], height: f32, end: f32, theme: Theme) {
    // As many points as can be told apart on a phone, and always the last one.
    let step = history.len().div_ceil(90).max(1);
    let mut points: Vec<Cents> = history.iter().copied().rev().step_by(step).collect();
    points.reverse();
    let (low, high) = (points.iter().min().copied().unwrap_or(0), points.iter().max().copied().unwrap_or(0));
    let range = (high - low).max(1) as f32;
    // Room for the dot above, and for the colour under the line to run out below.
    let at = |value: Cents| 0.08 + 0.74 * (1.0 - (value - low) as f32 / range);
    let last = points.len().saturating_sub(1).max(1) as f32;
    let line: Vec<(f32, f32)> = points.iter().enumerate().map(|(i, value)| (end * i as f32 / last, at(*value))).collect();
    let end = line.last().copied().unwrap_or((end, 0.5));
    let line = as_one_reads(cx.viewport(), line);
    let is_rtl = cx.viewport().direction.is_rtl();
    cx.zstack(move |cx| {
        let layer = cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Px(height)).id();
        play(layer, MotionKind::VectorPath { points: line, stroke: theme.accent, width: 2.5, fill: Some((theme.accent & 0xFFFF_FF00) | 0x1F) });
        cx.hstack(move |cx| {
            cx.view(|_| {}).width(Dimension::Percent(end.0 * 100.0)).margin(if is_rtl { Insets { left: -6.0, ..Insets::ZERO } } else { Insets { right: -6.0, ..Insets::ZERO } });
            cx.view(|_| {})
                .width(Dimension::Px(12.0))
                .height(Dimension::Px(12.0))
                .margin(Insets { top: end.1 * height - 6.0, ..Insets::ZERO })
                .corner_radius(6.0)
                .background(theme.accent)
                .border(2.5, theme.surface);
        })
        .align_items(Align::Start)
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(height));
    })
    .a11y_hidden(true)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Px(height));
}

/// The month: how much of what came in has gone out again, the two figures, and what to make of them.
fn month_so_far(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let month = store.today.first_of_month();
    // Against income where there is any. A month without income is full once something has been spent.
    let share = move || {
        let (spent, earned) = (store.spent_in(month), store.earned_in(month));
        if earned > 0 { (spent as f32 / earned as f32).clamp(0.0, 1.0) } else { f32::from(u8::from(spent > 0)) }
    };
    // The ring lives longer than any one value of it, so it moves from where it was.
    let ring = cx.create_signal(share());
    cx.use_effect(move || {
        ring.set_if_changed(share());
    });
    section_heading(cx, &month_title(month), theme, None);
    card(cx, theme, move |cx| {
        cx.hstack(move |cx| {
            progress_ring(cx, ring, 92.0, "of income", theme).a11y_label("How much of this month's income is spent");
            live(cx, app, move |cx| {
                let unit = store.currency();
                for (label, amount, colour) in
                    [("Spent", store.spent_in(month), theme.accent), ("Earned", store.earned_in(month), theme.ink_secondary)]
                {
                    let figure = money(amount, &unit);
                    cx.vstack(move |cx| {
                        cx.hstack(move |cx| {
                            cx.view(|_| {})
                                .width(Dimension::Px(8.0))
                                .height(Dimension::Px(8.0))
                                .corner_radius(4.0)
                                .flex_shrink(0.0)
                                .background(colour);
                            caption(cx, label, theme);
                        })
                        .gap(theme.xs)
                        .align_items(Align::Center);
                        let style = TextStyle::title(theme).weight(700).tabular();
                        let style = fixed_place(style, &figure, Fit::of(cx.viewport()).in_card(theme).room());
                        cx.text(figure).text_style(style).max_lines(1);
                    })
                    .gap(1.0);
                }
            })
            .width(Dimension::Auto)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
            Icon::system(chevron_forward(cx.viewport()), 14.0, theme.ink_secondary).mount(cx).a11y_hidden(true);
        })
        .flex_wrap(true)
        .gap(theme.l)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
    })
    .a11y_role(A11yRole::Button)
    .reactive(move |patch| {
        let unit = store.currency();
        let (spent, earned) = (money(store.spent_in(month), &unit), money(store.earned_in(month), &unit));
        patch.set_a11y_label(format!("This month, {spent} spent, {earned} earned, open cash flow"));
    })
    .interactive_press()
    .on_tap(move || router.push(Route::CashFlow));
    live(cx, app, move |cx| insight(cx, app));
}

/// What to make of the month, in a sentence. A half month is held against the same half of the last one.
fn insight(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let (now, before) = store.pace();
    // On the first days of a month there is next to nothing on either side, and every purchase is a hundred percent.
    let Some(delta) = delta_percent(now, before).filter(|_| now != before && store.today.day >= 4) else { return };
    let less = now < before;
    let share = delta.trim_start_matches(['+', '-']).to_string();
    let line = format!(
        "{share} {} spent than by this day last month: {} {}.",
        if less { "less" } else { "more" },
        plain_money((now - before).abs() / 100 * 100, &store.currency()),
        if less { "less" } else { "more" },
    );
    let tone = if less { Tone::Success } else { Tone::Warning };
    let (fill, ink) = tone.colors(theme);
    cx.hstack(move |cx| {
        Icon::system("sparkles", 20.0, ink).mount(cx).a11y_hidden(true);
        cx.text(line)
            .text_style(TextStyle::label(theme).weight(600).color(ink).line_height(1.35))
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0));
    })
    .gap(theme.m)
    .align_items(Align::Center)
    .padding(Theme::inset(theme.l))
    .width(Dimension::Percent(100.0))
    .min_height(Dimension::Px(theme.min_hit))
    .corner_radius(theme.radius_card)
    .background(fill)
    .a11y_group()
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .on_tap(move || router.switch_tab(Route::INSIGHTS_TAB));
}

/// The accounts as cards in a wallet, one beside the other.
fn accounts_strip(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let currency = store.currency();
    let accounts = store.with(|l| l.accounts.clone());
    section_heading(cx, "Accounts", theme, Some(("See all", Box::new(move || router.push(Route::Accounts)))));
    let figure = TextStyle::title(theme).weight(700).tabular();
    let fit = Fit::of(cx.viewport());
    let inside = fit.within_padding(theme.l);
    // They are all as wide as the widest balance, and no wider than the page.
    let longest = accounts.iter().map(|a| money(a.balance, &currency)).max_by_key(String::len).unwrap_or_default();
    let figure = fixed_place(figure, &longest, inside.room());
    let card_width = (fit.line(&longest, figure) + 2.0 * theme.l).clamp(206.0, fit.room().max(206.0));
    let strip = cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
        for (index, account) in accounts.iter().enumerate() {
            let (id, name, symbol, last4) = (account.id, account.name.clone(), account.kind.symbol(), digits_of(account).to_string());
            let balance = money(account.balance, &currency);
            let (from, to) = tile_colours(account.tint);
            let ink = 0xFFFF_FFFF;
            let label = format!("{name}, {balance}");
            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    Icon::system(symbol, 20.0, ink).mount(cx).a11y_hidden(true);
                    Spacer::new(cx);
                    if !last4.is_empty() {
                        cx.text(format!("\u{2022}\u{2022} {last4}")).text_style(TextStyle::caption(theme).weight(600).color(ink).tabular());
                    }
                })
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
                Spacer::new(cx);
                cx.text(name).text_style(TextStyle::label(theme).weight(500).color(ink)).max_lines(1);
                cx.text(balance).text_style(figure.color(ink)).max_lines(1);
            })
            .gap(2.0)
            .padding(Insets::all(theme.l))
            .width(Dimension::Px(card_width))
            .min_height(Dimension::Px(132.0))
            .flex_shrink(0.0)
            .corner_radius(theme.radius_card)
            .background(to)
            .gradient(Gradient::linear(50.0, [from, to]))
            .entrance_stagger(index, DEFAULT_STAGGER_MS)
            .a11y_label(label)
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || router.push(Route::Account(id)));
        }
    })
    .gap(theme.m);
    edge_to_edge(strip, fit.margin());
}

/// The three budgets closest to their limit.
fn budgets_glance(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let mut progress = store.standings();
    progress.truncate(3);
    if progress.is_empty() {
        return;
    }
    let currency = store.currency();
    section_heading(cx, "Budgets", theme, Some(("See all", Box::new(move || router.switch_tab(Route::BUDGETS_TAB)))));
    card(cx, theme, move |cx| {
        for (budget, standing) in progress {
            let unit = currency.clone();
            let (id, category) = (budget.id, budget.category);
            let name = fills(Fit::of(cx.viewport()).in_card(theme), TextStyle::body(theme).weight(600), category.label());
            let spoken =
                format!("{}, {} of {} spent", category.label(), money(standing.spent, &unit), money(standing.cap, &unit));
            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    cx.text(category.label()).text_style(name).flex_grow(1.0).min_width(Dimension::Px(0.0));
                    cx.text(format!("{} of {}", plain_money(standing.spent, &unit), plain_money(standing.cap, &unit)))
                        .text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary).tabular());
                })
                .flex_wrap(true)
                .gap(theme.s)
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
                budget_bar(cx, standing, theme);
            })
            .gap(theme.xs)
            .min_height(Dimension::Px(theme.min_hit))
            .width(Dimension::Percent(100.0))
            .a11y_group()
            .a11y_label(spoken)
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || router.push(Route::Budget(id)));
        }
    })
    .gap(theme.l);
}

/// What is due in the next three weeks, each with its day.
fn upcoming(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let due = store.upcoming(21);
    if due.is_empty() {
        return;
    }
    let (today, unit) = (store.today, store.currency());
    let spoken: Vec<String> =
        due.iter().take(3).map(|item| format!("{}, {}, {}", item.name, signed_money(item.amount, &unit), relative_day(item.next, today))).collect();
    section_heading(cx, "Coming up", theme, Some(("Calendar", Box::new(move || router.push(Route::Calendar)))));
    let stacked = stacks(Fit::of(cx.viewport()).within_padding(theme.m), theme, "ten lettrs", "-$1,234.56");
    rows(cx, theme, move |cx| {
        for (index, item) in due.iter().take(3).enumerate() {
            if index > 0 {
                between(cx, theme);
            }
            let (name, amount, next) = (item.name.clone(), item.amount, item.next);
            let figure = signed_money(amount, &unit);
            amount_row(
                cx,
                theme,
                stacked,
                move |cx| date_tile(cx, next, theme),
                move |cx| {
                    cx.text(name).text_style(TextStyle::body(theme).weight(600)).max_lines(1);
                    let is_late = next < today;
                    let when = if is_late { format!("Was due {}", day_in_a_sentence(next, today)) } else { relative_day(next, today) };
                    cx.text(when).text_style(TextStyle::caption(theme).color(if is_late { theme.danger } else { theme.ink_secondary }));
                },
                move |cx| {
                    let ink = if amount > 0 { theme.success } else { theme.ink };
                    cx.text(figure).text_style(TextStyle::body(theme).weight(600).tabular().color(ink)).max_lines(1);
                },
            )
            .padding(Theme::inset_vh(theme.s, theme.m))
            .min_height(Dimension::Px(64.0));
        }
    })
    .a11y_label(format!("Coming up. {}. Open recurring bills", spoken.join(". ")))
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .on_tap(move || router.push(Route::Recurring));
}

/// The last five things that moved.
fn recent_activity(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let recent = store.transactions(&Filter::default());
    section_heading(cx, "Latest", theme, Some(("See all", Box::new(move || router.switch_tab(Route::LEDGER_TAB)))));
    if recent.is_empty() {
        nothing_here(cx, "tray", "Nothing yet", "Transactions you add show up here.", theme);
        return;
    }
    rows(cx, theme, move |cx| {
        for (index, t) in recent.iter().take(5).enumerate() {
            if index > 0 {
                between(cx, theme);
            }
            transaction_row(cx, t, app, false);
        }
    });
}

/// 7 — the alert centre: unread first, each one swipeable away.
pub fn notifications(cx: &mut UiContext<'_>, app: App) {
    super::pushed(cx, app, "Alerts", move |cx| {
        live(cx, app, move |cx| alert_list(cx, app));
    });
}

fn alert_list(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let alerts = store.alerts();
    let unread = store.unread_alerts();
        if alerts.is_empty() {
            nothing_here(cx, "bell.slash", "No alerts", "A budget going over or a bill coming due shows up here.", theme);
            return;
        }
        if unread > 0 {
            cx.hstack(move |cx| {
                cx.text(format!("{unread} unread"))
                    .text_style(TextStyle::label(theme).color(theme.ink_secondary))
                    .flex_grow(1.0);
                link_button(cx, "Mark all read", theme).on_tap(move || {
                    store.read_all_alerts();
                    app.confirm("All caught up");
                });
            })
            .flex_wrap(true)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
        }
        for (index, alert) in alerts.iter().enumerate() {
            let (id, kind, title, body, date, read) =
                (alert.id, alert.kind, alert.title.clone(), alert.body.clone(), alert.date, alert.read);
            let tone = match kind {
                AlertKind::BudgetExceeded | AlertKind::Storage => Tone::Danger,
                AlertKind::BillDue => Tone::Warning,
                AlertKind::GoalReached => Tone::Success,
                AlertKind::Insight => Tone::Accent,
            };
            let spoken = format!("{}{title}. {body}", if read { "" } else { "Unread. " });
            let actions = vec![SwipeAction::new("Dismiss", "trash.fill", theme.danger, move || {
                store.dismiss_alert(id);
            })];
            swipe_action_row(cx, actions, theme, move |cx| {
                card(cx, theme, move |cx| {
                    cx.hstack(move |cx| {
                        cx.zstack(move |cx| {
                            Icon::system(kind.symbol(), 18.0, tone.solid(theme)).mount(cx);
                        })
                        .width(Dimension::Px(36.0))
                        .height(Dimension::Px(36.0))
                        .justify_content(Justify::Center)
                        .align_items(Align::Center)
                        .corner_radius(12.0)
                        .background(tone.colors(theme).0);
                        cx.vstack(move |cx| {
                            let style = TextStyle::body(theme).weight(if read { 600 } else { 800 });
                            let beside = Fit::of(cx.viewport()).in_card(theme).within_padding((36.0 + theme.m) / 2.0);
                            cx.text(title.clone()).text_style(fills(beside, style, &title));
                            cx.text(body)
                                .text_style(TextStyle::caption(theme).color(theme.ink_secondary).line_height(1.35));
                            // The dot says "unread" beside the date, so that it takes no width from the words.
                            cx.hstack(move |cx| {
                                if !read {
                                    cx.view(|_| {})
                                        .width(Dimension::Px(8.0))
                                        .height(Dimension::Px(8.0))
                                        .flex_shrink(0.0)
                                        .corner_radius(4.0)
                                        .background(theme.accent);
                                }
                                cx.text(short_date(date)).text_style(TextStyle::caption(theme).color(theme.ink_muted));
                            })
                            .gap(theme.xs)
                            .align_items(Align::Center);
                        })
                        .gap(3.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    })
                    .flex_wrap(true)
                    .gap(theme.s)
                    .align_items(Align::Start)
                    .width(Dimension::Percent(100.0));
                })
                .entrance_stagger(index, DEFAULT_STAGGER_MS)
                .a11y_group()
                .a11y_label(spoken)
                .a11y_role(A11yRole::Button)
                .interactive_press()
                .on_tap(move || store.read_alert(id));
            })
            .width(Dimension::Percent(100.0));
        }
}

/// 8 — one box over accounts, transactions, budgets and goals.
pub fn search(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let query = app.query;
    let currency = store.currency();

    super::root(cx, app, "Search", Vec::new(), move |cx| {
        search_box(cx, query, theme, move || store.remember_search(&query.get()));
        // Only the results are worked out again as the query changes: the box above keeps the
        // native field, and with it the keyboard and the caret.
        cx.dynamic(ContainerKind::VStack, move || (query.get(), store.revision()), move |cx, _| {
        let currency = currency.clone();
        cx.vstack(move |cx| {
            let recent = store.with(|l| l.recent_searches.clone());
            let results = store.search(&query.get());
            if query.get().trim().is_empty() {
                if recent.is_empty() {
                    nothing_here(
                        cx,
                        "magnifyingglass",
                        "Search everything",
                        "Merchants, accounts, budgets and goals, all at once.",
                        theme,
                    );
                } else {
                    section_heading(cx, "Recent", theme, None);
                    card(cx, theme, move |cx| {
                        for (index, term) in recent.iter().enumerate() {
                            if index > 0 {
                                divider(cx, theme);
                            }
                            let (term, typed) = (term.clone(), term.clone());
                            ListRow::new(term, theme)
                                .icon("clock.arrow.circlepath")
                                .chevron(false)
                                .grouped(true)
                                .mount(cx, move || query.set(typed.clone()));
                        }
                    })
                    .gap(0.0)
                    .padding(Theme::inset_vh(theme.xs, theme.m));
                }
                // Somewhere to start from, which is also what keeps this screen off empty.
                section_heading(cx, "Try", theme, None);
                cx.hstack(move |cx| {
                    for category in Category::SPENDING.into_iter().take(6) {
                        choice(cx, category.label(), theme)
                            .a11y_role(A11yRole::Button)
                            .interactive_press()
                            .on_tap(move || query.set(category.label().to_string()));
                    }
                })
                .gap(theme.xs)
                .wrap()
                .width(Dimension::Percent(100.0));
                return;
            }
            if results.is_empty() {
                nothing_here(cx, "magnifyingglass", "Nothing found", "Try a merchant, an account name or a goal.", theme);
                return;
            }
            if !results.accounts.is_empty() {
                section_heading(cx, "Accounts", theme, None);
                rows(cx, theme, move |cx| {
                    for (index, account) in results.accounts.iter().enumerate() {
                        if index > 0 {
                            between(cx, theme);
                        }
                        account_row(cx, account, app);
                    }
                });
            }
            if !results.transactions.is_empty() {
                let (shown, found, text) = (results.transactions.len(), results.transactions_found, query.get());
                let all = move || {
                    app.set_filter(Filter { text: text.clone(), ..Filter::default() });
                    router.switch_tab(Route::LEDGER_TAB);
                };
                section_heading(cx, "Transactions", theme, (found > shown).then(|| ("See all", Box::new(all) as Box<dyn Fn()>)));
                if found > shown {
                    caption(cx, format!("The newest {shown} of {found}"), theme);
                }
                rows(cx, theme, move |cx| {
                    for (index, t) in results.transactions.iter().enumerate() {
                        if index > 0 {
                            between(cx, theme);
                        }
                        transaction_row(cx, t, app, true);
                    }
                });
            }
            if !results.budgets.is_empty() {
                section_heading(cx, "Budgets", theme, None);
                for budget in &results.budgets {
                    let (id, category, limit) = (budget.id, budget.category, budget.limit);
                    let unit = currency.clone();
                    list_row(cx, category.symbol(), category.label(), theme)
                        .a11y_label(format!("{}, {} budget", category.label(), money(limit, &unit)))
                        .on_tap(move || router.push(Route::Budget(id)));
                }
            }
            if !results.goals.is_empty() {
                section_heading(cx, "Goals", theme, None);
                for goal in &results.goals {
                    let (id, name, symbol) = (goal.id, goal.name.clone(), goal.symbol.clone());
                    list_row(cx, symbol, name, theme).on_tap(move || router.push(Route::Goal(id)));
                }
            }
        })
        .gap(theme.m)
        .width(Dimension::Percent(100.0))
        })
        .width(Dimension::Percent(100.0));
    });
}

/// The system's own search field where there is one, and otherwise the one that is drawn.
fn search_box(cx: &mut UiContext<'_>, query: Signal<String>, theme: Theme, on_submit: impl Fn() + 'static) {
    const HINT: &str = "Merchants, accounts, goals";
    if scion::scion_core::native::supports(scion::scion_core::native::SEARCH) {
        cx.text_input(query)
            .tag(scion::scion_core::native::SEARCH)
            .a11y_label(HINT)
            .placeholder(HINT)
            .text_color(theme.ink)
            .return_key_type(ReturnKeyType::Search)
            .min_height(theme.min_hit)
            .width(Dimension::Percent(100.0))
            .on_submit(on_submit);
    } else {
        search_field_submitting(cx, HINT, query, theme, on_submit);
    }
}
