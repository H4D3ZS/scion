//! What is counted, such as coins: given once for each purchase, and taken back once.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::access::PartialRefund;
use crate::catalog::Line;
use crate::{Environment, ProductKind, Purchase, Share};

/// The name of a purchase in a book. The ids of two worlds of a store can be the same, and **Xcode counts from nothing
/// again** each time its transactions are deleted, so there the time is a part of it.
#[must_use]
pub fn key(purchase: &Purchase) -> String {
    let id = purchase.id.as_str();
    match purchase.environment {
        Environment::Xcode => format!("{:?}:Xcode:{id}@{}", purchase.shop, purchase.bought_at),
        environment => format!("{:?}:{environment:?}:{id}", purchase.shop),
    }
}

/// What one purchase gave.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Given {
    /// What is counted, and how much of it.
    units: BTreeMap<String, i64>,
    /// How much of that was taken back.
    taken: BTreeMap<String, i64>,
    /// When the store said what this rests on.
    said_at: u64,
}

/// The purchases that were given, and the balances that follow.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tally {
    given: BTreeMap<String, Given>,
    balances: BTreeMap<String, i64>,
}

impl Tally {
    /// Gives what `purchase` gives, unless that was done, and takes back what a refund takes, unless that was done.
    /// `items` are its products as the app sells them. A product that is not counted is noted all the same.
    pub fn give(&mut self, purchase: &Purchase, items: &[(Line, u32)], partial: PartialRefund) {
        let given = self.given.entry(key(purchase)).or_default();
        if purchase.signed_at < given.said_at {
            return;
        }
        given.said_at = purchase.signed_at;
        // Without units and known: it was refunded before it arrived. Only newer news can give it after all.
        if given.units.is_empty() && !purchase.is_taken() {
            for (line, quantity) in items.iter().filter(|(line, _)| line.kind == ProductKind::Consumable && line.units > 0) {
                let units = i64::from(line.units) * i64::from(*quantity);
                *given.units.entry(line.opens.clone()).or_default() += units;
                *self.balances.entry(line.opens.clone()).or_default() += units;
            }
        }
        for (name, units) in &given.units {
            let is_due = lost(*units, purchase, partial);
            let was = given.taken.insert(name.clone(), is_due).unwrap_or(0);
            // The difference, so that the second message about a refund takes nothing, and its reversal gives back
            // what was taken.
            *self.balances.entry(name.clone()).or_default() += was - is_due;
        }
    }

    /// Whether the purchase was given.
    #[must_use]
    pub fn has(&self, purchase: &Purchase) -> bool {
        self.given.contains_key(&key(purchase))
    }

    /// Takes `units` of `name` out of the balance, or says that there are not so many.
    pub fn spend(&mut self, name: &str, units: u32) -> bool {
        let units = i64::from(units);
        match self.balances.get_mut(name) {
            Some(balance) if *balance >= units => {
                *balance -= units;
                true
            }
            _ => units == 0,
        }
    }

    /// What is left of `name`. It is below zero when something was refunded that had been spent.
    #[must_use]
    pub fn balance(&self, name: &str) -> i64 {
        self.balances.get(name).copied().unwrap_or(0)
    }

    /// Replaces a balance, for a phone whose server counts.
    pub fn set(&mut self, name: &str, balance: i64) {
        self.balances.insert(name.to_owned(), balance);
    }

    /// Every balance.
    pub fn balances(&self) -> impl Iterator<Item = (&str, i64)> {
        self.balances.iter().map(|(name, balance)| (name.as_str(), *balance))
    }
}

/// How much of `units` a purchase has lost, in all.
fn lost(units: i64, purchase: &Purchase, partial: PartialRefund) -> i64 {
    let Some(taken) = purchase.taken.filter(|_| purchase.is_taken()) else { return 0 };
    match (taken.share, partial) {
        (Share::Whole, _) | (Share::Part(_), PartialRefund::EndAccess) => units,
        (Share::Part(_), PartialRefund::KeepAll) => 0,
        // Rounded down: in doubt the customer keeps one.
        (Share::Part(share), PartialRefund::TakeShare) => units * i64::from(share) / 100_000,
    }
}
