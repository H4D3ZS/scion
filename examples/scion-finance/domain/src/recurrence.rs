//! When something comes round, and what that costs a month.

use crate::data::{Cents, Day, Period, Recurring};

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
    let mut due: Vec<Recurring> = items.iter().filter(|r| !r.paused && r.next.ordinal() <= limit).cloned().collect();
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
