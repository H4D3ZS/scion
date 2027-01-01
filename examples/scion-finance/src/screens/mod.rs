//! One module per area of the application; one function per screen.

use std::rc::Rc;

use scion::prelude::*;

use crate::routes::Route;
use crate::ui::{App, begin_here};

pub mod accounts;
pub mod analytics;
pub mod budgets;
pub mod dashboard;
pub mod goals;
pub mod onboarding;
pub mod profile;
pub mod transactions;

/// Builds whichever screen the router is on.
///
/// A screen is built once, with its bar. What it shows of the ledger is in [`live`](crate::ui::live) parts of it, which are
/// built again when the ledger changes: a transaction added on one screen is on the one behind it, and nobody loses their
/// place on a page. A form and the lock have no such part, so nothing takes away what is half typed.
pub fn screen(cx: &mut UiContext<'_>, app: App, route: &Route) {
    match route {
        Route::Welcome => onboarding::welcome(cx, app),
        Route::ProfileSetup => onboarding::profile_setup(cx, app),
        Route::SecuritySetup => onboarding::security_setup(cx, app),
        Route::Lock => onboarding::lock_screen(cx, app),
        Route::PinManagement => onboarding::pin_management(cx, app),
        Route::Dashboard => dashboard::dashboard(cx, app),
        Route::Notifications => dashboard::notifications(cx, app),
        Route::Search => dashboard::search(cx, app),
        Route::Accounts => accounts::accounts(cx, app),
        Route::Account(id) => accounts::account_detail(cx, app, *id),
        Route::AccountForm(id) => accounts::account_form(cx, app, *id),
        Route::Transactions => transactions::transactions(cx, app),
        Route::Filters => transactions::filters(cx, app),
        Route::Transaction(id) => transactions::transaction_detail(cx, app, *id),
        Route::TransactionForm(id) => transactions::transaction_form(cx, app, *id),
        Route::Analytics => analytics::analytics(cx, app),
        Route::CategoryDetail(category) => analytics::category_detail(cx, app, *category),
        Route::CashFlow => analytics::cash_flow(cx, app),
        Route::Budgets => budgets::budgets(cx, app),
        Route::Budget(id) => budgets::budget_detail(cx, app, *id),
        Route::BudgetForm(id) => budgets::budget_form(cx, app, *id),
        Route::Goals => goals::goals(cx, app),
        Route::Goal(id) => goals::goal_detail(cx, app, *id),
        Route::Calendar => goals::calendar(cx, app),
        Route::Recurring => goals::recurring(cx, app),
        Route::Profile => profile::profile(cx, app),
    }
}

/// The widest a list or a form is. It is read from top to bottom, and a row as wide as a tablet takes the amount away from
/// its name.
const READING_WIDTH: f32 = 640.0;

/// A button at the end of a page's bar.
#[derive(Clone)]
pub struct Action {
    item: MenuItem,
    run: Rc<dyn Fn()>,
}

/// A button at the end of a bar: its symbol, its name, and what it does.
pub fn action(symbol: &str, label: &str, run: impl Fn() + 'static) -> Action {
    Action { item: MenuItem::new(label).icon(symbol), run: Rc::new(run) }
}

fn bar(title: &str, theme: Theme, actions: Vec<Action>) -> NativeAppBar {
    let (items, runs): (Vec<_>, Vec<_>) = actions.into_iter().map(|action| (action.item, action.run)).unzip();
    NativeAppBar::new(title, theme).actions(items, move |index| {
        if let Some(run) = runs.get(index) {
            run();
        }
    })
}

/// A pushed list or form: the bar with its back button, then the body, no wider than a page.
pub fn pushed(cx: &mut UiContext<'_>, app: App, title: &str, body: impl FnOnce(&mut UiContext<'_>)) {
    pushed_with(cx, app, title, Vec::new(), move |cx| reading(cx, app.theme, body));
}

/// `body` in the middle of a wide window, and as it is on a phone.
pub fn reading(cx: &mut UiContext<'_>, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    if Fit::of(cx.viewport()).room() > READING_WIDTH {
        ReadableContainer::new(theme).max_width(READING_WIDTH).padding(0.0).mount(cx, body);
    } else {
        body(cx);
    }
}

