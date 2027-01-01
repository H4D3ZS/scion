//! What is in an account, and what moving money does to it.
//!
//! A balance is kept with its account, and is what the account holds on [`Ledger::as_of`]. A transaction dated later is written
//! down and moves nothing until its day comes, which is what [`settle`] is for. Everything here that changes a transaction
//! keeps that true; nothing else may change a balance.

use crate::data::{Account, AccountKind, Category, Cents, Day, Ledger, Transaction};
use crate::recurrence;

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
/// `transactions` are newest first, as the ledger keeps them. After one that is still to come it is what the account will hold.
#[must_use]
pub fn after_each(account: &Account, transactions: &[Transaction], today: Day) -> Vec<(u32, Cents)> {
    let own = transactions.iter().filter(|t| t.account == account.id);
    let to_come: Cents = own.clone().filter(|t| t.date > today).map(|t| t.amount).sum();
    let mut held = account.balance + to_come;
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

/// Brings the balances to `today`: what has become due since [`Ledger::as_of`] has moved its account now. It goes back as well, for
/// a clock that was wrong.
pub fn settle(ledger: &mut Ledger, today: Day) {
    let before = std::mem::replace(&mut ledger.as_of, today);
    let (from, to, sign) = if before < today { (before, today, 1) } else { (today, before, -1) };
    for t in ledger.transactions.iter().filter(|t| t.date > from && t.date <= to) {
        if let Some(account) = ledger.accounts.iter_mut().find(|a| a.id == t.account) {
            account.balance += sign * t.amount;
        }
    }
}

/// Adds `transaction` under an id of its own, moves its account with it, and has its bill follow it. Says which id that is.
pub fn record(ledger: &mut Ledger, mut transaction: Transaction) -> u32 {
    transaction.id = next_id(ledger);
    recurrence::follow(ledger, None, &transaction);
    put(ledger, transaction.clone());
    newest_first(ledger);
    transaction.id
}

/// Replaces the transaction with the same id, putting right both accounts if it moved between them. The other half of a
/// transfer changes with it, and goes if this one is a transfer no longer.
pub fn amend(ledger: &mut Ledger, edited: Transaction) {
    let Some(before) = ledger.transactions.iter().find(|t| t.id == edited.id).cloned() else { return };
    if let Some(other) = other_half(ledger, edited.id) {
        let mirrored = take(ledger, other);
        if edited.category == Category::Transfer {
            let mirrored = mirrored.map(|other| Transaction {
                amount: -edited.amount,
                date: edited.date,
                note: edited.note.clone(),
                cleared: edited.cleared,
                ..other
            });
            mirrored.into_iter().for_each(|other| put(ledger, other));
        } else {
            ledger.transfers.retain(|pair| pair.0 != edited.id && pair.1 != edited.id);
        }
    }
    recurrence::follow(ledger, Some(&before), &edited);
    take(ledger, edited.id);
    put(ledger, edited);
    name_transfers(ledger);
    newest_first(ledger);
}

/// Puts a transaction into another category. The halves of a transfer and a correction are what they are.
pub fn recategorize(ledger: &mut Ledger, id: u32, category: Category) {
    if other_half(ledger, id).is_some() {
        return;
    }
    if let Some(t) = ledger.transactions.iter_mut().find(|t| t.id == id) {
        t.category = category;
    }
}

/// What was deleted, so that it can be put back as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removed {
    rows: Vec<Transaction>,
    pair: Option<(u32, u32)>,
}

/// Takes a transaction away, and what it did to its account. A transfer goes with both its halves.
pub fn remove(ledger: &mut Ledger, id: u32) -> Option<Removed> {
    let pair = ledger.transfers.iter().copied().find(|pair| pair.0 == id || pair.1 == id);
    let ids = pair.map_or_else(|| vec![id], |(from, to)| vec![from, to]);
    let rows: Vec<Transaction> = ids.into_iter().filter_map(|id| take(ledger, id)).collect();
    ledger.transfers.retain(|held| Some(*held) != pair);
    (!rows.is_empty()).then_some(Removed { rows, pair })
}

/// Puts back what [`remove`] took. The bills are left alone: nothing was paid that had not been paid before. Where something new
/// has taken its id since, it gets another one.
pub fn restore(ledger: &mut Ledger, mut removed: Removed) {
    if removed.rows.iter().any(|row| ledger.transactions.iter().any(|t| t.id == row.id)) {
        let free = next_id(ledger);
        for (row, id) in removed.rows.iter_mut().zip(free..) {
            row.id = id;
        }
        removed.pair = removed.pair.map(|_| (free, free + 1));
    }
    removed.rows.into_iter().for_each(|row| put(ledger, row));
    pair_up(ledger, removed.pair);
    newest_first(ledger);
}

