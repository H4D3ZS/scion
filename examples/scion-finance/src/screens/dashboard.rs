//! Screens 6–8: the overview a launch lands on, the alert centre, and search.

use scion::prelude::*;

use crate::data::{AlertKind, Category};
use crate::domain::budget::worst_first;
use crate::domain::search::Filter;
use crate::format::{compact_money, long_date, money, relative_day, short_date, signed_money};
use crate::routes::Route;
use crate::ui::{
    App, account_row, amount_row, budget_bar, category_badge, nothing_here, section_heading, stacks, tint, transaction_row,
};

/// 6 — net worth, what this month looks like, and what just happened.
pub fn dashboard(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let currency = store.currency();
    let scroll_y = cx.create_signal(0.0f32);
    let profile = store.profile();
    let greeting = match profile.name.split(' ').next().filter(|name| !name.is_empty()) {
        Some(name) => format!("Hello, {name}"),
        None => "Hello".to_string(),
    };

    PageScaffold::new(theme).track_scroll(scroll_y).dock_clearance(96.0).mount(cx, move |cx| {
        // Header: who this is, and the bell with its unread count.
        cx.hstack(move |cx| {
            cx.vstack(move |cx| {
                cx.text(greeting)
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                cx.text("Overview")
                    .text_style(TextStyle::display(theme).weight(800))
                    .a11y_role(A11yRole::Header);
            })
            .gap(2.0)
            .flex_grow(1.0);
            cx.zstack(move |cx| {
                icon_button(cx, "bell.fill", "Alerts", theme.ink, theme)
                    .on_tap(move || router.push(Route::Notifications));
                // Dynamic Type grows the count but not a box pinned to 18pt, so at font scales 1.5
                // and 2.0 the digits were clipped. The disc grows with them and stays a circle,
                // stopping at 24pt before it crowds the 44pt bell it sits on. The inset keeps the
                // disc's corner 4pt inside the bell's, which is where 18pt and a 22pt margin put it.
                let badge = (18.0 * cx.viewport().font_scale).clamp(18.0, 24.0);
                let inset = 44.0 - badge - 4.0;
                cx.reactive_text(move || {
                    let n = store.unread_alerts();
                    if n > 9 { "9+".into() } else { n.to_string() }
                })
                // 1.3 and not the system's 2.0: a count that doubles stops being a badge. Ten
                // points becomes thirteen at the largest setting, which the disc above has room for.
                .text_style(
                    TextStyle::caption(theme).size(10.0).max_scale(1.3).weight(800).color(theme.accent_ink),
                )
                .text_align(TextAlign::Center)
                .min_width(Dimension::Px(badge))
                .height(Dimension::Px(badge))
                .corner_radius(badge / 2.0)
                .background(theme.danger)
                .margin(Insets { top: 0.0, bottom: inset, left: inset, right: 0.0 })
                .a11y_hidden(true)
                .reactive(move |patch| patch.set_hidden(store.unread_alerts() == 0));
            })
            .width(Dimension::Px(44.0))
            .height(Dimension::Px(44.0))
            .justify_content(Justify::Center)
            .align_items(Align::Center);
        })
        .align_items(Align::Center)
        .gap(theme.s)
        .width(Dimension::Percent(100.0));

        let unit = currency.clone();
        two_columns(
            cx,
            theme,
            move |cx| {
                net_worth_card(cx, app, &unit);
                month_row(cx, app, &unit);
                accounts_strip(cx, app);
                upcoming_strip(cx, app, &unit);
            },
            move |cx| {
                budgets_glance(cx, app, &currency);
                recent_activity(cx, app);
            },
        );
    });
}

