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

use scion::prelude::*;
use scion::scion_core::region::{self, CalendarDate};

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
        planning_in: cx.create_signal(None),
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

    #[test]
    fn a_journey_begins_at_midnight() {
        let eve = Day::new(2026, 12, 31);
        set_today(eve);
        let app = |rt: &mut Runtime| rt.build(|cx| mount(cx, Store::in_memory(cx, today())));
        let mut rt = Runtime::new();
        let store = app(&mut rt).store;
        let id = store.add_journey("Silvester", eve.plus_days(1), 2, 900);
        rt.flush_mutations();
        set_today(eve.plus_days(1));
        assert!(rt.needs_restyle());
        let mut next = rt.successor();
        let store = app(&mut next).store;
        let journey = store.journey(id).expect("it is still there");
        assert_eq!(store.when(&journey), domain::trip::When::Running(1, 1));
        region::set_today(None);
    }
}