/// Writes down which two rows a transfer is, in the order of their ids.
fn pair_up(ledger: &mut Ledger, pair: Option<(u32, u32)>) {
    ledger.transfers.extend(pair);
    ledger.transfers.sort_unstable();
}

/// Money that goes from one account of the owner to another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// Where it comes from.
    pub from: u32,
    /// Where it goes.
    pub to: u32,
    /// How much, and more than nothing.
    pub amount: Cents,
    /// When.
    pub date: Day,
    /// Whatever the owner wrote on it.
    pub note: String,
    /// Whether the owner has checked it off.
    pub cleared: bool,
}

/// The transfer that transaction `id` is one half of.
#[must_use]
pub fn transfer_of(ledger: &Ledger, id: u32) -> Option<Transfer> {
    let (from, to) = ledger.transfers.iter().find(|pair| pair.0 == id || pair.1 == id)?;
    let row = |id: &u32| ledger.transactions.iter().find(|t| t.id == *id);
    let (from, to) = (row(from)?, row(to)?);
    let Transaction { date, note, cleared, .. } = from.clone();
    Some(Transfer { from: from.account, to: to.account, amount: to.amount, date, note, cleared })
}

/// Writes both sides of `moved` down, in place of transaction `instead_of` where there is one. `None`, and nothing is changed, if
/// one of the accounts is not there, both are the same, or it is no amount.
pub fn transfer(ledger: &mut Ledger, instead_of: Option<u32>, moved: Transfer) -> Option<u32> {
    let is_there = |id| ledger.accounts.iter().any(|a| a.id == id);
    if moved.from == moved.to || moved.amount <= 0 || !is_there(moved.from) || !is_there(moved.to) {
        return None;
    }
    let before = instead_of.and_then(|id| remove(ledger, id));
    let free = next_id(ledger).max(instead_of.unwrap_or(0) + 1);
    let (out, into) = match before {
        Some(Removed { pair: Some(pair), .. }) => pair,
        _ => instead_of.map_or((free, free + 1), |id| (id, free)),
    };
    let row = |id, account, amount| Transaction {
        id,
        account,
        merchant: String::new(),
        category: Category::Transfer,
        amount,
        date: moved.date,
        note: moved.note.clone(),
        recurring: false,
        cleared: moved.cleared,
    };
    put(ledger, row(out, moved.from, -moved.amount));
    put(ledger, row(into, moved.to, moved.amount));
    pair_up(ledger, Some((out, into)));
    name_transfers(ledger);
    newest_first(ledger);
    Some(out)
}

/// Each half of a transfer says where the other one is, by the name that account has now.
pub fn name_transfers(ledger: &mut Ledger) {
    for (out, into) in ledger.transfers.clone() {
        let account_of = |ledger: &Ledger, id| ledger.transactions.iter().find(|t| t.id == id).map(|t| t.account);
        let name_of = |ledger: &Ledger, id| ledger.accounts.iter().find(|a| Some(a.id) == account_of(ledger, id)).map(|a| a.name.clone());
        let named = [(out, name_of(ledger, into).map(|to| format!("To {to}"))), (into, name_of(ledger, out).map(|from| format!("From {from}")))];
        for (id, name) in named {
            if let (Some(t), Some(name)) = (ledger.transactions.iter_mut().find(|t| t.id == id), name) {
                t.merchant = name;
            }
        }
    }
}

/// Adds `account`, or replaces the one with the same id, and says which id it has.
///
/// The balance it comes with is what it holds today. The difference to what the ledger says is written down as an adjustment of
/// today, so that a correction does not change what was held last month, and a new account does not say that it was always there.
pub fn keep_account(ledger: &mut Ledger, mut account: Account) -> u32 {
    let wanted = account.balance;
    let (held, line) = match ledger.accounts.iter_mut().find(|a| a.id == account.id) {
        Some(existing) => {
            account.balance = existing.balance;
            *existing = account.clone();
            (existing.balance, "Balance corrected")
        }
        None => {
            account.id = ledger.accounts.iter().map(|a| a.id).max().unwrap_or(0) + 1;
            account.balance = 0;
            ledger.accounts.push(account.clone());
            (0, "Opening balance")
        }
    };
    if wanted != held {
        let correction = Transaction {
            id: 0,
            account: account.id,
            merchant: line.into(),
            category: Category::Adjustment,
            amount: wanted - held,
            date: ledger.as_of,
            note: String::new(),
            recurring: false,
            cleared: true,
        };
        record(ledger, correction);
    }
    name_transfers(ledger);
    account.id
}

