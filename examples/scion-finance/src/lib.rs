//! `scion-finance` — the **Scion Finance Lab**, the framework's reference application.
//!
//! Twenty-six screens over native views in 100% Safe Rust: onboarding, a local lock, a dashboard,
//! accounts, transactions, analytics, budgets, savings goals, a financial calendar, recurring
//! bills, notifications, search and settings. Its data is synthetic, generated once and kept in
//! `scion::storage`, so a second launch opens where the first one stopped.
//!
//! [`build_finance`] is the testable entry point: it returns the [`App`](ui::App) handle the
//! headless tests drive. [`build_app`] is what `run_app` and `android_entry!` call.
//!
//! The specification it is built against is frozen in `docs/FINANCE_LAB_SPEC.md`.

#![deny(unsafe_code)]
#![warn(missing_docs)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use scion::prelude::*;
use scion::scion_core::region::{self, CalendarDate};

pub mod format;
pub mod routes;
pub mod screens;
pub mod security;
pub mod store;
pub mod ui;

pub use finance_domain::{self as domain, data};

use data::{Appearance, Day};
use routes::Route;
use domain::search::Filter;
use store::{Opened, Store};
use ui::App;

/// Whether the tabs may be shown: onboarding is done and the app is unlocked.
///
/// A gate predicate is a plain function pointer, so what it reads has to outlive any one build.
static ACCESS: AtomicBool = AtomicBool::new(false);

// The store of the app that was built last, which is the one a fixture of [`routes`] puts into another state.
thread_local! {
    static MOUNTED: Cell<Option<Store>> = const { Cell::new(None) };
}

/// Runs `change` on the store of the app that `rt` shows.
pub(crate) fn with_mounted(rt: &mut Runtime, change: impl FnOnce(Store)) {
    if let Some(store) = MOUNTED.with(Cell::get) {
        rt.enter(|| change(store));
    }
}

/// Whether the tabs may be shown.
fn access_granted() -> bool {
    ACCESS.load(Ordering::Relaxed)
}

/// Opens the app: onboarding is finished and the lock, if any, is off.
pub fn unlock() {
    ACCESS.store(true, Ordering::Relaxed);
}

/// Closes it again.
pub fn lock() {
    ACCESS.store(false, Ordering::Relaxed);
}

/// The day it is where the phone is. A screen that reads it is built again at midnight, and when its owner travels.
#[must_use]
pub fn today() -> Day {
    let CalendarDate { year, month, day } = region::today();
    Day::new(year, u32::from(month), u32::from(day))
}

/// Says that it is `day`, for a test and a picture.
pub fn set_today(day: Day) {
    region::set_today(Some(CalendarDate::new(day.year, day.month as u8, day.day as u8)));
}

/// The screen `scion verify --screen` / `scion dev --screen` asked this launch to open on.
///
/// `scion verify --dir` otherwise audits whatever the app launches on and nothing else — for this
/// one, the introduction, 1 of 26 screens. The framework names the variable and forwards it to the
/// harness but reads it nowhere, and nothing obliges an app to read it either, so honouring it here
/// is what makes a per-screen audit mean what it says.
///
/// Debug builds only. It walks past the passcode as well as the introduction, and a shipped
/// ledger must not unlock for an environment variable.
#[cfg(debug_assertions)]
fn asked_to_open_on() -> Option<Route> {
    let id = std::env::var("SCION_INITIAL_SCREEN").ok()?;
    let id = id.trim().trim_start_matches('/');
    (!id.is_empty()).then(|| <Route as scion::prelude::Route>::from_route_id(id)).flatten()
}

/// Release builds open on the lock, whatever the environment says.
#[cfg(not(debug_assertions))]
fn asked_to_open_on() -> Option<Route> {
    None
}

/// The ledger is gone, and so is everything else that was somebody's: the screens the system keeps, what is typed, the
/// pictures. The app begins again in the next frame.
pub fn start_over() {
    for left in scion::signed_out().left {
        // There is no screen left to say it on.
        eprintln!("{} is still on this phone: {}", left.what, left.why.message());
    }
}

/// The entry point `run_app` and `android_entry!` call.
pub fn build_app(rt: &mut Runtime) {
    // `scion bench` launches an app with `SCION_BENCH=<scenario>` to measure it.
    if scion::bench::mount_from_env(rt) {
        return;
    }
    // The appearance the owner picked wins over the system's, and the whole tree is built for it.
    let opened = Opened::read(today());
    rt.set_appearance(match opened.appearance() {
        Appearance::System => scion::prelude::Appearance::System,
        Appearance::Light => scion::prelude::Appearance::Light,
        Appearance::Dark => scion::prelude::Appearance::Dark,
    });
    // Light and dark, and a new text size, build the app again over itself. That is no cold start, and nobody is asked for a
    // passcode in the middle of a form because the sun went down.
    let is_open = rt.is_restyling() && access_granted();
    rt.build(|cx| {
        let store = Store::open(cx, opened);
        mount_over(cx, store, is_open);
    });
}

/// Builds the whole app into `cx` and hands back the handle its tests drive.
pub fn build_finance(cx: &mut UiContext<'_>) -> App {
    let store = Store::load(cx, today());
    mount(cx, store)
}

