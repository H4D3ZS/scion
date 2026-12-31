//! Cases that the authors of the rules did not write. Each states what a person expects.
use travel_domain::data::*;
use travel_domain::{discovery, saved, trip};

#[test]
fn a_european_thousand_is_not_two() {
    assert_eq!((trip::parse_budget("1.800"), trip::parse_budget("1,800")), (Some(1_800), Some(1_800)));
}
#[test]
fn a_time_that_is_picked_is_the_time_that_is_kept() {
    let mut day = JourneyDay { date: Day::new(2026, 12, 31), city: 1, stops: vec![] };
    trip::add_stop(&mut day, PlaceRef::new(PlaceKind::City, 1), 9 * 60, String::new());
    trip::nudge(&mut day, 1, (23 * 60 + 45) - 9 * 60);
    assert_eq!(day.stops[0].at_minute, 23 * 60 + 45);
}
#[test]
fn a_share_of_the_budget_for_each_adds_up() {
    let mut a = generate(Day::new(2026, 12, 31));
    let id = trip::begin(&mut a, "x".into(), Day::new(2027, 1, 1), 3, 1_000);
    let r = trip::reckon(a.journeys.iter().find(|j| j.id == id).unwrap());
    assert!(r.each * 3 >= 1_000, "{} each", r.each);
}
#[test]
fn a_stop_is_not_a_whole_country() {
    let a = generate(Day::new(2026, 12, 31));
    let c = discovery::stop_candidates(&a, "");
    assert!(c.iter().all(|p| p.kind != PlaceKind::Country), "{c:?}");
}
#[test]
fn taking_a_place_off_a_list_and_back_keeps_the_order() {
    let mut l = generate(Day::new(2026, 12, 31)).lists.remove(0);
    let before = l.places.clone();
    l.places.retain(|p| *p != before[0]);
    saved::put_back(&mut l, before[0], 0);
    assert_eq!(l.places, before, "what Undo does");
}
#[test]
fn seeded_plans_are_sound() {
    for t in [Day::new(2026, 12, 31), Day::new(2027, 2, 28), Day::new(2028, 2, 29)] {
        let a = generate(t);
        for j in &a.journeys {
            let r = trip::reckon(j);
            assert_eq!(r.categories.iter().map(|c| c.planned).sum::<u32>(), j.budget, "{}", j.name);
            assert_eq!(r.categories.iter().map(|c| c.spent).sum::<u32>(), r.spent);
            for d in &j.days { for s in &d.stops {
                if s.place.kind == PlaceKind::Attraction {
                    let x = a.attractions.iter().find(|x| x.id == s.place.id).unwrap();
                    assert_eq!(x.city, d.city, "{} on a day in city {}", x.name, d.city);
                }
            }}
        }
    }
}
