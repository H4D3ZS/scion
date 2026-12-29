//! What makes a journey hold together: its dates, who goes, and where the money went.

use std::ops::RangeInclusive;

use crate::data::{Atlas, Day, Journey, JourneyDay, Pace, PlaceRef, Stop};

/// How long a journey's name may be, in characters.
pub const LONGEST_NAME: usize = 48;
/// How many people one journey can be for.
pub const TRAVELLERS: RangeInclusive<u32> = 1..=9;
/// What a journey can be budgeted at, in whole units.
pub const BUDGET: RangeInclusive<u32> = 1..=1_000_000;

/// What the journey form decides, once it is valid.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Its name.
    pub name: String,
    /// The first day.
    pub start: Day,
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
    }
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

/// A typed budget, in whole units, or `None` when it is not a figure a journey can have.
#[must_use]
pub fn parse_budget(text: &str) -> Option<u32> {
    let amount = text.trim().parse::<f64>().ok().filter(|v| v.is_finite())?.round();
    let bounds = f64::from(*BUDGET.start())..=f64::from(*BUDGET.end());
    bounds.contains(&amount).then_some(amount as u32)
}

/// A time of day, in minutes from midnight, from the hour and whether it is half past.
#[must_use]
pub fn at_minute(hour: u8, half_past: bool) -> u32 {
    u32::from(hour) * 60 + if half_past { 30 } else { 0 }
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
    /// The budget, shared between the travellers.
    pub each: u32,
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
        each: journey.budget.checked_div(journey.travellers).unwrap_or(journey.budget),
        categories,
    }
}

/// The latest a stop can be, in minutes after midnight.
const LATEST: i32 = 23 * 60 + 30;

/// Starts a journey with one empty day in the first city there is, and gives its id.
pub fn begin(atlas: &mut Atlas, name: String, start: Day, travellers: u32, budget: u32) -> u32 {
    let id = atlas.journeys.iter().map(|j| j.id).max().unwrap_or(0) + 1;
    let city = atlas.cities.first().map_or(1, |c| c.id);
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
    id
}

/// Adds a day to the end of a journey, in the city its last day ends in.
pub fn add_day(journey: &mut Journey) {
    let (date, city) = journey.days.last().map_or((journey.start, 1), |d| (d.date.plus_days(1), d.city));
    journey.days.push(JourneyDay { date, city, stops: Vec::new() });
}

/// Adds a stop to a day, in time order.
pub fn add_stop(day: &mut JourneyDay, place: PlaceRef, at_minute: u32, note: String) {
    let id = day.stops.iter().map(|s| s.id).max().unwrap_or(0) + 1;
    day.stops.push(Stop { id, place, at_minute, note });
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
        Plan { name: "After".into(), start, travellers: 5, budget: 70 }.apply(&mut after);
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
        for text in ["", "0", "-5", "0.4", "1000001", "nan", "inf", "-inf", "1e30", "lots", "1,800"] {
            assert_eq!(parse_budget(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_time_is_on_the_hour_or_half_past() {
        assert_eq!(at_minute(0, false), 0);
        assert_eq!(at_minute(9, true), 570);
        assert_eq!(at_minute(23, true), 1_410);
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
        assert_eq!((sum.each, sum.largest(), sum.categories.len()), (0, 1, 0));
        assert!(sum.fraction().abs() < f32::EPSILON);
    }
}
