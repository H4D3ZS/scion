//! Screens 16–18: where the money went this month, one category in detail, and cash flow.

use scion::motion::play;
use scion::prelude::*;

use crate::data::{Category, Day};
use crate::domain::report;
use crate::domain::search::Filter;
use crate::format::{compact_money, delta_percent, money, month_title, percent};
use crate::routes::Route;
use crate::ui::{
    App, amount_row, as_one_reads, begin_here, between, caption, card, category_badge, figure, fills, live, nothing_here, rows, section_heading,
    stacks, transaction_row,
};

use super::action;

/// 16 — the month's spending, by share and by size.
pub fn analytics(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let month = app.month;
    let actions = vec![action("arrow.up.arrow.down", "Cash flow", move || router.push(Route::CashFlow))];
    super::root(cx, app, "Insights", actions, move |cx| {
        month_switcher(cx, app);
        // Everything under the arrows is worked out again for the month they land on.
        cx.dynamic(ContainerKind::VStack, move || (month.get(), store.revision()), move |cx, (at, _)| {
            let at = *at;
            cx.vstack(move |cx| month_figures(cx, app, at)).gap(theme.m).width(Dimension::Percent(100.0))
        })
        .width(Dimension::Percent(100.0));
    });
}

/// What was spent in `at`, by share and by size.
fn month_figures(cx: &mut UiContext<'_>, app: App, at: Day) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let spent = store.spent_in(at);
    let by_category = store.spending_by_category(at);
    let unit = store.currency();

    if by_category.is_empty() {
        nothing_here(cx, "chart.pie", "Nothing spent", "This month has no outgoings recorded.", theme);
        return;
    }

    // Five named slices and everything else as one. Dropping the tail instead would make the ring add up to less than the
    // month, and every share in it larger than the same share in the list underneath.
    let mut shares: Vec<(u32, f32)> =
        by_category.iter().take(5).map(|(category, amount)| (category.color(), *amount as f32 / spent.max(1) as f32)).collect();
    let rest: i64 = by_category.iter().skip(5).map(|(_, amount)| *amount).sum();
    if rest > 0 {
        shares.push((theme.ink_secondary, rest as f32 / spent.max(1) as f32));
    }
    let before = by_category.iter().map(|(category, _)| store.spent_before_on(*category, at)).collect::<Vec<_>>();
    let rows_unit = unit.clone();
    two_columns(
        cx,
        theme,
        move |cx| {
            card(cx, theme, move |cx| {
                ring_of_shares(cx, &shares, money(spent, &unit), theme);
                // Half a month against a whole one says nothing, so this month is held against as much of the last one.
                let is_this = at.same_month(store.today);
                let (now, then) = (spent, store.spent_before(at));
                if let Some(delta) = delta_percent(now, then) {
                    status_pill(
                        cx,
                        format!("{delta} on {}", if is_this { "this day last month" } else { "the month before" }),
                        if now > then { Tone::Warning } else { Tone::Success },
                        theme,
                    );
                }
            })
            .gap(theme.m)
            .align_items(Align::Center);
            pace_card(cx, app, at);
        },
        move |cx| {
            section_heading(cx, "By category", theme, None);
            let widest = by_category.iter().map(|(_, amount)| money(*amount, &rows_unit)).max_by_key(String::len).unwrap_or_default();
            rows(cx, theme, move |cx| {
                for (index, ((category, amount), before)) in by_category.iter().zip(before).enumerate() {
                    if index > 0 {
                        between(cx, theme);
                    }
                    let (category, amount) = (*category, *amount);
                    let share = if spent > 0 { amount as f32 / spent as f32 } else { 0.0 };
                    let figure = money(amount, &rows_unit);
                    let spoken = format!("{}, {figure}, {}", category.label(), percent(share));
                    category_line(cx, app, category, share, figure, &widest, delta_percent(amount, before))
                        .entrance_stagger(index, DEFAULT_STAGGER_MS)
                        .a11y_group()
                        .a11y_label(spoken)
                        .a11y_role(A11yRole::Button)
                        .interactive_press()
                        .on_tap(move || router.push(Route::CategoryDetail(category)));
                }
            });
        },
    );
}

