//! What is in an account, and what moving money does to it.

use crate::data::{Account, AccountKind, Cents, Day, Ledger, Transaction};

/// Everything owned less everything owed: a debt is held as a negative balance.
#[must_use]
pub fn total(accounts: &[Account]) -> Cents {
    accounts.iter().map(|a| a.balance).sum()
}

/// The balance to keep for an account of `kind` when a form says `typed`.
///
/// A person writes what they owe on a card without a minus, so on a liability it is a debt whichever
/// way it was written. The exception is a balance nobody touched: `held` is what the form was opened
/// with, and a card in credit that is only being renamed is still in credit.
#[must_use]
pub fn entered(kind: AccountKind, typed: Cents, held: Option<&Account>) -> Cents {
    match held {
        Some(account) if account.kind == kind && account.balance == typed => typed,
        _ if kind.is_liability() => -typed.abs(),
        _ => typed,
    }
}

/// What `account` held at the end of each of the last `days` days, oldest first, worked back from
/// what it holds now.
#[must_use]
pub fn history(account: &Account, transactions: &[Transaction], today: Day, days: usize) -> Vec<Cents> {
    let start = today.ordinal() - days as i64 + 1;
    let mut moved = vec![0; days];
    for t in transactions.iter().filter(|t| t.account == account.id) {
        let day = usize::try_from(t.date.ordinal() - start).ok();
        if let Some(day) = day.and_then(|day| moved.get_mut(day)) {
            *day += t.amount;
        }
    }
    let mut running = account.balance;
    let mut out = vec![0; days];
    for (held, moved) in out.iter_mut().zip(moved).rev() {
        *held = running;
        running -= moved;
    }
    out
}

/// What `account` held after each of its transactions, by their ids, worked back from what it holds now.
/// `transactions` are newest first, as the ledger keeps them.
#[must_use]
pub fn after_each(account: &Account, transactions: &[Transaction]) -> Vec<(u32, Cents)> {
    let mut held = account.balance;
    let own = transactions.iter().filter(|t| t.account == account.id);
    own.map(|t| {
        let after = held;
        held -= t.amount;
        (t.id, after)
    })
    .collect()
}

/// What everything together was worth at the end of each of the last `days` days, oldest first.
#[must_use]
pub fn worth(accounts: &[Account], transactions: &[Transaction], today: Day, days: usize) -> Vec<Cents> {
    let mut out = vec![0; days];
    for account in accounts {
        for (total, held) in out.iter_mut().zip(history(account, transactions, today, days)) {
            *total += held;
        }
    }
    out
}

/// Adds `transaction` under an id of its own, and moves its account with it.
pub fn record(ledger: &mut Ledger, mut transaction: Transaction) {
    transaction.id = ledger.transactions.iter().map(|t| t.id).max().unwrap_or(0) + 1;
    shift(ledger, transaction.account, transaction.amount);
    ledger.transactions.push(transaction);
    newest_first(ledger);
}

/// Replaces the transaction with the same id, putting right both accounts if it moved between them.
pub fn amend(ledger: &mut Ledger, edited: Transaction) {
    let Some(index) = ledger.transactions.iter().position(|t| t.id == edited.id) else { return };
    let (account, amount) = (ledger.transactions[index].account, ledger.transactions[index].amount);
    shift(ledger, account, -amount);
    shift(ledger, edited.account, edited.amount);
    ledger.transactions[index] = edited;
    newest_first(ledger);
}

/// Takes a transaction away, and what it did to its account.
pub fn remove(ledger: &mut Ledger, id: u32) {
    let Some(index) = ledger.transactions.iter().position(|t| t.id == id) else { return };
    let gone = ledger.transactions.remove(index);
    shift(ledger, gone.account, -gone.amount);
}

fn shift(ledger: &mut Ledger, account: u32, by: Cents) {
    if let Some(account) = ledger.accounts.iter_mut().find(|a| a.id == account) {
        account.balance += by;
    }
}

