//! When something comes round, whether it has been paid, and what it costs a month.
//!
//! A bill keeps one day it was due on, and every other day is counted from there. Whether it has been paid is not written down
//! either: a transaction that repeats, to the same name, pays the time it is nearest to.

use crate::data::{Cents, Day, Ledger, Period, Recurring, Transaction};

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

/// The bill that a payment begins when it repeats: every month from there, on the same day. The payment itself is the first
/// time, and has been paid.
#[must_use]
pub fn begun_by(payment: &Transaction) -> Recurring {
    let Transaction { merchant, category, amount, date, .. } = payment;
    Recurring { id: 0, name: merchant.clone(), category: *category, amount: *amount, period: Period::Monthly, next: *date, paused: false }
}

/// What a payment that repeats does to the bills: it begins one, and one that is there takes on what was paid last.
///
/// `before` is what the payment was, where it was there already. A bill that has been deleted stays deleted: only a payment
/// that begins to repeat begins a bill.
pub fn follow(ledger: &mut Ledger, before: Option<&Transaction>, payment: &Transaction) {
    if !payment.recurring {
        return;
    }
    let before = before.filter(|before| before.recurring);
    // Another name on it is the same bill under another name, unless there is one of that name.
    if let Some(before) = before
        && ledger.recurring.iter().all(|bill| bill.name != payment.merchant)
        && let Some(bill) = ledger.recurring.iter_mut().find(|bill| bill.name == before.merchant)
    {
        bill.name.clone_from(&payment.merchant);
    }
    let is_last = ledger.transactions.iter().all(|t| !pays(t, &payment.merchant) || t.id == payment.id || t.date <= payment.date);
    match ledger.recurring.iter_mut().find(|bill| bill.name == payment.merchant) {
        Some(bill) if is_last && before.is_none_or(|before| before.amount != payment.amount) => bill.amount = payment.amount,
        Some(_) => {}
        None if before.is_none() => {
            let id = ledger.recurring.iter().map(|bill| bill.id).max().unwrap_or(0) + 1;
            ledger.recurring.push(Recurring { id, ..begun_by(payment) });
        }
        None => {}
    }
}

/// Whether `t` is a payment of the bill called `name`.
fn pays(t: &Transaction, name: &str) -> bool {
    t.recurring && t.merchant == name
}

/// The time that a payment on `date` is for: the one it is nearest to, early or late.
fn time_paid(item: &Recurring, date: Day) -> Option<Day> {
    let item = Recurring { paused: false, ..item.clone() };
    let reach = i64::from(item.period.days() / 2);
    let at = |by: i64| Some(Day::from_ordinal(date.ordinal() + by)).filter(|day| falls_on(&item, *day));
    (0..=reach).find_map(|by| at(by).or_else(|| at(-by)))
}

/// The days from `from` on, `days` of them, on which `item` is due and has not been paid.
#[must_use]
pub fn unpaid(item: &Recurring, transactions: &[Transaction], from: Day, days: u32) -> Vec<Day> {
    let due: Vec<Day> = (0..days).map(|by| from.plus_days(by)).filter(|day| falls_on(item, *day)).collect();
    if due.is_empty() {
        return due;
    }
    let paid: Vec<Day> = transactions.iter().filter(|t| pays(t, &item.name)).filter_map(|t| time_paid(item, t.date)).collect();
    due.into_iter().filter(|day| !paid.contains(day)).collect()
}

/// For how many days a bill that was missed is asked about, and never for more than half the time between two of them.
const LATE: u32 = 14;

/// `item` with the next day that it is due and has not been paid. That can be a day that has gone by: nothing is paid by itself,
/// so a bill that was missed is late, and not a month away. A paused one has the day it would come round.
#[must_use]
pub fn next_unpaid(item: &Recurring, transactions: &[Transaction], today: Day) -> Recurring {
    let running = Recurring { paused: false, ..item.clone() };
    let late = if item.paused { 0 } else { LATE.min(item.period.days() / 2) };
    // Two years and a little: the longest period twice, for one that was paid ahead.
    let next = unpaid(&running, transactions, Day::from_ordinal(today.ordinal() - i64::from(late)), 2 * 366 + 1).first().copied();
    Recurring { next: next.unwrap_or_else(|| seen_from(item, today).next), ..item.clone() }
}