/// One category of the month: its badge, its name and what it took, over a bar of its share.
fn category_line<'a>(
    cx: &'a mut UiContext<'_>,
    app: App,
    category: Category,
    share: f32,
    figure: String,
    widest: &str,
    delta: Option<String>,
) -> NodeBuilder<'a> {
    let theme = app.theme;
    let stacked = stacks(Fit::of(cx.viewport()).within_padding(theme.m), theme, "Entertainment", "$1,234.56");
    let fit = Fit::of(cx.viewport()).within_padding(theme.m);
    let name = fills(fit, TextStyle::body(theme).weight(600), category.label());
    let room = fit.line(widest, TextStyle::body(theme).weight(600).tabular());
    amount_row(
        cx,
        theme,
        stacked,
        move |cx| category_badge(cx, category, 40.0, theme),
        move |cx| {
            cx.text(category.label()).text_style(name);
            cx.zstack(move |cx| {
                cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Px(6.0)).corner_radius(3.0).background(theme.chip_bg);
                cx.view(|_| {})
                    .width(Dimension::Percent((share * 100.0).clamp(2.0, 100.0)))
                    .height(Dimension::Px(6.0))
                    .corner_radius(3.0)
                    .background(category.color());
            })
            .width(Dimension::Percent(100.0))
            .height(Dimension::Px(6.0))
            .margin(Insets { top: 4.0, ..Insets::ZERO })
            .justify_content(Justify::Start);
        },
        move |cx| {
            // As wide as the largest amount, so that the bars of all of them are as long as each other.
            if !stacked {
                cx.view(|_| {}).width(Dimension::Px(room)).height(Dimension::Px(0.0));
            }
            cx.text(figure).text_style(TextStyle::body(theme).weight(600).tabular()).max_lines(1);
            cx.text(delta.unwrap_or_else(|| "new".into())).text_style(TextStyle::caption(theme).color(theme.ink_secondary).tabular());
        },
    )
    .padding(Theme::inset_vh(theme.m, theme.m))
}

/// The shares of a month as one ring, with what they come to in the middle. The list beside it has their names, so there is no
/// legend that says everything twice.
fn ring_of_shares(cx: &mut UiContext<'_>, shares: &[(u32, f32)], total: String, theme: Theme) {
    const SIZE: f32 = 208.0;
    const STROKE: f32 = 20.0;
    /// What stays free between two shares, as a part of the ring.
    const GAP: f32 = 0.012;
    let shares = shares.to_vec();
    let inside = SIZE - 2.0 * STROKE - 24.0;
    let style = fixed_place(TextStyle::title(theme).size(26.0).weight(700).tabular().letter_spacing(-0.02), &total, inside);
    let under = fixed_place(TextStyle::label(theme).weight(500).color(theme.ink_secondary), "Spent", inside * 0.6);
    let spoken = format!("{total} spent, by category");
    cx.zstack(move |cx| {
        let mut from = 0.0f32;
        for (colour, share) in shares {
            let layer = cx.view(|_| {}).width(Dimension::Px(SIZE)).height(Dimension::Px(SIZE)).id();
            let turn = MotionTransform { rotation_rad: (from + GAP / 2.0) * std::f32::consts::TAU, ..MotionTransform::IDENTITY };
            play(layer, MotionKind::Animate { to: turn, spring: Spring::INSTANT });
            let progress = (share - GAP).max(0.004);
            play(layer, MotionKind::Arc { progress, track: theme.transparent, color: colour, width: STROKE });
            from += share;
        }
        cx.vstack(move |cx| {
            cx.text(total).text_style(style).max_lines(1);
            cx.text("Spent").text_style(under).max_lines(1);
        })
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .width(Dimension::Px(SIZE))
        .height(Dimension::Px(SIZE));
    })
    .width(Dimension::Px(SIZE))
    .height(Dimension::Px(SIZE))
    .a11y_group()
    .a11y_role(A11yRole::Image)
    .a11y_label(spoken);
}