/// Deletes an account with everything that went through it. No other account changes: where money was moved to it or from it, the
/// other half stays as a correction, which is what it is without this one.
pub fn remove_account(ledger: &mut Ledger, id: u32) {
    if ledger.accounts.iter().all(|a| a.id != id) {
        return;
    }
    let own: Vec<u32> = ledger.transactions.iter().filter(|t| t.account == id).map(|t| t.id).collect();
    for row in &own {
        if let Some(other) = other_half(ledger, *row) {
            ledger.transactions.iter_mut().filter(|t| t.id == other).for_each(|t| t.category = Category::Adjustment);
            ledger.transfers.retain(|pair| pair.0 != *row && pair.1 != *row);
        }
    }
    ledger.transactions.retain(|t| t.account != id);
    ledger.accounts.retain(|a| a.id != id);
}

/// Puts an account in front of all the others, wherever they are listed.
pub fn put_first(ledger: &mut Ledger, id: u32) {
    ledger.accounts.sort_by_key(|a| a.id != id);
}

/// The other half of the transfer that transaction `id` is part of.
fn other_half(ledger: &Ledger, id: u32) -> Option<u32> {
    ledger.transfers.iter().find_map(|(from, to)| if *from == id { Some(*to) } else { (*to == id).then_some(*from) })
}

fn next_id(ledger: &Ledger) -> u32 {
    ledger.transactions.iter().map(|t| t.id).max().unwrap_or(0) + 1
}

/// Writes `transaction` down as it is, and moves its account if its day has come.
fn put(ledger: &mut Ledger, transaction: Transaction) {
    shift(ledger, &transaction, 1);
    ledger.transactions.push(transaction);
}

/// Takes out the transaction with this id, and what it did.
fn take(ledger: &mut Ledger, id: u32) -> Option<Transaction> {
    let index = ledger.transactions.iter().position(|t| t.id == id)?;
    let gone = ledger.transactions.remove(index);
    shift(ledger, &gone, -1);
    Some(gone)
}

fn shift(ledger: &mut Ledger, t: &Transaction, sign: Cents) {
    if t.date > ledger.as_of {
        return;
    }
    if let Some(account) = ledger.accounts.iter_mut().find(|a| a.id == t.account) {
        account.balance += sign * t.amount;
    }
}

fn newest_first(ledger: &mut Ledger) {
    ledger.transactions.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));
}

#[cfg(test)]
mod tests {
    use super::*;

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
            as_of: TODAY,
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
        assert_eq!(after_each(&account, &moves, TODAY), [(9, 10_000), (7, 11_000)], "another account's move is not counted");
        let planned = [Transaction { id: 10, ..payment(1, -2_500, Day::new(2026, 12, 20)) }, moves[0].clone()];
        assert_eq!(after_each(&account, &planned, TODAY), [(10, 7_500), (9, 10_000)], "what it will hold, and what it holds");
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