/// The hero: net worth, rolling, with the month's change under it.
fn net_worth_card(cx: &mut UiContext<'_>, app: App, currency: &str) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let unit = currency.to_string();
    let roll_unit = unit.clone();
    let month = store.today.first_of_month();
    let spent = store.spent_in(month);
    let earned = store.earned_in(month);
    let net = earned - spent;
    // The figure grows with the type, up to the role's own limit, and never past the card.
    let size = theme.title + 12.0;
    let digits = money(store.net_worth(), &unit).chars().count().max(10) as f32;
    let widest = Fit::of(cx.viewport()).in_card(theme).room() / (0.65 * size * digits);
    let _hero = card(cx, theme, move |cx| {
        cx.text("Net worth").text_style(TextStyle::label(theme).color(theme.ink_secondary).letter_spacing(0.06));
        animated_counter(
            cx,
            move || store.net_worth() as f64,
            move |v| money(v as i64, &roll_unit),
            // `max_scale` takes a Dynamic Type multiplier, not a point size, and the 44 that was here
            // did not hold the number to 44pt — it replaced the display role's own 1.35 cap with a
            // 44x one, letting the net worth scale the full 2.0 and crowd the card. Leaving the
            // role's cap in place is what was meant.
            TextStyle::display(theme).weight(800).size(size).max_scale(widest.clamp(1.0, 1.35)),
        )
        .max_lines(1);
        cx.hstack(move |cx| {
            status_pill(
                cx,
                format!("{} this month", signed_money(net, &unit)),
                if net >= 0 { Tone::Success } else { Tone::Danger },
                theme,
            );
            Spacer::new(cx);
            link_button(cx, "Accounts", theme).on_tap(move || router.push(Route::Accounts));
        })
        // The pill and the link share a line while both fit and the link drops below when they do
        // not, which is what the narrowest screen at the largest type size asks for.
        .flex_wrap(true)
        .gap(theme.xs)
        .align_items(Align::Center)
        .width(Dimension::Percent(100.0));
    })
    .gap(theme.xs)
    .elevated(theme, Elevation::Raised);
}

/// The month: how much of what came in has gone out again, as a ring, with the two figures
/// beside it. The ring is the one number a person wants at a glance; the tiles open cash flow.
fn month_row(cx: &mut UiContext<'_>, app: App, currency: &str) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let month = store.today.first_of_month();
    let (spent, earned) = (store.spent_in(month), store.earned_in(month));
    let unit = currency.to_string();
    let out_unit = unit.clone();
    // Against income where there is any, against the month's own spending otherwise, so a month
    // with no income still reads as full rather than empty.
    let share = if earned > 0 { (spent as f32 / earned as f32).clamp(0.0, 1.0) } else { f32::from(u8::from(spent > 0)) };
    let ring = cx.create_signal(share);
    ring.set(share);
    let percent = (share * 100.0).round() as i32;
    let fit = Fit::of(cx.viewport());
    let figure = TextStyle::label(theme).size(theme.title).weight(700);
    let widest = fit.line(&compact_money(spent, &unit), figure).max(fit.line(&compact_money(earned, &unit), figure));
    // The figure, the padding on both sides of it, and the width of the word above it.
    let tile = widest.max(fit.line("Earned", TextStyle::label(theme))) + 2.0 * theme.l;
    cx.hstack(move |cx| {
        cx.vstack(move |cx| {
            progress_ring(cx, ring, 72.0, "", theme);
        })
        .flex_shrink(0.0)
        .a11y_label(format!("{percent}% of this month's income spent"));
        cx.hstack(move |cx| {
        // Spoken as "Spent, $1,240" from the tile's own two texts. A tile that announces itself as
        // a button and then says nothing is the single most common finding in this lab's audit.
        stat_tile(cx, "Spent", compact_money(spent, &out_unit), theme)
            .width(Dimension::Auto)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0))
            .interactive_press()
            .a11y_group()
            .a11y_role(A11yRole::Button)
            .on_tap(move || router.push(Route::CashFlow));
        stat_tile(cx, "Earned", compact_money(earned, &unit), theme)
            .width(Dimension::Auto)
            .flex_grow(1.0)
            .min_width(Dimension::Px(0.0))
            .interactive_press()
            .a11y_group()
            .a11y_role(A11yRole::Button)
            .on_tap(move || router.push(Route::CashFlow));
        })
        .flex_wrap(true)
        .gap(theme.s)
        // What both tiles need beside each other. Where the ring leaves less, they go below it, and below each other after that:
        // a figure that is cut is another figure.
        .width(Dimension::Px(2.0 * tile + theme.s))
        .flex_grow(1.0)
        .min_width(Dimension::Px(0.0));
    })
    .flex_wrap(true)
    .justify_content(Justify::Center)
    .gap(theme.m)
    .align_items(Align::Center)
    .width(Dimension::Percent(100.0));
}

