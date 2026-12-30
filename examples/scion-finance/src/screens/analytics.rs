//! Screens 16–18: where the money went this month, one category in detail, and cash flow.

use scion::prelude::*;

use crate::data::{Category, Day};
use crate::domain::report;
use crate::domain::search::Filter;
use crate::format::{compact_money, delta_percent, money, month_title, percent};
use crate::routes::Route;
use crate::ui::{App, category_badge, nothing_here, section_heading, transaction_row};

/// 16 — the month's spending, by share and by size.
pub fn analytics(cx: &mut UiContext<'_>, app: App) {
    let theme = app.theme;
    let month = app.month;

    PageScaffold::new(theme).dock_clearance(96.0).mount_with_large_title(cx, "Insights", move |cx| {
        month_switcher(cx, app);
        // Everything under the arrows is worked out again for the month they land on.
        cx.dynamic(ContainerKind::VStack, move || month.get(), move |cx, at| {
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
    let before = store.spent_in(at.months_ago(1));
    let by_category = store.spending_by_category(at);
    let unit = store.currency();

    if by_category.is_empty() {
        nothing_here(cx, "chart.pie", "Nothing spent", "This month has no outgoings recorded.", theme);
        return;
    }

    let total_unit = unit.clone();
    // Five named slices and everything else as one. Dropping the tail instead would make the
    // ring add up to less than the month, and every share in it larger than the same share
    // in the list underneath, which is the same number twice with two different meanings.
    let mut segments: Vec<DonutSegment> = by_category
        .iter()
        .take(5)
        .map(|(category, amount)| DonutSegment {
            label: category.label().into(),
            value: *amount as f32 / 100.0,
            color: category.color(),
        })
        .collect();
    let rest: i64 = by_category.iter().skip(5).map(|(_, amount)| *amount).sum();
    if rest > 0 {
        segments.push(DonutSegment {
            label: "Everything else".into(),
            value: rest as f32 / 100.0,
            color: theme.ink_muted,
        });
    }
    two_columns(
        cx,
        theme,
        move |cx| {
            card(cx, theme, move |cx| {
                donut_chart(cx, &segments, 180.0, "Spent", compact_money(spent, &total_unit), theme);
                if let Some(delta) = delta_percent(spent, before) {
                    status_pill(
                        cx,
                        format!("{delta} on last month"),
                        if spent > before { Tone::Danger } else { Tone::Success },
                        theme,
                    );
                }
            })
            .gap(theme.s)
            .align_items(Align::Center);

        },
        move |cx| {
            section_heading(cx, "BY CATEGORY", theme, None);
            let rows = by_category.clone();
            let row_unit = unit.clone();
            card(cx, theme, move |cx| {
                for (index, (category, amount)) in rows.iter().enumerate() {
                    if index > 0 {
                        divider(cx, theme);
                    }
                    let (category, amount) = (*category, *amount);
                    let share = if spent > 0 { amount as f32 / spent as f32 } else { 0.0 };
                    let unit = row_unit.clone();
                    cx.vstack(move |cx| {
                        cx.hstack(move |cx| {
                            category_badge(cx, category, 32.0, theme);
                            cx.vstack(move |cx| {
                                cx.text(category.label()).text_style(TextStyle::body(theme).weight(600));
                                cx.text(percent(share))
                                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary).tabular());
                            })
                            .gap(2.0)
                            .flex_grow(1.0)
                            .min_width(Dimension::Px(0.0));
                            cx.text(money(amount, &unit))
                                .text_style(TextStyle::body(theme).weight(700).tabular())
                                .max_lines(1);
                        })
                        .flex_wrap(true)
                        .gap(theme.s)
                        .align_items(Align::Center)
                        .width(Dimension::Percent(100.0));
                        cx.zstack(move |cx| {
                            cx.view(|_| {})
                                .width(Dimension::Percent((share * 100.0).clamp(1.0, 100.0)))
                                .height(Dimension::Px(6.0))
                                .corner_radius(3.0)
                                .background(category.color());
                        })
                        .width(Dimension::Percent(100.0))
                        .height(Dimension::Px(6.0))
                        .corner_radius(3.0)
                        .justify_content(Justify::Start)
                        .background(theme.chip_bg);
                    })
                    .gap(theme.xs)
                    .padding(Theme::inset_vh(theme.s, theme.m))
                    .width(Dimension::Percent(100.0))
                    .entrance_stagger(index, DEFAULT_STAGGER_MS)
                    .a11y_group()
                    .a11y_label(format!("{}, {}, {}", category.label(), money(amount, &row_unit), percent(share)))
                    .a11y_role(A11yRole::Button)
                    .interactive_press()
                    .on_tap(move || router.push(Route::CategoryDetail(category)));
                }
            })
            .gap(0.0)
            .padding(Insets::all(0.0));

            button(cx, "Income against expense", ButtonVariant::Secondary, theme)
                .width(Dimension::Percent(100.0))
                .on_tap(move || router.push(Route::CashFlow));
        },
    );
}

/// The month this screen and the budget pages are looking at.
fn month_switcher(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let month = app.month;
    let today = store.today;
    cx.hstack(move |cx| {
        icon_button(cx, chevron_back(cx.viewport()), "Previous month", theme.ink, theme)
            .on_tap(move || month.update(|m| *m = m.months_ago(1).first_of_month()));
        cx.reactive_text(move || month_title(month.get()))
            .text_style(TextStyle::body(theme).weight(700))
            .text_align(TextAlign::Center)
            .flex_grow(1.0);
        icon_button(cx, chevron_forward(cx.viewport()), "Next month", theme.ink, theme)
            .reactive(move |patch| {
                // The ledger stops at today: there is nothing to show past this month.
                patch.set_a11y_disabled(month.get().same_month(today));
            })
            .on_tap(move || {
                month.update(|m| {
                    if m.same_month(today) {
                        return;
                    }
                    let (mut year, mut index) = (m.year, m.month + 1);
                    if index > 12 {
                        index = 1;
                        year += 1;
                    }
                    *m = Day::new(year, index, 1);
                });
            });
    })
    .align_items(Align::Center)
    .width(Dimension::Percent(100.0));
}

/// 17 — one category: six months of it, who it was paid to, and every line.
pub fn category_detail(cx: &mut UiContext<'_>, app: App, category: Category) {
    let (theme, store) = (app.theme, app.store);
    let currency = store.currency();
    let today = store.today;
    // Six months of this category, oldest first, in whole units.
    let months: Vec<Day> = (0..6).rev().map(|back| today.months_ago(back).first_of_month()).collect();
    let totals: Vec<i64> = months.iter().map(|m| store.spent_on(category, *m)).collect();
    let labels: Vec<String> = months.iter().map(|m| Day::month_short(m.month).to_string()).collect();
    let this_month = totals.last().copied().unwrap_or(0);
    let average = if totals.is_empty() { 0 } else { totals.iter().sum::<i64>() / totals.len() as i64 };
    let lines = store.transactions(&Filter { categories: vec![category], ..Filter::default() });

    super::pushed_wide(cx, app, category.label(), move |cx| {
        let unit = currency.clone();
        let summary_unit = unit.clone();
        two_columns(
            cx,
            theme,
            move |cx| {
                card(cx, theme, move |cx| {
                    cx.hstack(move |cx| {
                        category_badge(cx, category, 48.0, theme);
                        let headline = money(this_month, &summary_unit);
                        let pill = compact_money(average, &summary_unit);
                        cx.vstack(move |cx| {
                            cx.text(headline)
                                .text_style(TextStyle::title(theme).weight(800).tabular().max_scale(1.6))
                                .max_lines(1);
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

                section_heading(cx, "SIX MONTHS", theme, None);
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
                    section_heading(cx, "WHERE IT WENT", theme, None);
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

                section_heading(cx, "EVERY LINE", theme, None);
                if lines.is_empty() {
                    nothing_here(cx, "tray", "Nothing here", "No spending in this category yet.", theme);
                    return;
                }
                card(cx, theme, move |cx| {
                    for (index, t) in lines.iter().take(30).enumerate() {
                        if index > 0 {
                            divider(cx, theme);
                        }
                        transaction_row(cx, t, app, true);
                    }
                })
                .gap(0.0)
                .padding(Insets::all(0.0));
            },
        );
    });
}

/// 18 — income against expense, month by month, with what is left over.
pub fn cash_flow(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let currency = store.currency();
    let flow = store.cash_flow(6);
    let labels: Vec<String> = flow.iter().map(|(m, _, _)| Day::month_short(m.month).to_string()).collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let earned: Vec<f32> = flow.iter().map(|(_, earned, _)| *earned as f32 / 100.0).collect();
    let spent: Vec<f32> = flow.iter().map(|(_, _, spent)| *spent as f32 / 100.0).collect();
    let total_in: i64 = flow.iter().map(|(_, earned, _)| *earned).sum();
    let total_out: i64 = flow.iter().map(|(_, _, spent)| *spent).sum();

    super::pushed_wide(cx, app, "Cash flow", move |cx| {
        let unit = currency.clone();
        let tile_unit = unit.clone();
        two_columns(
            cx,
            theme,
            move |cx| {
                cx.hstack(move |cx| {
                    stat_tile(cx, "In", compact_money(total_in, &tile_unit), theme)
                        .width(Dimension::Auto)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    stat_tile(cx, "Out", compact_money(total_out, &tile_unit), theme)
                        .width(Dimension::Auto)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    stat_tile(cx, "Kept", compact_money(total_in - total_out, &tile_unit), theme)
                        .width(Dimension::Auto)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                })
                .flex_wrap(true)
                .gap(theme.s)
                .width(Dimension::Percent(100.0));

                section_heading(cx, "SIX MONTHS", theme, None);
                let series = vec![
                    LineSeries { label: "In".into(), points: earned, color: Some(theme.success), fill: true },
                    LineSeries { label: "Out".into(), points: spent, color: Some(theme.danger), fill: false },
                ];
                card(cx, theme, move |cx| {
                    line_chart(cx, &label_refs, &series, 200.0, theme);
                });

            },
            move |cx| {
                section_heading(cx, "MONTH BY MONTH", theme, None);
                let table_unit = unit.clone();
                card(cx, theme, move |cx| {
                    for (index, (month, earned, spent)) in flow.iter().enumerate() {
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
                .padding(Insets::all(0.0));
            },
        );
    });
}
