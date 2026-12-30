//! Screens 19–21: every budget and how it is doing, one budget in detail, and the budget form.

use scion::prelude::*;

use crate::data::{Budget, Category, Cents, Day, Period};
use crate::domain::budget::{Standing, monthly_cap, overall, worst_first};
use crate::domain::money as typed_money;
use crate::domain::search::Filter;
use crate::format::{compact_money, money, percent, percent_used};
use crate::routes::Route;
use crate::ui::{
    App, amount_row, begin_here, between, budget_bar, caption, card, category_badge, chip_tint, choice, figure, fills, live, nothing_here, rows,
    section_heading, stacks, transaction_row,
};

use super::action;

/// 19 — the budgets, worst first, over a summary of the whole month.
pub fn budgets(cx: &mut UiContext<'_>, app: App) {
    let router = app.router;
    let actions = vec![action("plus", "New budget", move || router.present(Route::BudgetForm(None)))];
    super::root(cx, app, "Budgets", actions, move |cx| {
        live(cx, app, move |cx| budget_list(cx, app));
        let theme = app.theme;
        // A limit is what not to pass; a goal is what to reach. They live one tap apart.
        section_heading(cx, "Saving", theme, None);
        live(cx, app, move |cx| {
            let goals = app.store.with(|l| l.goals.clone());
            let saved: Cents = goals.iter().map(|goal| goal.saved).sum();
            ListRow::new("Savings goals", theme)
                .icon("target")
                .subtitle(match goals.len() {
                    0 => "None yet".to_string(),
                    n => format!("{} put aside for {n}", money(saved, &app.store.currency())),
                })
                .mount(cx, move || router.push(Route::Goals))
                .border(0.0, theme.transparent);
        });
    });
}

fn budget_list(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let unit = store.currency();
    let progress = store.budget_progress();
    let today = store.today;
    if progress.is_empty() {
        let words = ("chart.pie", "No budgets yet", "Set a limit on a category, and this page keeps score.");
        begin_here(cx, words, theme, ("Set a budget", move || router.present(Route::BudgetForm(None))));
        return;
    }
    let overall = overall(&progress, today);
    let left_days = Day::days_in_month(today.year, today.month) - today.day;
    let summary = unit.clone();
    cx.vstack(move |cx| {
        let (left, over) = (overall.left(), overall.is_over());
        caption(cx, if over { "Over in this month" } else { "Left to spend this month" }, theme);
        let says = money(left.abs(), &summary);
        figure(cx, theme, 44.0, move || (says.clone(), if over { theme.danger } else { theme.ink }));
        budget_bar(cx, overall, theme);
        // Two amounts may stand in two lines, and neither of them is cut.
        cx.text(format!(
            "{} of {}, {}",
            money(overall.spent, &summary),
            money(overall.cap, &summary),
            match left_days {
                0 => "and the month ends today".to_string(),
                1 => "with one day to go".to_string(),
                n => format!("with {n} days to go"),
            }
        ))
        .text_style(TextStyle::label(theme).weight(500).color(theme.ink_secondary).tabular());
    })
    .gap(theme.xs)
    .width(Dimension::Percent(100.0));

    section_heading(cx, "By category", theme, None);
    ResponsiveGrid::with_min_width(300.0).gap(theme.m).mount(cx, move |cx| {
        let fit = Fit::of(cx.viewport()).in_card(theme);
        let stacked = stacks(fit, theme, "Entertainment", "$1,234.56");
        for (index, (budget, at)) in worst_first(progress, today).into_iter().enumerate() {
            let (id, category) = (budget.id, budget.category);
            let unit = unit.clone();
            let (left, over) = (at.left(), at.is_over());
            let name = fills(fit, TextStyle::body(theme).weight(600), category.label());
            let of = format!("{} of {}", money(at.spent, &unit), money(at.cap, &unit));
            card(cx, theme, move |cx| {
                amount_row(
                    cx,
                    theme,
                    stacked,
                    move |cx| category_badge(cx, category, 40.0, theme),
                    move |cx| {
                        cx.text(category.label()).text_style(name);
                        cx.text(of).text_style(TextStyle::caption(theme).color(theme.ink_secondary).tabular());
                    },
                    move |cx| {
                        let figure = TextStyle::body(theme).weight(700).tabular().color(if over { theme.danger } else { theme.ink });
                        let (amount, word) = (money(left.abs(), &unit), if over { "over" } else { "left" });
                        // Below the name the word stands beside its amount, and at the end of the row below it.
                        let both = move |cx: &mut UiContext<'_>| {
                            cx.text(amount).text_style(figure).max_lines(1);
                            cx.text(word).text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        };
                        if stacked {
                            cx.hstack(both).flex_wrap(true).gap(theme.xs).align_items(Align::Center);
                        } else {
                            both(cx);
                        }
                    },
                );
                budget_bar(cx, at, theme);
            })
            .gap(theme.s)
            .entrance_stagger(index, DEFAULT_STAGGER_MS)
            .a11y_group()
            .a11y_label(format!("{}, {} of the limit used", category.label(), percent_used(at.ratio())))
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || router.push(Route::Budget(id)));
        }
    });
}