/// The handle every screen is given: the store, the router, the theme and the screen-to-screen
/// state (the filter, the month, the search box, the delete that is waiting to be confirmed).
fn handle(cx: &mut UiContext<'_>, store: Store, router: Router<Route>, theme: Theme) -> App {
    let app = App {
        store,
        router,
        theme,
        toasts: ToastQueue::create(cx),
        filter: cx.create_signal(Rc::new(Filter::default())),
        month: cx.create_signal(store.today.first_of_month()),
        query: cx.create_signal(String::new()),
        confirm_delete: cx.create_signal(None),
        moving: cx.create_signal(None),
        chosen: cx.create_signal(None),
        span: cx.create_signal(1),
        drawn: cx.create_signal(false),
    };
    // Back where the owner was after the system ended the app. The search box comes back by itself.
    cx.restores(app.chosen);
    cx.restores(app.moving);
    cx.restores_as(app.month, |day| (day.year, (day.month, day.day)).save(), |saved| {
        let (year, (month, day)) = Restore::restore(saved)?;
        Some(Day::new(year, month, day))
    });
    cx.restores_as(app.filter, |filter| ui::filter_as_text(filter), |saved| ui::filter_from_text(saved).map(Rc::new));
    app
}

/// Builds **one** screen on its own, over a store the caller made, and hands back its handle.
///
/// This is the seam the headless tests and the screenshot runs use: it skips the tab dock and the
/// router host, so a single screen can be laid out and audited at a given viewport.
pub fn build_screen(cx: &mut UiContext<'_>, store: Store, route: &Route) -> App {
    let theme = ui::theme_for(cx.viewport().dark_mode);
    let router = Router::create_with_tabs(cx, Route::tab_roots());
    let app = handle(cx, store, router, theme);
    screens::screen(cx, app, route);
    screens::transactions::delete_confirmation(cx, app);
    screens::transactions::move_sheet(cx, app);
    app
}

/// Builds the app over a store the caller made, for a test that wants its own data or no file.
pub fn mount(cx: &mut UiContext<'_>, store: Store) -> App {
    mount_over(cx, store, false)
}

/// [`mount`] for an app that is built again while it runs. One that `is_open` already stays open.
pub fn mount_over(cx: &mut UiContext<'_>, store: Store, is_open: bool) -> App {
    MOUNTED.with(|mounted| mounted.set(Some(store)));
    let theme = ui::theme_for(cx.viewport().dark_mode);
    security::adopt(&store.profile(), &mut *security::device(), || {
        store.update_profile(|p| p.legacy_pin.clear());
    });
    let profile = store.profile();
    // A fresh install goes to the introduction; a returning one with a lock goes to the lock.
    let locked_out = !profile.onboarded || (profile.lock && !is_open);
    ACCESS.store(!locked_out, Ordering::Relaxed);
    let fallback = if profile.onboarded { Route::Lock } else { Route::Welcome };

    let router = Router::create_with_tabs(cx, Route::tab_roots());
    router.gate(access_granted, fallback);
    if let Some(route) = asked_to_open_on() {
        // Past the gate as well: a screen behind the introduction or the lock is exactly the one
        // an audit cannot otherwise reach.
        ACCESS.store(true, Ordering::Relaxed);
        router.push(route);
    }

    let app = handle(cx, store, router, theme);

    cx.zstack(move |cx| {
        RouterHost::new(router)
            .transition_style(TransitionStyle::Ios)
            .tab_bar(TabBarStyle::Native)
            .search_tab(Route::SEARCH_TAB)
            .mount_with_tabs(cx, &Route::TABS, theme, move |cx, route| {
                screens::screen(cx, app, route);
            });
        toast_host_over(cx, app.toasts, theme, NATIVE_TAB_BAR_HEIGHT + theme.s);
        screens::transactions::delete_confirmation(cx, app);
        screens::transactions::move_sheet(cx, app);
    })
    .background(theme.surface)
    .width(Dimension::Percent(100.0))
    .height(Dimension::Percent(100.0));
    app
}

scion::android_entry!(build_app);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ledger_goes_into_the_new_year_with_its_owner() {
        let eve = Day::new(2026, 12, 31);
        set_today(eve);
        let app = |rt: &mut Runtime| rt.build(|cx| mount(cx, Store::in_memory(cx, today())));
        let mut rt = Runtime::new();
        let store = app(&mut rt).store;
        store.add_transaction(data::Transaction { id: 0, account: 1, amount: -5_000, date: eve.plus_days(1), ..store.with(|l| l.transactions[0].clone()) });
        let worth = store.net_worth();
        rt.flush_mutations();
        assert!(!rt.needs_restyle());

        set_today(eve.plus_days(1));
        assert!(rt.needs_restyle(), "it is midnight, and the screen says December");
        let mut next = rt.successor();
        let store = app(&mut next).store;
        assert_eq!((store.today, store.net_worth()), (Day::new(2027, 1, 1), worth - 5_000), "what was dated today has gone out");
        region::set_today(None);
    }
}
