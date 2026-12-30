//! When something comes round, and what that costs a month.

use crate::data::{Cents, Day, Period, Recurring, Transaction};

/// Whether `item` falls on `day`: the day it is next due, or any later day its period brings it back
/// to. One due on the 31st falls on the last day of a shorter month.
#[must_use]
pub fn falls_on(item: &Recurring, day: Day) -> bool {
    if item.paused || day < item.next {
        return false;
    }
    let every_months = match item.period {
        Period::Weekly => return (day.ordinal() - item.next.ordinal()) % 7 == 0,
        Period::Monthly => 1,
        Period::Quarterly => 3,
        Period::Yearly => 12,
    };
    let months = (day.year - item.next.year) * 12 + day.month as i32 - item.next.month as i32;
    months % every_months == 0 && day.day == item.next.day.min(Day::days_in_month(day.year, day.month))
}

/// `item` with the day it comes round next, seen from `today`. What is written down is the day it was first due, and that day
/// goes by.
#[must_use]
pub fn seen_from(item: &Recurring, today: Day) -> Recurring {
    // Longer than a year with a leap day in it, so that every period comes round once.
    let running = Recurring { paused: false, ..item.clone() };
    let next = (0..=367).map(|days| today.plus_days(days)).find(|day| falls_on(&running, *day));
    Recurring { next: if item.next < today { next.unwrap_or(item.next) } else { item.next }, ..item.clone() }
}

/// The bill that a payment begins when it repeats: the same again a month later, and every month from there.
#[must_use]
pub fn begun_by(payment: &Transaction) -> Recurring {
    let Transaction { merchant, category, amount, date, .. } = payment;
    let (year, month) = if date.month == 12 { (date.year + 1, 1) } else { (date.year, date.month + 1) };
    let next = Day::new(year, month, date.day.min(Day::days_in_month(year, month)));
    Recurring { id: 0, name: merchant.clone(), category: *category, amount: *amount, period: Period::Monthly, next, paused: false }
}

/// Everything in `items` that falls on `day`.
#[must_use]
pub fn due_on(items: &[Recurring], day: Day) -> Vec<Recurring> {
    items.iter().filter(|item| falls_on(item, day)).cloned().collect()
}

/// How many bills are being paid, and what they come to in a month. Income comes round as well, and
/// is not a commitment.
#[must_use]
pub fn commitments(items: &[Recurring]) -> (usize, Cents) {
    let paid = items.iter().filter(|item| item.amount < 0 && !item.paused);
    paid.fold((0, 0), |(count, total), item| (count + 1, total + item.monthly_cost()))
}

/// What is due in the next `days` days and is not paused, soonest first.
#[must_use]
pub fn upcoming(items: &[Recurring], today: Day, days: u32) -> Vec<Recurring> {
    let limit = today.ordinal() + i64::from(days);
    let seen = items.iter().filter(|item| !item.paused).map(|item| seen_from(item, today));
    let mut due: Vec<Recurring> = seen.filter(|item| item.next.ordinal() <= limit).collect();
    due.sort_by_key(|r| r.next.ordinal());
    due
}

