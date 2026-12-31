//! What makes a journey hold together: its dates, who goes, and where the money went.

use std::ops::RangeInclusive;

use crate::data::{Atlas, Day, Journey, JourneyDay, Pace, PlaceRef, Stop};
use crate::hours::{A_DAY, Hours};

/// How long a journey's name may be, in characters.
pub const LONGEST_NAME: usize = 48;
/// How many people one journey can be for.
pub const TRAVELLERS: RangeInclusive<u32> = 1..=9;
/// What a journey can be budgeted at, in whole units.
pub const BUDGET: RangeInclusive<u32> = 1..=1_000_000;

/// How many days a journey can have.
pub const DAYS: RangeInclusive<u32> = 1..=60;
/// What a journey's money goes on. A plan and an expense are each for one of these.
pub const CATEGORIES: [&str; 5] = ["Flights", "Stays", "Food", "Getting about", "Seeing things"];

/// What the journey form decides, once it is valid.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Its name.
    pub name: String,
    /// The first day.
    pub start: Day,
    /// The last one.
    pub end: Day,
    /// Where the days are that it adds. `None` is where the day before them is.
    pub city: Option<u32>,
    /// How many are going.
    pub travellers: u32,
    /// What it is budgeted at.
    pub budget: u32,
}

impl Plan {
    /// Changes `journey` to this plan and leaves everything the form does not ask about — where each
    /// day is, its stops, the packing, the money — as it was.
    pub fn apply(self, journey: &mut Journey) {
        journey.name = self.name;
        journey.travellers = self.travellers;
        journey.budget = self.budget;
        reschedule(journey, self.start);
        set_length(journey, days_between(self.start, self.end), self.city);
    }
}

/// How many days there are from `start` to `end`, both of them counted, and never more than a journey can have.
#[must_use]
pub fn days_between(start: Day, end: Day) -> u32 {
    (start.days_until(end).max(0) as u32 + 1).clamp(*DAYS.start(), *DAYS.end())
}

/// Gives a journey `days` days. What is too many goes from its end, with what was planned on it. What is new is in `city`, or
/// where the day before it is.
pub fn set_length(journey: &mut Journey, days: u32, city: Option<u32>) {
    let days = days.clamp(*DAYS.start(), *DAYS.end()) as usize;
    journey.days.truncate(days);
    while journey.days.len() < days {
        add_day(journey);
        if let (Some(day), Some(city)) = (journey.days.last_mut(), city) {
            day.city = city;
        }
    }
}

/// Takes day `index` out, with what was planned on it, and the days after it come one earlier. A journey keeps its last day.
pub fn remove_day(journey: &mut Journey, index: usize) -> Option<JourneyDay> {
    if journey.days.len() < 2 || index >= journey.days.len() {
        return None;
    }
    let gone = journey.days.remove(index);
    let start = journey.start;
    reschedule(journey, start);
    Some(gone)
}

/// Puts a day back that [`remove_day`] took out.
pub fn put_day_back(journey: &mut Journey, index: usize, day: JourneyDay) {
    journey.days.insert(index.min(journey.days.len()), day);
    let start = journey.start;
    reschedule(journey, start);
}

/// Where a journey is in time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// It begins in so many days.
    Ahead(u32),
    /// It is on: which day it is, counted from 1, and of how many.
    Running(u32, u32),
    /// It ended so many days ago.
    Over(u32),
}

/// Where `journey` is on `today`.
#[must_use]
pub fn when(journey: &Journey, today: Day) -> When {
    let (since, left) = (journey.start.days_until(today), today.days_until(journey.end()));
    if since < 0 {
        When::Ahead(since.unsigned_abs())
    } else if left < 0 {
        When::Over(left.unsigned_abs())
    } else {
        When::Running(since as u32 + 1, (since + left) as u32 + 1)
    }
}

/// Puts journeys in the order they matter in: the one that is on, then the next ones, then those that are over, the latest first.
pub fn in_order(journeys: &mut [Journey], today: Day) {
    journeys.sort_by_key(|journey| match when(journey, today) {
        When::Running(day, _) => (0, day),
        When::Ahead(days) => (1, days),
        When::Over(days) => (2, days),
    });
}

