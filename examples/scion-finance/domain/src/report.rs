//! What came in and what went out, by month and by category.
//!
//! Every question here is asked with a day, and is about **the month of that day, up to and with it**. A month that is over is
//! asked for with its last day, and the running one with today, so what is dated tomorrow is in no figure of today, and every
//! screen that shows the same thing has the same number.

use std::cmp::Reverse;

use crate::data::{Category, Cents, Day, Transaction};

/// The transactions of the month of `until`, up to and with it.
fn month_until(transactions: &[Transaction], until: Day) -> impl Iterator<Item = &Transaction> {
    transactions.iter().filter(move |t| t.date.same_month(until) && t.date <= until)
}

/// Everything spent, less what was given back.
#[must_use]
pub fn spent(transactions: &[Transaction], until: Day) -> Cents {
    month_until(transactions, until).map(Transaction::spent).sum()
}

/// What had been spent at the end of each of the days. The last one is [`spent`].
#[must_use]
pub fn running_total(transactions: &[Transaction], until: Day) -> Vec<Cents> {
    let mut by_day = vec![0; until.day as usize];
    for t in month_until(transactions, until) {
        by_day[t.date.day as usize - 1] += t.spent();
    }
    let mut so_far = 0;
    for spent in &mut by_day {
        so_far += *spent;
        *spent = so_far;
    }
    by_day
}

/// Everything earned. A refund is not, and neither is money moved between two accounts.
#[must_use]
pub fn earned(transactions: &[Transaction], until: Day) -> Cents {
    month_until(transactions, until).map(Transaction::earned).sum()
}

/// Spent on `category`, less what was given back. Negative in a month that brought more back than it took.
#[must_use]
pub fn spent_on(transactions: &[Transaction], category: Category, until: Day) -> Cents {
    month_until(transactions, until).filter(|t| t.category == category).map(Transaction::spent).sum()
}

/// Spending by category, biggest first, without income and transfers. It adds up to [`spent`].
#[must_use]
pub fn by_category(transactions: &[Transaction], until: Day) -> Vec<(Category, Cents)> {
    let expenses = month_until(transactions, until).filter(|t| t.category.is_spending());
    let mut totals = tally(expenses.map(|t| (t.category, t.spent())));
    totals.retain(|(_, total)| *total != 0);
    totals.sort_by_key(|(category, total)| (Reverse(*total), category.label()));
    totals
}

/// Who was paid by `transactions`, less what they gave back, biggest first, and no more than `most` of them.
#[must_use]
pub fn payees(transactions: &[Transaction], most: usize) -> Vec<(String, Cents)> {
    let mut totals = tally(transactions.iter().map(|t| (t.merchant.clone(), t.spent())));
    totals.retain(|(_, total)| *total > 0);
    totals.sort_by_key(|(_, total)| Reverse(*total));
    totals.truncate(most);
    totals
}

/// Earned and spent for each of the last `months` months, oldest first, and the running one as far as it has come.
#[must_use]
pub fn cash_flow(transactions: &[Transaction], today: Day, months: u32) -> Vec<(Day, Cents, Cents)> {
    let of = |month: Day| {
        let until = if month.same_month(today) { today } else { month.last_of_month() };
        (month, earned(transactions, until), spent(transactions, until))
    };
    (0..months).rev().map(|back| of(today.months_ago(back))).collect()
}

/// How much more `now` is than `before`, in whole percent, rounded. `None` when there is nothing to compare with.
#[must_use]
pub fn change(now: Cents, before: Cents) -> Option<i64> {
    (before != 0).then(|| ((now - before) as f64 / before.abs() as f64 * 100.0).round() as i64)
}