/// The account cards, scrolling sideways.
fn accounts_strip(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let currency = store.currency();
    let accounts = store.with(|l| l.accounts.clone());
    section_heading(cx, "ACCOUNTS", theme, Some(("See all", Box::new(move || router.push(Route::Accounts)))));
    // They scroll, so all of them are as wide as the widest balance.
    let figure = TextStyle::title(theme).weight(800).tabular().max_scale(1.7);
    let fit = Fit::of(cx.viewport());
    let widest = accounts.iter().map(|a| fit.line(&money(a.balance, &currency), figure)).fold(0.0, f32::max);
    let card_width = (widest + 2.0 * theme.m).max(180.0);
    let margin = fit.margin();
    let strip = cx.scroll_view(ScrollAxis::Horizontal, move |cx| {
        for (index, account) in accounts.iter().enumerate() {
            let (id, name, kind, last4, balance) = (
                account.id,
                account.name.clone(),
                account.kind,
                account.last4.clone(),
                account.balance,
            );
            let color = tint(account.tint, theme);
            let unit = currency.clone();
            let label = format!("{name}, {}", money(balance, &unit));
            let card_name = name;
            let card_unit = unit;
            cx.vstack(move |cx| {
                cx.hstack(move |cx| {
                    Icon::system(kind.symbol(), 18.0, color).mount(cx);
                    Spacer::new(cx);
                    cx.text(format!("•••• {last4}"))
                        .text_style(TextStyle::caption(theme).color(theme.ink_secondary).tabular());
                })
                .align_items(Align::Center)
                .width(Dimension::Percent(100.0));
                Spacer::new(cx);
                cx.text(card_name)
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary))
                    .max_lines(1);
                cx.text(money(balance, &card_unit))
                    .text_style(figure.color(if balance < 0 { theme.danger } else { theme.ink }))
                    .max_lines(1);
            })
            .gap(theme.xs)
            .padding(Insets::all(theme.m))
            .width(Dimension::Px(card_width))
            .min_height(Dimension::Px(128.0))
            .corner_radius(theme.radius_card)
            .background(theme.surface_elevated)
            .border(theme.hairline_width, theme.hairline)
            .entrance_stagger(index, DEFAULT_STAGGER_MS)
            .a11y_label(label)
            .a11y_role(A11yRole::Button)
            .interactive_press()
            .on_tap(move || router.push(Route::Account(id)));
        }
    })
    .gap(theme.s);
    edge_to_edge(strip, margin);
}

/// The three budgets closest to their limit.
fn budgets_glance(cx: &mut UiContext<'_>, app: App, currency: &str) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let mut progress = worst_first(store.budget_progress(), store.today);
    progress.truncate(3);
    if progress.is_empty() {
        return;
    }
    section_heading(cx, "BUDGETS", theme, Some(("See all", Box::new(move || router.switch_tab(3)))));
    for (budget, standing) in progress {
        let unit = currency.to_string();
        let (id, category) = (budget.id, budget.category);
        let spoken = format!(
            "{}, {} of {} spent",
            category.label(),
            money(standing.spent, &unit),
            money(standing.cap, &unit)
        );
        card(cx, theme, move |cx| {
            cx.hstack(move |cx| {
                category_badge(cx, category, 32.0, theme);
                cx.text(category.label())
                    .text_style(TextStyle::body(theme).weight(600))
                    .flex_grow(1.0)
                    .min_width(Dimension::Px(0.0));
                cx.text(format!("{} of {}", money(standing.spent, &unit), money(standing.cap, &unit)))
                    .text_style(TextStyle::caption(theme).color(theme.ink_secondary).tabular());
            })
            .flex_wrap(true)
            .gap(theme.s)
            .align_items(Align::Center)
            .width(Dimension::Percent(100.0));
            budget_bar(cx, standing, theme);
        })
        .gap(theme.s)
        .a11y_group()
        .a11y_label(spoken)
        .a11y_role(A11yRole::Button)
        .interactive_press()
        .on_tap(move || router.push(Route::Budget(id)));
    }
}

/// What is due in the next three weeks.
fn upcoming_strip(cx: &mut UiContext<'_>, app: App, currency: &str) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let due = store.upcoming(21);
    if due.is_empty() {
        return;
    }
    let today = store.today;
    section_heading(cx, "COMING UP", theme, Some(("Calendar", Box::new(move || router.push(Route::Calendar)))));
    let stacked = stacks(Fit::of(cx.viewport()).in_card(theme), theme, "ten lettrs", "-$1,234.56");
    card(cx, theme, move |cx| {
        for (index, item) in due.iter().take(4).enumerate() {
            if index > 0 {
                divider(cx, theme);
            }
            let unit = currency.to_string();
            let (name, category, amount, next) = (item.name.clone(), item.category, item.amount, item.next);
            amount_row(
                cx,
                theme,
                stacked,
                move |cx| category_badge(cx, category, 34.0, theme),
                move |cx| {
                    cx.text(name).text_style(TextStyle::body(theme).weight(600)).max_lines(1);
                    cx.text(relative_day(next, today)).text_style(TextStyle::caption(theme).color(theme.ink_secondary));
                },
                move |cx| {
                    cx.text(money(amount, &unit)).text_style(TextStyle::body(theme).weight(700).tabular()).max_lines(1);
                },
            )
            .min_height(Dimension::Px(52.0));
        }
    })
    .gap(theme.xs)
    .a11y_label("Coming up, open recurring bills")
    .a11y_role(A11yRole::Button)
    .interactive_press()
    .on_tap(move || router.push(Route::Recurring));
}

