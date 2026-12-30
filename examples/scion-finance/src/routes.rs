//! Every screen the app can be on, and the text each one is saved and restored as.

use scion::prelude::{Route as RouteTrait, RouteFixture, Runtime, ScreenState};
use scion::storage::StorageFault;

use crate::data::{Category, Ledger};

/// An id that names nothing in the ledger.
const GONE: u32 = u32::MAX;

/// One screen. The twenty-six of the frozen specification, in the order the specification lists
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// 1 — the paged introduction a first launch opens on.
    Welcome,
    /// 2 — name, email and currency.
    ProfileSetup,
    /// 3 — offer the lock, take a PIN.
    SecuritySetup,
    /// 4 — the lock itself, on every cold start while the lock is on.
    Lock,
    /// 5 — change or turn off the PIN.
    PinManagement,
    /// 6 — net worth, accounts, this month, what just happened.
    Dashboard,
    /// 7 — the notification centre.
    Notifications,
    /// 8 — search across everything.
    Search,
    /// 9 — accounts grouped by kind.
    Accounts,
    /// 10 — one account: its balance over time and what moved through it.
    Account(u32),
    /// 11 — add an account, or edit the one with this id.
    AccountForm(Option<u32>),
    /// 12 — every transaction, filtered.
    Transactions,
    /// 13 — the filter sheet, as a route so the back gesture closes it.
    Filters,
    /// 14 — one transaction.
    Transaction(u32),
    /// 15 — add a transaction, or edit the one with this id.
    TransactionForm(Option<u32>),
    /// 16 — where the money went this month.
    Analytics,
    /// 17 — one category, over time and by merchant.
    CategoryDetail(Category),
    /// 18 — income against expense, month by month.
    CashFlow,
    /// 19 — every budget and how it is doing.
    Budgets,
    /// 20 — one budget: history and projection.
    Budget(u32),
    /// 21 — add a budget, or edit the one with this id.
    BudgetForm(Option<u32>),
    /// 22 — savings goals.
    Goals,
    /// 23 — one goal, with somewhere to pay into it.
    Goal(u32),
    /// 24 — the month, marked with what is due.
    Calendar,
    /// 25 — subscriptions and bills.
    Recurring,
    /// 26 — profile, appearance, currency, security, data.
    Profile,
}

impl Route {
    /// The five tab roots, in dock order.
    #[must_use]
    pub fn tab_roots() -> Vec<Self> {
        vec![Self::Dashboard, Self::Transactions, Self::Budgets, Self::Analytics, Self::Search]
    }

    /// `(symbol, label)` for each tab, for the dock.
    pub const TABS: [(&'static str, &'static str); 5] = [
        ("house", "Home"),
        ("list.bullet", "Spending"),
        ("target", "Budgets"),
        ("chart.pie", "Insights"),
        ("magnifyingglass", "Search"),
    ];

    /// The tab with the ledger, the one with the budgets, and the one that searches, which stands apart on a new iPhone.
    pub const LEDGER_TAB: usize = 1;
    /// See [`Self::LEDGER_TAB`].
    pub const BUDGETS_TAB: usize = 2;
    /// See [`Self::LEDGER_TAB`].
    pub const INSIGHTS_TAB: usize = 3;
    /// See [`Self::LEDGER_TAB`].
    pub const SEARCH_TAB: usize = 4;

    /// The title its bar shows.
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Welcome => "Welcome".into(),
            Self::ProfileSetup => "About you".into(),
            Self::SecuritySetup => "Security".into(),
            Self::Lock => "Locked".into(),
            Self::PinManagement => "Passcode".into(),
            Self::Dashboard => "Overview".into(),
            Self::Notifications => "Alerts".into(),
            Self::Search => "Search".into(),
            Self::Accounts => "Accounts".into(),
            Self::Account(_) => "Account".into(),
            Self::AccountForm(id) => if id.is_some() { "Edit account" } else { "New account" }.into(),
            Self::Transactions => "Spending".into(),
            Self::Filters => "Filters".into(),
            Self::Transaction(_) => "Transaction".into(),
            Self::TransactionForm(id) => if id.is_some() { "Edit transaction" } else { "New transaction" }.into(),
            Self::Analytics => "Insights".into(),
            Self::CategoryDetail(c) => c.label().into(),
            Self::CashFlow => "Cash flow".into(),
            Self::Budgets => "Budgets".into(),
            Self::Budget(_) => "Budget".into(),
            Self::BudgetForm(id) => if id.is_some() { "Edit budget" } else { "New budget" }.into(),
            Self::Goals => "Goals".into(),
            Self::Goal(_) => "Goal".into(),
            Self::Calendar => "Calendar".into(),
            Self::Recurring => "Recurring".into(),
            Self::Profile => "You".into(),
        }
    }
}

