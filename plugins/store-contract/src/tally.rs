//! What is counted, such as coins: given once for each purchase, and taken back once.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::access::PartialRefund;
use crate::catalog::Line;
use crate::{Environment, ProductKind, Purchase, Share, Shop};

/// The name of a purchase in a book, the same on the phone and on the server. The ids of two worlds of Apple can be the same,
/// and **Xcode counts from nothing again** each time its transactions are deleted, so there the time is a part of it. A token
/// of Play is the only one of its kind, and a phone does not know which world it is from.
#[must_use]
pub fn key(purchase: &Purchase) -> String {
    let id = purchase.id.as_str();
    match purchase.environment {
        _ if purchase.shop == Shop::Play => format!("Play:{id}"),
        Environment::Xcode => format!("AppStore:Xcode:{id}@{}", purchase.bought_at),
        environment => format!("AppStore:{environment:?}:{id}"),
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
        self.knows(&key(purchase))
    }

    /// Whether the purchase with this name was given.
    #[must_use]
    pub fn knows(&self, name: &str) -> bool {
        self.given.contains_key(name)
    }

    /// Stops counting what the purchase with this name gave, because somebody else counts it from now on. It stays known.
    pub fn let_go(&mut self, name: &str) {
        let Some(given) = self.given.get_mut(name) else { return };
        for (what, units) in std::mem::take(&mut given.units) {
            *self.balances.entry(what.clone()).or_default() -= units - given.taken.get(&what).copied().unwrap_or(0);
        }
        given.taken.clear();
    }

    /// Takes in everything that `other` counts. A purchase that both have is counted once.
    pub fn join(&mut self, other: Self) {
        let mut both = BTreeMap::new();
        for (name, given) in other.given {
            if let Some(ours) = self.given.get(&name) {
                for (what, units) in &given.units {
                    if ours.units.contains_key(what) {
                        *both.entry(what.clone()).or_insert(0) += units - given.taken.get(what).copied().unwrap_or(0);
                    }
                }
            } else {
                self.given.insert(name, given);
            }
        }
        for (what, balance) in other.balances {
            *self.balances.entry(what.clone()).or_default() += balance - both.remove(&what).unwrap_or(0);
        }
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

    /// Every balance.
    pub fn balances(&self) -> impl Iterator<Item = (&str, i64)> {
        self.balances.iter().map(|(name, balance)| (name.as_str(), *balance))
    }
}

/// How much of `units` a purchase has lost, in all.
fn lost(units: i64, purchase: &Purchase, partial: PartialRefund) -> i64 {
    let Some(taken) = purchase.taken.filter(|_| purchase.is_taken()) else { return 0 };
    match (taken.share, partial) {
        (Share::Whole, _) | (_, PartialRefund::EndAccess) => units,
        (_, PartialRefund::KeepAll) => 0,
        (Share::Items { gone, of }, PartialRefund::TakeShare) => units * i64::from(gone.min(of)) / i64::from(of.max(1)),
        // Rounded down: in doubt the customer keeps one.
        (Share::Part(share), PartialRefund::TakeShare) => units * i64::from(share) / 100_000,
    }
}