        let before = l.clone();
        let gone = remove(&mut l, 1).expect("it was there");
        assert_eq!(balances(&l), balances(&ledger()));
        assert!(l.transactions.is_empty());
        restore(&mut l, gone.clone());
        assert_eq!(l, before);
        // Something new has the id by the time it is taken back.
        remove(&mut l, 1);
        assert_eq!(record(&mut l, payment(1, -99, TODAY)), 1);
        restore(&mut l, gone);
        assert_eq!((l.transactions.len(), balances(&l)), (2, vec![9_901, -6_000]));
    }

    fn between(from: u32, to: u32, amount: Cents) -> Transfer {
        Transfer { from, to, amount, date: TODAY, note: String::new(), cleared: true }
    }

    #[test]
    fn a_transfer_is_written_on_both_accounts_and_stays_one_thing() {
        let mut l = ledger();
        let id = transfer(&mut l, None, between(1, 2, 3_000)).expect("a transfer");
        assert_eq!((balances(&l), total(&l.accounts)), (vec![7_000, -1_000], 6_000));
        let names: Vec<&str> = l.transactions.iter().map(|t| t.merchant.as_str()).collect();
        assert_eq!(names, ["From Account 1", "To Account 2"]);
        assert_eq!(transfer_of(&l, id), Some(between(1, 2, 3_000)));

        // Another amount, written on the half that came in.
        let into = l.transactions.iter().find(|t| t.amount > 0).cloned().expect("the other half");
        amend(&mut l, Transaction { amount: 5_000, ..into.clone() });
        assert_eq!(balances(&l), [5_000, 1_000]);
        assert_eq!(transfer(&mut l, Some(into.id), between(2, 1, 1_000)), Some(id), "the other way round, and still the same two");
        assert_eq!((balances(&l), l.transactions.len()), (vec![11_000, -5_000], 2));

        recategorize(&mut l, id, Category::Dining);
        assert_eq!(l.transactions.iter().filter(|t| t.category == Category::Transfer).count(), 2, "half a transfer is no lunch");
        remove(&mut l, into.id);
        assert_eq!(l, ledger(), "and it goes as one");
    }

    #[test]
    fn an_account_goes_with_what_went_through_it_and_no_other_one_changes() {
        let mut l = ledger();
        record(&mut l, payment(2, -700, TODAY));
        record(&mut l, payment(1, -100, TODAY));
        transfer(&mut l, None, between(1, 2, 3_000)).expect("a transfer");
        put_first(&mut l, 2);
        assert_eq!(balances(&l), [-1_700, 6_900], "the card is first");
        remove_account(&mut l, 2);
        assert_eq!((balances(&l), l.transactions.len(), l.transfers.len()), (vec![6_900], 2, 0));
        let left = l.transactions.iter().find(|t| t.amount == -3_000).expect("where the money went");
        assert_eq!((left.category, left.merchant.as_str()), (Category::Adjustment, "To Account 2"));
        let before = l.clone();
        remove_account(&mut l, 2);
        assert_eq!(l, before);
    }

    #[test]
    fn a_transfer_that_was_a_payment_after_all_leaves_one_row() {
        let mut l = ledger();
        let id = transfer(&mut l, None, between(1, 2, 3_000)).expect("a transfer");
        let out = l.transactions.iter().find(|t| t.id == id).cloned().expect("its first half");
        amend(&mut l, Transaction { category: Category::Dining, merchant: "Kettle".into(), ..out });
        assert_eq!((balances(&l), l.transactions.len(), l.transfers.len()), (vec![7_000, -4_000], 1, 0));
        // And back again.
        assert_eq!(transfer(&mut l, Some(id), between(1, 2, 3_000)), Some(id));
        assert_eq!((balances(&l), l.transactions.len()), (vec![7_000, -1_000], 2));
    }

    #[test]
    fn what_is_dated_later_moves_its_account_on_its_day() {
        let mut l = ledger();
        record(&mut l, payment(1, -3_000, Day::new(2026, 12, 20)));
        assert_eq!(balances(&l), [10_000, -4_000]);
        assert_eq!(history(&l.accounts[0], &l.transactions, TODAY, 2), [10_000, 10_000]);
        settle(&mut l, Day::new(2026, 12, 19));
        assert_eq!(balances(&l), [10_000, -4_000]);
        settle(&mut l, Day::new(2026, 12, 20));
        assert_eq!(balances(&l), [7_000, -4_000]);
        settle(&mut l, TODAY);
        assert_eq!(balances(&l), [10_000, -4_000], "a clock that was put back");
    }

    #[test]
    fn a_corrected_balance_leaves_the_past_alone_and_says_so() {
        let mut l = ledger();
        record(&mut l, payment(1, -1_000, TODAY));
        let past = |l: &Ledger| history(&l.accounts[0], &l.transactions, TODAY, 5)[..4].to_vec();
        let before = past(&l);
        let corrected = Account { balance: 12_345, name: "Main".into(), ..l.accounts[0].clone() };
        assert_eq!(keep_account(&mut l, corrected), 1);
        assert_eq!((l.accounts[0].balance, l.accounts[0].name.as_str()), (12_345, "Main"));
        assert_eq!(past(&l), before);
        let line = l.transactions.iter().find(|t| t.category == Category::Adjustment).expect("a line that says so");
        assert_eq!((line.amount, line.date, line.merchant.as_str()), (3_345, TODAY, "Balance corrected"));
        let id = keep_account(&mut l, account(0, AccountKind::Savings, 50_000));
        assert_eq!((id, l.accounts[2].balance), (3, 50_000));
        assert_eq!(history(&l.accounts[2], &l.transactions, TODAY, 2), [0, 50_000], "it was not in the ledger yesterday");
    }

    #[test]
    fn a_transaction_that_is_not_there_changes_nothing() {
        let mut l = ledger();
        amend(&mut l, Transaction { id: 9, ..payment(1, -1, TODAY) });
        assert_eq!(remove(&mut l, 9), None);
        assert_eq!(transfer(&mut l, None, between(1, 1, 500)), None, "from an account to itself");
        assert_eq!(transfer(&mut l, None, between(1, 9, 500)), None, "to an account that is not there");
        assert_eq!(transfer(&mut l, None, between(1, 2, 0)), None);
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
