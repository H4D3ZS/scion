//! What the Travel Lab's screens actually *do*, driven through the native tree rather than
//! through the store.
//!
//! `screens.rs` proves every screen lays out and is legible. These tests tap the controls a
//! finger would tap and read back what the tree says afterwards, which is the only way to catch a
//! screen that is built once and then never follows its data again, a form that submits while it
//! is empty, or a control whose accessibility name is not the one a test — or a screen reader —
//! can find it by.

mod common;

use common::{Harness, viewport};
use scion::scion_core::Frame;
use scion_travel::data::{Day, PlaceKind, PlaceRef};
use scion_travel::routes::Route;
use scion_travel::store::Store;
use scion_travel::ui::App;
use scion_travel::{begin, build_screen, mount, set_today, theme_for};
use scion_ui::prelude::*;

const TODAY: Day = Day::new(2026, 12, 12);

/// Mounts one screen over its own store, and hands back both so a test can read the store after
/// driving the screen.
fn driven(route: Route, vp: Viewport) -> (Harness, Store) {
    set_today(TODAY);
    begin();
    let canvas = theme_for(vp.dark_mode).surface;
    let mut held = None;
    let h = Harness::mount(vp, canvas, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            held = Some(store);
            build_screen(cx, store, &route);
        });
    });
    (h, held.expect("a store"))
}

/// Mounts one screen over a store the caller has already changed, which is how a test reaches a
/// screen in a state the generated world does not start in.
fn prepared(route: Route, vp: Viewport, prep: impl FnOnce(Store)) -> (Harness, Store) {
    set_today(TODAY);
    begin();
    let canvas = theme_for(vp.dark_mode).surface;
    let mut held = None;
    let h = Harness::mount(vp, canvas, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            prep(store);
            held = Some(store);
            build_screen(cx, store, &route);
        });
    });
    (h, held.expect("a store"))
}

/// Mounts the whole application — router, dock, toasts — for what one screen on its own cannot show.
fn whole_app(vp: Viewport) -> (Harness, Store, App) {
    set_today(TODAY);
    let mut held = None;
    let h = Harness::mount(vp, theme_for(vp.dark_mode).surface, |rt| {
        rt.build(|cx| {
            let store = Store::in_memory(cx, TODAY);
            store.update_traveller(|me| me.onboarded = true);
            held = Some((store, mount(cx, store)));
        });
    });
    let (store, app) = held.expect("an application");
    (h, store, app)
}

fn phone() -> Viewport {
    viewport(375.0, false)
}

/// Whether the control named `name` says it is selected.
fn is_selected(h: &Harness, name: &str) -> bool {
    h.rt.nodes()
        .find(|(id, n)| n.a11y_label.as_deref() == Some(name) && !h.hidden(*id))
        .and_then(|(_, n)| n.a11y_state.selected)
        .unwrap_or(false)
}

/// A long press on the first control whose name begins with `label`.
fn press_long(h: &mut Harness, label: &str) -> bool {
    let is_it = |n: &UiNode| n.a11y_label.as_deref().is_some_and(|l| l.starts_with(label)) && n.event_handlers.contains_key(&EventKind::LongPress);
    let held = h.rt.nodes().find(|(id, n)| is_it(n) && !h.hidden(*id)).and_then(|(_, n)| n.event_handlers.get(&EventKind::LongPress).copied());
    let Some(held) = held else { return false };
    h.rt.dispatch_event(held, EventPayload::Click);
    h.relayout();
    true
}

/// A tap on the last control that reads `text`: the one in the sheet, where the page under it has one as well.
fn tap_on_top(h: &mut Harness, text: &str) -> bool {
    let taps = |n: &UiNode| n.event_handlers.get(&EventKind::Tap).copied();
    let found = h.rt.nodes().filter(|(id, n)| n.text.as_deref() == Some(text) && !h.hidden(*id)).filter_map(|(_, n)| taps(n)).last();
    let Some(handler) = found else { return false };
    h.rt.dispatch_event(handler, EventPayload::Click);
    h.relayout();
    true
}

#[test]
fn a_form_refuses_an_empty_submission_and_keeps_what_was_typed() {
    // The journey form: a name and a budget, both required, and nothing is created until both
    // are there.
    let (mut h, store) = driven(Route::JourneyForm(None), phone());
    let before = store.journeys().len();

    assert!(h.enter("Name", ""), "the name field is not reachable by its label");
    assert!(h.enter("Budget", ""), "the budget field is not reachable by its label");
    assert!(h.tap_text("Create"), "no Create button");
    assert_eq!(store.journeys().len(), before, "an empty form created a journey");
    assert!(h.shows("A journey needs a name"), "{:?}", h.texts());
    assert!(h.shows("A budget, even a rough one"), "{:?}", h.texts());

    // What was typed survives the refusal.
    assert!(h.enter("Name", "Andes again"));
    assert!(h.tap_text("Create"));
    assert_eq!(store.journeys().len(), before, "a half-filled form created a journey");
    assert!(h.shows("Andes again"), "the name was thrown away: {:?}", h.texts());

    assert!(h.enter("Budget", "not a number"));
    assert!(h.tap_text("Create"));
    assert_eq!(store.journeys().len(), before);
    assert!(h.shows("Figures only, please"), "{:?}", h.texts());

    assert!(h.enter("Budget", "1800"));
    assert!(h.tap_text("Create"));
    let after = store.journeys();
    assert_eq!(after.len(), before + 1, "a filled form created nothing");
    let fresh = after.iter().find(|j| j.name == "Andes again").expect("the new journey");
    assert_eq!(fresh.budget, 1_800);
    assert_eq!(fresh.days.len(), 3, "as many days as the form said");
}

#[test]
fn every_form_of_the_specification_refuses_an_empty_submission() {
    // Clause 4: *every* form validates per field and blocks submission while invalid. The
    // messages are the application's own words, so they are asserted literally.
    //
    // `(the screen, how to empty the form on it, the button, what it says)`
    type Empty = fn(&mut Harness) -> bool;
    let cases: [(Route, Empty, &str, &str); 7] = [
        // The generated world already knows the traveller's name, so empty it to see the rule.
        (Route::Taste, |h| h.enter("Name", ""), "Start exploring", "We need something to call you"),
        (Route::JourneyForm(None), |_| true, "Create", "A journey needs a name"),
        (Route::AddStop(1, 0), |_| true, "Add it", "Choose somewhere to go"),
        (Route::Lists, |h| h.tap("Start a list", A11yRole::Button), "Create", "A list needs a name"),
        (Route::ListDetail(1), |h| h.tap("Rename", A11yRole::Button) && h.enter("Name", ""), "Save", "A list needs a name"),
        (Route::Checklist(1), |h| h.tap("Add something", A11yRole::Button), "Add", "Something to pack"),
        (
            Route::Traveller,
            |h| {
                h.tap("What you are after, Interests and pace", A11yRole::Button)
                    && ["Food", "History", "Nature"].iter().all(|chip| h.tap_text(chip))
            },
            "Save",
            "Pick at least one thing you are after",
        ),
    ];
    for (route, empty, submit, message) in cases {
        let (mut h, store) = driven(route, phone());
        let before = store.snapshot();
        assert!(empty(&mut h), "{}: the form cannot be reached", route.title());
        assert!(!h.shows(message), "{}: it complains before it is asked anything", route.title());
        assert!(h.tap_text(submit), "{}: no `{submit}` button", route.title());
        assert!(h.shows(message), "{}: expected {message:?}, got {:?}", route.title(), h.texts());
        assert_eq!(store.snapshot(), before, "{}: an empty form changed something", route.title());
    }
}

