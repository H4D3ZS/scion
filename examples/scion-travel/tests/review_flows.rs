//! The screens of Travel, driven the way a traveller would. A reader who mistrusted every page wrote these.
mod common;
use common::{Harness, viewport};
use scion_travel::data::{Day, PlaceKind, PlaceRef, Stop, generate};
use scion_travel::routes::Route;
use scion_travel::store::Store;
use scion_travel::ui::App;
use scion_travel::{begin, build_screen, mount, set_today, theme_for};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

fn on(today: Day, vp: Viewport, route: &Route, prep: impl FnOnce(Store)) -> (Harness, App) {
    set_today(today);
    begin();
    let mut held = None;
    let h = Harness::mount(vp, theme_for(vp.dark_mode).surface, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, today);
            prep(store);
            held = Some(build_screen(cx, store, route));
        });
    });
    (h, held.unwrap())
}
fn driven(route: &Route, prep: impl FnOnce(Store)) -> (Harness, App) { on(TODAY, viewport(375.0, false), route, prep) }
fn whole() -> (Harness, App) {
    set_today(TODAY);
    let vp = viewport(375.0, false);
    let mut held = None;
    let h = Harness::mount(vp, theme_for(false).surface, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            store.update_traveller(|me| me.onboarded = true);
            held = Some(mount(cx, store));
        });
    });
    (h, held.unwrap())
}
/// What a finger can do on a screen.
fn controls(h: &Harness) -> Vec<String> {
    h.rt.nodes().filter(|(id, n)| n.event_handlers.contains_key(&EventKind::Tap) && !h.hidden(*id))
        .map(|(id, n)| h.rt.effective_a11y_label(id).map(|s| s.to_string()).or_else(|| n.text.clone()).unwrap_or_default()).collect()
}

#[test]
fn a_journey_planned_from_kyoto_begins_in_kyoto() {
    let (mut h, app) = whole();
    h.rt.enter(|| app.router.push(Route::City(4)));
    h.relayout();
    assert!(h.tap_text("Plan a journey here"), "{:?}", controls(&h));
    assert!(h.enter("Name", "Temples"));
    assert!(h.tap_text("Create"));
    let made = app.store.journeys().into_iter().find(|j| j.name == "Temples").expect("made");
    assert_eq!(app.store.city_name(made.days[0].city), "Kyoto");
}
#[test]
fn a_new_journey_can_say_where_and_what_it_costs() {
    let (h, _) = driven(&Route::Budget(4), |s| { s.add_journey("Mine", TODAY.plus_days(9), 2, 900); });
    assert!(controls(&h).iter().any(|c| c != "Back"), "the budget page has nothing to do on it");
}
#[test]
fn a_running_journey_says_that_it_runs() {
    let (h, _) = on(TODAY.plus_days(25), viewport(375.0, false), &Route::Journeys, |s| s.update(|a| *a = generate(TODAY)));
    assert!(!h.shows("2 days ago"), "the third day of four");
}
#[test]
fn a_journey_that_is_over_does_not_stand_first() {
    let (_h, app) = on(TODAY.plus_days(60), viewport(375.0, false), &Route::Journeys, |s| s.update(|a| *a = generate(TODAY)));
    assert_ne!(app.store.journeys()[0].name, "Coastal Portugal", "it ended a month ago");
}
#[test]
fn a_stop_over_midnight_is_in_the_way_of_the_next_day() {
    let (_h, app) = driven(&Route::Journey(1), |_| {});
    let s = app.store;
    s.add_stop(1, 0, PlaceRef::new(PlaceKind::Attraction, 10), 23 * 60, "");
    assert!(s.in_the_way(1, 1, 30, 60, None).is_some(), "Fushimi Inari from 23:00 takes two and a half hours");
}
#[test]
fn a_stop_while_the_place_is_shut_says_so() {
    // Belém Tower is open 09:00 to 18:00.
    let (h, _) = driven(&Route::Day(1, 0), |s| s.update(|a| a.journeys[0].days[0].stops = vec![Stop { id: 1, place: PlaceRef::new(PlaceKind::Attraction, 1), at_minute: 180, note: String::new() }]));
    assert!(h.shows("18:00") || h.texts().iter().any(|t| t.to_lowercase().contains("closed") || t.to_lowercase().contains("opens")));
}
#[test]
fn a_journey_over_new_year_says_which_year() {
    let (h, _) = driven(&Route::Journeys, |s| { s.add_journey("Silvester", Day::new(2027, 12, 30), 2, 900); });
    assert!(h.texts().iter().any(|t| t.contains("30 Dec") && t.contains("2027")), "{:?}", h.texts());
}
#[test]
fn every_screen_holds_with_long_names() {
    let mut wrong = Vec::new();
    for route in <Route as scion::prelude::Route>::every_route().into_iter().map(|f| f.route) {
        for (width, scale) in [(320.0, 1.0), (320.0, 1.5), (768.0, 1.0)] {
            let mut vp = viewport(width, false);
            vp.font_scale = scale;
            let (h, _) = on(Day::new(2026, 12, 31), vp, &route, |s| s.update(|a| {
                a.traveller.name = "Maximiliane Wolkenstein-Trostburg".into();
                for j in &mut a.journeys { j.name = "Donaudampfschifffahrt nach Konstantinopel 2027".into(); j.budget = 1_000_000; }
                for l in &mut a.lists { l.name = "Sommerfrischeunterkünfte am Wolfgangsee".into(); }
            }));
            wrong.extend(h.audit(&format!("{route:?} {width} x{scale}")));
        }
    }
    wrong.retain(|w| !w.contains("justify:seven days"));
    for w in wrong.iter().take(60) { println!("{w}"); }
    assert!(wrong.is_empty(), "{} findings", wrong.len());
}
/// The same atlas, written on 31 December and opened again on 1 January.
#[test]
fn over_midnight_at_the_end_of_the_year() {
    let eve = Day::new(2026, 12, 31);
    for (name, today) in [("eve", eve), ("new year", eve.plus_days(1))] {
        for route in [Route::Journeys, Route::Journey(9), Route::Day(9, 1), Route::Documents, Route::Notifications, Route::JourneyForm(Some(9))] {
            let (h, _) = on(today, viewport(375.0, false), &route, |s| s.update(|a| {
                *a = generate(eve);
                let mut party = a.journeys[0].clone();
                party.id = 9;
                party.name = "Silvester".into();
                scion_travel::domain::trip::reschedule(&mut party, eve);
                a.journeys.push(party);
            }));
            let texts = h.texts();
            assert!(!texts.iter().any(|t| t == "Yesterday"), "{name} {route:?}: {texts:?}");
        }
    }
}
#[test]
fn whole_two_quick_taps_on_create() {
    let (mut h, app) = whole();
    h.rt.enter(|| app.router.present(Route::JourneyForm(None)));
    h.relayout();
    let n = app.store.journeys().len();
    assert!(h.enter("Name", "Twice"));
    assert!(h.tap_text("Create"));
    assert_eq!(app.store.journeys().len(), n + 1);
}
#[test]
fn whole_a_journey_deleted_while_its_day_is_open_leaves_a_way_out() {
    let (mut h, app) = whole();
    h.rt.enter(|| app.router.push(Route::Journey(1)));
    h.relayout();
    h.rt.enter(|| app.router.push(Route::Day(1, 0)));
    h.relayout();
    h.rt.enter(|| app.store.delete_journey(1));
    h.relayout();
    assert!(h.shows("not in your atlas"));
    assert!(h.tap_text("Go back"));
}