impl RouteTrait for Route {
    fn route_id(&self) -> String {
        match self {
            Self::Welcome => "welcome".into(),
            Self::ProfileSetup => "profile-setup".into(),
            Self::SecuritySetup => "security-setup".into(),
            Self::Lock => "lock".into(),
            Self::PinManagement => "pin".into(),
            Self::Dashboard => "dashboard".into(),
            Self::Notifications => "alerts".into(),
            Self::Search => "search".into(),
            Self::Accounts => "accounts".into(),
            Self::Account(id) => format!("account/{id}"),
            Self::AccountForm(None) => "account-form".into(),
            Self::AccountForm(Some(id)) => format!("account-form/{id}"),
            Self::Transactions => "transactions".into(),
            Self::Filters => "filters".into(),
            Self::Transaction(id) => format!("transaction/{id}"),
            Self::TransactionForm(None) => "transaction-form".into(),
            Self::TransactionForm(Some(id)) => format!("transaction-form/{id}"),
            Self::Analytics => "analytics".into(),
            Self::CategoryDetail(c) => format!("category/{}", c.label()),
            Self::CashFlow => "cash-flow".into(),
            Self::Budgets => "budgets".into(),
            Self::Budget(id) => format!("budget/{id}"),
            Self::BudgetForm(None) => "budget-form".into(),
            Self::BudgetForm(Some(id)) => format!("budget-form/{id}"),
            Self::Goals => "goals".into(),
            Self::Goal(id) => format!("goal/{id}"),
            Self::Calendar => "calendar".into(),
            Self::Recurring => "recurring".into(),
            Self::Profile => "profile".into(),
        }
    }

    fn from_route_id(id: &str) -> Option<Self> {
        let numbered = |prefix: &str| id.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
        match id {
            "welcome" => Some(Self::Welcome),
            "profile-setup" => Some(Self::ProfileSetup),
            "security-setup" => Some(Self::SecuritySetup),
            "lock" => Some(Self::Lock),
            "pin" => Some(Self::PinManagement),
            "dashboard" => Some(Self::Dashboard),
            "alerts" => Some(Self::Notifications),
            "search" => Some(Self::Search),
            "accounts" => Some(Self::Accounts),
            "account-form" => Some(Self::AccountForm(None)),
            "transactions" => Some(Self::Transactions),
            "filters" => Some(Self::Filters),
            "transaction-form" => Some(Self::TransactionForm(None)),
            "analytics" => Some(Self::Analytics),
            "cash-flow" => Some(Self::CashFlow),
            "budgets" => Some(Self::Budgets),
            "budget-form" => Some(Self::BudgetForm(None)),
            "goals" => Some(Self::Goals),
            "calendar" => Some(Self::Calendar),
            "recurring" => Some(Self::Recurring),
            "profile" => Some(Self::Profile),
            _ => numbered("account/")
                .map(Self::Account)
                .or_else(|| numbered("account-form/").map(|id| Self::AccountForm(Some(id))))
                .or_else(|| numbered("transaction/").map(Self::Transaction))
                .or_else(|| numbered("transaction-form/").map(|id| Self::TransactionForm(Some(id))))
                .or_else(|| numbered("budget/").map(Self::Budget))
                .or_else(|| numbered("budget-form/").map(|id| Self::BudgetForm(Some(id))))
                .or_else(|| numbered("goal/").map(Self::Goal))
                .or_else(|| id.strip_prefix("category/").and_then(Category::from_label).map(Self::CategoryDetail)),
        }
    }

    /// The twenty-six screens, a form being one screen for adding and one for editing, then what the screens with a parameter
    /// show when what it names has gone, then what somebody sees who has written nothing down yet, and the notice that a change
    /// could not be saved. The ledger is on the device and is read before the first frame, so no screen ever waits for it or
    /// needs a network: there is no loading and no offline state to list.
    fn every_route() -> Vec<RouteFixture<Self>> {
        let gone = |route| RouteFixture::new(route).state(ScreenState::Error);
        let form = |route| RouteFixture::new(route).modal();
        let blank = |route| RouteFixture::new(route).state(ScreenState::Empty).prepare(nothing_written_down);
        vec![
            RouteFixture::new(Self::Welcome).signed_out(),
            RouteFixture::new(Self::ProfileSetup).signed_out(),
            RouteFixture::new(Self::SecuritySetup).signed_out(),
            RouteFixture::new(Self::Lock).signed_out(),
            form(Self::PinManagement),
            Self::Dashboard.into(),
            Self::Notifications.into(),
            Self::Search.into(),
            Self::Accounts.into(),
            Self::Account(1).into(),
            form(Self::AccountForm(None)),
            form(Self::AccountForm(Some(1))),
            Self::Transactions.into(),
            form(Self::Filters),
            Self::Transaction(1).into(),
            form(Self::TransactionForm(None)),
            form(Self::TransactionForm(Some(1))),
            Self::Analytics.into(),
            Self::CategoryDetail(Category::Dining).into(),
            Self::CashFlow.into(),
            Self::Budgets.into(),
            Self::Budget(1).into(),
            form(Self::BudgetForm(None)),
            form(Self::BudgetForm(Some(1))),
            Self::Goals.into(),
            Self::Goal(1).into(),
            Self::Calendar.into(),
            Self::Recurring.into(),
            Self::Profile.into(),
            gone(Self::Account(GONE)),
            gone(Self::Transaction(GONE)),
            gone(Self::Budget(GONE)),
            gone(Self::Goal(GONE)),
            blank(Self::Dashboard),
            blank(Self::Notifications),
            blank(Self::Search),
            blank(Self::Accounts),
            blank(Self::Transactions),
            blank(Self::Analytics),
            blank(Self::CashFlow),
            blank(Self::Budgets),
            blank(Self::Goals),
            blank(Self::Calendar),
            blank(Self::Recurring),
            blank(Self::TransactionForm(None)).modal(),
            RouteFixture::new(Self::Notifications).state(ScreenState::Error).prepare(the_disk_is_full),
        ]
    }
}

