//! What is worth saying about the ledger today.
//!
//! An alert is not a message that was sent once: it is a sentence that is true of the ledger, worked out again after every change
//! and on every new day by [`refresh`]. One that is not true any more goes. What is kept of it is whether it was read, and that it
//! was wiped away.

use std::cmp::Ordering;

use crate::budget::{Standing, worst_first};
use crate::data::{Alert, AlertKind, Category, Day, Ledger};
use crate::{recurrence, report};

/// How many days before it is due a bill is worth a line.
const AHEAD: u32 = 7;
/// From how many percent on a budget is worth a line before it is over.
const CLOSE: i64 = 80;

/// `14 Dec`, for a caller that has no other way to write a day.
#[must_use]
pub fn day_and_month(day: Day) -> String {
    format!("{} {}", day.day, Day::month_short(day.month))
}

/// Brings the alerts of `ledger` up to `today`. `write` says how a day is written.
pub fn refresh(ledger: &mut Ledger, today: Day, write: impl Fn(Day) -> String) {
    let facts = facts(ledger, today, &write);
    // Wiped away for as long as it is true. If it is true again after that, it is new.
    ledger.dismissed.retain(|id| facts.iter().any(|fact| fact.id == *id));
    let before = std::mem::take(&mut ledger.alerts);
    let known = |id: u32| before.iter().find(|alert| alert.id == id && alert.kind != AlertKind::Storage);
    let current = facts.into_iter().filter(|fact| !ledger.dismissed.contains(&fact.id)).map(|fact| match known(fact.id) {
        Some(known) => Alert { read: known.read, date: known.date, ..fact },
        None => fact,
    });
    ledger.alerts = before.iter().filter(|alert| alert.kind == AlertKind::Storage).cloned().chain(current).collect();
}

/// Wipes an alert away.
pub fn dismiss(ledger: &mut Ledger, id: u32) {
    if ledger.alerts.iter().any(|alert| alert.id == id && alert.kind != AlertKind::Storage) {
        ledger.dismissed.push(id);
    }
    ledger.alerts.retain(|alert| alert.id != id);
}

/// An id that is the same for the same thing at the same time: what it is about, which one, and the month or the day.
fn id(kind: u32, which: u32, when: i64) -> u32 {
    (kind << 28) | ((which & 0xFFF) << 16) | (when as u32 & 0xFFFF)
}

