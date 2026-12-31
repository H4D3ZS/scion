//! How a budget is doing.
//!
//! A budget is set for a week, a month, a quarter or a year, and every screen shows one month. So
//! there is one conversion, [`monthly_cap`], and one comparison, [`Standing::of`]. Nothing compares
//! spending against [`Budget::limit`] itself: that is how a card once said "fine" and "over" at once.

use crate::data::{Budget, Cents, Day, Ledger, Transaction};
use crate::{recurrence, report};

/// How far past an even pace a budget may be before it is worth a warning.
const LENIENCY: f32 = 0.1;

/// From which day on a month says something about the rest of it. A few days are one shopping trip, and not a habit.
const TELLING: u32 = 7;

/// What `budget` allows in the month it is shown in.
#[must_use]
pub const fn monthly_cap(budget: &Budget) -> Cents {
    budget.period.per_month(budget.limit)
}

/// What last month left of `budget`, where that is carried over. Nothing is taken off for a month that went over, and nothing is
/// left by a month from before the ledger began.
#[must_use]
pub fn carried(budget: &Budget, transactions: &[Transaction], today: Day) -> Cents {
    let before = today.months_ago(1).last_of_month();
    // Money that only moved between accounts, or set a balance right, is no month that was lived through.
    let is_of_a_month = |t: &Transaction| t.date <= before && (t.category.is_spending() || t.earned() != 0);
    if !budget.carry_over || !transactions.iter().any(is_of_a_month) {
        return 0;
    }
    (monthly_cap(budget) - report::spent_on(transactions, budget.category, before)).max(0)
}

/// How a month's spending stands against what the month allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Standing {
    /// What the month allows, with what was carried over.
    pub cap: Cents,
    /// How much of that was left by the month before.
    pub carried: Cents,
    /// What has been spent of it.
    pub spent: Cents,
    /// How much of that went to bills. They come once, and not faster for having come already.
    pub bills: Cents,
    /// What is still to come this month and is known: bills that are due, and what is written down for a later day.
    pub to_come: Cents,
    /// How much of the month has gone, 0.0 to 1.0.
    pub expected: f32,
}

/// Which of the three things a budget can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Inside the limit, and no faster than the month.
    Fine,
    /// Inside the limit, and ahead of the month.
    Fast,
    /// Past the limit.
    Over,
}

impl Standing {
    /// Where `spent` stands against `cap` on `today`.
    #[must_use]
    pub fn of(cap: Cents, spent: Cents, today: Day) -> Self {
        let days = Day::days_in_month(today.year, today.month);
        Self { cap, carried: 0, spent, bills: 0, to_come: 0, expected: (today.day as f32 / days as f32).clamp(0.0, 1.0) }
    }

    /// How `budget` stands today.
    #[must_use]
    pub fn today(budget: &Budget, ledger: &Ledger, today: Day) -> Self {
        let carried = carried(budget, &ledger.transactions, today);
        let spent = report::spent_on(&ledger.transactions, budget.category, today);
        let this_month = |t: &&Transaction| t.category == budget.category && t.date.same_month(today);
        let own = ledger.transactions.iter().filter(this_month);
        let bills = own.clone().filter(|t| t.recurring && t.date <= today).map(Transaction::spent).sum();
        let written: Cents = own.filter(|t| t.date > today).map(Transaction::spent).sum();
        let days_left = today.last_of_month().day - today.day + 1;
        let due = ledger.recurring.iter().filter(|bill| bill.category == budget.category);
        let due: Cents = due.map(|bill| recurrence::unpaid(bill, &ledger.transactions, today, days_left).len() as Cents * -bill.amount).sum();
        Self { carried, bills, to_come: written + due, ..Self::of(monthly_cap(budget) + carried, spent, today) }
    }

    /// Spent over allowed, in whole percent, rounded: the figure that is written down, wherever it is.
    #[must_use]
    pub fn percent(&self) -> i64 {
        (f64::from(self.ratio()) * 100.0).round() as i64
    }

    /// Spent over allowed, uncapped, so 1.3 is 30% over.
    #[must_use]
    pub fn ratio(&self) -> f32 {
        if self.cap <= 0 { 0.0 } else { self.spent as f32 / self.cap as f32 }
    }

    /// What is left of the month's allowance. Negative once it is passed.
    #[must_use]
    pub const fn left(&self) -> Cents {
        self.cap - self.spent
    }