/// How the month goes, day by day, over how the one before it went.
fn pace_card(cx: &mut UiContext<'_>, app: App, at: Day) {
    let (theme, store) = (app.theme, app.store);
    if !at.same_month(store.today) {
        return;
    }
    let (now, before) = store.running_totals();
    let days = now.len().max(before.len()).max(2);
    let high = now.iter().chain(&before).copied().max().unwrap_or(0).max(1) as f32;
    let line = move |totals: &[i64]| -> Vec<(f32, f32)> {
        let point = |(day, total): (usize, &i64)| (day as f32 / (days - 1) as f32, 0.05 + 0.9 * (1.0 - *total as f32 / high));
        totals.iter().enumerate().map(point).collect()
    };
    let (now, before) = (as_one_reads(cx.viewport(), line(&now)), as_one_reads(cx.viewport(), line(&before)));
    // Behind the line of this month, and still to be seen.
    let faint = (theme.ink_secondary & 0xFFFF_FF00) | 0x80;
    section_heading(cx, "Day by day", theme, None);
    card(cx, theme, move |cx| {
        cx.zstack(move |cx| {
            for (points, stroke, width, fill) in [
                (before, faint, 2.0, None),
                (now, theme.accent, 3.0, Some((theme.accent & 0xFFFF_FF00) | 0x1F)),
            ] {
                let layer = cx.view(|_| {}).width(Dimension::Percent(100.0)).height(Dimension::Px(120.0)).id();
                if points.len() > 1 {
                    play(layer, MotionKind::VectorPath { points, stroke, width, fill });
                }
            }
        })
        .width(Dimension::Percent(100.0))
        .height(Dimension::Px(120.0))
        .a11y_role(A11yRole::Image)
        .a11y_label("What was spent by each day of this month, over the month before");
        cx.hstack(move |cx| {
            for (label, colour) in [("This month", theme.accent), ("Last month", faint)] {
                cx.hstack(move |cx| {
                    cx.view(|_| {}).width(Dimension::Px(14.0)).height(Dimension::Px(3.0)).corner_radius(1.5).background(colour);
                    cx.text(label).text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                })
                .gap(theme.xs)
                .align_items(Align::Center);
            }
        })
        .flex_wrap(true)
        .gap(theme.l)
        .width(Dimension::Percent(100.0));
    });
}

/// The month this screen and the budget pages are looking at.
fn month_switcher(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let month = app.month;
    let today = store.today;
    cx.hstack(move |cx| {
        icon_button(cx, chevron_back(cx.viewport()), "Previous month", theme.accent, theme)
            .on_tap(move || month.update(|m| *m = m.months_ago(1).first_of_month()));
        let style = fixed_place(TextStyle::body(theme).weight(600), "September 2026", Fit::of(cx.viewport()).room() - 2.0 * theme.min_hit);
        cx.reactive_text(move || month_title(month.get()))
            .text_style(style)
            .text_align(TextAlign::Center)
            .flex_grow(1.0);
        icon_button(cx, chevron_forward(cx.viewport()), "Next month", theme.accent, theme)
            .reactive(move |patch| {
                // The ledger stops at today: there is nothing to show past this month.
                let is_last = month.get().same_month(today);
                patch.set_a11y_disabled(is_last);
                patch.set_opacity(if is_last { 0.3 } else { 1.0 });
            })
            .on_tap(move || {
                month.update(|m| {
                    if !m.same_month(today) {
                        *m = m.plus_days(Day::days_in_month(m.year, m.month)).first_of_month();
                    }
                });
            });
    })
    .align_items(Align::Center)
    .width(Dimension::Percent(100.0));
}