/// The last five things that moved.
fn recent_activity(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let recent = store.transactions(&Filter::default());
    section_heading(cx, "ACTIVITY", theme, Some(("All", Box::new(move || router.switch_tab(1)))));
    if recent.is_empty() {
        nothing_here(cx, "tray", "Nothing yet", "Transactions you add show up here.", theme);
        return;
    }
    card(cx, theme, move |cx| {
        for (index, t) in recent.iter().take(5).enumerate() {
            if index > 0 {
                divider(cx, theme);
            }
            transaction_row(cx, t, app, true);
        }
    })
    .gap(0.0)
    .padding(Insets::all(0.0));
}

/// 7 — the alert centre: unread first, each one swipeable away.
pub fn notifications(cx: &mut UiContext<'_>, app: App) {
    let (theme, store) = (app.theme, app.store);
    let alerts = store.alerts();
    let unread = store.unread_alerts();
    super::pushed(cx, app, "Alerts", move |cx| {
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
                            cx.text(title).text_style(TextStyle::body(theme).weight(if read { 600 } else { 800 }));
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
    });
}

/// 8 — one box over accounts, transactions, budgets and goals.
pub fn search(cx: &mut UiContext<'_>, app: App) {
    let (theme, store, router) = (app.theme, app.store, app.router);
    let query = app.query;
    let currency = store.currency();

    super::pushed(cx, app, "Search", move |cx| {
        search_field_submitting(cx, "Merchants, accounts, goals", query, theme, move || {
            store.remember_search(&query.get());
        });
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
                    section_heading(cx, "RECENT", theme, None);
                    for term in &recent {
                        let term = term.clone();
                        let typed = term.clone();
                        list_row(cx, "clock.arrow.circlepath", term, theme)
                            .on_tap(move || query.set(typed.clone()));
                    }
                }
                // Somewhere to start from, which is also what keeps this screen off empty.
                section_heading(cx, "TRY", theme, None);
                cx.hstack(move |cx| {
                    for category in Category::SPENDING.into_iter().take(6) {
                        chip(cx, category.label(), false, theme)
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
                section_heading(cx, "ACCOUNTS", theme, None);
                card(cx, theme, move |cx| {
                    for account in &results.accounts {
                        account_row(cx, account, app);
                    }
                })
                .padding(Insets::all(0.0));
            }
            if !results.transactions.is_empty() {
                section_heading(cx, "TRANSACTIONS", theme, None);
                card(cx, theme, move |cx| {
                    for t in results.transactions.iter().take(20) {
                        transaction_row(cx, t, app, true);
                    }
                })
                .padding(Insets::all(0.0));
            }
            if !results.budgets.is_empty() {
                section_heading(cx, "BUDGETS", theme, None);
                for budget in &results.budgets {
                    let (id, category, limit) = (budget.id, budget.category, budget.limit);
                    let unit = currency.clone();
                    list_row(cx, category.symbol(), category.label(), theme)
                        .a11y_label(format!("{}, {} budget", category.label(), money(limit, &unit)))
                        .on_tap(move || router.push(Route::Budget(id)));
                }
            }
            if !results.goals.is_empty() {
                section_heading(cx, "GOALS", theme, None);
                for goal in &results.goals {
                    let (id, name, symbol) = (goal.id, goal.name.clone(), goal.symbol.clone());
                    list_row(cx, symbol, name, theme).on_tap(move || router.push(Route::Goal(id)));
                }
            }
        })
        .gap(theme.s)
        .width(Dimension::Percent(100.0))
        })
        .width(Dimension::Percent(100.0));
    });
}

/// The label a category search matches on, so the search screen and the filter sheet agree.
#[must_use]
pub fn category_hint(category: Category, today: crate::data::Day) -> String {
    format!("{} · {}", category.label(), long_date(today))
}