#[test]
fn saving_a_place_is_a_toggle_the_control_itself_reports() {
    // The defect this catches: a control drawn once from the atlas and never bound to it, so the
    // bookmark stays hollow after it has saved something.
    let (mut h, store) = driven(Route::City(1), phone());
    let lisbon = PlaceRef::new(PlaceKind::City, 1);
    assert!(!store.is_saved(lisbon), "Lisbon is not saved in a fresh world");
    assert!(h.tap("Save Lisbon", A11yRole::Button), "no bookmark on the city screen");
    assert!(store.is_saved(lisbon), "the bookmark saved nothing");
    assert!(h.tap("Remove Lisbon from saved", A11yRole::Button), "the bookmark did not follow the atlas");
    assert!(!store.is_saved(lisbon), "tapping it again did not remove it");
    assert!(h.tap("Save Lisbon", A11yRole::Button), "and it says so again");
}

#[test]
fn a_place_saved_on_one_screen_is_listed_on_another() {
    // Both screens are mounted, and the Saved one was built before there was anything new to list.
    let (mut h, store, app) = whole_app(phone());
    let kyoto = PlaceRef::new(PlaceKind::City, 4);
    assert!(h.tap("Saved", A11yRole::Tab), "no Saved tab");
    assert!(h.shows("Cities"), "{:?}", h.texts());
    assert!(!h.shows("Kyoto"), "Kyoto is not saved in a fresh world: {:?}", h.texts());

    assert!(h.tap("Discover", A11yRole::Tab));
    // A poster has the rest of what can be done with it in the menu of a long press.
    assert!(press_long(&mut h, "Kyoto, ") && h.tap_text("Save or remove"), "no way to save from a poster: {:?}", h.texts());
    assert!(store.is_saved(kyoto), "the menu of the poster saved nothing");
    assert_eq!(app.router.current(), Route::Discover, "the menu opened the poster it is on");
    assert!(h.tap("Saved", A11yRole::Tab));
    assert!(h.shows("Kyoto"), "the Saved screen never heard of it: {:?}", h.texts());
}

#[test]
fn a_saved_place_can_be_removed_from_the_screen_that_lists_it() {
    let (mut h, store) = driven(Route::Saved, phone());
    let before = store.saved();
    assert!(!before.is_empty(), "the generated world saves a few places");
    // The screen groups by kind, so the first row is the first saved country, not the first
    // saved anything.
    let first = store.saved_of(PlaceKind::Country).first().copied().expect("a saved country");
    let (name, _) = store.describe(first);
    assert!(h.shows(&name), "the first saved place is not on the screen: {:?}", h.texts());

    assert!(h.tap_text("Delete"), "no delete on a saved row");
    assert_eq!(store.saved().len(), before.len() - 1, "the swipe action removed nothing");
    assert!(!store.is_saved(first), "it removed something other than the row that was swiped");
    assert!(!h.shows(&name), "the removed place is still on the screen: {:?}", h.texts());
}

#[test]
fn the_filters_narrow_the_world_and_say_how_much() {
    let (mut h, store, app) = whole_app(phone());
    app.router.push(Route::Filters);
    h.relayout();
    assert!(h.shows("24 cities match"), "the unfiltered world is 24 cities: {:?}", h.texts());
    assert!(h.tap_text("Europe"), "no Europe chip");
    assert!(h.shows("8 cities match"), "picking a region narrowed nothing: {:?}", h.texts());
    assert!(is_selected(&h, "Europe"), "the chip does not say it is on");
    assert!(h.tap_text("Show places"), "no way to apply the filter");

    // The filter is applied by a screen, not merely stored: what is in front of the traveller now is
    // exactly what was counted.
    assert_eq!(app.router.current(), Route::Discover);
    assert_eq!(city_cards(&h, store), EUROPE);
    // And the button that set it says it is on, to an eye and to a screen reader.
    assert!(is_selected(&h, "Filters"), "nothing marks the filter button");

    // The sheet on Discover opens on the filter as it is, though another screen set it.
    assert!(h.tap("Filters", A11yRole::Button));
    assert!(is_selected(&h, "Europe"), "the sheet has its own idea of the filter");
    assert!(h.tap_text("Clear"), "no way to clear the filter");
    assert!(h.shows("24 cities match"), "clearing did not put the world back: {:?}", h.texts());
    assert!(!is_selected(&h, "Europe"));
}

#[test]
fn a_journey_gains_a_day_and_a_stop_without_being_left_behind() {
    let (mut h, store) = driven(Route::Journey(1), phone());
    let before = store.journey(1).expect("the journey").days.len();
    assert!(h.shows(&format!("Day {before}")), "the days are not listed: {:?}", h.texts());
    assert!(h.tap_text("Add a day"), "no way to add a day");
    let after = store.journey(1).expect("the journey").days.len();
    assert_eq!(after, before + 1);
    // The screen is built inside `cx.dynamic` keyed on the revision, so the new day is on it.
    assert!(h.shows(&format!("Day {after}")), "the new day never appeared: {:?}", h.texts());

    // A stop can be moved, and the screen follows it.
    let (mut day, store) = driven(Route::Day(1, 0), phone());
    assert!(day.tap("Change Bel\u{e9}m Tower", A11yRole::Button) && day.tap_text("Half an hour later"), "no way to move a stop later");
    let moved = store.journey_day(1, 0).expect("the day").stops[0].at_minute;
    assert_eq!(moved, 9 * 60 + 30, "the first stop did not move");
    assert!(day.shows("09:30"), "the time on the screen is stale: {:?}", day.texts());
}