/// How many payments the page of a category lists itself. The ledger has the rest.
const NEWEST: usize = 20;

/// 17 — one category: six months of it, who it was paid to, and every line.
pub fn category_detail(cx: &mut UiContext<'_>, app: App, category: Category) {
    super::pushed_with(cx, app, category.label(), Vec::new(), move |cx| {
        live(cx, app, move |cx| category_figures(cx, app, category));
    });
}

fn category_figures(cx: &mut UiContext<'_>, app: App, category: Category) {
    let (theme, store) = (app.theme, app.store);
    let currency = store.currency();
    let today = store.today;
    // Six months of this category, oldest first, in whole units.
    let months: Vec<Day> = (0..6).rev().map(|back| today.months_ago(back).first_of_month()).collect();
    let totals: Vec<i64> = months.iter().map(|m| store.spent_on(category, *m)).collect();
    let labels: Vec<String> = months.iter().map(|m| Day::month_short(m.month).to_string()).collect();
    let this_month = totals.last().copied().unwrap_or(0);
    let average = if totals.is_empty() { 0 } else { totals.iter().sum::<i64>() / totals.len() as i64 };
    // The same six months as the bars, and no payment that is still to come.
    let lines = store.transactions(&Filter { categories: vec![category], from: months.first().copied(), to: Some(today), ..Filter::default() });

        let unit = currency.clone();
        let summary_unit = unit.clone();
        two_columns(
            cx,
            theme,
            move |cx| {
                card(cx, theme, move |cx| {
                    cx.hstack(move |cx| {
                        category_badge(cx, category, 48.0, theme);
                        let fit = Fit::of(cx.viewport()).in_card(theme);
                        let headline = money(this_month, &summary_unit);
                        let pill = compact_money(average, &summary_unit);
                        cx.vstack(move |cx| {
                            let style = fixed_place(TextStyle::title(theme).size(24.0).weight(700).tabular(), &headline, fit.room());
                            cx.text(headline).text_style(style).max_lines(1);
                            cx.text("this month").text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        })
                        .gap(2.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                        status_pill(
                            cx,
                            format!("avg {pill}"),
                            if this_month > average { Tone::Warning } else { Tone::Success },
                            theme,
                        );
                    })
                    .flex_wrap(true)
                    .gap(theme.m)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                });

                section_heading(cx, "Six months", theme, None);
                let bars: Vec<ChartBar> = labels
                    .iter()
                    .zip(&totals)
                    .map(|(label, amount)| ChartBar {
                        label: label.clone(),
                        value: *amount as f32 / 100.0,
                        color: Some(category.color()),
                    })
                    .collect();
                card(cx, theme, move |cx| {
                    bar_chart(cx, &bars, 170.0, theme);
                });

            },
            move |cx| {
                // Who this category was paid to, biggest first.
                let merchants = report::payees(&lines, 5);
                if !merchants.is_empty() {
                    section_heading(cx, "Where it went", theme, None);
                    let merchant_unit = unit.clone();
                    card(cx, theme, move |cx| {
                        for (index, (name, total)) in merchants.iter().enumerate() {
                            if index > 0 {
                                divider(cx, theme);
                            }
                            key_value_row(cx, name.clone(), money(*total, &merchant_unit), true, theme);
                        }
                    })
                    .gap(0.0);
                }

                let all = move || {
                    app.set_filter(Filter { categories: vec![category], ..Filter::default() });
                    app.router.switch_tab(Route::LEDGER_TAB);
                };
                section_heading(cx, "Transactions", theme, (lines.len() > NEWEST).then(|| ("See all", Box::new(all) as Box<dyn Fn()>)));
                if lines.is_empty() {
                    nothing_here(cx, "tray", "Nothing here", "No spending in this category in six months.", theme);
                    return;
                }
                rows(cx, theme, move |cx| {
                    for (index, t) in lines.iter().take(NEWEST).enumerate() {
                        if index > 0 {
                            between(cx, theme);
                        }
                        transaction_row(cx, t, app, true);
                    }
                });
            },
        );
}

/// 18 — income against expense, month by month, with what is left over.
pub fn cash_flow(cx: &mut UiContext<'_>, app: App) {
    super::pushed_with(cx, app, "Cash flow", Vec::new(), move |cx| {
        live(cx, app, move |cx| cash_figures(cx, app));
    });
}

fn cash_figures(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let currency = store.currency();
    let flow = store.cash_flow(6);
    if flow.iter().all(|(_, earned, spent)| *earned == 0 && *spent == 0) {
        let words = ("arrow.up.arrow.down", "Nothing in or out yet", "What came in beside what went out, month by month, and how much of it you kept.");
        begin_here(cx, words, theme, ("Add a transaction", move || app.router.present(Route::TransactionForm(None))));
        return;
    }
    let labels: Vec<String> = flow.iter().map(|(m, _, _)| Day::month_short(m.month).to_string()).collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let earned: Vec<f32> = flow.iter().map(|(_, earned, _)| *earned as f32 / 100.0).collect();
    let spent: Vec<f32> = flow.iter().map(|(_, _, spent)| *spent as f32 / 100.0).collect();
    let total_in: i64 = flow.iter().map(|(_, earned, _)| *earned).sum();
    let total_out: i64 = flow.iter().map(|(_, _, spent)| *spent).sum();

        let unit = currency.clone();
        let tile_unit = unit.clone();
        two_columns(
            cx,
            theme,
            move |cx| {
                // The saving rate is what the page is about: of all that came in, how much is still there.
                let kept = total_in - total_out;
                let rate = if total_in > 0 { kept as f32 / total_in as f32 } else { 0.0 };
                cx.vstack(move |cx| {
                    caption(cx, "Kept of what came in, in six months", theme);
                    let share = format!("{}%", (rate * 100.0).round() as i32);
                    figure(cx, theme, 44.0, move || (share.clone(), if kept >= 0 { theme.ink } else { theme.danger }));
                    cx.text(format!("{} of {}", money(kept, &tile_unit), money(total_in, &tile_unit)))
                        .text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary).tabular());
                })
                .gap(2.0)
                .width(Dimension::Percent(100.0));

                section_heading(cx, "Six months", theme, None);
                let series = vec![
                    LineSeries { label: "In".into(), points: earned, color: Some(theme.success), fill: true },
                    LineSeries { label: "Out".into(), points: spent, color: Some(theme.danger), fill: false },
                ];
                card(cx, theme, move |cx| {
                    line_chart_from_zero(cx, &label_refs, &series, 200.0, theme);
                });

            },
            move |cx| {
                section_heading(cx, "Month by month", theme, None);
                let table_unit = unit.clone();
                card(cx, theme, move |cx| {
                    for (index, (month, earned, spent)) in flow.iter().rev().enumerate() {
                        if index > 0 {
                            divider(cx, theme);
                        }
                        let kept = earned - spent;
                        let unit = table_unit.clone();
                        cx.hstack(move |cx| {
                            cx.text(month_title(*month))
                                .text_style(TextStyle::body(theme).weight(600))
                                .flex_grow(1.0)
                                .min_width(Dimension::Px(0.0));
                            status_pill(
                                cx,
                                money(kept, &unit),
                                if kept >= 0 { Tone::Success } else { Tone::Danger },
                                theme,
                            );
                        })
                        .flex_wrap(true)
                        .gap(theme.s)
                        .align_items(Align::Center)
                        .padding(Theme::inset_vh(theme.s, theme.m))
                        .min_height(Dimension::Px(48.0))
                        .width(Dimension::Percent(100.0));
                    }
                })
                .gap(0.0)
                .padding(Theme::inset_vh(theme.xs, 0.0));
            },
        );
}