/// Writes down that the next time of bill `id` is paid, and says on which day: today, or the day it is due where today would count
/// for another time. It goes through the account that the last one went through.
pub fn pay(ledger: &mut Ledger, id: u32, today: Day) -> Option<Day> {
    let bill = ledger.recurring.iter().find(|bill| bill.id == id)?.clone();
    let due = next_unpaid(&bill, &ledger.transactions, today).next;
    let date = if time_paid(&bill, today) == Some(due) { today } else { due };
    let last = ledger.transactions.iter().filter(|t| pays(t, &bill.name)).find(|t| ledger.accounts.iter().any(|a| a.id == t.account));
    let account = last.map(|t| t.account).or_else(|| ledger.accounts.first().map(|a| a.id))?;
    let Recurring { name, category, amount, .. } = bill;
    let payment =
        Transaction { id: 0, account, merchant: name, category, amount, date, note: String::new(), recurring: true, cleared: date <= today };
    crate::balance::record(ledger, payment);
    Some(date)
}

/// Everything in `items` that is due on `day` and has not been paid.
#[must_use]
pub fn due_on(items: &[Recurring], transactions: &[Transaction], day: Day) -> Vec<Recurring> {
    items.iter().filter(|item| !unpaid(item, transactions, day, 1).is_empty()).cloned().collect()
}

/// How many bills are being paid, and what they come to in a month. Income comes round as well, and
/// is not a commitment.
#[must_use]
pub fn commitments(items: &[Recurring]) -> (usize, Cents) {
    let paid = items.iter().filter(|item| item.amount < 0 && !item.paused);
    paid.fold((0, 0), |(count, total), item| (count + 1, total + item.monthly_cost()))
}

/// What is due in the `days` days from `today` on, and what is late, unless it is paused: each bill with the next day it is due, and
/// each payment that is written down for a later day. Soonest first.
#[must_use]
pub fn upcoming(ledger: &Ledger, today: Day, days: u32) -> Vec<Recurring> {
    let limit = today.plus_days(days);
    let bills = ledger.recurring.iter().filter(|item| !item.paused).map(|item| next_unpaid(item, &ledger.transactions, today));
    let written = ledger.transactions.iter().filter(|t| t.date > today && t.category != crate::data::Category::Transfer).map(begun_by);
    let mut due: Vec<Recurring> = bills.chain(written).filter(|item| item.next <= limit).collect();
    due.sort_by_key(|item| item.next);
    due
}