/// The days of `month` that something is due on.
#[must_use]
pub fn days_due(items: &[Recurring], month: Day) -> Vec<u32> {
    let is_due = |day: &u32| items.iter().any(|r| falls_on(r, Day::new(month.year, month.month, *day)));
    (1..=Day::days_in_month(month.year, month.month)).filter(is_due).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Category;

    fn bill(amount: Cents, period: Period, next: Day) -> Recurring {
        Recurring { id: 1, name: "Bill".into(), category: Category::Utilities, amount, period, next, paused: false }
    }

    /// The days of a month `item` falls on.
    fn days(item: &Recurring, year: i32, month: u32) -> Vec<u32> {
        (1..=Day::days_in_month(year, month)).filter(|d| falls_on(item, Day::new(year, month, *d))).collect()
    }

    #[test]
    fn a_weekly_bill_comes_round_every_week_and_across_a_year_end() {
        let weekly = bill(-4_500, Period::Weekly, Day::new(2026, 12, 14));
        assert_eq!(days(&weekly, 2026, 12), [14, 21, 28], "and not before it is first due");
        assert_eq!(days(&weekly, 2027, 1), [4, 11, 18, 25]);
    }

    #[test]
    fn a_bill_on_the_31st_falls_on_the_last_day_of_a_shorter_month() {
        let monthly = bill(-900, Period::Monthly, Day::new(2026, 12, 31));
        assert_eq!(days(&monthly, 2027, 1), [31]);
        assert_eq!(days(&monthly, 2027, 2), [28]);
        assert_eq!(days(&monthly, 2027, 3), [31], "February did not move it for good");
        assert_eq!(days(&monthly, 2028, 2), [29]);
    }

    #[test]
    fn quarters_and_years_skip_the_months_between() {
        let quarterly = bill(-900, Period::Quarterly, Day::new(2026, 11, 5));
        let due: Vec<u32> = (1..=12).filter(|m| !days(&quarterly, 2027, *m).is_empty()).collect();
        assert_eq!(due, [2, 5, 8, 11]);
        let yearly = bill(-900, Period::Yearly, Day::new(2026, 11, 5));
        let due: Vec<u32> = (1..=12).filter(|m| !days(&yearly, 2027, *m).is_empty()).collect();
        assert_eq!(due, [11]);
    }

    #[test]
    fn a_day_that_has_gone_by_is_not_the_next_one() {
        let today = Day::new(2027, 3, 10);
        let next = |period, first| seen_from(&bill(-900, period, first), today).next;
        assert_eq!(next(Period::Weekly, Day::new(2026, 12, 14)), Day::new(2027, 3, 15));
        assert_eq!(next(Period::Monthly, Day::new(2026, 12, 31)), Day::new(2027, 3, 31));
        assert_eq!(next(Period::Quarterly, Day::new(2026, 11, 5)), Day::new(2027, 5, 5));
        assert_eq!(next(Period::Yearly, Day::new(2026, 3, 9)), Day::new(2028, 3, 9), "yesterday, so in a year");
        assert_eq!(next(Period::Monthly, Day::new(2027, 6, 1)), Day::new(2027, 6, 1), "and one still to come stays");
        let late = [bill(-900, Period::Monthly, Day::new(2026, 12, 12))];
        assert_eq!(upcoming(&late, today, 21)[0].next, Day::new(2027, 3, 12));
        assert!(upcoming(&late, today, 1).is_empty());
    }

    #[test]
    fn a_payment_that_repeats_begins_a_bill() {
        let paid = |date| Transaction {
            id: 7,
            account: 1,
            merchant: "Forge".into(),
            category: Category::Subscriptions,
            amount: -1_500,
            date,
            note: String::new(),
            recurring: true,
            cleared: true,
        };
        let begun = begun_by(&paid(Day::new(2026, 12, 31)));
        assert_eq!((begun.name.as_str(), begun.amount, begun.period, begun.next), ("Forge", -1_500, Period::Monthly, Day::new(2027, 1, 31)));
        assert_eq!(begun_by(&paid(Day::new(2027, 1, 31))).next, Day::new(2027, 2, 28));
    }

    #[test]
    fn a_paused_bill_never_comes_round() {
        let paused = Recurring { paused: true, ..bill(-900, Period::Weekly, Day::new(2026, 12, 14)) };
        assert!(days(&paused, 2026, 12).is_empty());
        assert!(due_on(&[paused], Day::new(2026, 12, 14)).is_empty());
    }

    #[test]
    fn a_salary_is_not_a_commitment_and_neither_is_a_paused_bill() {
        let day = Day::new(2026, 12, 14);
        let items = [
            bill(-148_000, Period::Monthly, day),
            bill(-4_500, Period::Weekly, day),
            bill(452_000, Period::Monthly, day),
            Recurring { paused: true, ..bill(-18_000, Period::Yearly, day) },
        ];
        assert_eq!(commitments(&items), (2, -148_000 - 19_500));
    }
}
