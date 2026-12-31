//! The ledger as it may be found on the disk, which is not always the shape it has now.

use scion::storage::StorageFault;
use serde::Deserialize;

use crate::data::{Account, Alert, AlertKind, Budget, Day, Goal, Ledger, Profile, Recurring, Transaction};

/// A saved [`Ledger`].
///
/// **A field added to `Ledger` goes here with `#[serde(default)]`**, and [`Self::open`] does not
/// compile until it does. Without the default, every ledger saved before the field existed is set
/// aside as unreadable. The same goes for a field added to anything inside it. A field with no
/// default is one every save has always had, so a save without it is damaged and is not guessed at.
#[derive(Deserialize)]
pub(super) struct SavedLedger {
    pub(super) profile: Profile,
    accounts: Vec<Account>,
    transactions: Vec<Transaction>,
    budgets: Vec<Budget>,
    goals: Vec<Goal>,
    recurring: Vec<Recurring>,
    #[serde(default)]
    alerts: Vec<Alert>,
    #[serde(default)]
    recent_searches: Vec<String>,
    #[serde(default)]
    as_of: Option<Day>,
    #[serde(default)]
    transfers: Vec<(u32, u32)>,
    #[serde(default)]
    dismissed: Vec<u32>,
}

impl SavedLedger {
    /// The ledger it holds, in the shape the app uses now.
    pub(super) fn open(self, today: Day) -> Ledger {
        // Before the day was written down, a transaction moved its account at once, whatever day it had. So those balances are
        // the ones of the last day there is anything on, and not of today.
        let last = || self.transactions.iter().map(|t| t.date).max().map_or(today, |last| last.max(today));
        let as_of = self.as_of.unwrap_or_else(last);
        Ledger {
            profile: self.profile,
            accounts: self.accounts,
            transactions: self.transactions,
            budgets: self.budgets,
            goals: self.goals,
            recurring: self.recurring,
            alerts: self.alerts,
            recent_searches: self.recent_searches,
            as_of,
            transfers: self.transfers,
            dismissed: self.dismissed,
        }
    }
}

/// What the app opens on when there is a save it cannot use: nothing in it but the reason.
/// Generated history would be somebody else's money under the owner's name.
pub(super) fn blank(today: Day, fault: &StorageFault) -> Ledger {
    let alerts = match fault {
        // Part of the ledger, so it is still there after the next launch.
        StorageFault::SetAside { .. } => vec![alert(fault, 1, today)],
        _ => Vec::new(),
    };
    Ledger { alerts, as_of: today, ..Ledger::default() }
}

/// `fault`, as a line in the notification centre.
pub(super) fn alert(fault: &StorageFault, id: u32, today: Day) -> Alert {
    Alert {
        id,
        kind: AlertKind::Storage,
        title: fault.title().to_string(),
        body: fault.to_string(),
        date: today,
        read: false,
    }
}