/// Moves a journey so it starts on `start`.
///
/// Day `n` of a journey is `n` days after its first, always: that is what this puts back, so it also
/// mends a journey whose start was once moved without its days.
pub fn reschedule(journey: &mut Journey, start: Day) {
    journey.start = start;
    for (n, day) in (0..).zip(&mut journey.days) {
        day.date = start.plus_days(n);
    }
}

/// Whether a journey may start on `start`.
///
/// A new one starts today or later. One that is already under way, or over, may keep the day it did
/// start on — otherwise its name could never be corrected — but cannot be moved to another past one.
#[must_use]
pub fn can_start_on(start: Day, today: Day, already: Option<Day>) -> bool {
    start >= today || already == Some(start)
}

/// A typed amount in whole units, or `None` when it is not a figure a journey can have.
///
/// A point or a comma before three figures stands between thousands, whichever of the two it is: nobody plans a journey to a
/// thousandth. Before one or two figures it is the decimal sign, and the amount is rounded.
#[must_use]
pub fn parse_budget(text: &str) -> Option<u32> {
    let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let mut groups: Vec<&str> = text.trim().split(['.', ',', ' ', '\u{a0}', '\u{202f}', '\'', '\u{2019}']).collect();
    let decimals = if groups.len() > 1 && groups.last().is_some_and(|last| last.len() < 3) { groups.pop() } else { None };
    if !groups.iter().chain(decimals.iter()).all(|group| is_digits(group)) || groups[1..].iter().any(|group| group.len() != 3) {
        return None;
    }
    let round_up = decimals.is_some_and(|decimals| decimals.as_bytes()[0] >= b'5');
    let amount = groups.concat().parse::<u32>().ok()?.checked_add(u32::from(round_up))?;
    BUDGET.contains(&amount).then_some(amount)
}

/// The pace a journey is planned at, worked out from how full its days are.
#[must_use]
pub fn pace_of(journey: &Journey) -> Pace {
    let days = journey.days.len().max(1);
    let stops = journey.days.iter().map(|d| d.stops.len()).sum::<usize>();
    let per_day = (stops / days) as u32;
    *Pace::ALL.iter().rev().find(|p| per_day >= p.stops_a_day()).unwrap_or(&Pace::Slow)
}

/// How many days `journeys` add up to.
#[must_use]
pub fn days_planned(journeys: &[Journey]) -> usize {
    journeys.iter().map(|j| j.days.len()).sum()
}

/// One category of a journey's money.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
    /// What it is for.
    pub name: String,
    /// What was meant to go on it.
    pub planned: u32,
    /// What has.
    pub spent: u32,
}

impl Category {
    /// Whether more went on it than was meant to.
    #[must_use]
    pub const fn is_over(&self) -> bool {
        self.spent > self.planned
    }
}

/// A journey's budget against what has been spent of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reckoning {
    /// The budget.
    pub limit: u32,
    /// Everything spent.
    pub spent: u32,
    /// What the budget is for each traveller, rounded up: together they have to have it all.
    pub each: u32,
    /// How much of the budget is not planned for anything yet. Negative where the plans come to more than the budget.
    pub unplanned: i64,
    /// Every category that is planned for or spent on, the planned ones first.
    pub categories: Vec<Category>,
}

impl Reckoning {
    /// What is left to spend, or `None` once there is nothing left to be under.
    #[must_use]
    pub const fn left(&self) -> Option<u32> {
        self.limit.checked_sub(self.spent)
    }

    /// How far over the budget it is.
    #[must_use]
    pub const fn over_by(&self) -> u32 {
        self.spent.saturating_sub(self.limit)
    }

    /// How much of the budget has gone, from 0 to 1.
    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.limit == 0 { 0.0 } else { (self.spent as f32 / self.limit as f32).min(1.0) }
    }

    /// The largest figure in any category, which is what the bars are drawn against. Never 0.
    #[must_use]
    pub fn largest(&self) -> u32 {
        self.categories.iter().map(|c| c.planned.max(c.spent)).max().unwrap_or(1).max(1)
    }
}

