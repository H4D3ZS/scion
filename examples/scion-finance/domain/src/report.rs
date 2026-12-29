//! What came in and what went out, by month and by category.

use std::cmp::Reverse;

use crate::data::{Category, Cents, Day, Transaction};

/// Everything spent in `month`.
#[must_use]
pub fn spent(transactions: &[Transaction], month: Day) -> Cents {
    transactions.iter().filter(|t| t.is_expense() && t.date.same_month(month)).map(|t| -t.amount).sum()
}

/// Everything earned in `month`. Money moved between two accounts is not.
#[must_use]
pub fn earned(transactions: &[Transaction], month: Day) -> Cents {
    transactions
        .iter()
        .filter(|t| t.amount > 0 && t.category != Category::Transfer && t.date.same_month(month))
        .map(|t| t.amount)
        .sum()
}

/// Spent on `category` in `month`.
#[must_use]
pub fn spent_on(transactions: &[Transaction], category: Category, month: Day) -> Cents {
    transactions
        .iter()
        .filter(|t| t.category == category && t.amount < 0 && t.date.same_month(month))
        .map(|t| -t.amount)
        .sum()
}

/// Spending in `month` by category, biggest first, without income and transfers.
#[must_use]
pub fn by_category(transactions: &[Transaction], month: Day) -> Vec<(Category, Cents)> {
    let expenses = transactions.iter().filter(|t| t.is_expense() && t.date.same_month(month));
    let mut totals = tally(expenses.map(|t| (t.category, -t.amount)));
    totals.sort_by_key(|(category, total)| (Reverse(*total), category.label()));
    totals
}

/// Who `transactions` went to, biggest first, and no more than `most` of them.
#[must_use]
pub fn payees(transactions: &[Transaction], most: usize) -> Vec<(String, Cents)> {
    let mut totals = tally(transactions.iter().map(|t| (t.merchant.clone(), t.amount.abs())));
    totals.sort_by_key(|(_, total)| Reverse(*total));
    totals.truncate(most);
    totals
}

/// Earned and spent for each of the last `months` months, oldest first.
#[must_use]
pub fn cash_flow(transactions: &[Transaction], today: Day, months: u32) -> Vec<(Day, Cents, Cents)> {
    let of = |month| (month, earned(transactions, month), spent(transactions, month));
    (0..months).rev().map(|back| of(today.months_ago(back))).collect()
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
    fn a_month_is_its_own_days_and_nothing_moved_between_accounts() {
        let all = december();
        assert_eq!(spent(&all, TODAY), 10_200);
        assert_eq!(earned(&all, TODAY), 90_000);
        assert_eq!(spent_on(&all, Category::Dining, TODAY), 5_200);
        assert_eq!(by_category(&all, TODAY), [(Category::Dining, 5_200), (Category::Groceries, 5_000)]);
        let flow = cash_flow(&all, TODAY, 2);
        assert_eq!(flow.iter().map(|(_, earned, spent)| (*earned, *spent)).collect::<Vec<_>>(), [(0, 700), (90_000, 10_200)]);
    }

    #[test]
    fn payees_are_added_up_by_name_and_cut_off() {
        let mut all = december();
        all.retain(|t| t.amount < 0);
        assert_eq!(payees(&all, 5), [("Kettle".into(), 5_900), ("Market".into(), 5_000)]);
        assert_eq!(payees(&all, 1).len(), 1);
    }
}