fn newest_first(ledger: &mut Ledger) {
    ledger.transactions.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Category;

    const TODAY: Day = Day::new(2026, 12, 12);

    fn account(id: u32, kind: AccountKind, balance: Cents) -> Account {
        Account { id, name: format!("Account {id}"), kind, last4: String::new(), balance, tint: 0 }
    }

    fn payment(account: u32, amount: Cents, date: Day) -> Transaction {
        Transaction {
            id: 0,
            account,
            merchant: "Shop".into(),
            category: Category::Shopping,
            amount,
            date,
            note: String::new(),
            recurring: false,
            cleared: true,
        }
    }

    fn ledger() -> Ledger {
        Ledger {
            accounts: vec![account(1, AccountKind::Checking, 10_000), account(2, AccountKind::Credit, -4_000)],
            ..Ledger::default()
        }
    }

    fn balances(ledger: &Ledger) -> Vec<Cents> {
        ledger.accounts.iter().map(|a| a.balance).collect()
    }

    #[test]
    fn every_move_knows_what_it_left_behind() {
        let account = account(1, AccountKind::Checking, 10_000);
        let moves = [
            Transaction { id: 9, ..payment(1, -1_000, TODAY) },
            Transaction { id: 8, ..payment(2, -7_000, TODAY) },
            Transaction { id: 7, ..payment(1, 4_000, Day::new(2026, 12, 11)) },
        ];
        assert_eq!(after_each(&account, &moves), [(9, 10_000), (7, 11_000)], "another account's move is not counted");
    }

    #[test]
    fn the_worth_of_everything_ends_on_what_it_is_now() {
        let accounts = ledger().accounts;
        let moves = [payment(1, -1_000, TODAY), payment(2, -500, Day::new(2026, 12, 11))];
        assert_eq!(worth(&accounts, &moves, TODAY, 3), [7_500, 7_000, 6_000]);
        assert_eq!(worth(&[], &moves, TODAY, 2), [0, 0]);
    }

    #[test]
    fn what_is_owed_counts_against_the_total() {
        assert_eq!(total(&ledger().accounts), 6_000);
        assert_eq!(total(&[]), 0);
    }

    #[test]
    fn a_debt_is_a_debt_however_it_is_written() {
        assert_eq!(entered(AccountKind::Credit, 82_940, None), -82_940);
        assert_eq!(entered(AccountKind::Credit, -82_940, None), -82_940);
        assert_eq!(entered(AccountKind::Checking, -500, None), -500, "a current account can be overdrawn");
    }

    #[test]
    fn a_balance_nobody_touched_is_left_alone() {
        let in_credit = account(1, AccountKind::Credit, 2_000);
        assert_eq!(entered(AccountKind::Credit, 2_000, Some(&in_credit)), 2_000);
        assert_eq!(entered(AccountKind::Credit, 3_000, Some(&in_credit)), -3_000, "this one was typed");
        let savings = account(1, AccountKind::Savings, 2_000);
        assert_eq!(entered(AccountKind::Credit, 2_000, Some(&savings)), -2_000, "it has become a card");
    }

    #[test]
    fn every_change_can_be_undone_to_the_cent() {
        let mut l = ledger();
        record(&mut l, payment(1, -1_250, TODAY));
        assert_eq!(balances(&l), [8_750, -4_000]);
        let kept = l.transactions[0].clone();
        assert_eq!(kept.id, 1);

        amend(&mut l, Transaction { account: 2, amount: -2_000, ..kept });
        assert_eq!(balances(&l), [10_000, -6_000], "it left the first account and went to the second");

        remove(&mut l, 1);
        assert_eq!(balances(&l), balances(&ledger()));
        assert!(l.transactions.is_empty());
    }

    #[test]
    fn a_transaction_that_is_not_there_changes_nothing() {
        let mut l = ledger();
        amend(&mut l, Transaction { id: 9, ..payment(1, -1, TODAY) });
        remove(&mut l, 9);
        assert_eq!(l, ledger());
    }

    #[test]
    fn the_newest_is_first_whatever_order_they_were_added_in() {
        let mut l = ledger();
        for day in [5, 9, 1, 9] {
            record(&mut l, payment(1, -1, Day::new(2026, 12, day)));
        }
        let order: Vec<(u32, u32)> = l.transactions.iter().map(|t| (t.date.day, t.id)).collect();
        assert_eq!(order, [(9, 4), (9, 2), (5, 1), (1, 3)]);
    }

    #[test]
    fn a_history_is_worked_back_from_what_the_account_holds_now() {
        let held = account(1, AccountKind::Checking, 10_000);
        let moves = [
            payment(1, -1_000, TODAY),
            payment(1, 3_000, Day::new(2026, 12, 10)),
            payment(2, -9_999, TODAY),
            payment(1, -7_777, Day::new(2026, 11, 1)),
        ];
        assert_eq!(history(&held, &moves, TODAY, 4), [8_000, 11_000, 11_000, 10_000]);
        assert!(history(&held, &moves, TODAY, 0).is_empty());
    }
}
