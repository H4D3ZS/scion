//! What is always true of a ledger, whatever its owner does with it.
//!
//! 1. What everything is worth changes by what came in less what went out. The one exception is an adjustment, and it is a line
//!    in the ledger that says so.
//! 2. A transfer changes no total: not the worth, not what was spent, not what was earned.
//! 3. A refund lowers what was spent on its category, and is not earned.
//! 4. What is shown in two places is one number: the ring, the list under it, the line that runs up to it, the bars.
//! 5. What is dated tomorrow changes nothing today, and does on its day.
//! 6. What is deleted is gone, and what is put back is as it was.
//! 7. A correction does not change what was held yesterday.
//! 8. A bill that is paid is not due, and what it cost has gone out of one account.
//! 9. An account that is deleted takes what it held out of the worth, and changes no other one.
//! 10. It does not matter on how many days the ledger was looked at in between.
//!
//! They are tried on ledgers and on changes that are made up, from a number each: a failure says which number, and that number
//! always makes the same one. That closing and opening changes nothing is tried in the application, which has the disk.

use finance_domain::balance::{self, Transfer};
use finance_domain::budget::{Standing, worst_first};
use finance_domain::data::*;
use finance_domain::{alerts, recurrence, report};

const TODAY: Day = Day::new(2027, 1, 14);

/// How many ledgers, and how many things are done to each.
const LEDGERS: u64 = 60;
const CHANGES: usize = 40;

struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % sides
    }

    fn is(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }

    fn of<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len() as u64) as usize].clone()
    }

    fn amount(&mut self) -> Cents {
        1 + self.below(90_000) as Cents
    }

    /// From three months back to six weeks ahead.
    fn day(&mut self, today: Day) -> Day {
        Day::from_ordinal(today.ordinal() - 90 + self.below(132) as i64)
    }

    fn payment(&mut self, ledger: &Ledger, today: Day) -> Transaction {
        let category = if self.is(6) { Category::Income } else { self.of(&Category::SPENDING) };
        let comes_in = category == Category::Income || self.is(5);
        let amount = self.amount();
        let accounts: Vec<u32> = ledger.accounts.iter().map(|a| a.id).collect();
        Transaction {
            id: 0,
            account: self.of(&accounts),
            merchant: self.of(&["Harbour Lofts", "Kettle & Co", "Metro Card", "Bäckerei", "Work"]).to_string(),
            category,
            amount: if comes_in { amount } else { -amount },
            date: self.day(today),
            note: String::new(),
            recurring: self.is(5),
            cleared: self.is(2),
        }
    }
}

/// Everything a screen says about today.
#[derive(Clone, Debug, PartialEq)]
struct Figures {
    balances: Vec<(u32, Cents)>,
    worth: Vec<Cents>,
    spent: Cents,
    earned: Cents,
    by_category: Vec<(Category, Cents)>,
    line: Vec<Cents>,
    flow: Vec<(Day, Cents, Cents)>,
    budgets: Vec<(u32, Cents, Cents, i64)>,
}

fn figures(l: &Ledger, today: Day) -> Figures {
    Figures {
        balances: l.accounts.iter().map(|a| (a.id, a.balance)).collect(),
        worth: balance::worth(&l.accounts, &l.transactions, today, 90),
        spent: report::spent(&l.transactions, today),
        earned: report::earned(&l.transactions, today),
        by_category: report::by_category(&l.transactions, today),
        line: report::running_total(&l.transactions, today),
        flow: report::cash_flow(&l.transactions, today, 4),
        budgets: worst_first(l, today).iter().map(|(b, at)| (b.id, at.cap, at.spent, at.percent())).collect(),
    }
}