/// A pushed screen that has something for the whole width, such as [`two_columns`], and buttons in its bar.
pub fn pushed_with(
    cx: &mut UiContext<'_>,
    app: App,
    title: &str,
    actions: Vec<Action>,
    body: impl FnOnce(&mut UiContext<'_>),
) {
    bar(title, app.theme, actions).inline().back("Back", move || close(app)).page(cx, body);
}

/// Says it where the system ended the app in the background and what was typed here did not come back: it was too much to keep, or
/// the thing it was about has changed since. `typed` are the fields of this page or sheet, and the line goes with the first of them
/// that somebody writes in: it is about what was lost, and not about what comes after it.
///
/// Only where somebody types is it asked. Other pages lose how far they were scrolled, and a line about that would teach people not to
/// read the one that matters. A passcode is never kept, and nothing is said about it: no field, no line.
pub fn say_what_was_lost(cx: &mut UiContext<'_>, theme: Theme, typed: &[Field]) {
    if typed.is_empty() || !cx.started_afresh() {
        return;
    }
    let before: Vec<(Field, String)> = typed.iter().map(|field| (*field, field.value.get_untracked())).collect();
    // Once and for all: a form that was sent off is as empty as it was, and the next thing written in it is a new one.
    let is_replaced = cx.create_signal(false);
    cx.never_restores(is_replaced);
    cx.use_effect(move || {
        if before.iter().any(|(field, was)| field.value.with(|now| now != was)) {
            is_replaced.set_if_changed(true);
        }
    });
    StatusBanner::info("What you had typed here could not be kept.", theme)
        .mount(cx)
        .reactive(move |patch| patch.set_hidden(is_replaced.get()));
}

/// A page over the others, which is a form: a cross at the end of its bar, and no way back to the side.
/// `typed` are its fields: see [`say_what_was_lost`].
pub fn form(cx: &mut UiContext<'_>, app: App, title: &str, typed: Vec<Field>, body: impl FnOnce(&mut UiContext<'_>)) {
    let theme = app.theme;
    bar(title, theme, vec![action("xmark", "Close", move || close(app))]).inline().page(cx, move |cx| {
        reading(cx, theme, move |cx| {
            say_what_was_lost(cx, theme, &typed);
            body(cx);
        });
    });
}

/// Leaves the screen the way it came: a form goes down again, and every other page back to the side.
pub fn close(app: App) {
    if app.router.is_modal() {
        app.router.dismiss();
    } else {
        app.router.pop();
    }
}

/// A tab root: a large title that goes into the bar as the page is scrolled, then the body.
pub fn root(cx: &mut UiContext<'_>, app: App, title: &str, actions: Vec<Action>, body: impl FnOnce(&mut UiContext<'_>)) {
    bar(title, app.theme, actions).page(cx, body);
}

/// A screen about one thing of the ledger, built again when that thing is renamed or gone, because its bar says its name.
/// `name` is `None` once it has gone.
pub fn about<K: std::fmt::Debug + 'static>(
    cx: &mut UiContext<'_>,
    name: impl Fn() -> K + 'static,
    build: impl Fn(&mut UiContext<'_>, &K) + 'static,
) {
    let (build, name) = (Rc::new(build), Rc::new(name));
    let asked = Rc::clone(&name);
    // By its text: what somebody left on the page, such as an open sheet, is found again under a key that can be written down.
    cx.dynamic(ContainerKind::VStack, move || format!("{:?}", asked()), move |cx, _| {
        let (build, name) = (Rc::clone(&build), name());
        cx.vstack(move |cx| build(cx, &name)).width(Dimension::Percent(100.0)).height(Dimension::Percent(100.0))
    })
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
}

/// The page for something that is not in the ledger any more. A link that is old can lead here.
pub fn gone(cx: &mut UiContext<'_>, app: App, title: &str, line: &'static str) {
    let theme = app.theme;
    pushed(cx, app, title, move |cx| begin_here(cx, ("questionmark.circle", "Gone", line), theme, ("Go back", move || close(app))));
}