/// Adds up a journey's money.
#[must_use]
pub fn reckon(journey: &Journey) -> Reckoning {
    let mut categories: Vec<Category> = journey
        .planned
        .iter()
        .map(|(name, planned)| Category { name: name.clone(), planned: *planned, spent: 0 })
        .collect();
    for (name, spent) in &journey.spent {
        match categories.iter_mut().find(|c| c.name == *name) {
            Some(category) => category.spent += spent,
            None => categories.push(Category { name: name.clone(), planned: 0, spent: *spent }),
        }
    }
    Reckoning {
        limit: journey.budget,
        spent: journey.spent_total(),
        each: journey.budget.div_ceil(journey.travellers.max(1)),
        unplanned: i64::from(journey.budget) - journey.planned.iter().map(|(_, planned)| i64::from(*planned)).sum::<i64>(),
        categories,
    }
}

/// Plans `amount` for one category of a journey. Nothing takes the category out of the plan.
pub fn plan_for(journey: &mut Journey, category: &str, amount: u32) {
    match journey.planned.iter_mut().find(|(name, _)| name == category) {
        Some((_, planned)) => *planned = amount,
        None => journey.planned.push((category.to_string(), amount)),
    }
    journey.planned.retain(|(_, planned)| *planned > 0);
}

/// Writes an expense down.
pub fn spend(journey: &mut Journey, category: &str, amount: u32) {
    if amount > 0 {
        journey.spent.push((category.to_string(), amount));
    }
}

/// The latest a stop can begin, in minutes after midnight.
const LATEST: i32 = A_DAY as i32 - 1;

/// Starts a journey with one empty day, and gives its id. It is somewhere new until somebody says where.
pub fn begin(atlas: &mut Atlas, name: String, start: Day, travellers: u32, budget: u32) -> u32 {
    begin_as(atlas, Plan { name, start, end: start, city: None, travellers, budget })
}

/// Starts the journey that `plan` is, and gives its id.
pub fn begin_as(atlas: &mut Atlas, plan: Plan) -> u32 {
    let id = atlas.journeys.iter().map(|j| j.id).max().unwrap_or(0) + 1;
    let city = plan.city.or_else(|| crate::discovery::feature(atlas).map(|city| city.id)).unwrap_or(1);
    let days = days_between(plan.start, plan.end);
    let Plan { name, start, travellers, budget, .. } = plan;
    atlas.journeys.push(Journey {
        id,
        name,
        start,
        travellers,
        budget,
        spent: Vec::new(),
        planned: Vec::new(),
        days: vec![JourneyDay { date: start, city, stops: Vec::new() }],
        checklist: Vec::new(),
    });
    if let Some(journey) = atlas.journeys.last_mut() {
        set_length(journey, days, None);
    }
    id
}

/// Adds a day to the end of a journey, in the city its last day ends in.
pub fn add_day(journey: &mut Journey) {
    let (date, city) = journey.days.last().map_or((journey.start, 1), |d| (d.date.plus_days(1), d.city));
    journey.days.push(JourneyDay { date, city, stops: Vec::new() });
}

/// When the first stop of a day begins, unless it is said otherwise, and when the last one should be over.
const MORNING: u32 = 9 * 60;
const EVENING: u32 = 21 * 60;

/// Something that is planned already for some of the time that is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    /// What is planned.
    pub place: PlaceRef,
    /// When it begins, in minutes from the midnight that the day begins with. Before 0 it is a stop of the day before.
    pub from: i32,
    /// When it is over. After the 1440th minute it is the next day.
    pub until: i32,
}

/// Every stop of a journey that has to do with day `index`, by when it is there: its own, those of the day before that go on
/// over midnight, and those of the day after, for something that does itself. The first one is the one that begins first.
fn around(journey: &Journey, index: usize, except: Option<u32>, length_of: &impl Fn(PlaceRef) -> u32) -> Vec<Taken> {
    let a_day = A_DAY as i32;
    let near = [(index.checked_sub(1), -a_day), (Some(index), 0), (index.checked_add(1), a_day)];
    let mut taken: Vec<Taken> = Vec::new();
    for (day, shift) in near {
        let Some(day) = day.and_then(|day| journey.days.get(day)) else { continue };
        for stop in day.stops.iter().filter(|stop| shift != 0 || Some(stop.id) != except) {
            let from = stop.at_minute as i32 + shift;
            taken.push(Taken { place: stop.place, from, until: from + length_of(stop.place) as i32 });
        }
    }
    taken.sort_by_key(|taken| taken.from);
    taken
}

