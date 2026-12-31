//! What is always true of a journey, whatever its traveller does with it.
//!
//! 1. Day `n` is `n` days after the first, and a journey has at least one.
//! 2. The stops of a day are in the order of their times, and a time that was picked is the time that is kept.
//! 3. A stop that is in the way of another one is so from both sides, and midnight makes no difference.
//! 4. What a new stop is offered is free, wherever the day has room.
//! 5. The money adds up: what is spent is the sum of what was written down, by category and altogether, and what is spent and
//!    what is left are the budget.
//! 6. What is taken out is gone, and what is put back is as it was.

use travel_domain::data::*;
use travel_domain::hours::Hours;
use travel_domain::trip::{self, Plan, When};

const TODAY: Day = Day::new(2026, 12, 12);

struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % sides
    }

    fn index(&mut self, len: usize) -> usize {
        self.below(len as u64) as usize
    }
}

fn length_of(atlas: &Atlas, place: PlaceRef) -> u32 {
    let sight = (place.kind == PlaceKind::Attraction).then(|| atlas.attractions.iter().find(|x| x.id == place.id)).flatten();
    sight.map_or(60, |sight| sight.minutes)
}

fn holds(atlas: &Atlas, journey: &Journey) {
    assert!(!journey.days.is_empty());
    for (n, day) in (0..).zip(&journey.days) {
        assert_eq!(day.date, journey.start.plus_days(n), "1. day {n}");
        assert!(day.stops.windows(2).all(|pair| pair[0].at_minute <= pair[1].at_minute), "2. {:?}", day.stops);
        assert!(day.stops.iter().all(|stop| stop.at_minute < 1_440));
        let mut ids: Vec<u32> = day.stops.iter().map(|stop| stop.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), day.stops.len());
    }
    // 3. Every pair of stops of the journey, on one line of minutes.
    let length = |place| length_of(atlas, place);
    let line: Vec<(usize, &Stop, i64, i64)> = journey
        .days
        .iter()
        .enumerate()
        .flat_map(|(n, day)| day.stops.iter().map(move |stop| (n, stop, n as i64 * 1_440 + i64::from(stop.at_minute))))
        .map(|(n, stop, from)| (n, stop, from, from + i64::from(length(stop.place))))
        .collect();
    for (n, stop, from, until) in &line {
        let meets = line.iter().any(|(m, other, a, b)| (m, other.id) != (n, stop.id) && from < b && a < until);
        let said = trip::in_the_way(journey, *n, stop.at_minute, length(stop.place), Some(stop.id), length);
        assert_eq!(said.is_some(), meets, "3. day {n}, {stop:?}");
        let is_late = line.iter().any(|(m, other, a, b)| (m, other.id) != (n, stop.id) && a < from && from < b);
        if is_late {
            assert!(trip::not_over_at(journey, *n, stop, length).is_some(), "3. day {n}, {stop:?}");
        }
    }
    let sum = trip::reckon(journey);
    assert_eq!(sum.categories.iter().map(|c| c.spent).sum::<u32>(), sum.spent, "5.");
    assert_eq!(journey.spent.iter().map(|(_, spent)| spent).sum::<u32>(), sum.spent, "5.");
    assert_eq!(i64::from(sum.spent) + sum.left().map_or(-i64::from(sum.over_by()), i64::from), i64::from(sum.limit), "5.");
    assert_eq!(sum.categories.iter().map(|c| i64::from(c.planned)).sum::<i64>() + sum.unplanned, i64::from(sum.limit), "5.");
    assert!(u64::from(sum.each) * u64::from(journey.travellers) >= u64::from(journey.budget), "5. together they are short");
}

