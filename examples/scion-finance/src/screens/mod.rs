//! One module per area of the application; one function per screen.

use scion::prelude::*;

use crate::routes::Route;
use crate::ui::App;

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
/// A screen that shows the ledger is built inside a [`UiContext::dynamic`] keyed on
/// [`crate::store::Store::revision`], so adding a transaction on one screen is visible on the one
/// behind it. Without that, a screen keeps whatever it worked out when it was pushed: the stack
/// reads the ledger once, and only a binding — `.reactive(..)`, a `VirtualList`, or this — follows
/// it afterwards. The screens left out are the ones that must *not* be rebuilt under the user:
/// a form would lose what is half-typed in it, and the lock would lose the PIN being entered.
pub fn screen(cx: &mut UiContext<'_>, app: App, route: &Route) {
    if route.follows_the_ledger() {
        let route = *route;
        cx.dynamic(
            ContainerKind::VStack,
            move || app.store.revision(),
            move |cx, _| {
                cx.vstack(move |cx| build(cx, app, &route))
                    .width(Dimension::Percent(100.0))
                    .height(Dimension::Percent(100.0))
            },
        )
        .width(Dimension::Percent(100.0))
        .height(Dimension::Percent(100.0));
    } else {
        build(cx, app, route);
    }
}

fn build(cx: &mut UiContext<'_>, app: App, route: &Route) {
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

/// A pushed list or form: the bar with its back button, then the body, no wider than a page.
pub fn pushed(cx: &mut UiContext<'_>, app: App, title: &str, body: impl FnOnce(&mut UiContext<'_>)) {
    pushed_wide(cx, app, title, move |cx| reading(cx, app.theme, body));
}

/// `body` in the middle of a wide window, and as it is on a phone.
fn reading(cx: &mut UiContext<'_>, theme: Theme, body: impl FnOnce(&mut UiContext<'_>)) {
    if Fit::of(cx.viewport()).room() > READING_WIDTH {
        ReadableContainer::new(theme).max_width(READING_WIDTH).padding(0.0).mount(cx, body);
    } else {
        body(cx);
    }
}

/// A pushed screen that has something for the whole width, such as [`two_columns`].
pub fn pushed_wide(cx: &mut UiContext<'_>, app: App, title: &str, body: impl FnOnce(&mut UiContext<'_>)) {
    let (theme, router) = (app.theme, app.router);
    let title = title.to_string();
    PageScaffold::new(theme).mount(cx, move |cx| {
        app_bar_with_back(cx, title, theme, move || router.pop());
        body(cx);
    });
}

/// A tab root: the bar with its large title, then the body.
pub fn root(cx: &mut UiContext<'_>, app: App, title: &str, body: impl FnOnce(&mut UiContext<'_>)) {
    let theme = app.theme;
    // The title collapses into the pinned bar as the page scrolls under it.
    PageScaffold::new(theme).dock_clearance(96.0).mount_with_large_title(cx, title, body);
}