/// What has to hold of any ledger at any time.
fn holds(l: &Ledger, today: Day) {
    let now = figures(l, today);
    // 1. Day by day, the line of the worth moves by what the ledger has written down for that day.
    assert_eq!(now.worth.last().copied(), Some(balance::total(&l.accounts)), "the line ends on the figure over it");
    for (index, pair) in now.worth.windows(2).enumerate() {
        let day = Day::from_ordinal(today.ordinal() - 88 + index as i64);
        let of = |what: fn(&Transaction) -> Cents| -> Cents { l.transactions.iter().filter(|t| t.date == day).map(what).sum() };
        let corrected = of(|t| if t.category == Category::Adjustment { t.amount } else { 0 });
        assert_eq!(pair[1] - pair[0], of(Transaction::earned) - of(Transaction::spent) + corrected, "{day:?}");
    }
    // 2. Both halves of a transfer are there, on the same day, and come to nothing.
    for (out, into) in &l.transfers {
        let row = |id: &u32| l.transactions.iter().find(|t| t.id == *id).expect("half a transfer is missing");
        let (out, into) = (row(out), row(into));
        assert_eq!((out.amount + into.amount, out.date, out.category, into.category), (0, into.date, Category::Transfer, Category::Transfer));
        assert!(out.amount < 0 && out.account != into.account);
    }
    assert_eq!(l.transactions.iter().filter(|t| t.category == Category::Transfer).count(), 2 * l.transfers.len(), "a transfer with one side");
    // 4. One number.
    let listed: Cents = now.by_category.iter().map(|(_, spent)| spent).sum();
    assert_eq!((listed, now.line.last().copied()), (now.spent, Some(now.spent)));
    assert_eq!(now.flow.last().map(|(_, earned, spent)| (*earned, *spent)), Some((now.earned, now.spent)));
    for (budget, at) in worst_first(l, today) {
        assert_eq!(at.spent, report::spent_on(&l.transactions, budget.category, today));
        assert_eq!(at, Standing::today(&budget, l, today));
    }
    for account in &l.accounts {
        let after = balance::after_each(account, &l.transactions, today);
        let newest = l.transactions.iter().find(|t| t.account == account.id && t.date <= today);
        if let Some(newest) = newest {
            assert_eq!(after.iter().find(|(id, _)| *id == newest.id).map(|(_, held)| *held), Some(account.balance));
        }
    }
    // 5. Without everything that is still to come, today looks the same. A bill that began with it, and what is known to be
    // coming, are about tomorrow.
    let mut without = l.clone();
    without.transactions.retain(|t| t.date <= today);
    assert_eq!(figures(&without, today), now, "tomorrow is in a figure of today");
    let mut ids: Vec<u32> = l.transactions.iter().map(|t| t.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), l.transactions.len(), "two have one id");
    assert!(l.transactions.windows(2).all(|pair| pair[0].date >= pair[1].date), "newest first");
}

/// One thing that an owner does. What it promises is held against the ledger before it.
fn change(l: &mut Ledger, dice: &mut Dice, today: &mut Day) -> &'static str {
    let before = l.clone();
    let (was, worth) = (figures(l, *today), balance::total(&l.accounts));
    let some = |dice: &mut Dice, l: &Ledger| dice.of(&l.transactions);
    match dice.below(12) {
        0 | 1 => {
            let written = dice.payment(l, *today);
            let (is_past, is_refund) = (written.date <= *today, written.amount > 0 && written.category.is_spending());
            let spent = |l: &Ledger| report::spent_on(&l.transactions, written.category, written.date);
            let (spent_before, earned) = (spent(l), report::earned(&l.transactions, written.date));
            let id = balance::record(l, written.clone());
            if is_refund {
                assert_eq!(spent(l), spent_before - written.amount, "a refund lowers what was spent");
                assert_eq!(report::earned(&l.transactions, written.date), earned, "and is not earned");
            }
            assert_eq!(balance::total(&l.accounts) - worth, if is_past { written.amount } else { 0 });
            if !is_past {
                assert_eq!(figures(l, *today), was, "it is dated later");
            }
            // 6. Gone, as if it had never been.
            let mut without = l.clone();
            balance::remove(&mut without, id).expect("it is there");
            assert_eq!((&without.transactions, figures(&without, *today)), (&before.transactions, was));
            "a payment"
        }
        2 => {
            let edited = some(dice, l);
            if edited.category == Category::Adjustment {
                return "nothing";
            }
            let fresh = dice.payment(l, *today);
            let kept = l.transfers.iter().any(|pair| pair.0 == edited.id || pair.1 == edited.id) && dice.is(2);
            let edited = if kept { Transaction { cleared: !edited.cleared, note: "x".into(), ..edited } } else { Transaction { id: edited.id, ..fresh } };
            balance::amend(l, edited);
            "an edit"
        }
        3 => {
            let gone = some(dice, l).id;
            let removed = balance::remove(l, gone).expect("it is there");
            assert!(l.transactions.iter().all(|t| t.id != gone));
            holds(l, *today);
            if dice.is(2) {
                balance::restore(l, removed);
                assert_eq!(*l, before, "it was put back as it was");
            }
            "a deletion"
        }
        4 | 5 => {
            let accounts: Vec<u32> = l.accounts.iter().map(|a| a.id).collect();
            let (from, to) = (dice.of(&accounts), dice.of(&accounts));
            let moved = Transfer { from, to, amount: dice.amount(), date: dice.day(*today), note: String::new(), cleared: true };
            // A new one, or one that is there already and is written again.
            let instead_of = dice.is(3).then(|| l.transfers.first().map(|pair| pair.0)).flatten();
            let done = balance::transfer(l, instead_of, moved);
            assert_eq!(done.is_some(), from != to);
            let is = figures(l, *today);
            assert_eq!(
                (is.worth, is.spent, is.earned, is.by_category, is.flow, is.budgets),
                (was.worth, was.spent, was.earned, was.by_category, was.flow, was.budgets),
                "a transfer changed a total"
            );
            "a transfer"
        }
        6 => {
            let held = dice.of(&l.accounts);
            let is_new = dice.is(4);
            let wanted = Account { id: if is_new { 0 } else { held.id }, balance: dice.amount() - 45_000, ..held.clone() };
            balance::keep_account(l, wanted.clone());
            let by = if is_new { wanted.balance } else { wanted.balance - held.balance };
            let lines: Cents = l.transactions.iter().filter(|t| !before.transactions.contains(t)).map(|t| t.amount).sum();
            assert_eq!((balance::total(&l.accounts) - worth, lines), (by, by), "what was corrected is a line of the ledger");
            let is = figures(l, *today);
            assert_eq!(is.worth[..89], was.worth[..89], "7. yesterday was changed");
            assert_eq!((is.spent, is.earned), (was.spent, was.earned));
            "a correction"
        }
        7 => {
            let to = dice.of(&Category::SPENDING);
            let id = some(dice, l);
            if id.category != Category::Adjustment {
                balance::recategorize(l, id.id, to);
                assert_eq!(figures(l, *today).worth, was.worth, "another category moves no money");
            }
            "a category"
        }
        8 => {
            let bill = dice.of(&l.recurring);
            let due = recurrence::next_unpaid(&bill, &l.transactions, *today).next;
            if bill.paused {
                return "nothing";
            }
            let on = recurrence::pay(l, bill.id, *today).expect("there is an account");
            let next = recurrence::next_unpaid(&bill, &l.transactions, *today).next;
            assert!(next > due, "8. paid on {on:?} for {due:?}, and due on {next:?}");
            assert_eq!(balance::total(&l.accounts) - worth, if on <= *today { bill.amount } else { 0 }, "8.");
            "a bill"
        }
        9 => {
            if l.accounts.len() < 3 {
                return "nothing";
            }
            let gone = dice.of(&l.accounts);
            balance::remove_account(l, gone.id);
            let others: Vec<(u32, Cents)> = was.balances.iter().copied().filter(|(id, _)| *id != gone.id).collect();
            assert_eq!(figures(l, *today).balances, others, "9.");
            assert_eq!(balance::total(&l.accounts), worth - gone.balance, "9.");
            "an account"
        }
        10 => {
            // 10. A week on: every day looked at, or none of them.
            let mut at_once = l.clone();
            let later = today.plus_days(1 + dice.below(20) as u32);
            for day in today.ordinal() + 1..=later.ordinal() {
                balance::settle(l, Day::from_ordinal(day));
            }
            balance::settle(&mut at_once, later);
            assert_eq!(*l, at_once);
            balance::settle(&mut at_once, *today);
            assert_eq!(at_once, before, "there and back");
            *today = later;
            "days"
        }
        _ => {
            alerts::refresh(l, *today, alerts::day_and_month);
            let once = l.clone();
            alerts::refresh(l, *today, alerts::day_and_month);
            assert_eq!(*l, once, "nothing happened, and there is news");
            for (budget, at) in worst_first(l, *today).iter().filter(|(_, at)| at.percent() > 100) {
                let says = format!("{}% past", at.percent() - 100);
                assert!(l.alerts.iter().any(|a| a.title.starts_with(budget.category.label()) && a.body.contains(&says)), "4. the alert and the page: {says}");
            }
            "a look at the alerts"
        }
    }
}