/// What takes some of the time on day `index` from `at` on, for `length` minutes, if something does. `length_of` is how long a
/// place takes, and `except` is a stop of that day that does not count, because it is the one that moves.
#[must_use]
pub fn in_the_way(
    journey: &Journey,
    index: usize,
    at: u32,
    length: u32,
    except: Option<u32>,
    length_of: impl Fn(PlaceRef) -> u32,
) -> Option<Taken> {
    let (from, until) = (at as i32, (at + length) as i32);
    around(journey, index, except, &length_of).into_iter().find(|taken| from < taken.until && taken.from < until)
}

/// What is not over yet when `stop` of day `index` begins, and lasts longest.
#[must_use]
pub fn not_over_at(journey: &Journey, index: usize, stop: &Stop, length_of: impl Fn(PlaceRef) -> u32) -> Option<Taken> {
    let at = stop.at_minute as i32;
    let is_before = |taken: &Taken| taken.from < at || (taken.from == at && earlier_in_list(journey, index, stop, taken));
    around(journey, index, Some(stop.id), &length_of).into_iter().filter(|taken| is_before(taken) && taken.until > at).max_by_key(|taken| taken.until)
}

/// Of two stops that begin at the same minute, only the second one is told about the other.
fn earlier_in_list(journey: &Journey, index: usize, stop: &Stop, taken: &Taken) -> bool {
    let Some(day) = journey.days.get(index) else { return false };
    let place = |of: &dyn Fn(&&Stop) -> bool| day.stops.iter().position(|held| of(&held));
    let other = place(&|held| held.id != stop.id && held.place == taken.place && held.at_minute == stop.at_minute);
    other < place(&|held| held.id == stop.id) && other.is_some()
}

/// The first time of day `index` at which `length` minutes are free, on a half hour, while the place is open where it has
/// `hours`. A day that has no such time is offered the first that is free at all, and a full one the time after its last stop.
#[must_use]
pub fn first_free(journey: &Journey, index: usize, length: u32, hours: Option<Hours>, length_of: impl Fn(PlaceRef) -> u32) -> u32 {
    let is_free = |at: &u32| in_the_way(journey, index, *at, length, None, &length_of).is_none();
    let date = journey.days.get(index).map_or(journey.start, |day| day.date);
    let is_open = |at: &u32| hours.is_none_or(|hours| hours.shut(date, *at, length).is_none());
    let in_the_day = || (MORNING..=EVENING.saturating_sub(length)).step_by(30);
    let all_day = (0..A_DAY).step_by(30);
    let after_the_last = || {
        let last = journey.days.get(index).and_then(|day| day.stops.iter().map(|stop| stop.at_minute + length_of(stop.place)).max());
        last.unwrap_or(MORNING).next_multiple_of(30).min(A_DAY - 30)
    };
    in_the_day()
        .find(|at| is_free(at) && is_open(at))
        .or_else(|| hours.and_then(|_| all_day.clone().find(|at| is_free(at) && is_open(at))))
        .or_else(|| in_the_day().find(is_free))
        .unwrap_or_else(after_the_last)
}

/// Adds a stop to a day, in time order.
pub fn add_stop(day: &mut JourneyDay, place: PlaceRef, at_minute: u32, note: String) {
    let id = day.stops.iter().map(|s| s.id).max().unwrap_or(0) + 1;
    day.stops.push(Stop { id, place, at_minute, note });
    day.stops.sort_by_key(|s| s.at_minute);
}

/// Has a stop begin at another minute of its day, and keeps the day in order.
pub fn set_time(day: &mut JourneyDay, stop: u32, at_minute: u32) {
    if let Some(s) = day.stops.iter_mut().find(|s| s.id == stop) {
        s.at_minute = at_minute.min(LATEST as u32);
    }
    day.stops.sort_by_key(|s| s.at_minute);
}