    /// Whether the limit has been passed. Spending all of it exactly has not passed it.
    #[must_use]
    pub const fn is_over(&self) -> bool {
        self.left() < 0
    }

    /// The one answer the bar, the words and the colour are all drawn from.
    #[must_use]
    pub fn verdict(&self) -> Verdict {
        if self.is_over() {
            Verdict::Over
        } else if self.ratio() > self.expected + LENIENCY {
            Verdict::Fast
        } else {
            Verdict::Fine
        }
    }

    /// Where the month ends if the rest of it looks like the start. The bills are counted as they come, and only what is left goes
    /// on at its pace, once there is enough of the month to call it one.
    #[must_use]
    pub fn projected(self, today: Day) -> Self {
        let days = i64::from(Day::days_in_month(today.year, today.month));
        let other = self.spent - self.bills;
        let other = if today.day < TELLING { other } else { other.max(0) * days / i64::from(today.day) };
        Self { spent: self.bills + self.to_come + other, expected: 1.0, ..self }
    }
}

/// Each budget of `ledger` with how it stands, the one in most trouble first.
#[must_use]
pub fn worst_first(ledger: &Ledger, today: Day) -> Vec<(Budget, Standing)> {
    let mut out: Vec<(Budget, Standing)> =
        ledger.budgets.iter().map(|budget| (budget.clone(), Standing::today(budget, ledger, today))).collect();
    out.sort_by(|a, b| b.1.ratio().total_cmp(&a.1.ratio()));
    out
}