#[test]
fn they_hold_whatever_is_done() {
    for seed in 1..=LEDGERS {
        let mut dice = Dice(seed);
        let mut today = TODAY;
        let mut ledger = generate(today, seed);
        for budget in &mut ledger.budgets {
            budget.carry_over = dice.is(2);
            budget.period = dice.of(&Period::ALL);
        }
        holds(&ledger, today);
        for step in 0..CHANGES {
            let mut next = ledger.clone();
            let mut then = today;
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let what = change(&mut next, &mut dice, &mut then);
                holds(&next, then);
                what
            }));
            assert!(done.is_ok(), "ledger {seed}, step {step}: the message over this one says what does not hold");
            (ledger, today) = (next, then);
        }
    }
}

/// A bill is due or it is paid, and never both.
#[test]
fn a_time_that_was_paid_is_never_due_again() {
    for seed in 1..=LEDGERS {
        let mut dice = Dice(seed);
        let first = Day::from_ordinal(TODAY.ordinal() - dice.below(400) as i64);
        let period = dice.of(&Period::ALL);
        let bill = Recurring { id: 1, name: "Bill".into(), category: Category::Health, amount: -900, period, next: first, paused: false };
        let days = 3 * period.days() + 40;
        let due = recurrence::unpaid(&bill, &[], TODAY, days);
        assert!(!due.is_empty());
        let day = dice.of(&due);
        let paid = Transaction { merchant: "Bill".into(), recurring: true, date: day, ..dice.payment(&generate(TODAY, 1), TODAY) };
        let left = recurrence::unpaid(&bill, &[paid], TODAY, days);
        assert_eq!(left, due.iter().copied().filter(|other| *other != day).collect::<Vec<_>>(), "{period:?} from {first:?}, paid on {day:?}");
    }
}