/// The app of somebody who has just begun: a name, and nothing under it.
fn nothing_written_down(rt: &mut Runtime) {
    crate::with_mounted(rt, |store| {
        store.pretend(
            |ledger| {
                *ledger = Ledger {
                    profile: ledger.profile.clone(),
                    accounts: Vec::new(),
                    transactions: Vec::new(),
                    budgets: Vec::new(),
                    goals: Vec::new(),
                    recurring: Vec::new(),
                    alerts: Vec::new(),
                    recent_searches: Vec::new(),
                };
            },
            None,
        );
    });
}

/// The app on a device that has no room for its last change.
fn the_disk_is_full(rt: &mut Runtime) {
    let fault = StorageFault::NotSaved { reason: "No space left on device".into() };
    crate::with_mounted(rt, |store| store.pretend(|_| {}, Some(fault)));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the frozen specification lists it. There is no wildcard, so a new screen does not compile until
    /// it has a number, and then [`every_screen_of_the_specification_is_declared`] asks for it in the list.
    const fn number(route: &Route) -> usize {
        match route {
            Route::Welcome => 1,
            Route::ProfileSetup => 2,
            Route::SecuritySetup => 3,
            Route::Lock => 4,
            Route::PinManagement => 5,
            Route::Dashboard => 6,
            Route::Notifications => 7,
            Route::Search => 8,
            Route::Accounts => 9,
            Route::Account(_) => 10,
            Route::AccountForm(_) => 11,
            Route::Transactions => 12,
            Route::Filters => 13,
            Route::Transaction(_) => 14,
            Route::TransactionForm(_) => 15,
            Route::Analytics => 16,
            Route::CategoryDetail(_) => 17,
            Route::CashFlow => 18,
            Route::Budgets => 19,
            Route::Budget(_) => 20,
            Route::BudgetForm(_) => 21,
            Route::Goals => 22,
            Route::Goal(_) => 23,
            Route::Calendar => 24,
            Route::Recurring => 25,
            Route::Profile => 26,
        }
    }
    const SCREENS: usize = 26;

    fn every_route() -> Vec<Route> {
        <Route as RouteTrait>::every_route().into_iter().map(|fixture| fixture.route).collect()
    }

    /// Whether this is a screen that is listed already, in a state that had to be made.
    fn is_prepared(fixture: &RouteFixture<Route>) -> bool {
        fixture.screen_state() == ScreenState::Empty
            || (fixture.screen_state() == ScreenState::Error && fixture.route == Route::Notifications)
    }

    #[test]
    fn every_screen_of_the_specification_is_declared() {
        let shows_content = |fixture: &RouteFixture<Route>| fixture.screen_state() == ScreenState::Content;
        let mut numbers: Vec<usize> =
            <Route as RouteTrait>::every_route().iter().filter(|f| shows_content(f)).map(|f| number(&f.route)).collect();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers, (1..=SCREENS).collect::<Vec<_>>());
    }

    #[test]
    fn every_screen_survives_being_saved_and_restored() {
        for route in every_route() {
            let id = route.route_id();
            assert_eq!(Route::from_route_id(&id), Some(route), "{id} did not come back");
            assert!(!route.title().is_empty());
        }
        assert_eq!(Route::from_route_id("nonsense"), None);
        assert_eq!(Route::from_route_id("account/not-a-number"), None);
    }

    #[test]
    fn no_two_screens_share_an_address() {
        // A screen that is shown in another state is at the address it always has.
        let ids: Vec<String> =
            <Route as RouteTrait>::every_route().iter().filter(|fixture| !is_prepared(fixture)).map(|f| f.route.route_id()).collect();
        for (i, id) in ids.iter().enumerate() {
            assert!(!ids[..i].contains(id), "`{id}` twice");
        }
        // The three forms are each one screen used twice (new and edit), and four screens are also shown
        // for something that has gone.
        assert_eq!(ids.len(), SCREENS + 3 + 4);
        assert_eq!(<Route as RouteTrait>::every_route().len(), ids.len() + 13, "and these in another state");
        assert_eq!(Route::tab_roots().len(), Route::TABS.len());
    }
}
