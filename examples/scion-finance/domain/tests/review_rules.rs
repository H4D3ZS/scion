//! Cases that the authors of the rules did not write. Each states what a person expects.
use finance_domain::data::*;
use finance_domain::{balance, budget, money, recurrence, report};

fn d(y: i32, m: u32, day: u32) -> Day { Day::new(y, m, day) }
fn t(id: u32, account: u32, category: Category, amount: Cents, date: Day) -> Transaction {
    Transaction { id, account, merchant: "Shop".into(), category, amount, date, note: String::new(), recurring: false, cleared: true }
}

#[test]
fn a_refund_lowers_what_was_spent_on_its_category() {
    let all = [t(1, 1, Category::Shopping, -10_000, d(2026, 12, 2)), t(2, 1, Category::Shopping, 4_000, d(2026, 12, 5))];
    let m = d(2026, 12, 12);
    let got = (report::spent_on(&all, Category::Shopping, m), report::spent(&all, m), report::earned(&all, m), report::payees(&all, 5)[0].1);
    assert_eq!(got, (6_000, 6_000, 0, 6_000), "(spent on, spent, earned, paid to the shop)");
}
#[test]
fn a_payment_on_the_31st_repeats_on_the_31st() {
    let paid = Transaction { recurring: true, ..t(1, 1, Category::Housing, -100_000, d(2027, 1, 31)) };
    let bill = recurrence::begun_by(&paid);
    let march: Vec<u32> = (1..=31).filter(|n| recurrence::falls_on(&bill, d(2027, 3, *n))).collect();
    assert_eq!(march, [31], "rent paid on 31 January");
}
#[test]
fn a_months_saving_for_a_goal_gets_there() {
    let g = Goal { id: 1, name: "x".into(), symbol: "target".into(), target: 100_000, saved: 0, due: d(2027, 3, 1), tint: 0, contributions: vec![] };
    let a = g.a_month_from(d(2026, 12, 1)).unwrap();
    assert!(a * 3 >= 100_000, "{a} a month for three months is {} of 100000", a * 3);
}
#[test]
fn a_payment_dated_next_week_is_not_in_todays_balance() {
    let today = d(2026, 12, 12);
    let mut l = Ledger { accounts: vec![Account { id: 1, name: "A".into(), kind: AccountKind::Checking, last4: String::new(), balance: 10_000, tint: 0 }], ..Ledger::default() };
    balance::record(&mut l, t(0, 1, Category::Housing, -3_000, d(2026, 12, 20)));
    let line = balance::history(&l.accounts[0], &l.transactions, today, 3);
    assert_eq!((l.accounts[0].balance, line), (10_000, vec![10_000, 10_000, 10_000]));
}
#[test]
fn rent_paid_on_the_third_is_not_paid_ten_times_by_the_end() {
    let s = budget::Standing::of(150_000, 148_000, d(2026, 12, 3)).projected(d(2026, 12, 3));
    assert!(s.spent <= 200_000, "on course for {}", s.spent);
}
#[test]
fn what_people_type() {
    let got: Vec<_> = ["12,50", "1.800", "1e3", "12.345", "1 200", "$5"].iter().map(|s| money::parse(s)).collect();
    assert_eq!(got[0], Some(1_250), "a decimal comma");
}
#[test]
fn a_leap_day_bill_and_short_months() {
    let y = Recurring { id: 1, name: "b".into(), category: Category::Health, amount: -1, period: Period::Yearly, next: d(2028, 2, 29), paused: false };
    assert_eq!(recurrence::seen_from(&y, d(2028, 3, 1)).next, d(2029, 2, 28));
    assert_eq!(recurrence::seen_from(&y, d(2031, 3, 1)).next, d(2032, 2, 29));
    let q = Recurring { period: Period::Quarterly, next: d(2026, 11, 30), ..y };
    assert_eq!(recurrence::seen_from(&q, d(2026, 12, 31)).next, d(2027, 2, 28));
}
#[test]
fn the_seeded_years_add_up_on_awkward_days() {
    for today in [d(2026, 12, 31), d(2027, 1, 1), d(2027, 2, 28), d(2028, 2, 29), d(2027, 3, 31)] {
        for seed in 1..40 {
            let l = generate(today, seed);
            let by: Cents = report::by_category(&l.transactions, today).iter().map(|(_, a)| a).sum();
            assert_eq!(by, report::spent(&l.transactions, today));
            assert_eq!(report::running_total(&l.transactions, today).last().copied().unwrap(), by);
            let w = balance::worth(&l.accounts, &l.transactions, today, 40);
            assert_eq!(*w.last().unwrap(), balance::total(&l.accounts));
            let moved: Cents = l.transactions.iter().filter(|t| t.date.ordinal() > today.ordinal() - 39).map(|t| t.amount).sum();
            assert_eq!(w[39] - w[0], moved);
        }
    }
}