#[test]
fn a_stop_is_added_from_the_day_it_is_for_and_lands_in_time_order() {
    let (mut h, store, app) = whole_app(phone());
    app.router.push(Route::Day(1, 0));
    h.relayout();
    let times = |store: Store| -> Vec<u32> {
        store.journey_day(1, 0).expect("the day").stops.iter().map(|s| s.at_minute).collect()
    };
    assert_eq!(times(store), [9 * 60, 12 * 60 + 30, 17 * 60]);

    assert!(h.tap("Add a stop", A11yRole::Button));
    assert_eq!(app.router.current(), Route::AddStop(1, 0));
    assert!(h.enter("Countries, cities, sights", "Senhora"), "nowhere to search: {:?}", h.texts());
    assert!(h.tap("Senhora do Monte, Lisbon", A11yRole::Button), "{:?}", h.texts());
    // Belém Tower is planned from nine to ten, so ten is what it offers.
    assert!(!h.shows("is planned from"), "{:?}", h.texts());
    assert!(press(&mut h, "Decrease hour"), "no way to set the hour: {:?}", h.texts());
    assert!(h.shows("Belém Tower is planned from 09:00 to 10:00"), "{:?}", h.texts());
    assert!(press(&mut h, "Increase hour") && !h.shows("is planned from"));
    assert!(press(&mut h, "30 minutes"), "nor the minute");
    assert!(h.enter("Note", "Bring water") && h.tap_text("Add it"));

    assert_eq!(app.router.current(), Route::Day(1, 0), "adding it goes back to the day");
    assert_eq!(times(store), [9 * 60, 10 * 60 + 30, 12 * 60 + 30, 17 * 60], "out of order");
    let added = store.journey_day(1, 0).expect("the day").stops[1].clone();
    assert_eq!((added.place, added.note.as_str()), (PlaceRef::new(PlaceKind::Attraction, 3), "Bring water"));
    assert!(h.shows("10:30") && h.shows("Bring water"), "it is not on the day: {:?}", h.texts());
}

/// Presses the control called `name`, of whatever kind it is, as a finger does.
fn press(h: &mut Harness, name: &str) -> bool {
    let is_it = |(id, n): &(NodeId, &UiNode)| n.a11y_label.as_deref() == Some(name) && !h.hidden(*id);
    let found = h.rt.nodes().find(is_it).map(|(id, _)| id);
    let pressed = found.is_some_and(|id| h.rt.tap(id));
    h.relayout();
    pressed
}