/// The days of `month` that something is due on.
#[must_use]
pub fn days_due(items: &[Recurring], transactions: &[Transaction], month: Day) -> Vec<u32> {
    let first = month.first_of_month();
    let mut days: Vec<u32> = items.iter().flat_map(|item| unpaid(item, transactions, first, month.last_of_month().day)).map(|day| day.day).collect();
    days.sort_unstable();
    days.dedup();
    days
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
        let late = Ledger { recurring: vec![bill(-900, Period::Monthly, Day::new(2026, 12, 12))], ..Ledger::default() };
        assert_eq!(upcoming(&late, today, 21)[0].next, Day::new(2027, 3, 12));
        assert!(upcoming(&late, today, 1).is_empty());
    }

    fn paid(date: Day, amount: Cents) -> Transaction {
        Transaction { id: 0, account: 1, merchant: "Bill".into(), category: Category::Utilities, amount, date, note: String::new(), recurring: true, cleared: true }
    }

    #[test]
    fn a_payment_that_repeats_begins_a_bill_on_the_same_day_of_every_month() {
        let last = paid(Day::new(2027, 1, 31), -1_500);
        let begun = begun_by(&last);
        assert_eq!((begun.name.as_str(), begun.amount, begun.period), ("Bill", -1_500, Period::Monthly));
        let next = |today| next_unpaid(&begun, std::slice::from_ref(&last), today).next;
        assert_eq!(next(Day::new(2027, 1, 31)), Day::new(2027, 2, 28), "what began it has been paid");
        assert_eq!(next(Day::new(2027, 3, 1)), Day::new(2027, 2, 28), "a day late, and not a month away");
        assert_eq!(next(Day::new(2027, 3, 20)), Day::new(2027, 3, 31), "February did not move it for good");
    }

    #[test]
    fn a_time_that_was_paid_is_not_due_whether_early_or_late() {
        let rent = bill(-900, Period::Monthly, Day::new(2027, 1, 3));
        let due = |moves: &[Transaction]| unpaid(&rent, moves, Day::new(2027, 1, 1), 90);
        let (jan, feb, mar) = (Day::new(2027, 1, 3), Day::new(2027, 2, 3), Day::new(2027, 3, 3));
        assert_eq!(due(&[]), [jan, feb, mar]);
        assert_eq!(due(&[paid(Day::new(2027, 2, 1), -900)]), [jan, mar], "two days early");
        assert_eq!(due(&[paid(Day::new(2027, 2, 9), -950)]), [jan, mar], "six days late, and dearer");
        assert_eq!(due(&[Transaction { recurring: false, ..paid(feb, -900) }]), [jan, feb, mar], "a purchase at the same place is not the bill");
        let weekly = bill(-10, Period::Weekly, Day::new(2027, 1, 4));
        assert_eq!(unpaid(&weekly, &[paid(Day::new(2027, 1, 12), -10)], Day::new(2027, 1, 1), 20), [Day::new(2027, 1, 4), Day::new(2027, 1, 18)]);
    }

    #[test]
    fn a_bill_follows_what_was_paid_last_and_comes_back_for_nobody() {
        let mut ledger = Ledger::default();
        follow(&mut ledger, None, &paid(Day::new(2027, 1, 3), -900));
        ledger.transactions.push(paid(Day::new(2027, 1, 3), -900));
        assert_eq!((ledger.recurring.len(), ledger.recurring[0].id, ledger.recurring[0].amount), (1, 1, -900));
        let newer = Transaction { id: 2, ..paid(Day::new(2027, 2, 3), -950) };
        follow(&mut ledger, None, &newer);
        assert_eq!(ledger.recurring[0].amount, -950);
        ledger.transactions.push(newer.clone());
        let old = Transaction { id: 3, ..paid(Day::new(2026, 12, 3), -100) };
        follow(&mut ledger, None, &old);
        assert_eq!(ledger.recurring[0].amount, -950, "an old one that is written down late says nothing about the next one");
        follow(&mut ledger, Some(&newer), &Transaction { merchant: "New name".into(), ..newer.clone() });
        assert_eq!((ledger.recurring.len(), ledger.recurring[0].name.as_str()), (1, "New name"));

        ledger.recurring.clear();
        follow(&mut ledger, Some(&newer), &Transaction { cleared: false, ..newer.clone() });
        assert!(ledger.recurring.is_empty(), "it was deleted, and a tick on an old payment is no wish to have it back");
        follow(&mut ledger, Some(&Transaction { recurring: false, ..newer.clone() }), &newer);
        assert_eq!(ledger.recurring.len(), 1, "that is one");
    }

    #[test]
    fn a_bill_is_paid_when_its_owner_says_so() {
        let account = |id| crate::data::Account { id, name: String::new(), kind: crate::data::AccountKind::Checking, last4: String::new(), balance: 0, tint: 0 };
        let today = Day::new(2027, 1, 10);
        let with = |next| Ledger {
            accounts: vec![account(1), account(2)],
            recurring: vec![bill(-900, Period::Monthly, next)],
            transactions: vec![Transaction { account: 2, ..paid(Day::new(2026, 11, 8), -900) }],
            as_of: today,
            ..Ledger::default()
        };
        // Late, due soon, and so far ahead that today would count for the time before it.
        for (due, on) in [(Day::new(2027, 1, 7), today), (Day::new(2027, 1, 14), today), (Day::new(2027, 1, 30), Day::new(2027, 1, 30))] {
            let mut ledger = with(due);
            assert_eq!(pay(&mut ledger, 1, today), Some(on), "{due:?}");
            assert_eq!(next_unpaid(&ledger.recurring[0], &ledger.transactions, today).next.month, 2, "{due:?} is still due");
            assert_eq!(ledger.accounts[1].balance, if on > today { 0 } else { -900 }, "from the account it always goes from");
        }
        assert_eq!(pay(&mut with(today), 9, today), None);
        assert_eq!(pay(&mut Ledger { accounts: Vec::new(), transactions: Vec::new(), ..with(today) }, 1, today), None, "from no account");
    }

    #[test]
    fn what_is_written_down_for_later_is_coming_up() {
        let today = Day::new(2027, 1, 10);
        let ledger = Ledger {
            recurring: vec![bill(-900, Period::Monthly, Day::new(2027, 1, 20))],
            transactions: vec![Transaction { merchant: "Dentist".into(), recurring: false, ..paid(Day::new(2027, 1, 15), -80) }, paid(today, -900)],
            ..Ledger::default()
        };
        let due: Vec<(String, u32)> = upcoming(&ledger, today, 60).into_iter().map(|item| (item.name, item.next.month * 100 + item.next.day)).collect();
        assert_eq!(due, [("Dentist".to_string(), 115), ("Bill".to_string(), 220)], "January's was paid ten days early");
    }

    #[test]
    fn a_paused_bill_never_comes_round() {
        let paused = Recurring { paused: true, ..bill(-900, Period::Weekly, Day::new(2026, 12, 14)) };
        assert!(days(&paused, 2026, 12).is_empty());
        assert!(due_on(&[paused], &[], Day::new(2026, 12, 14)).is_empty());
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