/// Moves a stop earlier or later within its day, and keeps the day in order.
pub fn nudge(day: &mut JourneyDay, stop: u32, minutes: i32) {
    if let Some(s) = day.stops.iter_mut().find(|s| s.id == stop) {
        s.at_minute = (s.at_minute as i32 + minutes).clamp(0, LATEST) as u32;
    }
    day.stops.sort_by_key(|s| s.at_minute);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{ChecklistItem, PlaceKind};

    fn day(date: Day, stops: u32) -> JourneyDay {
        let stop = |id| Stop {
            id,
            place: PlaceRef::new(PlaceKind::City, 1),
            at_minute: id * 60,
            note: format!("stop {id}"),
        };
        JourneyDay { date, city: 7, stops: (1..=stops).map(stop).collect() }
    }

    fn journey(start: Day, stops: &[u32]) -> Journey {
        Journey {
            id: 1,
            name: "Before".into(),
            start,
            travellers: 2,
            budget: 1_000,
            spent: Vec::new(),
            planned: Vec::new(),
            days: (0..).zip(stops).map(|(n, count)| day(start.plus_days(n), *count)).collect(),
            checklist: vec![ChecklistItem { name: "Hat".into(), group: "Clothes".into(), done: true }],
        }
    }

    fn dates(journey: &Journey) -> Vec<Day> {
        journey.days.iter().map(|d| d.date).collect()
    }

    #[test]
    fn a_new_stop_begins_when_there_is_time_for_it() {
        let mut trip = journey(Day::new(2027, 1, 22), &[0, 0]);
        let an_hour = |_| 60;
        let free = |trip: &Journey, length, hours| first_free(trip, 0, length, hours, an_hour);
        assert_eq!(free(&trip, 60, None), 9 * 60, "an empty day begins in the morning");
        for at in [9 * 60, 12 * 60 + 30, 17 * 60] {
            add_stop(&mut trip.days[0], PlaceRef::new(PlaceKind::City, 1), at, String::new());
        }
        assert_eq!(free(&trip, 60, None), 10 * 60);
        assert_eq!(free(&trip, 180, None), 13 * 60 + 30, "three hours are not free before lunch");
        assert_eq!(free(&trip, 300, None), 18 * 60, "and five only after the last one");
        let evenings = Hours { opens: 19 * 60, closes: 23 * 60, shut_on: None };
        assert_eq!(free(&trip, 60, Some(evenings)), 19 * 60, "not while it is shut");
        let late = Hours { opens: 22 * 60, closes: 24 * 60, shut_on: None };
        assert_eq!(free(&trip, 60, Some(late)), 22 * 60, "later than a day ends by itself");
        let fridays_off = Hours { shut_on: Some(4), ..evenings };
        assert_eq!(free(&trip, 60, Some(fridays_off)), 10 * 60, "shut all day, so when there is time, and the day says what is wrong");

        let first = trip.days[0].stops[0].id;
        let way = |at, length, except| in_the_way(&trip, 0, at, length, except, an_hour).map(|taken| taken.from);
        assert_eq!(way(9 * 60 + 30, 30, None), Some(540));
        assert_eq!(way(8 * 60 + 30, 60, None), Some(540));
        assert_eq!(way(10 * 60, 60, None), None, "one ends as the other begins");
        assert_eq!(way(9 * 60, 60, Some(first)), None, "nothing is in its own way");
    }

    #[test]
    fn midnight_is_no_wall() {
        let mut trip = journey(Day::new(2027, 1, 22), &[0, 0]);
        let long = |_| 150;
        add_stop(&mut trip.days[0], PlaceRef::new(PlaceKind::City, 1), 23 * 60, String::new());
        let taken = in_the_way(&trip, 1, 30, 60, None, long).expect("it goes on until half past one");
        assert_eq!((taken.from, taken.until), (-60, 90));
        assert_eq!(in_the_way(&trip, 1, 90, 60, None, long), None);
        add_stop(&mut trip.days[1], PlaceRef::new(PlaceKind::City, 2), 60, String::new());
        let early = trip.days[1].stops[0].clone();
        assert_eq!(not_over_at(&trip, 1, &early, long).map(|taken| taken.until), Some(90));
        assert_eq!(not_over_at(&trip, 0, &trip.days[0].stops[0], long), None, "the later one says so, and only that one");
        assert!(in_the_way(&trip, 0, 23 * 60 + 30, 120, trip.days[0].stops.first().map(|s| s.id), long).is_some(), "and the other way round");
    }

    #[test]
    fn a_journey_gets_longer_and_shorter() {
        let mut trip = journey(Day::new(2026, 12, 30), &[1, 2, 3]);
        let whole = trip.clone();
        set_length(&mut trip, 5, Some(4));
        assert_eq!((trip.days.len(), trip.end(), trip.days[2].city, trip.days[4].city), (5, Day::new(2027, 1, 3), 7, 4));
        set_length(&mut trip, 0, None);
        assert_eq!(trip.days.len(), 1, "a journey has a day");
        assert_eq!(remove_day(&mut trip, 0), None, "and keeps it");

        let mut trip = whole.clone();
        let gone = remove_day(&mut trip, 1).expect("there are three");
        assert_eq!((trip.days.len(), trip.end(), trip.days[1].stops.len()), (2, Day::new(2026, 12, 31), 3), "the third comes a day earlier");
        put_day_back(&mut trip, 1, gone);
        assert_eq!(trip, whole);
    }

    #[test]
    fn a_journey_knows_whether_it_is_on() {
        let today = Day::new(2027, 1, 10);
        let at = |days| journey(today.plus_days(days), &[0, 0, 0, 0]);
        assert_eq!(when(&at(3), today), When::Ahead(3));
        assert_eq!((when(&at(0), today), when(&at(-1), today), when(&at(-3), today)), (When::Running(1, 4), When::Running(2, 4), When::Running(4, 4)));
        assert_eq!(when(&at(-4), today), When::Over(1));
        let mut all: Vec<Journey> = [-40, 9, -1, 2, -9].into_iter().map(at).collect();
        in_order(&mut all, today);
        let starts: Vec<i32> = all.iter().map(|j| today.days_until(j.start)).collect();
        assert_eq!(starts, [-1, 2, 9, -9, -40]);
    }

    #[test]
    fn a_journey_moves_as_one() {
        let mut trip = journey(Day::new(2027, 1, 4), &[3, 0, 1]);
        // Over the end of February in a leap year, which is where date arithmetic goes wrong.
        reschedule(&mut trip, Day::new(2028, 2, 28));
        assert_eq!(dates(&trip), [Day::new(2028, 2, 28), Day::new(2028, 2, 29), Day::new(2028, 3, 1)]);
        assert_eq!(trip.end(), Day::new(2028, 3, 1));
        // Back again, earlier than it was, over the end of a year.
        reschedule(&mut trip, Day::new(2026, 12, 30));
        assert_eq!(dates(&trip), [Day::new(2026, 12, 30), Day::new(2026, 12, 31), Day::new(2027, 1, 1)]);
        assert_eq!(trip.days.iter().map(|d| d.stops.len()).collect::<Vec<_>>(), [3, 0, 1]);
    }

    #[test]
    fn a_journey_left_out_of_step_is_put_back_in_step() {
        // What the form used to leave behind: a new start, and days on the old dates.
        let mut trip = journey(Day::new(2027, 1, 4), &[1, 1]);
        trip.start = Day::new(2027, 4, 1);
        let start = trip.start;
        reschedule(&mut trip, start);
        assert_eq!(dates(&trip), [Day::new(2027, 4, 1), Day::new(2027, 4, 2)]);
    }

    #[test]
    fn a_plan_changes_what_the_form_asks_and_nothing_else() {
        let before = journey(Day::new(2027, 1, 4), &[2, 1]);
        let mut after = before.clone();
        let start = Day::new(2027, 1, 10);
        Plan { name: "After".into(), start, end: start.plus_days(1), city: None, travellers: 5, budget: 70 }.apply(&mut after);
        assert_eq!((after.name.as_str(), after.start, after.travellers, after.budget), ("After", start, 5, 70));
        assert_eq!(dates(&after), [start, Day::new(2027, 1, 11)]);
        assert_eq!(after.checklist, before.checklist);
        for (was, is) in before.days.iter().zip(&after.days) {
            assert_eq!((was.city, &was.stops), (is.city, &is.stops));
        }
    }

    #[test]
    fn a_journey_starts_today_or_later_unless_it_already_has() {
        let today = Day::new(2026, 12, 12);
        let (yesterday, last_week) = (today.plus_days(-1), today.plus_days(-7));
        assert!(can_start_on(today, today, None));
        assert!(can_start_on(today.plus_days(1), today, None));
        assert!(!can_start_on(yesterday, today, None));
        assert!(can_start_on(last_week, today, Some(last_week)), "one under way can be edited");
        assert!(!can_start_on(yesterday, today, Some(last_week)), "and not moved to another past day");
    }

    #[test]
    fn a_budget_is_a_figure_a_journey_can_have() {
        assert_eq!(parse_budget(" 1800 "), Some(1_800));
        assert_eq!(parse_budget("99.6"), Some(100));
        assert_eq!(parse_budget("1"), Some(1));
        assert_eq!(parse_budget("1000000"), Some(1_000_000));
        for text in ["1,800", "1.800", "1 800", "1800,00", "1'800", "1.800,40"] {
            assert_eq!(parse_budget(text), Some(1_800), "{text:?}");
        }
        for text in ["", "0", "-5", "0.4", "1000001", "nan", "inf", "-inf", "1e30", "lots", "1,80,000", ",800", "1.80.0"] {
            assert_eq!(parse_budget(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_pace_is_how_full_the_days_are() {
        let on = |stops: &[u32]| pace_of(&journey(Day::new(2027, 1, 1), stops));
        assert_eq!(on(&[]), Pace::Slow, "a journey with no days divides by nothing");
        assert_eq!(on(&[2, 2]), Pace::Slow);
        assert_eq!(on(&[3, 3]), Pace::Steady);
        assert_eq!(on(&[9, 0]), Pace::Steady, "it is an average, rounded down");
        assert_eq!(on(&[5, 5]), Pace::Packed);
    }

    #[test]
    fn days_add_up_over_every_journey() {
        let start = Day::new(2027, 1, 1);
        assert_eq!(days_planned(&[]), 0);
        assert_eq!(days_planned(&[journey(start, &[1, 1]), journey(start, &[]), journey(start, &[0])]), 3);
    }

    #[test]
    fn money_is_reckoned_by_category_and_altogether() {
        let mut trip = journey(Day::new(2027, 1, 1), &[]);
        trip.planned = vec![("Stays".into(), 400), ("Food".into(), 100)];
        trip.spent = vec![("Food".into(), 90), ("Taxis".into(), 30), ("Food".into(), 20)];
        let sum = reckon(&trip);
        assert_eq!((sum.limit, sum.spent, sum.each), (1_000, 140, 500));
        assert_eq!((sum.left(), sum.over_by()), (Some(860), 0));
        let line = |name: &str, planned, spent| Category { name: name.into(), planned, spent };
        assert_eq!(sum.categories, [line("Stays", 400, 0), line("Food", 100, 110), line("Taxis", 0, 30)]);
        assert_eq!(sum.categories.iter().map(Category::is_over).collect::<Vec<_>>(), [false, true, true]);
        assert_eq!(sum.largest(), 400);
        assert!((sum.fraction() - 0.14).abs() < 1e-6);
        assert_eq!(sum.unplanned, 500);
        plan_for(&mut trip, "Food", 700);
        plan_for(&mut trip, "Flights", 300);
        plan_for(&mut trip, "Stays", 0);
        assert_eq!((trip.planned.clone(), reckon(&trip).unplanned), (vec![("Food".into(), 700), ("Flights".into(), 300)], 0));
        spend(&mut trip, "Flights", 0);
        spend(&mut trip, "Flights", 260);
        assert_eq!(reckon(&trip).spent, 400);
        trip.travellers = 3;
        assert_eq!(reckon(&trip).each, 334, "three times 333 is a unit short");
    }

    #[test]
    fn an_overspend_is_the_amount_over_and_a_full_bar() {
        let mut trip = journey(Day::new(2027, 1, 1), &[]);
        trip.spent = vec![("Flights".into(), 1_250)];
        let sum = reckon(&trip);
        assert_eq!((sum.left(), sum.over_by()), (None, 250));
        assert!((sum.fraction() - 1.0).abs() < f32::EPSILON);
        // Exactly spent is not over.
        trip.budget = 1_250;
        assert_eq!((reckon(&trip).left(), reckon(&trip).over_by()), (Some(0), 0));
    }

    #[test]
    fn nothing_and_nobody_do_not_divide_by_zero() {
        let mut trip = journey(Day::new(2027, 1, 1), &[]);
        (trip.budget, trip.travellers) = (0, 0);
        let sum = reckon(&trip);
        assert_eq!((sum.each, sum.unplanned, sum.largest(), sum.categories.len()), (0, 0, 1, 0));
        assert!(sum.fraction().abs() < f32::EPSILON);
    }
}