fn change(atlas: &Atlas, journey: &mut Journey, dice: &mut Dice) {
    let before = journey.clone();
    let index = dice.index(journey.days.len());
    let length = |place| length_of(atlas, place);
    match dice.below(9) {
        0 | 1 => {
            let sight = &atlas.attractions[dice.index(atlas.attractions.len())];
            let hours = Hours::read(&sight.hours);
            let at = trip::first_free(journey, index, sight.minutes, hours, length);
            // 4. It is free, unless there is no such time in the whole day.
            let is_free = |at| trip::in_the_way(journey, index, at, sight.minutes, None, length).is_none();
            let has_room = (9 * 60..=21 * 60 - sight.minutes).step_by(30).any(is_free);
            assert!(is_free(at) || !has_room, "4. {} at {at}", sight.name);
            if let Some(hours) = hours {
                let fits = |at: u32| is_free(at) && hours.shut(journey.days[index].date, at, sight.minutes).is_none();
                assert!(fits(at) || !(0..1_440).step_by(30).any(fits), "4. {} at {at}, open {}", sight.name, sight.hours);
            }
            let at = if dice.below(2) == 0 { at } else { dice.below(1_440) as u32 };
            trip::add_stop(&mut journey.days[index], PlaceRef::new(PlaceKind::Attraction, sight.id), at, String::new());
            assert!(journey.days[index].stops.iter().any(|stop| stop.at_minute == at), "2.");
        }
        2 => {
            let Some(stop) = journey.days[index].stops.first().map(|stop| stop.id) else { return };
            let to = dice.below(1_440) as u32;
            trip::set_time(&mut journey.days[index], stop, to);
            assert_eq!(journey.days[index].stops.iter().find(|s| s.id == stop).map(|s| s.at_minute), Some(to), "2.");
        }
        3 => {
            let gone = trip::remove_day(journey, index);
            assert_eq!(gone.is_some(), before.days.len() > 1);
            holds(atlas, journey);
            if let Some(gone) = gone.filter(|_| dice.below(2) == 0) {
                trip::put_day_back(journey, index, gone);
                assert_eq!(*journey, before, "6.");
            }
        }
        4 => trip::add_day(journey),
        5 => {
            let start = TODAY.plus_days(dice.below(700) as i64);
            let end = start.plus_days(dice.below(12) as i64);
            let plan = Plan { name: "New".into(), start, end, city: Some(4), travellers: 1 + dice.below(9) as u32, budget: 1 + dice.below(9_000) as u32 };
            plan.apply(journey);
            assert_eq!((journey.start, journey.end()), (start, end));
            for (was, is) in before.days.iter().zip(&journey.days) {
                assert_eq!((was.city, &was.stops), (is.city, &is.stops), "another date changes no plan");
            }
        }
        6 => trip::plan_for(journey, trip::CATEGORIES[dice.index(5)], dice.below(2_000) as u32),
        7 => {
            let (category, amount) = (trip::CATEGORIES[dice.index(5)], dice.below(900) as u32);
            trip::spend(journey, category, amount);
            assert_eq!(trip::reckon(journey).spent, trip::reckon(&before).spent + amount, "5.");
        }
        _ => {
            for days in -3..(journey.days.len() as i64 + 3) {
                let expected = match days {
                    ..=-1 => When::Ahead(days.unsigned_abs() as u32),
                    days if days < journey.days.len() as i64 => When::Running(days as u32 + 1, journey.days.len() as u32),
                    days => When::Over((days - journey.days.len() as i64) as u32 + 1),
                };
                assert_eq!(trip::when(journey, journey.start.plus_days(days)), expected);
            }
        }
    }
}

#[test]
fn they_hold_whatever_is_done() {
    let atlas = generate(TODAY);
    for seed in 1..=150 {
        let mut dice = Dice(seed);
        let mut journey = atlas.journeys[dice.index(atlas.journeys.len())].clone();
        holds(&atlas, &journey);
        for step in 0..40 {
            let mut next = journey.clone();
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                change(&atlas, &mut next, &mut dice);
                holds(&atlas, &next);
            }));
            assert!(done.is_ok(), "journey {seed}, step {step}: the message over this one says what does not hold");
            journey = next;
        }
    }
}

#[test]
fn a_new_journey_is_what_the_form_said() {
    let mut atlas = generate(TODAY);
    let start = Day::new(2026, 12, 30);
    let id = trip::begin_as(&mut atlas, Plan { name: "Temples".into(), start, end: start.plus_days(4), city: Some(4), travellers: 2, budget: 900 });
    let made = atlas.journeys.iter().find(|j| j.id == id).expect("made");
    assert_eq!((made.days.len(), made.end(), made.days.iter().all(|day| day.city == 4)), (5, Day::new(2027, 1, 3), true));
    holds(&atlas, made);
}
