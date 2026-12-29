//! How a budget is doing.
//!
//! A budget is set for a week, a month, a quarter or a year, and every screen shows one month. So
//! there is one conversion, [`monthly_cap`], and one comparison, [`Standing::of`]. Nothing compares
//! spending against [`Budget::limit`] itself: that is how a card once said "fine" and "over" at once.

use crate::data::{Budget, Cents, Day};

/// How far past an even pace a budget may be before it is worth a warning.
const LENIENCY: f32 = 0.1;

/// What `budget` allows in the month it is shown in.
#[must_use]
pub const fn monthly_cap(budget: &Budget) -> Cents {
    budget.period.per_month(budget.limit)
}

/// How a month's spending stands against what the month allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Standing {
    /// What the month allows.
    pub cap: Cents,
    /// What has been spent of it.
    pub spent: Cents,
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
        Self { cap, spent, expected: (today.day as f32 / days as f32).clamp(0.0, 1.0) }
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

    /// Where the month ends if the rest of it looks like the start.
    #[must_use]
    pub fn projected(self, today: Day) -> Self {
        let days = i64::from(Day::days_in_month(today.year, today.month));
        Self { spent: self.spent * days / i64::from(today.day.max(1)), expected: 1.0, ..self }
    }
}

/// Every budget together: what they allow in a month between them, against what was spent.
#[must_use]
pub fn overall(progress: &[(Budget, Cents)], today: Day) -> Standing {
    let cap = progress.iter().map(|(budget, _)| monthly_cap(budget)).sum();
    Standing::of(cap, progress.iter().map(|(_, spent)| *spent).sum(), today)
}

/// Each budget with its standing, the one in most trouble first.
#[must_use]
pub fn worst_first(progress: Vec<(Budget, Cents)>, today: Day) -> Vec<(Budget, Standing)> {
    let mut out: Vec<(Budget, Standing)> = progress
        .into_iter()
        .map(|(budget, spent)| {
            let standing = Standing::of(monthly_cap(&budget), spent, today);
            (budget, standing)
        })
        .collect();
    out.sort_by(|a, b| b.1.ratio().total_cmp(&a.1.ratio()));
    out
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

    #[test]
    fn budgets_are_added_up_and_ranked_as_months() {
        let progress = vec![(budget(1, 15_000, Period::Weekly), 30_000), (budget(2, 30_000, Period::Monthly), 27_000)];
        let all = overall(&progress, HALFWAY);
        assert_eq!((all.cap, all.spent), (95_000, 57_000));
        let ranked: Vec<u32> = worst_first(progress, HALFWAY).iter().map(|(b, _)| b.id).collect();
        assert_eq!(ranked, [2, 1], "90% of a month's allowance is worse than 46%");
    }
}
