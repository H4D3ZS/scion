//! `scion-travel` — the **Scion Travel Lab**, the framework's editorial reference application.
//!
//! Twenty-six screens over native views in 100% Safe Rust: an introduction, a taste profile,
//! destination discovery with search and filters, country, city and attraction profiles, a paged
//! gallery, a map, saved places and lists, journeys with itinerary editing, a packing list, a
//! budget, documents, notifications and settings. Where the Finance Lab is tables and figures,
//! this one is **media, editorial type and motion a finger drives**.
//!
//! The places in it are real, and so are its photographs, which are in the package with the names of those who took them
//! ([`media`]). Nothing is fetched but the tiles of a map, by the system. What the traveller does with this world is kept in
//! `scion::storage`, so a second launch opens where the first one stopped.
//!
//! [`build_travel`] is the testable entry point: it returns the [`App`](ui::App) handle the
//! headless tests drive. [`build_app`] is what `run_app` and `android_entry!` call.
//!
//! The specification it is built against is frozen in `docs/TRAVEL_LAB_SPEC.md`.

#![deny(unsafe_code)]
#![warn(missing_docs)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use scion::prelude::*;

pub mod format;
pub mod media;
pub mod routes;
pub mod screens;
pub mod store;
pub mod ui;

pub use travel_domain::{self as domain, data};

use data::{Appearance, Day, PlaceRef};
use domain::discovery::Filter;
use routes::Route;
use store::{Opened, Store};
use ui::App;

pub use ui::theme_for;

/// Whether the tabs may be shown: the introduction is done.
///
/// A gate predicate is a plain function pointer, so what it reads has to outlive any one build.
static ACCESS: AtomicBool = AtomicBool::new(false);

// The store of the application that was built last, which is the one a fixture of [`routes`] puts into another state.
thread_local! {
    static MOUNTED: Cell<Option<Store>> = const { Cell::new(None) };
}

/// Runs `change` on the store of the application that `rt` shows.
pub(crate) fn with_mounted(rt: &mut Runtime, change: impl FnOnce(Store)) {
    if let Some(store) = MOUNTED.with(Cell::get) {
        rt.enter(|| change(store));
    }
}

// Today, as the application sees it: read once and then fixed for the whole session, so a countdown
// does not change under the traveller, and settable so a test and a screenshot always show the same
// dates.
thread_local! {
    static TODAY: Cell<Option<Day>> = const { Cell::new(None) };
}

/// Whether the tabs may be shown.
fn access_granted() -> bool {
    ACCESS.load(Ordering::Relaxed)
}

/// Opens the application: the introduction is finished.
pub fn begin() {
    ACCESS.store(true, Ordering::Relaxed);
}

/// Closes it again, which is what a data reset does.
pub fn restart() {
    ACCESS.store(false, Ordering::Relaxed);
}

/// The day the application treats as today: the one [`set_today`] fixed, or the day it is.
#[must_use]
pub fn today() -> Day {
    TODAY.with(|t| {
        let day = t.get().unwrap_or_else(the_day_it_is);
        t.set(Some(day));
        day
    })
}

/// Fixes the day the application treats as today, before it is built.
pub fn set_today(day: Day) {
    TODAY.with(|t| t.set(Some(day)));
}

/// The screen `scion verify --screen` / `scion dev --screen` asked this launch to open on.
///
/// `scion verify --dir` otherwise audits whatever the application launches on and nothing else —
/// for this one, the introduction, 1 of 26 screens. The framework names the variable and forwards
/// it to the harness but reads it nowhere, and nothing obliges an app to read it either, so
/// honouring it here is what makes a per-screen audit mean what it says.
///
/// Debug builds only: it walks past the introduction, which is a developer affordance and not
/// something a shipped binary should offer.
#[cfg(debug_assertions)]
fn asked_to_open_on() -> Option<Route> {
    let id = std::env::var("SCION_INITIAL_SCREEN").ok()?;
    let id = id.trim().trim_start_matches('/');
    (!id.is_empty()).then(|| <Route as scion::prelude::Route>::from_route_id(id)).flatten()
}

/// Release builds open where the traveller left off, whatever the environment says.
#[cfg(not(debug_assertions))]
fn asked_to_open_on() -> Option<Route> {
    None
}

/// The date in UTC: the framework offers the name of the device's time zone and not its offset, so
/// for the hours the two disagree a countdown is a day out.
fn the_day_it_is() -> Day {
    // A `wasm32` guest has no clock, and asking for one is a panic.
    if cfg!(target_family = "wasm") {
        return Day::new(2026, 12, 12);
    }
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Day::from_epoch_day((since.as_secs() / 86_400) as i64)
}

/// The entry point `run_app` and `android_entry!` call.
pub fn build_app(rt: &mut Runtime) {
    // `scion bench` launches an app with `SCION_BENCH=<scenario>` to measure it.
    if scion::bench::mount_from_env(rt) {
        return;
    }
    // The appearance the traveller picked wins over the system's, and the whole tree is built
    // for it.
    let opened = Opened::read(today());
    rt.set_appearance(match opened.appearance() {
        Appearance::System => scion::prelude::Appearance::System,
        Appearance::Light => scion::prelude::Appearance::Light,
        Appearance::Dark => scion::prelude::Appearance::Dark,
    });
    rt.build(|cx| {
        let store = Store::open(cx, opened);
        mount(cx, store);
    });
}