fn facts(ledger: &Ledger, today: Day, write: &impl Fn(Day) -> String) -> Vec<Alert> {
    let month = i64::from(today.year) * 12 + i64::from(today.month);
    let alert = |id, kind, title, body, read| Alert { id, kind, title, body, date: today, read };
    let mut out = Vec::new();

    let left = today.last_of_month().day - today.day;
    let days = match left {
        0 => "on the last day of the month".to_string(),
        1 => "with 1 day of the month to go".to_string(),
        left => format!("with {left} days of the month to go"),
    };
    for (budget, at) in worst_first(ledger, today) {
        let (name, percent) = (budget.category.label(), Standing::percent(&at));
        if at.is_over() {
            let by = if percent > 100 { format!("{}% past its limit", percent - 100) } else { "just past its limit".to_string() };
            out.push(alert(id(1, budget.id, month), AlertKind::BudgetExceeded, format!("{name} is over budget"), format!("It is {by}, {days}."), false));
        } else if percent >= CLOSE {
            out.push(alert(id(2, budget.id, month), AlertKind::Insight, format!("{name} is close to its limit"), format!("{percent}% of it is spent, {days}."), false));
        }
    }
    for bill in recurrence::upcoming(ledger, today, AHEAD) {
        if bill.amount < 0 && bill.id != 0 {
            let (name, day) = (&bill.name, write(bill.next));
            let (title, body) = match bill.next.cmp(&today) {
                Ordering::Less => (format!("{name} was due on {day}"), "If it has been paid, mark it as paid."),
                Ordering::Equal => (format!("{name} is due today"), "Mark it as paid when it is."),
                Ordering::Greater => (format!("{name} is due on {day}"), "See that there is enough for it."),
            };
            out.push(alert(id(3, bill.id, bill.next.ordinal()), AlertKind::BillDue, title, body.into(), false));
        }
    }
    for goal in ledger.goals.iter().filter(|goal| goal.target > 0 && goal.saved >= goal.target) {
        out.push(alert(id(4, goal.id, 0), AlertKind::GoalReached, format!("{} is fully funded", goal.name), "It is all there. Spend it whenever you like.".into(), false));
    }
    // Half a month is held against the same half of the last one.
    let of = |day| report::spent_on(&ledger.transactions, Category::Groceries, day);
    if let Some(change) = report::change(of(today), of(today.months_ago(1))) {
        let groceries = match change {
            0 => "Groceries are as they were".to_string(),
            down if down < 0 => format!("Groceries are down {}%", -down),
            up => format!("Groceries are up {up}%"),
        };
        out.push(alert(id(5, 0, month), AlertKind::Insight, groceries, "Compared with this day last month.".into(), true));
    }
    for bill in ledger.recurring.iter().filter(|bill| bill.paused) {
        let body = "It is not counted in what goes out every month. Delete it if you are done with it.".to_string();
        out.push(alert(id(6, bill.id, 0), AlertKind::Insight, format!("{} is paused", bill.name), body, true));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Cents, Transaction, generate};

    const TODAY: Day = Day::new(2026, 12, 12);

    fn titles(ledger: &Ledger) -> Vec<&str> {
        ledger.alerts.iter().map(|alert| alert.title.as_str()).collect()
    }

    fn lunch(amount: Cents) -> Transaction {
        Transaction { id: 0, account: 1, merchant: "Kettle".into(), category: Category::Dining, amount, date: TODAY, note: String::new(), recurring: false, cleared: true }
    }

    #[test]
    fn the_first_news_is_true_on_any_day() {
        for today in [TODAY, Day::new(2027, 2, 28), Day::new(2027, 6, 1), Day::new(2028, 2, 29)] {
            let ledger = generate(today, 7);
            let over = |kind| ledger.alerts.iter().filter(|alert| alert.kind == kind).count();
            let is_over = worst_first(&ledger, today).iter().filter(|(_, at)| at.is_over()).count();
            assert_eq!(over(AlertKind::BudgetExceeded), is_over, "{today:?}");
            let due = recurrence::upcoming(&ledger, today, AHEAD).iter().filter(|bill| bill.amount < 0).count();
            assert_eq!(over(AlertKind::BillDue), due, "{today:?}");
            assert_eq!(over(AlertKind::GoalReached), 1);
        }
    }

    #[test]
    fn an_alert_comes_with_what_it_says_and_goes_with_it() {
        let mut ledger = generate(TODAY, 7);
        ledger.transactions.retain(|t| t.category != Category::Dining);
        let is_said = |ledger: &Ledger| titles(ledger).contains(&"Dining is over budget");
        refresh(&mut ledger, TODAY, day_and_month);
        assert!(!is_said(&ledger));
        let id = crate::balance::record(&mut ledger, lunch(-500_000));
        refresh(&mut ledger, TODAY, day_and_month);
        assert!(is_said(&ledger), "{:?}", titles(&ledger));

        // Read, and still read on the next day, with the day it was raised on.
        let at = ledger.alerts.iter().position(|alert| alert.title.starts_with("Dining")).expect("it is there");
        ledger.alerts[at].read = true;
        refresh(&mut ledger, TODAY.plus_days(1), day_and_month);
        let kept = ledger.alerts.iter().find(|alert| alert.title.starts_with("Dining")).expect("still there");
        assert_eq!((kept.read, kept.date), (true, TODAY));

        // Wiped away, and not back with the next change.
        let gone = kept.id;
        dismiss(&mut ledger, gone);
        refresh(&mut ledger, TODAY, day_and_month);
        assert!(!is_said(&ledger));

        // The money comes back, and goes again: that is news.
        crate::balance::remove(&mut ledger, id);
        refresh(&mut ledger, TODAY, day_and_month);
        crate::balance::record(&mut ledger, lunch(-500_000));
        refresh(&mut ledger, TODAY, day_and_month);
        assert!(is_said(&ledger));
    }

    #[test]
    fn a_bill_that_was_paid_is_not_due() {
        let mut ledger = generate(TODAY, 7);
        assert!(titles(&ledger).contains(&"Fibrelink is due on 14 Dec"), "{:?}", titles(&ledger));
        crate::balance::record(&mut ledger, Transaction { merchant: "Fibrelink".into(), recurring: true, ..lunch(-5_900) });
        refresh(&mut ledger, TODAY, day_and_month);
        assert!(titles(&ledger).iter().all(|title| !title.starts_with("Fibrelink")), "{:?}", titles(&ledger));
    }
}