/// How often a limit resets, with the limit itself where that is not the month every figure is for.
fn limit_as_set(budget: &Budget, unit: &str) -> String {
    match budget.period {
        Period::Monthly => budget.period.label().to_string(),
        period => format!("{} {}", money(budget.limit, unit), period.label().to_lowercase()),
    }
}

/// 20 — one budget: this month against the last six, and what it is on course to do.
pub fn budget_detail(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (store, router) = (app.store, app.router);
    super::about(cx, move || store.budget(id).map(|budget| budget.category.label()), move |cx, name| {
        let Some(name) = name else {
            super::gone(cx, app, "Budget", "This budget was deleted.");
            return;
        };
        let actions = vec![action("pencil", "Edit budget", move || router.present(Route::BudgetForm(Some(id))))];
        super::pushed_with(cx, app, name, actions, move |cx| {
            live(cx, app, move |cx| budget_figures(cx, app, id));
        });
    });
}

fn budget_figures(cx: &mut UiContext<'_>, app: App, id: u32) {
    let (theme, store) = (app.theme, app.store);
    let Some(budget) = store.budget(id) else { return };
    let currency = store.currency();
    let today = store.today;
    let days = Day::days_in_month(today.year, today.month);
    let category = budget.category;
    let at = Standing::of(monthly_cap(&budget), store.spent_on(category, today.first_of_month()), today);
    let projected = at.projected(today);
    let set_as = limit_as_set(&budget, &currency);
    let history: Vec<(String, Cents)> = (0..6)
        .rev()
        .map(|back| {
            let month = today.months_ago(back).first_of_month();
            (Day::month_short(month.month).to_string(), store.spent_on(category, month))
        })
        .collect();
    let lines = store.transactions(&Filter {
        categories: vec![category],
        from: Some(today.first_of_month()),
        ..Filter::default()
    });

        let unit = currency.clone();
        let hero_unit = unit.clone();
        let used = money(at.spent, &hero_unit);
        let cap = money(at.cap, &hero_unit);
        two_columns(
            cx,
            theme,
            move |cx| {
                card(cx, theme, move |cx| {
                    cx.hstack(move |cx| {
                        category_badge(cx, category, 48.0, theme);
                        cx.vstack(move |cx| {
                            // It may stand in two lines, and grows until the longer amount fills one.
                            let style = TextStyle::title(theme).weight(700).tabular();
                            let longer = if used.len() > cap.len() { &used } else { &cap };
                            let style = fixed_place(style, longer, Fit::of(cx.viewport()).in_card(theme).room());
                            cx.text(format!("{used} of {cap}")).text_style(style);
                            cx.text(format!("{set_as} · day {} of {days}", today.day))
                                .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        })
                        .gap(2.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                    })
                    .flex_wrap(true)
                    .gap(theme.m)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                    budget_bar(cx, at, theme);
                    cx.hstack(move |cx| {
                        status_pill(
                            cx,
                            format!("{} used", percent_used(at.ratio())),
                            if at.is_over() { Tone::Danger } else { Tone::Success },
                            theme,
                        );
                        status_pill(
                            cx,
                            format!("{} expected by now", percent(at.expected)),
                            Tone::Neutral,
                            theme,
                        );
                    })
                    .gap(theme.xs)
                    .wrap()
                    .width(Dimension::Percent(100.0));
                })
                .gap(theme.s);

                section_heading(cx, "On course for", theme, None);
                let projection_unit = unit.clone();
                card(cx, theme, move |cx| {
                    cx.hstack(move |cx| {
                        cx.vstack(move |cx| {
                            let sum = money(projected.spent, &projection_unit);
                            let style = TextStyle::display(theme).size(32.0).weight(700).tabular();
                            let style = fixed_place(style, &sum, Fit::of(cx.viewport()).in_card(theme).room() - 34.0);
                            cx.text(sum)
                                .text_style(style.color(if projected.is_over() { theme.danger } else { theme.ink }))
                                .max_lines(1);
                            cx.text(if projected.is_over() {
                                "which is over the limit"
                            } else {
                                "which stays inside the limit"
                            })
                            .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                        })
                        .gap(2.0)
                        .flex_grow(1.0)
                        .min_width(Dimension::Px(0.0));
                        Icon::system(
                            if projected.is_over() { "exclamationmark.triangle.fill" } else { "checkmark.seal.fill" },
                            26.0,
                            if projected.is_over() { theme.danger } else { theme.success },
                        )
                        .mount(cx);
                    })
                    .gap(theme.s)
                    .align_items(Align::Center)
                    .width(Dimension::Percent(100.0));
                });

                section_heading(cx, "Six months", theme, None);
                let bars: Vec<ChartBar> = history
                    .iter()
                    .map(|(label, amount)| ChartBar {
                        label: label.clone(),
                        value: *amount as f32 / 100.0,
                        color: Some(if *amount > at.cap { theme.danger } else { category.color() }),
                    })
                    .collect();
                card(cx, theme, move |cx| {
                    bar_chart(cx, &bars, 170.0, theme);
                });

            },
            move |cx| {
                section_heading(cx, "This month", theme, None);
                if lines.is_empty() {
                    nothing_here(cx, "tray", "Nothing yet", "No spending against this budget this month.", theme);
                } else {
                    rows(cx, theme, move |cx| {
                        for (index, t) in lines.iter().take(20).enumerate() {
                            if index > 0 {
                                between(cx, theme);
                            }
                            transaction_row(cx, t, app, true);
                        }
                    });
                }
            },
        );
}

/// 21 — set or change a limit on one category.
pub fn budget_form(cx: &mut UiContext<'_>, app: App, id: Option<u32>) {
    let (theme, store) = (app.theme, app.store);
    let existing = id.and_then(|id| store.budget(id));
    let seed = existing.unwrap_or(Budget {
        id: 0,
        category: Category::Groceries,
        limit: 0,
        period: Period::Monthly,
        carry_over: false,
    });
    let limit = Field::new(
        cx,
        if id.is_some() { typed_money::plain(seed.limit) } else { String::new() },
        vec![
            Rule::required("A budget needs a limit"),
            Rule::number("Digits only"),
            Rule::min(1.0, "At least one unit of currency"),
            Rule::custom(typed_money::is_amount, "More than this can count"),
        ],
    );
    let form = Form::new(cx, vec![limit]);
    let category = cx.create_signal(
        Category::SPENDING.iter().position(|c| *c == seed.category).unwrap_or(0),
    );
    cx.restores(category);
    let period = cx.create_signal(Period::ALL.iter().position(|p| *p == seed.period).unwrap_or(1));
    let carry = cx.create_signal(seed.carry_over);
    let title = if id.is_some() { "Edit budget" } else { "New budget" };

    super::form(cx, app, title, move |cx| {
        section_heading(cx, "Category", theme, None);
        cx.hstack(move |cx| {
            for (index, option) in Category::SPENDING.into_iter().enumerate() {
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
                    .on_tap(move || category.set(index));
            }
        })
        .gap(theme.xs)
        .wrap()
        .width(Dimension::Percent(100.0));

        card(cx, theme, move |cx| {
            limit.mount(cx, "Limit", "400.00", theme);
            let labels: Vec<&str> = Period::ALL.iter().map(|p| p.label()).collect();
            native_select_picker(cx, "Period", &labels, period, theme);
            toggle_switch(cx, "Carry what is left into next month", carry, theme);
        })
        .gap(theme.m);

        // What this limit would mean against what this category actually costs.
        let unit = store.currency();
        cx.reactive_text(move || {
            let picked = Category::SPENDING[category.get().min(Category::SPENDING.len() - 1)];
            let spent = store.spent_on(picked, store.today.first_of_month());
            format!("{} so far this month on {}", compact_money(spent, &unit), picked.label())
        })
        .text_style(TextStyle::caption(theme).color(theme.ink_secondary));

        button(cx, "Save", ButtonVariant::Primary, theme)
            .width(Dimension::Percent(100.0))
            .haptic(HapticStyle::Light)
            .on_tap(move || {
                if !form.submit() {
                    return;
                }
                let Some(cents) = typed_money::parse(&limit.value.get()) else { return };
                let picked = Category::SPENDING[category.get().min(Category::SPENDING.len() - 1)];
                if store.budget_exists(picked, id.unwrap_or(0)) {
                    limit.set_error("There is already a budget on that category");
                    return;
                }
                store.save_budget(Budget {
                    id: id.unwrap_or(0),
                    category: picked,
                    limit: cents,
                    period: Period::ALL[period.get().min(Period::ALL.len() - 1)],
                    carry_over: carry.get(),
                });
                app.confirm("Budget saved");
                super::close(app);
            });

        if let Some(existing_id) = id {
            button(cx, "Delete budget", ButtonVariant::Destructive, theme)
                .width(Dimension::Percent(100.0))
                .on_tap(move || {
                    let Some(gone) = store.budget(existing_id) else { return };
                    super::close(app);
                    // Its own page is under the form, and has nothing left to show.
                    if app.router.current() == Route::Budget(existing_id) {
                        app.router.pop();
                    }
                    store.delete_budget(existing_id);
                    if !app.warn_if_unsaved() {
                        app.toasts.show_with_action(StatusKind::Success, "Budget deleted", 6_000, "Undo", move || {
                            store.save_budget(Budget { id: 0, ..gone.clone() });
                        });
                    }
                });
        }
    });
}