/// Builds the whole application into `cx` and hands back the handle its tests drive.
pub fn build_travel(cx: &mut UiContext<'_>) -> App {
    let store = Store::load(cx, today());
    mount(cx, store)
}

/// The handle every screen is given: the store, the router, the theme and the state that has to
/// outlive one screen (the filter, the search box, the comparison, the sheet).
fn handle(cx: &mut UiContext<'_>, store: Store, router: Router<Route>, theme: Theme) -> App {
    let (first, second) = store.with(|a| {
        let mut ids = a.cities.iter().map(|c| c.id);
        (ids.next().unwrap_or(1), ids.next().unwrap_or(1))
    });
    let app = App {
        store,
        router,
        theme,
        toasts: ToastQueue::create(cx),
        filter: cx.create_signal(Rc::new(Filter::default())),
        query: cx.create_signal(String::new()),
        compare: cx.create_signal((first, second)),
        filing: cx.create_signal(None),
    };
    // Back where the traveller was after the system ended the app. The search box comes back by itself.
    cx.restores(app.compare);
    cx.restores_as(app.filing, |place| place.map(|place| ui::place_as_pair((place.kind, place.id))).save(), |saved| {
        let place = Option::<(u8, u32)>::restore(saved)?;
        place.map_or(Some(None), |pair| {
            ui::place_from_pair(pair).map(|(kind, id)| Some(PlaceRef { kind, id }))
        })
    });
    cx.restores_as(app.filter, |filter| ui::filter_as_text(filter), |saved| ui::filter_from_text(saved).map(Rc::new));
    app
}

/// Builds **one** screen on its own, over a store the caller made, and hands back its handle.
///
/// This is the seam the headless tests and the screenshot runs use: it skips the tab dock and the
/// router host, so a single screen can be laid out and audited at a given viewport.
pub fn build_screen(cx: &mut UiContext<'_>, store: Store, route: &Route) -> App {
    let theme = theme_for(cx.viewport().dark_mode);
    let router = Router::create_with_tabs(cx, Route::tab_roots());
    let app = handle(cx, store, router, theme);
    screens::screen(cx, app, route);
    screens::saved::filing_sheet(cx, app);
    app
}

/// Builds the application over a store the caller made, for a test that wants its own data or no
/// file.
pub fn mount(cx: &mut UiContext<'_>, store: Store) -> App {
    MOUNTED.with(|mounted| mounted.set(Some(store)));
    let theme = theme_for(cx.viewport().dark_mode);
    let onboarded = store.traveller().onboarded;
    ACCESS.store(onboarded, Ordering::Relaxed);

    let router = Router::create_with_tabs(cx, Route::tab_roots());
    router.gate(access_granted, Route::Welcome);
    if let Some(route) = asked_to_open_on() {
        // Past the gate as well: a screen behind the introduction is exactly the one an audit
        // cannot otherwise reach.
        ACCESS.store(true, Ordering::Relaxed);
        router.push(route);
    }

    let app = handle(cx, store, router, theme);

    // A page that begins with a picture has the clock in white. Every other page gives it back to the system.
    let current = router.select_current();
    cx.use_effect(move || {
        use scion::sdk::system_ui::{StatusBarStyle, set_status_bar};
        if !current.get().begins_with_a_picture() {
            set_status_bar(StatusBarStyle::default());
        }
    });

    cx.zstack(move |cx| {
        RouterHost::new(router)
            .transition_style(TransitionStyle::Ios)
            .tab_bar(TabBarStyle::Native)
            .tab_badges(move |tab| {
                let unread = store.unread_alerts();
                (tab == Route::YOU_TAB && unread > 0).then(|| unread.to_string())
            })
            .search_tab(Route::SEARCH_TAB)
            .mount_with_tabs(
            cx,
            &Route::TABS,
            theme,
            move |cx, route| {
                screens::screen(cx, app, route);
            },
        );
        toast_host_over(cx, app.toasts, theme, NATIVE_TAB_BAR_HEIGHT + theme.s);
        screens::saved::filing_sheet(cx, app);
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
    use std::process::Command;

    #[test]
    fn the_application_opens_on_the_day_it_is_unless_one_was_fixed() {
        // A thread of its own, because the fixed day belongs to the thread.
        std::thread::spawn(|| {
            let read = || Command::new("date").args(["-u", "+%Y-%-m-%-d"]).output().expect("a clock").stdout;
            let before = read();
            let here = today();
            let said = format!("{}-{}-{}\n", here.year, here.month, here.day).into_bytes();
            assert!(said == before || said == read(), "the application thinks it is {here:?}");

            set_today(Day::new(2030, 1, 2));
            assert_eq!(today(), Day::new(2030, 1, 2), "a test and a screenshot can fix it");
        })
        .join()
        .expect("the day");
    }
}