#[test]
fn a_day_says_what_overlaps() {
    let (mut h, store) = driven(Route::Day(1, 0), phone());
    assert!(!h.shows("takes until"), "{:?}", h.texts());
    store.add_stop(1, 0, PlaceRef::new(PlaceKind::Attraction, 3), 9 * 60 + 30, "");
    h.relayout();
    assert!(h.shows("Belém Tower takes until 10:00"), "{:?}", h.texts());
    let problems = h.audit("a day with an overlap");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn what_the_app_holds_survives_a_restart() {
    // Clause 2: saved places, journeys, itinerary edits, checklists, the taste profile and the
    // settings survive a process restart. The test writes with one store and reads with another,
    // which is the same thing a relaunch does.
    let dir = std::env::temp_dir().join(format!("scion-travel-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let mut first = Runtime::with_viewport(phone());
    let store = first.build(|cx| Store::at(cx, TODAY, dir.clone()));
    let lisbon = PlaceRef::new(PlaceKind::City, 1);
    store.toggle_saved(lisbon);
    let list = store.add_list("Written down");
    store.add_to_list(list, lisbon);
    store.add_stop(1, 0, PlaceRef::new(PlaceKind::Attraction, 4), 7 * 60, "early start");
    store.toggle_packed(1, 3);
    store.update_traveller(|me| {
        me.name = "Reader".into();
        me.onboarded = true;
        me.currency = "GBP".into();
        me.appearance = scion_travel::data::Appearance::Dark;
        me.units = scion_travel::data::Units::Imperial;
        me.interests = vec![scion_travel::data::Interest::Art];
    });
    store.update_journey(2, |j| scion_travel::domain::trip::reschedule(j, Day::new(2027, 6, 1)));
    let journey = store.add_journey("Written down too", TODAY.plus_days(9), 3, 700);
    // Nothing asks for a save: a process that is killed here has to have written it all already. What it holds is read now:
    // once the next one runs, this store is nobody's.
    let held = store.snapshot();

    let mut again = Runtime::with_viewport(phone());
    let reopened = again.build(|cx| Store::at(cx, TODAY, dir.clone()));
    assert!(reopened.is_saved(lisbon), "a saved place did not survive");
    assert_eq!(reopened.list(list).expect("the list").places, vec![lisbon], "a list did not survive");
    let day = reopened.journey_day(1, 0).expect("the day");
    assert_eq!(day.stops[0].at_minute, 7 * 60, "an itinerary edit did not survive");
    assert_eq!(day.stops[0].note, "early start");
    assert!(reopened.journey(1).expect("the journey").checklist[3].done, "a tick did not survive");
    let me = reopened.traveller();
    assert_eq!(me.name, "Reader");
    assert_eq!(me.currency, "GBP");
    assert!(me.onboarded, "the introduction would be shown again");
    assert_eq!(reopened.journey(2).expect("the journey").end(), Day::new(2027, 6, 3));
    assert_eq!(reopened.journey(journey).expect("the new journey").travellers, 3);
    // And whatever was not named above.
    assert_eq!(reopened.snapshot(), held, "something else did not survive");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the page itself is painted.
fn page(h: &Harness) -> u32 {
    let (id, _) = h.rt.nodes().find(|(_, n)| n.kind == WidgetKind::Screen).expect("a screen");
    h.backdrop(id)
}

/// Every colour a visible line of text is written in.
fn inks(h: &Harness) -> std::collections::BTreeSet<u32> {
    let text = |n: &UiNode| n.kind == WidgetKind::Text && n.text.is_some();
    h.rt.nodes().filter(|(id, n)| !h.hidden(*id) && text(n)).map(|(_, n)| n.text_style.color_rgba).collect()
}

#[test]
fn both_appearances_are_built_from_the_same_screen() {
    // Clause 6: light and dark are both polished, and neither is a tinted copy of the other.
    for route in [Route::Discover, Route::City(1), Route::Journeys, Route::Traveller, Route::Gallery(1)] {
        let (light, _) = driven(route, viewport(375.0, false));
        let (dark, _) = driven(route, viewport(375.0, true));
        let (a, b) = (light.texts(), dark.texts());
        assert_eq!(a, b, "{} says different things in the two appearances", route.title());
        // Each is its own set of colours, light on dark and dark on light, except where the ink is
        // over media and has to be the same in both.
        let brightest = |h: &Harness| scion_ui::prelude::contrast_ratio(page(h), 0x0000_00FF);
        assert!(brightest(&light) > 15.0 || route == Route::Gallery(1), "{}: a dark light", route.title());
        assert!(brightest(&dark) < 3.0, "{}: the dark appearance is on a light page", route.title());
        if route != Route::Gallery(1) {
            assert_ne!(inks(&light), inks(&dark), "{} is written in the same ink in both", route.title());
        }
        assert!(light.audit("light").is_empty());
        assert!(dark.audit("dark").is_empty());
    }
}

#[test]
fn the_gallery_pages_and_counts() {
    // Clause 7: a paged full-screen gallery with captions and a counter.
    let (mut h, _) = driven(Route::Gallery(1), phone());
    assert!(h.shows("1 of 4"), "no counter: {:?}", h.texts());
    assert!(h.shows("Lisbon") && h.shows("CC"), "no caption, or nobody is named: {:?}", h.texts());
    let pages =
        h.rt.nodes()
            .filter(|(id, n)| {
                !h.hidden(*id) && n.a11y_label.as_deref().is_some_and(|l| l.starts_with("Picture "))
            })
            .count();
    assert_eq!(pages, 4, "the city and its three sights, each announced");

    // Swiping settles the scroller on a page, and the counter and the caption go with it.
    let settled = h.rt.nodes().find_map(|(id, n)| {
        let paged = n.kind == WidgetKind::ScrollView && !h.hidden(id);
        paged.then(|| n.event_handlers.get(&EventKind::Scroll).copied()).flatten()
    });
    let settled = settled.expect("the pages report no scrolling");
    h.rt.dispatch_event(settled, EventPayload::Scroll { x: 750.0, y: 0.0 });
    h.relayout();
    assert!(h.shows("3 of 4"), "the counter did not follow the page: {:?}", h.texts());
    assert!(h.shows("Ribeira Market"), "nor did the caption: {:?}", h.texts());
    // The dots are the way there without a swipe.
    assert!(h.tap("Slide 4 of 4", A11yRole::Button), "no dots");
    assert!(h.shows("4 of 4") && h.shows("Senhora do Monte"), "{:?}", h.texts());
}

/// `id` and everything under it.
fn below(h: &Harness, id: NodeId) -> Vec<NodeId> {
    let mut found = vec![id];
    let mut next = 0;
    while let Some(id) = found.get(next).copied() {
        found.extend(h.rt.get_node(id).map(|n| n.children.clone()).unwrap_or_default());
        next += 1;
    }
    found
}

#[test]
fn the_collapsing_hero_is_wired_to_the_scroll_it_collapses_with() {
    // Clause 8: the hero header follows the scroll offset. The contract is a queued
    // `AttachParallax` against the scroller, with the header and the compact bar it fades in.
    let _ = scion_layout::motion::drain();
    let _ = scion::scion_core::motion::drain_requests();
    let (h, _store) = driven(Route::City(1), phone());
    let queued = scion_layout::motion::drain();
    let bars: Vec<_> = scion::scion_core::motion::drain_requests()
        .into_iter()
        .filter_map(|request| match request {
            scion::motion::MotionRequest::ScrollMotion { binding, .. } => Some(binding),
            _ => None,
        })
        .collect();
    let parallax = queued
        .iter()
        .find(|c| matches!(c.kind, MotionKind::AttachParallax { .. }))
        .expect("the city hero is not attached to the scroll offset");
    let MotionKind::AttachParallax { header, title, header_height } = &parallax.kind else {
        unreachable!("matched above")
    };
    // It is attached to the scroller the page is in, it moves the picture, and what fades in over it
    // says where the traveller still is.
    let scroller = h.rt.get_node(parallax.node).expect("the scroller");
    assert_eq!(scroller.kind, WidgetKind::ScrollView);
    assert_eq!(scroller.layout.scroll_axis, ScrollAxis::Vertical);
    assert!(below(&h, parallax.node).contains(header), "the header is not in what scrolls");
    assert!(
        below(&h, *header).iter().any(|id| h.rt.get_node(*id).is_some_and(|n| n.kind == WidgetKind::Image)),
        "there is no picture in what collapses"
    );
    // The bar comes as the last of the picture goes under it, which is later than the host would have it by itself.
    assert_eq!(*title, None);
    let fades = bars.iter().find(|bar| bar.maps[0].channel == scion::motion::Channel::Opacity).expect("no bar");
    let said: Vec<_> = below(&h, fades.target).iter().filter_map(|id| h.rt.get_node(*id)?.text.clone()).collect();
    assert_eq!(said, ["Lisbon"], "the compact bar does not name the city");
    let whole = fades.maps[0].input[1];
    assert!(whole > header_height - 140.0 && whole < header_height - 40.0, "it is there at {whole} of {header_height}");
    let usual = scion_travel::ui::hero_height(phone(), theme_for(false), "Portugal", "Lisbon", "Seven hills and a river that acts like a sea");
    assert!((*header_height - usual).abs() < 0.5, "the header is {header_height}pt");
}

#[test]
fn a_swipe_row_is_attached_to_the_content_it_slides() {
    // Clause 8: swipe-to-remove rows. The contract is a queued `AttachSwipeRow` naming the
    // content node and how far it slides.
    let _ = scion_layout::motion::drain();
    let (h, store) = driven(Route::Saved, phone());
    let queued = scion_layout::motion::drain();
    let mut slides = Vec::new();
    for command in &queued {
        let MotionKind::AttachSwipeRow { content, actions_width } = command.kind else { continue };
        // Two actions, File and Delete, each at least a finger wide.
        assert!(actions_width >= 88.0, "it slides {actions_width}pt, which uncovers less than its actions");
        let said = below(&h, content).iter().find_map(|id| h.rt.get_node(*id)?.a11y_label.clone());
        slides.push(said.expect("a row that says what it is"));
    }
    slides.sort();
    let mut saved: Vec<String> = store
        .saved()
        .into_iter()
        .map(|place| {
            let line = match place.kind {
                PlaceKind::Country => store.country(place.id).expect("it").tagline,
                PlaceKind::City => store.city(place.id).expect("it").tagline,
                PlaceKind::Attraction => store.attraction(place.id).expect("it").tagline,
            };
            format!("{}, {line}", store.describe(place).0)
        })
        .collect();
    saved.sort();
    assert_eq!(slides, saved, "every saved row, and nothing else, can be swiped away");
}

#[test]
fn the_taste_screen_will_not_start_without_an_answer() {
    let (mut h, store) = driven(Route::Taste, phone());
    assert!(!store.traveller().onboarded, "a first launch has not been through this screen");
    assert!(h.enter("Name", "Alex"), "the name field is not reachable");
    // Clear what the world pre-filled: nothing picked is the state the rule is about.
    for already in ["Food", "History", "Nature"] {
        assert!(h.tap_text(already), "no {already} chip");
    }
    assert!(h.tap_text("Start exploring"));
    assert!(!store.traveller().onboarded, "an unanswered screen finished the introduction");
    assert!(h.shows("Pick at least one thing you are after"), "{:?}", h.texts());

    assert!(h.tap_text("Food"), "no Food chip");
    assert!(!h.shows("Pick at least one thing you are after"), "the message stayed after an answer");
    assert!(h.tap_text("Start exploring"));
    let me = store.traveller();
    assert!(me.onboarded, "the introduction did not finish");
    assert_eq!(me.name, "Alex");
    assert_eq!(me.interests, vec![scion_travel::data::Interest::Food]);
}

#[test]
fn the_search_screen_finds_things_and_remembers_what_was_asked() {
    let (mut h, store) = driven(Route::Search, phone());
    assert!(h.shows("Kyoto"), "the recent searches are not shown: {:?}", h.texts());
    assert!(h.enter("Countries, cities, sights", "Lisbon"), "the search box is not reachable");
    assert!(h.shows("Bel\u{e9}m Tower"), "what there is to see in it did not turn up: {:?}", h.texts());
    assert!(h.shows("Cities") && h.shows("Sights"), "the results are not grouped: {:?}", h.texts());
    // A country is found by its own name, and comes back under its own heading.
    assert!(h.enter("Countries, cities, sights", "Portugal"));
    assert!(h.shows("Countries"), "a country search is not grouped: {:?}", h.texts());
    assert!(h.shows("Europe"), "the country's region is not shown: {:?}", h.texts());

    assert!(h.enter("Countries, cities, sights", "qqqq"));
    assert!(h.shows("Nothing matched"), "{:?}", h.texts());

    // Typing is not asking: the store is unchanged until something that was found is opened.
    assert_eq!(store.recent_searches(), ["Kyoto", "coast", "Lisbon"]);
    assert!(h.enter("Countries, cities, sights", "Porto"));
    assert!(h.tap("Bolh\u{e3}o Market, Two floors of what is for dinner", A11yRole::Button), "{:?}", h.texts());
    assert_eq!(store.recent_searches(), ["Porto", "Kyoto", "coast", "Lisbon"], "the search was forgotten");

    // Emptying the box offers it again, and picking it searches for it.
    assert!(h.enter("Countries, cities, sights", ""));
    assert!(h.shows("Recent") && h.tap_text("Porto"), "{:?}", h.texts());
    assert!(h.shows("Bolh\u{e3}o Market"), "{:?}", h.texts());
}

#[test]
fn a_packing_list_ticks_and_shows_its_own_progress() {
    let (mut h, store) = driven(Route::Checklist(1), phone());
    let (done, total) = store.journey(1).expect("the journey").packed();
    assert_eq!((done, total), (3, 11));
    assert!(h.shows("3 of 11 packed"), "{:?}", h.texts());
    assert!(h.tap_text("Walking shoes"), "no way to tick an item");
    assert_eq!(store.journey(1).expect("the journey").packed(), (4, 11));
    assert!(h.shows("4 of 11 packed"), "the progress is stale: {:?}", h.texts());
}

#[test]
fn the_budget_adds_up_the_same_way_on_the_screen_and_in_the_store() {
    let (h, store) = driven(Route::Budget(1), phone());
    let journey = store.journey(1).expect("the journey");
    assert_eq!(journey.spent_total(), 1_285);
    assert!(h.shows("$1,285 spent of $2,400"), "{:?}", h.texts());
    assert!(h.shows("Still to spend"));
    assert!(h.shows("$1,115"), "what is left is {:?}", h.texts());
    // Every planned category is on the screen with its own bar.
    for (name, _) in &journey.planned {
        assert!(h.shows(name), "{name} is not on the budget screen");
    }
}

#[test]
fn the_settings_screen_writes_what_it_offers() {
    // The city is open behind the settings, so it has to follow them rather than start from them.
    let (mut h, store, app) = whole_app(phone());
    app.router.push(Route::City(1));
    h.relayout();
    assert!(h.shows("24\u{b0}C") && h.shows("$95"), "a fresh world is metric, in dollars: {:?}", h.texts());

    app.router.push(Route::Settings);
    h.relayout();
    assert!(h.tap_text("Dark"), "no Dark segment");
    assert!(h.tap("Units", A11yRole::Button) && h.tap("Imperial", A11yRole::Button), "no units picker");
    assert!(h.tap("Currency", A11yRole::Button) && h.tap("GBP", A11yRole::Button), "no currency picker");
    let me = store.traveller();
    assert_eq!((me.appearance.label(), me.units.label(), me.currency.as_str()), ("Dark", "Imperial", "GBP"));

    app.router.pop();
    h.relayout();
    assert!(h.shows("75\u{b0}F") && h.shows("\u{a3}95"), "the city does not read in them: {:?}", h.texts());
}

/// The cities of the catalogue whose own card is on the screen, in atlas order.
fn city_cards(h: &Harness, store: Store) -> Vec<String> {
    let labels: Vec<String> =
        h.rt.nodes().filter(|(id, _)| !h.hidden(*id)).filter_map(|(_, n)| n.a11y_label.clone()).collect();
    store.with(|a| {
        a.cities
            .iter()
            .filter(|c| labels.iter().any(|label| label.starts_with(&format!("{}, ", c.name)) && label.ends_with(" a day")))
            .map(|c| c.name.clone())
            .collect()
    })
}

/// The cities of Europe, read off the catalogue by hand rather than through the filter.
const EUROPE: [&str; 8] =
    ["Lisbon", "Porto", "Lagos", "Amalfi", "Florence", "Athens", "Santorini", "Reykjavik"];

#[test]
fn show_places_shows_the_places_the_filter_promised() {
    let (mut h, store) = driven(Route::Discover, phone());
    assert!(h.shows("Somewhere new"), "the editorial home is what an unfiltered Discover shows");
    assert!(h.tap("Filters", A11yRole::Button), "no filter button");
    assert!(tap_on_top(&mut h, "Europe"), "no Europe chip");
    assert!(h.shows("8 cities match"), "{:?}", h.texts());
    assert!(h.tap_text("Show places"), "no way to apply the filter");

    assert_eq!(city_cards(&h, store), EUROPE, "Discover does not show what the sheet counted");
    assert!(!h.shows("Marrakesh"), "a city in Africa is still on the screen: {:?}", h.texts());

    // Undoing it is on the same screen, and puts the editorial home back.
    assert!(h.tap_text("Clear the filter"), "no way out of the filter: {:?}", h.texts());
    assert!(h.shows("Somewhere new") && h.shows("Marrakesh"), "{:?}", h.texts());
}

#[test]
fn a_filter_that_matches_nothing_says_so_and_offers_a_way_out() {
    let (mut h, store) = driven(Route::Discover, phone());
    assert!(h.tap("Filters", A11yRole::Button));
    // Nowhere in the catalogue costs that much.
    assert!(tap_on_top(&mut h, "Europe") && h.tap_text("Lavish"));
    assert!(h.shows("Nothing matches that"), "{:?}", h.texts());
    assert!(h.tap_text("Show places"));
    assert!(city_cards(&h, store).is_empty(), "{:?}", h.texts());
    assert!(h.shows("Nowhere matches all of that"), "an empty screen explains nothing: {:?}", h.texts());
    assert!(h.tap_text("Clear the filter"));
    assert!(h.shows("Somewhere new"));
}

#[test]
fn the_filter_set_from_search_narrows_what_search_finds() {
    let (mut h, _store, app) = whole_app(phone());
    app.router.push(Route::Search);
    h.relayout();
    assert!(h.enter("Countries, cities, sights", "market"));
    assert!(h.shows("Nishiki Market") && h.shows("Bolh\u{e3}o Market"), "{:?}", h.texts());

    app.router.push(Route::Filters);
    h.relayout();
    assert!(h.tap_text("Europe") && h.tap_text("Show places"));
    assert_eq!(app.router.current(), Route::Search, "applying it goes back to the search");
    assert!(h.shows("Bolh\u{e3}o Market"), "{:?}", h.texts());
    assert!(!h.shows("Nishiki Market"), "the search ignores the filter: {:?}", h.texts());

    // With nothing typed, "Show places" still has to show places.
    assert!(h.enter("Countries, cities, sights", ""));
    assert!(h.shows("Reykjavik"), "a filter on its own shows nothing: {:?}", h.texts());
    assert!(h.enter("Countries, cities, sights", "Kyoto"));
    assert!(h.shows("Nothing matched") && h.shows("filter"), "it does not say why: {:?}", h.texts());
}

#[test]
fn moving_a_journeys_start_moves_its_days_with_it() {
    let (mut h, store) = driven(Route::JourneyForm(Some(1)), phone());
    let before = store.journey(1).expect("the journey");
    assert_eq!(before.start, Day::new(2027, 1, 4));
    assert!(h.tap("Next month", A11yRole::Button) && h.tap("Mon, Feb 15, 2027", A11yRole::Button), "no calendar");
    assert!(h.tap_text("Save"));

    let after = store.journey(1).expect("the journey");
    assert_eq!(after.start, Day::new(2027, 2, 15));
    let dates: Vec<Day> = after.days.iter().map(|d| d.date).collect();
    assert_eq!(dates, [15, 16, 17, 18].map(|d| Day::new(2027, 2, d)), "the days stayed behind");
    assert_eq!(after.end(), Day::new(2027, 2, 18), "it ends before it starts");
    // What is planned on each day is untouched.
    for (was, is) in before.days.iter().zip(&after.days) {
        assert_eq!((was.city, &was.stops), (is.city, &is.stops));
    }
}

#[test]
fn a_journey_cannot_be_planned_for_a_day_that_has_gone() {
    // Clause 4: the dates are a field of the form like any other.
    let (mut h, store) = driven(Route::JourneyForm(None), phone());
    let before = store.journeys().len();
    assert!(h.enter("Name", "Yesterday's trip"));
    // The form opens on 11 January, thirty days out. The calendar goes back to today and no further, whatever is touched.
    assert!(h.tap("Previous month", A11yRole::Button) && h.tap("Fri, Dec 11, 2026", A11yRole::Button));
    assert!(h.tap_text("Create"));
    let journeys = store.journeys();
    assert!(journeys.iter().all(|journey| journey.start >= TODAY), "a journey was planned for yesterday");
    assert_eq!(journeys.len(), before + 1, "leaving today is allowed");
}

#[test]
fn a_budget_has_to_be_a_figure() {
    let (mut h, store) = driven(Route::JourneyForm(None), phone());
    let before = store.journeys().len();
    assert!(h.enter("Name", "Not a number"));
    for text in ["nan", "inf", "-5", "0"] {
        assert!(h.enter("Budget", text) && h.tap_text("Create"));
        assert_eq!(store.journeys().len(), before, "a budget of {text:?} was accepted");
    }
}

#[test]
fn a_form_for_a_journey_that_has_gone_does_not_claim_to_have_saved_it() {
    let gone = [Route::JourneyForm(Some(999)), Route::AddStop(999, 0), Route::AddStop(1, 99)];
    let offered: Vec<Route> =
        gone.into_iter().filter(|r| !driven(*r, phone()).0.shows("not in your atlas")).collect();
    assert!(offered.is_empty(), "{offered:?} offer a form over nothing");
}

#[test]
fn a_note_is_what_the_traveller_wrote() {
    let (mut h, store) = driven(Route::Day(1, 0), phone());
    let note = |store: Store| store.journey_day(1, 0).expect("the day").stops[0].note.clone();
    assert_eq!(note(store), "Before the queue.");
    assert!(h.tap("Change Bel\u{e9}m Tower", A11yRole::Button) && h.tap_text("Write a note"), "no way to write a note");
    assert_eq!(note(store), "Before the queue.", "opening the note threw away what was written");
    assert!(h.enter("Note", "Tickets are in the blue folder"), "nowhere to write it: {:?}", h.texts());
    assert!(h.tap_text("Save the note"));
    assert_eq!(note(store), "Tickets are in the blue folder");
    assert!(h.shows("Tickets are in the blue folder"), "{:?}", h.texts());

    // The second stop's note is its own, and the editor opens on it.
    assert_eq!(store.journey_day(1, 0).expect("the day").stops[1].note, "Lunch here.");
}

#[test]
fn a_city_prices_what_there_is_to_see_in_the_travellers_currency() {
    let (h, _) =
        prepared(Route::City(1), phone(), |s| s.update_traveller(|me| me.currency = "EUR".into()));
    assert!(h.shows("\u{20ac}95"), "the city itself is priced in euros: {:?}", h.texts());
    assert!(!h.shows("$"), "and what is in it is not: {:?}", h.texts());
}

#[test]
fn a_pin_counts_the_pins_that_are_there() {
    let (h, _) = prepared(Route::Map(1), phone(), |s| s.update(|a| a.attractions.retain(|x| x.id != 3)));
    let labels: Vec<String> = h.rt.nodes().filter_map(|(_, n)| n.a11y_label.clone()).collect();
    assert!(labels.contains(&"Bel\u{e9}m Tower, pin 1 of 2".to_string()), "{labels:?}");
}

#[test]
fn the_profile_sheet_holds_to_the_rule_the_introduction_set() {
    // At least one interest: without it there is nothing to choose a feature by.
    let (mut h, store) = driven(Route::Traveller, phone());
    let before = store.traveller().interests;
    assert!(h.tap("What you are after, Interests and pace", A11yRole::Button), "the profile sheet does not open");
    for already in ["Food", "History", "Nature"] {
        assert!(h.tap_text(already), "no {already} chip");
    }
    assert!(h.tap_text("Save"));
    assert_eq!(store.traveller().interests, before, "a traveller after nothing was saved");
    assert!(h.shows("Pick at least one thing you are after"), "{:?}", h.texts());
    assert!(h.tap_text("Art") && h.tap_text("Save"));
    assert_eq!(store.traveller().interests, vec![scion_travel::data::Interest::Art]);
}

#[test]
fn a_list_is_renamed_under_the_rule_it_was_named_under() {
    let long = "x".repeat(41);
    let (mut h, store) = driven(Route::ListDetail(1), phone());
    assert!(h.tap("Rename", A11yRole::Button), "no way to rename it");
    for (name, message) in [(long.as_str(), "Too long for a list"), ("  ", "A list needs a name")] {
        assert!(h.enter("Name", name) && h.tap_text("Save"));
        assert_eq!(store.list(1).expect("the list").name, "Someday", "renamed to {name:?}");
        assert!(h.shows(message), "{:?}", h.texts());
    }
    assert!(h.enter("Name", "Sooner") && h.tap_text("Save"));
    assert_eq!(store.list(1).expect("the list").name, "Sooner");
}

#[test]
fn a_half_typed_form_outlives_a_change_to_the_atlas() {
    // The screens that hold something of their own are not rebuilt under the traveller, and the ones
    // worked out from the atlas are: the same change is seen by one and not by the other.
    let (mut h, store) = driven(Route::JourneyForm(None), phone());
    assert!(h.enter("Name", "Half a na"));
    store.update_traveller(|me| me.name = "Somebody else".into());
    h.relayout();
    assert!(h.shows("Half a na"), "the form was rebuilt under the traveller: {:?}", h.texts());

    let (mut h, store) = driven(Route::Traveller, phone());
    store.update_traveller(|me| me.name = "Somebody else".into());
    h.relayout();
    assert!(h.shows("Somebody else"), "{:?}", h.texts());
}

#[test]
fn a_screen_is_as_sound_with_its_sheet_open_or_its_message_showing() {
    // `screens.rs` audits every screen as it opens. These are the states a tap puts them in.
    type Reach = fn(&mut Harness) -> bool;
    let cases: [(&str, Route, Reach); 7] = [
        ("narrowed", Route::Discover, |h| {
            h.tap("Filters", A11yRole::Button) && tap_on_top(h, "Europe") && h.tap_text("Show places")
        }),
        ("nothing matches", Route::Discover, |h| {
            h.tap("Filters", A11yRole::Button) && h.tap_text("Lavish") && h.tap_text("Show places")
        }),
        ("filter sheet", Route::Discover, |h| h.tap("Filters", A11yRole::Button)),
        ("menu", Route::Day(1, 0), |h| h.tap("Change Bel\u{e9}m Tower", A11yRole::Button)),
        ("note", Route::Day(1, 0), |h| h.tap("Change Bel\u{e9}m Tower", A11yRole::Button) && h.tap_text("Write a note")),
        ("past day", Route::JourneyForm(None), |h| {
            h.tap("Previous month", A11yRole::Button) && h.tap("Fri, Dec 11, 2026", A11yRole::Button)
        }),
        ("no interests", Route::Traveller, |h| {
            h.tap("What you are after, Interests and pace", A11yRole::Button)
                && ["Food", "History", "Nature", "Save"].iter().all(|t| h.tap_text(t))
        }),
    ];
    let mut problems = Vec::new();
    for (state, route, reach) in cases {
        for width in [375.0, 430.0, 768.0] {
            for dark in [false, true] {
                let (mut h, _) = driven(route, viewport(width, dark));
                assert!(reach(&mut h), "{state} @ {width}pt cannot be reached");
                problems.extend(h.audit(&format!("{state} @ {width}pt dark={dark}")));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_part_of_the_world_is_one_tap_away() {
    let (mut h, store) = driven(Route::Discover, phone());
    assert!(h.tap("Only Europe", A11yRole::Button), "no quick filter");
    assert_eq!(city_cards(&h, store), EUROPE);
    assert!(is_selected(&h, "Only Europe") && is_selected(&h, "Filters"), "nothing says that a filter is on");
    assert!(h.tap("Only Europe", A11yRole::Button));
    assert!(h.shows("Somewhere new"), "a second tap takes it back: {:?}", h.texts());
}

/// A swipe is easily made by mistake.
#[test]
fn what_is_taken_away_can_be_brought_back() {
    type Take = fn(&mut Harness) -> bool;
    let cases: [(Route, Take); 3] = [
        (Route::Saved, |h| h.tap_text("Delete")),
        (Route::Lists, |h| h.tap_text("Delete")),
        (Route::Day(1, 0), |h| h.tap("Change Bel\u{e9}m Tower", A11yRole::Button) && h.tap_text("Take it off")),
    ];
    for (route, take) in cases {
        let (mut h, store, app) = whole_app(phone());
        app.router.push(route);
        h.relayout();
        let counts = |store: Store| {
            let stops = store.journey_day(1, 0).expect("the day").stops.len();
            (store.saved().len(), store.lists().len(), stops)
        };
        let before = counts(store);
        assert!(take(&mut h), "{route:?}: {:?}", h.texts());
        assert_ne!(counts(store), before, "{route:?}: nothing was taken away");
        assert!(h.tap_text("Undo"), "{route:?}: no way back: {:?}", h.texts());
        assert_eq!(counts(store), before, "{route:?}");
    }
}

/// The page and the fields of a screen, which have to be the same ones after the atlas has changed: a page that is made again
/// is back at its top, and a field that is made again is empty.
#[test]
fn a_change_takes_nobodys_place_on_a_page_away() {
    let held = |h: &Harness| -> Vec<NodeId> {
        let is_kept = |n: &UiNode| {
            n.kind == WidgetKind::TextInput || (n.kind == WidgetKind::ScrollView && n.layout.scroll_axis == ScrollAxis::Vertical)
        };
        h.rt.nodes().filter(|(id, n)| is_kept(n) && !h.hidden(*id)).map(|(id, _)| id).collect()
    };
    for route in [
        Route::Discover, Route::Search, Route::City(1), Route::Country(1), Route::Saved, Route::Journeys, Route::Journey(1),
        Route::Day(1, 0), Route::Checklist(1), Route::Taste, Route::Filters, Route::AddStop(1, 0), Route::JourneyForm(None),
    ] {
        let (mut h, store) = driven(route, phone());
        let before = held(&h);
        assert!(!before.is_empty(), "{route:?} has no page");
        store.toggle_saved(PlaceRef::new(PlaceKind::City, 5));
        store.toggle_packed(1, 4);
        h.relayout();
        assert_eq!(held(&h), before, "{route:?} was built again");
    }
}

/// An iPhone refuses an underscore in it, and Android a hyphen. It had one, and no Android package could be made with these settings.
#[test]
fn both_systems_take_the_name_the_app_is_installed_under() {
    let settings = include_str!("../scion.toml");
    let id = settings.lines().find_map(|line| line.strip_prefix("bundle_id = ")).expect("an id").trim_matches('"');
    let is_part = |part: &str| part.starts_with(|c: char| c.is_ascii_alphabetic()) && part.chars().all(|c| c.is_ascii_alphanumeric());
    assert!(id.split('.').count() > 1 && id.split('.').all(is_part), "{id}");
}

#[test]
fn a_journey_is_planned_where_and_for_how_long_one_says() {
    let (mut h, store, app) = whole_app(phone());
    app.router.push(Route::City(4));
    h.relayout();
    assert!(h.tap_text("Plan a journey here"));
    assert!(h.shows("Kyoto") && h.shows("3 days in all."), "{:?}", h.texts());
    assert!(h.enter("Name", "Temples") && h.tap_text("Create"));
    let made = store.journeys().into_iter().find(|j| j.name == "Temples").expect("made");
    assert_eq!((made.days.len(), made.days.iter().all(|day| day.city == 4)), (3, true));
    // The next one is not in Kyoto because the last one was.
    app.router.present(Route::JourneyForm(None));
    h.relayout();
    assert!(app.planning_in.get().is_none());
}

#[test]
fn a_budget_is_planned_and_spent_on_its_own_page() {
    let (mut h, store) = prepared(Route::Budget(4), phone(), |s| {
        s.add_journey("Mine", TODAY.plus_days(9), 2, 900);
    });
    assert!(h.shows("$900 of the budget is not planned for anything yet."), "{:?}", h.texts());
    assert!(h.tap("Food, Not planned, plan", A11yRole::Button), "{:?}", h.texts());
    assert!(h.enter("Planned", "1.000") && h.tap_text("Save"));
    assert_eq!(store.journey(4).expect("mine").planned, [("Food".to_string(), 1_000)]);
    assert!(h.shows("The plans come to $100 more than the budget."), "{:?}", h.texts());

    assert!(h.tap("Add an expense", A11yRole::Button) && h.enter("How much", "120") && h.tap_text("Write it down"));
    assert!(h.shows("$120 spent of $900, which is $450 for each of 2"), "{:?}", h.texts());
    assert!(h.shows("$120 of $1,000"), "on the category it was for: {:?}", h.texts());
    assert!(h.tap("Take off Food, $120", A11yRole::Button), "{:?}", h.texts());
    assert_eq!(store.journey(4).expect("mine").spent_total(), 0);
    let problems = h.audit("a budget that is being used");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_day_can_be_somewhere_else_and_can_go() {
    let (mut h, store, app) = whole_app(phone());
    app.router.push(Route::Day(1, 1));
    h.relayout();
    let before = store.journey(1).expect("the journey");
    assert!(h.tap_text("Take this day out"), "{:?}", h.texts());
    let after = store.journey(1).expect("the journey");
    assert_eq!((after.days.len(), after.end()), (before.days.len() - 1, before.end().plus_days(-1)));
    assert!(h.tap_text("Undo"), "{:?}", h.texts());
    assert_eq!(store.journey(1), Some(before));
}

#[test]
fn a_document_is_written_down_and_taken_off() {
    let (mut h, store) = prepared(Route::Documents, phone(), |s| s.update(|a| a.documents.clear()));
    assert!(h.shows("No documents") && h.tap_text("Add a document"), "{:?}", h.texts());
    assert!(h.tap_text("Add it") && h.shows("What is it?"));
    assert!(h.enter("What it is", "Passport") && h.tap_text("Add it"));
    let held = store.documents();
    assert_eq!((held.len(), held[0].title.as_str(), held[0].expires), (1, "Passport", TODAY.plus_days(365)));
    assert!(h.tap("Take Passport off", A11yRole::Button), "{:?}", h.texts());
    assert!(store.documents().is_empty());
    // A ticket is for a day.
    let (h, _) = driven(Route::Documents, phone());
    assert!(h.shows("Leaves on 4 January 2027") && h.shows("Good until 18 April 2028"), "{:?}", h.texts());
}

#[test]
fn everything_that_was_said_at_first_can_be_changed_later() {
    let (mut h, store) = driven(Route::Traveller, phone());
    assert!(h.tap("Edit name and home", A11yRole::Button));
    assert!(h.enter("Name", "Grace Hopper"));
    assert!(h.tap("Where you start from", A11yRole::Button) && h.tap("Europe", A11yRole::Button), "{:?}", h.texts());
    assert!(tap_on_top(&mut h, "Save"));
    let me = store.traveller();
    assert_eq!((me.name.as_str(), me.home), ("Grace Hopper", scion_travel::data::Region::Europe));

    let (mut h, store) = driven(Route::Country(3), phone());
    assert!(!store.traveller().visited.contains(&3));
    assert!(h.tap("I have been here", A11yRole::Switch), "{:?}", h.texts());
    assert!(store.traveller().visited.contains(&3));
}

#[test]
fn a_day_says_how_far_its_stops_are_from_each_other_and_shows_them_on_a_map() {
    let (h, _) = driven(Route::Day(1, 0), phone());
    assert!(h.texts().iter().any(|t| t.contains("km on")), "{:?}", h.texts());
    assert!(h.rt.nodes().any(|(_, n)| n.a11y_label.as_deref() == Some("Map of Lisbon, 3 places")));
}

/// On Android and in a browser the plan is drawn, and its words once lay over its southern end.
#[test]
fn no_place_on_a_drawn_plan_is_hidden_by_its_words() {
    for city in 1..=24 {
        let (h, _) = driven(Route::City(city), phone());
        let words = h.rt.nodes().find(|(_, n)| n.text.as_deref().is_some_and(|text| text.starts_with("A drawn plan"))).expect("a plan").0;
        let words = h.layout.frame(words).expect("its words");
        let is_pin = |frame: &Frame| (frame.width, frame.height) == (18.0, 18.0) && frame.y < words.y + words.height;
        let pins: Vec<Frame> = h.rt.nodes().filter_map(|(id, _)| h.layout.frame(id)).filter(is_pin).collect();
        assert!(pins.len() >= 2, "city {city}: {} pins", pins.len());
        assert!(pins.iter().all(|pin| pin.y + pin.height <= words.y), "city {city}: {pins:?} and the words at {words:?}");
    }
}
