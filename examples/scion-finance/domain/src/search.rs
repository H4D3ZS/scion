//! What a list is narrowed to, and what a search finds.

use crate::data::{Account, Budget, Category, Cents, Day, Goal, Ledger, Transaction};

/// The most transactions a search answers with.
const MOST: usize = 20;
/// How many searches are remembered.
const REMEMBERED: usize = 6;

/// What a transactions list is being asked to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Only this account, when set.
    pub account: Option<u32>,
    /// Only these categories, when any are chosen.
    pub categories: Vec<Category>,
    /// Nothing smaller than this, in cents, ignoring sign.
    pub min_amount: Option<Cents>,
    /// Nothing larger than this.
    pub max_amount: Option<Cents>,
    /// Nothing before this day.
    pub from: Option<Day>,
    /// Nothing after this day.
    pub to: Option<Day>,
    /// Merchant, note or category text.
    pub text: String,
}

impl Filter {
    /// Whether anything is set, for the "Filters" button's badge.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self != &Self::default()
    }

    /// How many conditions are set, for the badge's number.
    #[must_use]
    pub fn count(&self) -> usize {
        usize::from(self.account.is_some())
            + usize::from(!self.categories.is_empty())
            + usize::from(self.min_amount.is_some() || self.max_amount.is_some())
            + usize::from(self.from.is_some() || self.to.is_some())
            + usize::from(!self.text.trim().is_empty())
    }

    /// Whether `t` belongs in the list.
    #[must_use]
    pub fn matches(&self, t: &Transaction) -> bool {
        if self.account.is_some_and(|a| a != t.account) {
            return false;
        }
        if !self.categories.is_empty() && !self.categories.contains(&t.category) {
            return false;
        }
        let size = t.amount.abs();
        if self.min_amount.is_some_and(|m| size < m) || self.max_amount.is_some_and(|m| size > m) {
            return false;
        }
        if self.from.is_some_and(|d| t.date < d) || self.to.is_some_and(|d| t.date > d) {
            return false;
        }
        let needle = self.text.trim().to_lowercase();
        needle.is_empty() || mentions(t, &needle)
    }
}

/// What a global search found.
#[derive(Clone, Debug, Default)]
pub struct SearchResults {
    /// Accounts whose name matched.
    pub accounts: Vec<Account>,
    /// The newest transactions whose merchant, note or category matched.
    pub transactions: Vec<Transaction>,
    /// How many there are altogether.
    pub transactions_found: usize,
    /// Budgets whose category matched.
    pub budgets: Vec<Budget>,
    /// Goals whose name matched.
    pub goals: Vec<Goal>,
}

impl SearchResults {
    /// Whether nothing matched.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty() && self.transactions.is_empty() && self.budgets.is_empty() && self.goals.is_empty()
    }

    /// How many things matched altogether.
    #[must_use]
    pub fn total(&self) -> usize {
        self.accounts.len() + self.transactions_found + self.budgets.len() + self.goals.len()
    }
}

/// Everything in `ledger` that `query` is a part of. An empty query finds nothing.
#[must_use]
pub fn everywhere(ledger: &Ledger, query: &str) -> SearchResults {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return SearchResults::default();
    }
    let in_name = |name: &str| name.to_lowercase().contains(&needle);
    let found = || ledger.transactions.iter().filter(|t| mentions(t, &needle));
    SearchResults {
        accounts: ledger.accounts.iter().filter(|a| in_name(&a.name)).cloned().collect(),
        transactions: found().take(MOST).cloned().collect(),
        transactions_found: found().count(),
        budgets: ledger.budgets.iter().filter(|b| in_name(b.category.label())).cloned().collect(),
        goals: ledger.goals.iter().filter(|g| in_name(&g.name)).cloned().collect(),
    }
}

/// Whether the merchant, the note or the category of `t` has `needle`, which is in lower case.
fn mentions(t: &Transaction, needle: &str) -> bool {
    [t.merchant.as_str(), &t.note, t.category.label()].iter().any(|text| text.to_lowercase().contains(needle))
}

/// Puts `query` in front of what was searched for before, once however it is written, and forgets the
/// oldest. An empty one is not remembered.
pub fn remember(recent: &mut Vec<String>, query: &str) {
    let query = query.trim();
    if query.is_empty() {
        return;
    }
    recent.retain(|q| !q.eq_ignore_ascii_case(query));
    recent.insert(0, query.to_string());
    recent.truncate(REMEMBERED);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::generate;

    const TODAY: Day = Day::new(2026, 12, 12);

    #[test]
    fn a_filter_narrows_to_what_it_says_and_nothing_else() {
        let ledger = generate(TODAY, 7);
        let rows = |filter: &Filter| ledger.transactions.iter().filter(|t| filter.matches(t)).collect::<Vec<_>>();
        let all = rows(&Filter::default()).len();
        assert!(all > 200 && !Filter::default().is_active());

        let one_account = Filter { account: Some(3), ..Filter::default() };
        assert!(rows(&one_account).iter().all(|t| t.account == 3) && rows(&one_account).len() < all);
        assert_eq!(one_account.count(), 1);

        let dining = Filter { categories: vec![Category::Dining], ..Filter::default() };
        assert!(rows(&dining).iter().all(|t| t.category == Category::Dining));

        let big = Filter { min_amount: Some(50_000), ..Filter::default() };
        assert!(rows(&big).iter().all(|t| t.amount.abs() >= 50_000));

        let month = Filter { from: Some(TODAY.first_of_month()), to: Some(TODAY), ..Filter::default() };
        assert!(rows(&month).iter().all(|t| t.date.same_month(TODAY)));

        let text = Filter { text: "harbour".into(), ..Filter::default() };
        assert!(rows(&text).iter().all(|t| t.merchant.to_lowercase().contains("harbour")));

        let nothing = Filter { text: "zzzzz".into(), ..Filter::default() };
        assert!(rows(&nothing).is_empty(), "an empty state is a real state");
    }

    #[test]
    fn a_search_finds_each_kind_of_thing() {
        let ledger = generate(TODAY, 7);
        assert!(everywhere(&ledger, "  ").is_empty(), "an empty query finds nothing, not everything");
        assert_eq!(everywhere(&ledger, "rainy").accounts.len(), 1);
        let dining = everywhere(&ledger, "dining");
        assert!(!dining.transactions.is_empty() && dining.transactions.len() <= MOST);
        assert_eq!(dining.transactions_found, ledger.transactions.iter().filter(|t| t.category == Category::Dining).count());
        assert_eq!(dining.budgets.len(), 1);
        let japan = everywhere(&ledger, "japan");
        assert_eq!((japan.goals.len(), japan.total()), (1, 1));
    }

    #[test]
    fn a_search_is_remembered_once_and_the_oldest_is_forgotten() {
        let mut recent = Vec::new();
        for query in ["Japan", "rent", " ", "japan"] {
            remember(&mut recent, query);
        }
        assert_eq!(recent, ["japan", "rent"], "newest first, no duplicates");
        for n in 0..9 {
            remember(&mut recent, &n.to_string());
        }
        assert_eq!(recent, ["8", "7", "6", "5", "4", "3"]);
    }
}