/// Every budget together: what they allow in a month between them, against what was spent.
#[must_use]
pub fn overall(standings: &[(Budget, Standing)], today: Day) -> Standing {
    let sum = |of: fn(&Standing) -> Cents| standings.iter().map(|(_, at)| of(at)).sum();
    Standing {
        carried: sum(|at| at.carried),
        bills: sum(|at| at.bills),
        to_come: sum(|at| at.to_come),
        ..Standing::of(sum(|at| at.cap), sum(|at| at.spent), today)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Category, Period};

    /// The 15th of a 30-day month: half of it has gone.
    const HALFWAY: Day = Day::new(2026, 11, 15);

    fn budget(id: u32, limit: Cents, period: Period) -> Budget {
        Budget { id, category: Category::Dining, limit, period, carry_over: false }
    }

    fn standing(limit: Cents, period: Period, spent: Cents) -> Standing {
        Standing::of(monthly_cap(&budget(1, limit, period)), spent, HALFWAY)
    }

    #[test]
    fn every_period_is_compared_as_a_month() {
        assert_eq!(monthly_cap(&budget(1, 60_000, Period::Monthly)), 60_000);
        assert_eq!(monthly_cap(&budget(1, 15_000, Period::Weekly)), 65_000);
        assert_eq!(monthly_cap(&budget(1, 90_000, Period::Quarterly)), 30_000);
        assert_eq!(monthly_cap(&budget(1, 120_000, Period::Yearly)), 10_000, "a twelfth, not 30/365ths");
    }

    #[test]
    fn over_and_left_and_the_verdict_never_disagree() {
        for period in Period::ALL {
            for spent in (0..200_000).step_by(777) {
                let at = standing(15_000, period, spent);
                assert_eq!(at.is_over(), at.left() < 0, "{at:?}");
                assert_eq!(at.is_over(), at.verdict() == Verdict::Over, "{at:?}");
                assert_eq!(at.is_over(), at.ratio() > 1.0, "{at:?}");
            }
        }
    }

    #[test]
    fn a_weekly_budget_part_way_through_a_month_is_not_over() {
        let at = standing(15_000, Period::Weekly, 30_000);
        assert_eq!((at.is_over(), at.left()), (false, 35_000));
    }

    #[test]
    fn an_overspend_is_as_large_as_it_is() {
        let at = standing(60_000, Period::Monthly, 78_000);
        assert_eq!(at.left(), -18_000);
        assert!((at.ratio() - 1.3).abs() < 0.001);
        assert_eq!(standing(60_000, Period::Monthly, 60_000).verdict(), Verdict::Fast, "all of it is not over it");
        assert!(standing(0, Period::Monthly, 1).is_over(), "no allowance at all");
    }

    #[test]
    fn ahead_of_the_month_is_a_warning_before_it_is_over() {
        assert_eq!(standing(60_000, Period::Monthly, 30_000).verdict(), Verdict::Fine, "half and half");
        assert_eq!(standing(60_000, Period::Monthly, 42_000).verdict(), Verdict::Fast);
    }

    #[test]
    fn a_projection_carries_the_start_of_the_month_to_its_end() {
        let at = standing(60_000, Period::Monthly, 33_000).projected(HALFWAY);
        assert_eq!((at.spent, at.is_over()), (66_000, true));
        assert_eq!(standing(15_000, Period::Weekly, 30_000).projected(HALFWAY).spent, 60_000);
        assert!(!standing(15_000, Period::Weekly, 30_000).projected(HALFWAY).is_over());
    }

    fn paid(category: Category, amount: Cents, date: Day) -> Transaction {
        Transaction { id: 0, account: 1, merchant: "Shop".into(), category, amount, date, note: String::new(), recurring: false, cleared: true }
    }

    fn ledger(budgets: Vec<Budget>, transactions: Vec<Transaction>) -> Ledger {
        Ledger { budgets, transactions, as_of: HALFWAY, ..Ledger::default() }
    }

    #[test]
    fn budgets_are_added_up_and_ranked_as_months() {
        let transport = Budget { category: Category::Transport, ..budget(2, 30_000, Period::Monthly) };
        let moves = vec![paid(Category::Dining, -30_000, HALFWAY), paid(Category::Transport, -27_000, HALFWAY)];
        let ranked = worst_first(&ledger(vec![budget(1, 15_000, Period::Weekly), transport], moves), HALFWAY);
        let all = overall(&ranked, HALFWAY);
        assert_eq!((all.cap, all.spent), (95_000, 57_000));
        let ranked: Vec<u32> = ranked.iter().map(|(b, _)| b.id).collect();
        assert_eq!(ranked, [2, 1], "90% of a month's allowance is worse than 46%");
    }

    #[test]
    fn what_a_month_leaves_is_carried_into_the_next_one() {
        let carries = Budget { carry_over: true, ..budget(1, 30_000, Period::Monthly) };
        let cap = |budget: &Budget, moves: Vec<Transaction>| Standing::today(budget, &ledger(vec![], moves), HALFWAY).cap;
        let october = |amount| paid(Category::Dining, amount, Day::new(2026, 10, 31));
        assert_eq!(cap(&carries, vec![october(-10_000)]), 50_000);
        assert_eq!(cap(&budget(1, 30_000, Period::Monthly), vec![october(-10_000)]), 30_000, "only where it is asked for");
        assert_eq!(cap(&carries, vec![october(-40_000)]), 30_000, "a debt is not carried");
        assert_eq!(cap(&carries, vec![paid(Category::Dining, -500, HALFWAY)]), 30_000, "there was no month before");
        for moved in [Category::Transfer, Category::Adjustment] {
            assert_eq!(cap(&carries, vec![paid(moved, -500, Day::new(2026, 10, 5))]), 30_000, "and {moved:?} does not make one");
        }
    }

    #[test]
    fn rent_is_not_paid_again_for_having_been_paid() {
        let rent = Budget { category: Category::Housing, ..budget(1, 150_000, Period::Monthly) };
        let paid_once = Transaction { recurring: true, ..paid(Category::Housing, -148_000, Day::new(2026, 11, 3)) };
        let mut ledger = ledger(vec![rent.clone()], vec![paid_once, paid(Category::Housing, -500, HALFWAY)]);
        assert_eq!(Standing::today(&rent, &ledger, HALFWAY).projected(HALFWAY).spent, 149_000, "only the 5.00 go on");
        // One that is still due, and one that is written down for later, are counted before they come.
        let repairs = crate::data::Recurring { id: 1, name: "Repairs".into(), category: Category::Housing, amount: -2_000, period: Period::Weekly, next: Day::new(2026, 11, 20), paused: false };
        ledger.recurring.push(repairs);
        ledger.transactions.push(paid(Category::Housing, -700, Day::new(2026, 11, 28)));
        let at = Standing::today(&rent, &ledger, HALFWAY);
        assert_eq!((at.spent, at.to_come, at.projected(HALFWAY).spent), (148_500, 4_700, 153_700));
    }

    #[test]
    fn three_days_say_nothing_about_a_month() {
        let third = Day::new(2026, 12, 3);
        assert_eq!(Standing::of(150_000, 148_000, third).projected(third).spent, 148_000);
    }
}