/// The total for each name, in the order they were first seen.
fn tally<T: PartialEq>(amounts: impl Iterator<Item = (T, Cents)>) -> Vec<(T, Cents)> {
    let mut totals: Vec<(T, Cents)> = Vec::new();
    for (name, amount) in amounts {
        match totals.iter_mut().find(|(seen, _)| *seen == name) {
            Some((_, total)) => *total += amount,
            None => totals.push((name, amount)),
        }
    }
    totals
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: Day = Day::new(2026, 12, 12);

    fn moved(merchant: &str, category: Category, amount: Cents, date: Day) -> Transaction {
        Transaction {
            id: 0,
            account: 1,
            merchant: merchant.into(),
            category,
            amount,
            date,
            note: String::new(),
            recurring: false,
            cleared: true,
        }
    }

    fn december() -> Vec<Transaction> {
        vec![
            moved("Kettle", Category::Dining, -1_200, TODAY),
            moved("Market", Category::Groceries, -5_000, TODAY),
            moved("Kettle", Category::Dining, -4_000, Day::new(2026, 12, 1)),
            moved("Work", Category::Income, 90_000, TODAY),
            moved("To savings", Category::Transfer, 20_000, TODAY),
            moved("Kettle", Category::Dining, -700, Day::new(2026, 11, 30)),
        ]
    }

    #[test]
    fn a_month_that_is_not_over_is_held_against_as_much_of_another_one() {
        let of = |amount, day| moved("Shop", Category::Shopping, amount, day);
        let moves = [
            of(-1_000, Day::new(2026, 12, 2)),
            of(-2_000, Day::new(2026, 12, 12)),
            of(-4_000, Day::new(2026, 12, 20)),
            of(-8_000, Day::new(2026, 11, 2)),
        ];
        assert_eq!(spent(&moves, TODAY), 3_000);
        assert_eq!(spent(&moves, Day::new(2026, 11, 30)), 8_000);
        let line = running_total(&moves, TODAY);
        assert_eq!((line.len(), line[0], line[1], line[10], line[11]), (12, 0, 1_000, 1_000, 3_000));
        assert_eq!(line.last().copied(), Some(spent(&moves, TODAY)), "the line ends on the figure");
    }

    #[test]
    fn a_month_is_its_own_days_and_nothing_moved_between_accounts() {
        let all = december();
        let november = Day::new(2026, 11, 30);
        assert_eq!((spent(&all, TODAY), spent(&all, november)), (10_200, 700));
        assert_eq!(earned(&all, TODAY), 90_000);
        assert_eq!(spent_on(&all, Category::Dining, TODAY), 5_200);
        assert_eq!(by_category(&all, TODAY), [(Category::Dining, 5_200), (Category::Groceries, 5_000)]);
        let flow = cash_flow(&all, TODAY, 2);
        assert_eq!(flow.iter().map(|(_, earned, spent)| (*earned, *spent)).collect::<Vec<_>>(), [(0, 700), (90_000, 10_200)]);
    }

    #[test]
    fn a_refund_takes_something_off_what_was_spent_and_is_not_earned() {
        let mut all = december();
        all.push(moved("Kettle", Category::Dining, 1_000, TODAY));
        all.push(moved("Shoes", Category::Shopping, 3_000, TODAY));
        assert_eq!((spent(&all, TODAY), earned(&all, TODAY)), (6_200, 90_000));
        assert_eq!((spent_on(&all, Category::Dining, TODAY), spent_on(&all, Category::Shopping, TODAY)), (4_200, -3_000));
        assert_eq!(by_category(&all, TODAY).iter().map(|(_, total)| total).sum::<Cents>(), 6_200);
        assert_eq!(payees(&all, 5), [("Market".into(), 5_000), ("Kettle".into(), 4_900)]);
    }

    #[test]
    fn a_change_is_rounded_and_not_cut_off() {
        assert_eq!((change(112, 100), change(4, 300), change(50, 0)), (Some(12), Some(-99), None));
    }

    #[test]
    fn payees_are_added_up_by_name_and_cut_off() {
        let mut all = december();
        all.retain(|t| t.amount < 0);
        assert_eq!(payees(&all, 5), [("Kettle".into(), 5_900), ("Market".into(), 5_000)]);
        assert_eq!(payees(&all, 1).len(), 1);
    }
}
