//! The app's own book: what was given for which purchase. One document, written in one piece.
//!
//! Two rules of money are types here and not advice:
//!
//! - **Given once.** A purchase that is in the book gives nothing a second time, whichever way it arrives.
//! - **Written down, then finished.** [`Shop::settle`](crate::Shop::settle) takes a [`Granted`], and only
//!   [`Ledger::give`] makes one, after the document was saved.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use scion_platform::secure;
use scion_store_contract::access::{Entitlement, Fact, Facts, PartialRefund, Source};
use scion_store_contract::claim::Claimed;
use scion_store_contract::{Environment, Period, ProductId, ProductKind, Purchase, PurchaseId, Share, Shop, Stage, play};
use serde::{Deserialize, Serialize};

use crate::catalog::Line;
use crate::error::{StoreError, Why};

/// Where the book is kept.
pub trait Keep {
    /// The text that was saved last.
    ///
    /// # Errors
    /// When it cannot be read **now**, such as before a phone was unlocked. Nothing is written over it then.
    fn load(&self) -> Result<Option<String>, String>;

    /// Saves `text` over the last one, whole or not at all.
    ///
    /// # Errors
    /// When it was not saved. The last one is still there.
    fn save(&self, text: &str) -> Result<(), String>;

    /// Puts away a text that cannot be read any more, so that somebody can look at it.
    fn set_aside(&self, text: &str) {
        let _ = text;
    }
}

/// The Keychain, or on Android a file under a key of the Keystore. It is a convenience and no protection: who
/// controls the phone controls the app.
#[derive(Clone, Copy, Debug, Default)]
pub struct SecureKeep;

const NAME: &str = "scion.store.book";

impl Keep for SecureKeep {
    fn load(&self) -> Result<Option<String>, String> {
        let store = secure::open().map_err(|e| e.to_string())?;
        let bytes = store.get(NAME).map_err(|e| e.to_string())?;
        Ok(bytes.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn save(&self, text: &str) -> Result<(), String> {
        secure::open().and_then(|mut store| store.set(NAME, text.as_bytes())).map_err(|e| e.to_string())
    }

    fn set_aside(&self, text: &str) {
        let _ = secure::open().and_then(|mut store| store.set("scion.store.book.damaged", text.as_bytes()));
    }
}

/// A book in memory, for a test. Its clones are the same book, so it outlives an app that "crashed".
#[derive(Clone, Debug, Default)]
pub struct MemoryKeep {
    text: Rc<RefCell<Option<String>>>,
    is_broken: Rc<Cell<bool>>,
    saves: Rc<Cell<usize>>,
}

impl MemoryKeep {
    /// Whether saving fails from now on, as on a phone that is full.
    pub fn break_down(&self, is_broken: bool) {
        self.is_broken.set(is_broken);
    }

    /// The text that was saved last.
    #[must_use]
    pub fn text(&self) -> Option<String> {
        self.text.borrow().clone()
    }

    /// How often it was saved.
    #[must_use]
    pub fn saves(&self) -> usize {
        self.saves.get()
    }

    /// Whether the purchase is in what was saved.
    #[must_use]
    pub fn has(&self, purchase: &Purchase) -> bool {
        let book: Option<Book> = self.text.borrow().as_deref().and_then(|text| serde_json::from_str(text).ok());
        book.is_some_and(|book| book.given.contains_key(&key(purchase)))
    }
}

impl Keep for MemoryKeep {
    fn load(&self) -> Result<Option<String>, String> {
        Ok(self.text())
    }

    fn save(&self, text: &str) -> Result<(), String> {
        if self.is_broken.get() {
            return Err("there is no room".to_owned());
        }
        self.saves.set(self.saves.get() + 1);
        self.text.replace(Some(text.to_owned()));
        Ok(())
    }
}

/// What was given for one purchase.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Given {
    /// What is counted, and how much of it was given.
    units: BTreeMap<String, i64>,
    /// How much of that was taken back.
    taken: BTreeMap<String, i64>,
    /// When the store said what this rests on.
    said_at: u64,
    /// Whether the store knows.
    is_settled: bool,
    /// Until when it wants to know, if it gives the money back otherwise.
    settle_by: Option<u64>,
}

/// A purchase that somebody started and that has not ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Open {
    /// It waits for a person: a parent, a bank, cash. It may never come.
    Waiting,
    /// Nobody knows whether it was bought.
    NoAnswer,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    facts: Facts,
    given: BTreeMap<String, Given>,
    balances: BTreeMap<String, i64>,
    open: BTreeMap<ProductId, (Open, u64)>,
    server_version: u64,
}

/// The name of a purchase in the book. The ids of two worlds of a store can be the same, and **Xcode counts from
/// nothing again** each time its transactions are deleted, so there the time is a part of it.
pub(crate) fn key(purchase: &Purchase) -> String {
    let id = purchase.id.as_str();
    match purchase.environment {
        Environment::Xcode => format!("{:?}:Xcode:{id}@{}", purchase.shop, purchase.bought_at),
        environment => format!("{:?}:{environment:?}:{id}", purchase.shop),
    }
}

/// Proof that a purchase was given and written down. Nothing else can finish one.
#[derive(Debug)]
pub struct Granted {
    key: String,
    id: PurchaseId,
    is_consumed: bool,
    is_settled: bool,
}

impl Granted {
    /// The purchase.
    #[must_use]
    pub const fn id(&self) -> &PurchaseId {
        &self.id
    }

    /// Whether it is to be used up, so that it can be bought again. Only Play asks.
    #[must_use]
    pub const fn is_consumed(&self) -> bool {
        self.is_consumed
    }

    /// Whether the store knows already.
    #[must_use]
    pub const fn is_settled(&self) -> bool {
        self.is_settled
    }
}

/// The book, and where it is kept.
pub struct Ledger {
    keep: Rc<dyn Keep>,
    /// `None` until it could be read.
    book: Option<Book>,
}

impl Ledger {
    /// The book in `keep`. If it cannot be read now, [`Self::read`] tries again.
    #[must_use]
    pub fn open(keep: Rc<dyn Keep>) -> Self {
        let mut ledger = Self { keep, book: None };
        let _ = ledger.read();
        ledger
    }

    /// Reads the book, if that has not worked yet.
    ///
    /// # Errors
    /// When it cannot be read now. Until then nothing is given, because a book that starts empty would give
    /// everything a second time, and write over the one that is there.
    pub fn read(&mut self) -> Result<(), StoreError> {
        if self.book.is_some() {
            return Ok(());
        }
        let text = self.keep.load().map_err(|why| StoreError::new(Why::NotStored, format!("the book cannot be read: {why}")))?;
        let book = text.as_deref().map(serde_json::from_str);
        self.book = Some(match book {
            Some(Ok(book)) => book,
            Some(Err(_)) => {
                // The stores hand over again what was not finished, and list what is owned. Only balances are lost.
                self.keep.set_aside(text.as_deref().unwrap_or_default());
                Book::default()
            }
            None => Book::default(),
        });
        Ok(())
    }

    fn change<T>(&mut self, change: impl FnOnce(&mut Book) -> T) -> Result<T, StoreError> {
        self.read()?;
        let mut next = self.book.clone().unwrap_or_default();
        let made = change(&mut next);
        if self.book.as_ref() != Some(&next) {
            let not_stored = |why: String| StoreError::new(Why::NotStored, format!("the book cannot be saved: {why}"));
            let text = serde_json::to_string(&next).map_err(|e| not_stored(e.to_string()))?;
            self.keep.save(&text).map_err(not_stored)?;
            self.book = Some(next);
        }
        Ok(made)
    }

    /// Gives what `purchase` gives, unless that was done, or takes back what a refund takes, unless that was done.
    /// `items` are its products as the app sells them.
    ///
    /// # Errors
    /// When it could not be written down. Then nothing was given, and the purchase must not be finished.
    pub fn give(&mut self, purchase: &Purchase, items: &[(Line, u32)], partial: PartialRefund, now: u64) -> Result<Granted, StoreError> {
        let is_consumed = items.iter().any(|(line, _)| line.kind == ProductKind::Consumable);
        self.change(|book| {
            for (line, _) in items {
                let lasts = line.period.map(Period::about_ms);
                if let Some(fact) = Fact::of(purchase, &line.id, line.kind, lasts, partial, now) {
                    book.facts.learn(fact);
                }
                book.open.remove(&line.id);
            }
            let mut given = book.given.get(&key(purchase)).cloned().unwrap_or_default();
            // Without units and known: it was refunded before it arrived. Only newer news can give it after all.
            if given.units.is_empty() && !purchase.is_taken() && purchase.signed_at >= given.said_at {
                for (line, quantity) in items.iter().filter(|(line, _)| line.kind == ProductKind::Consumable) {
                    let units = i64::from(line.units) * i64::from(*quantity);
                    *given.units.entry(line.opens.clone()).or_default() += units;
                    *book.balances.entry(line.opens.clone()).or_default() += units;
                }
            }
            if purchase.signed_at >= given.said_at {
                given.said_at = purchase.signed_at;
                for (name, units) in &given.units {
                    let is_due = share(*units, purchase, partial);
                    let was = given.taken.insert(name.clone(), is_due).unwrap_or(0);
                    // The difference, so that the second message about a refund takes nothing, and its reversal
                    // gives back what was taken.
                    *book.balances.entry(name.clone()).or_default() += was - is_due;
                }
            }
            given.is_settled |= purchase.is_settled;
            if purchase.shop == Shop::Play && !given.is_settled && given.settle_by.is_none() {
                let prepaid = items.iter().find(|(line, _)| line.is_prepaid).and_then(|(line, _)| line.period);
                given.settle_by = Some(play::settle_by(purchase.bought_at, prepaid));
            }
            book.given.insert(key(purchase), given);
        })?;
        // What the list says that it came in, and not what the book says: Apple brings a purchase again that nobody
        // finished, and the book may think that somebody had.
        Ok(Granted { key: key(purchase), id: purchase.id.clone(), is_consumed, is_settled: purchase.is_settled })
    }

    /// Takes in what is known about access and gives nothing that is counted. Nothing can be finished on it.
    ///
    /// # Errors
    /// As [`Self::give`].
    pub fn learn(&mut self, fact: Fact) -> Result<bool, StoreError> {
        self.change(|book| book.facts.learn(fact))
    }

    /// Takes in what the app's server answered, unless a newer answer is known. The server counts: its balances
    /// replace those of the phone.
    ///
    /// # Errors
    /// As [`Self::give`].
    pub fn hear(&mut self, claimed: &Claimed, now: u64) -> Result<(), StoreError> {
        self.change(|book| {
            if claimed.version < book.server_version {
                return;
            }
            book.server_version = claimed.version;
            for fact in &claimed.facts {
                book.facts.learn(Fact { source: Source::Server, heard_at: now, ..fact.clone() });
            }
            for (name, balance) in &claimed.balances {
                book.balances.insert(name.clone(), *balance);
            }
        })
    }

    /// Notes that the store knows.
    ///
    /// # Errors
    /// As [`Self::give`]. The store is then told again, which does no harm.
    pub fn settled(&mut self, granted: &Granted) -> Result<(), StoreError> {
        self.change(|book| {
            if let Some(given) = book.given.get_mut(&granted.key) {
                (given.is_settled, given.settle_by) = (true, None);
            }
        })
    }

    /// Notes that a purchase of `product` was started and has not ended. The stronger doubt stays.
    ///
    /// # Errors
    /// As [`Self::give`].
    pub fn mark_open(&mut self, product: &ProductId, open: Open, now: u64) -> Result<(), StoreError> {
        self.change(|book| {
            let entry = book.open.entry(product.clone()).or_insert((open, now));
            if open == Open::NoAnswer {
                entry.0 = open;
            }
        })
    }

    /// Forgets that `product` waits, because the customer does not want to hear of it any more. If it comes, it is
    /// delivered all the same.
    ///
    /// # Errors
    /// As [`Self::give`].
    pub fn dismiss(&mut self, product: &ProductId) -> Result<(), StoreError> {
        self.change(|book| {
            book.open.remove(product);
        })
    }

    /// Takes `units` of `name` out of the balance, or says that there are not so many.
    ///
    /// # Errors
    /// As [`Self::give`]. Then nothing was spent.
    pub fn spend(&mut self, name: &str, units: u32) -> Result<bool, StoreError> {
        let units = i64::from(units);
        self.change(|book| match book.balances.get_mut(name) {
            Some(balance) if *balance >= units => {
                *balance -= units;
                true
            }
            _ => units == 0,
        })
    }

    /// What is left of `name`. It is below zero when something was refunded that had been spent.
    #[must_use]
    pub fn balance(&self, name: &str) -> i64 {
        self.book.as_ref().and_then(|book| book.balances.get(name).copied()).unwrap_or(0)
    }

    /// Whether somebody has one of the products that `opens` names. See [`Facts::entitlement`].
    #[must_use]
    pub fn entitlement(&self, opens: impl Fn(&ProductId) -> bool, now: u64, opened: u64) -> Entitlement {
        self.book.as_ref().map_or_else(Entitlement::nothing, |book| book.facts.entitlement(opens, now, opened))
    }

    /// Whether a purchase of `product` was started and has not ended.
    #[must_use]
    pub fn is_open(&self, product: &ProductId) -> Option<Open> {
        self.book.as_ref()?.open.get(product).map(|(open, _)| *open)
    }

    /// The purchase that `product` rests on now.
    #[must_use]
    pub fn latest(&self, product: &ProductId) -> Option<PurchaseId> {
        let facts = self.book.iter().flat_map(|book| book.facts.iter());
        facts.filter(|fact| fact.product == *product).max_by_key(|fact| fact.bought_at).map(|fact| fact.purchase.clone())
    }

    /// When the next thing ends by itself.
    #[must_use]
    pub fn next_end(&self, now: u64) -> Option<u64> {
        self.book.as_ref()?.facts.next_end(now)
    }

    /// Whether the purchase was given.
    #[must_use]
    pub fn has(&self, purchase: &Purchase) -> bool {
        self.book.as_ref().is_some_and(|book| book.given.contains_key(&key(purchase)))
    }

    /// The purchases that were given and that Play does not know of, with the time at which it gives the money
    /// back. Anything here for more than a minute is a fault worth looking at.
    #[must_use]
    pub fn owed_to_play(&self) -> Vec<(String, u64)> {
        let given = self.book.iter().flat_map(|book| &book.given);
        given.filter(|(_, given)| !given.is_settled).filter_map(|(key, given)| Some((key.clone(), given.settle_by?))).collect()
    }
}

/// How much of `units` a purchase has lost, in all.
fn share(units: i64, purchase: &Purchase, partial: PartialRefund) -> i64 {
    let Some(taken) = purchase.taken.filter(|_| purchase.is_taken()) else { return 0 };
    match (taken.share, partial) {
        (Share::Whole, _) | (Share::Part(_), PartialRefund::EndAccess) => units,
        (Share::Part(_), PartialRefund::KeepAll) => 0,
        // Rounded down: in doubt the customer keeps one.
        (Share::Part(share), PartialRefund::TakeShare) => units * i64::from(share) / 100_000,
    }
}

/// Whether anything can be given for `purchase` at all.
pub(crate) const fn is_paid(purchase: &Purchase) -> bool {
    !matches!(purchase.stage, Stage::Pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_store_contract::{Checked, Item, Loss, Ownership, Proof, Taken};

    fn coins() -> Vec<(Line, u32)> {
        let catalog = crate::Catalog::read("[store.products]\ncoins = \"consumable coins 100\"\n").unwrap();
        vec![(catalog.lines()[0].clone(), 3)]
    }

    fn purchase(signed_at: u64, taken: Option<Taken>) -> Purchase {
        Purchase {
            shop: Shop::AppStore,
            environment: Environment::Xcode,
            id: "7".into(),
            line: "7".into(),
            items: vec![Item { product: "coins".into(), quantity: 3 }],
            kind: Some(ProductKind::Consumable),
            group: None,
            stage: Stage::Bought,
            bought_at: 1,
            until: None,
            signed_at,
            taken,
            ownership: Ownership::Purchased,
            account: None,
            is_settled: false,
            proof: Proof::None,
            checked: Checked::Verified,
        }
    }

    const fn refund(share: Share) -> Option<Taken> {
        Some(Taken { at: 5, loss: Loss::Refund, share })
    }

    #[test]
    fn three_packs_are_given_once_also_after_a_crash() {
        let keep = MemoryKeep::default();
        let mut ledger = Ledger::open(Rc::new(keep.clone()));
        for _ in 0..3 {
            ledger.give(&purchase(1, None), &coins(), PartialRefund::KeepAll, 1).unwrap();
        }
        assert_eq!(ledger.balance("coins"), 300);
        let mut again = Ledger::open(Rc::new(keep));
        again.give(&purchase(9, None), &coins(), PartialRefund::KeepAll, 9).unwrap();
        assert_eq!(again.balance("coins"), 300);
    }

    #[test]
    fn what_was_not_written_down_was_not_given_and_cannot_be_finished() {
        let keep = MemoryKeep::default();
        keep.break_down(true);
        let mut ledger = Ledger::open(Rc::new(keep.clone()));
        let error = ledger.give(&purchase(1, None), &coins(), PartialRefund::KeepAll, 1).unwrap_err();
        assert_eq!((error.why, ledger.balance("coins")), (Why::NotStored, 0));
        keep.break_down(false);
        ledger.give(&purchase(1, None), &coins(), PartialRefund::KeepAll, 1).unwrap();
        assert_eq!(ledger.balance("coins"), 300);
    }

    #[test]
    fn a_refund_is_taken_once_and_given_back_when_it_is_reversed() {
        for (partial, part, whole) in [
            (PartialRefund::KeepAll, 300, 0),
            (PartialRefund::TakeShare, 201, 0),
            (PartialRefund::EndAccess, 0, 0),
        ] {
            let mut ledger = Ledger::open(Rc::new(MemoryKeep::default()));
            let mut give = |purchase: Purchase| {
                ledger.give(&purchase, &coins(), partial, 1).unwrap();
                ledger.balance("coins")
            };
            assert_eq!(give(purchase(1, None)), 300);
            assert_eq!(give(purchase(5, refund(Share::Part(33_300)))), part, "{partial:?}");
            assert_eq!(give(purchase(6, refund(Share::Part(33_300)))), part, "{partial:?}: said twice");
            assert_eq!(give(purchase(7, refund(Share::Whole))), whole);
            assert_eq!(give(purchase(7, refund(Share::Whole))), whole);
            assert_eq!(give(purchase(2, None)), whole, "old news");
            assert_eq!(give(purchase(8, None)), 300, "reversed");
        }
    }

    #[test]
    fn what_was_refunded_before_it_arrived_is_never_given() {
        let mut ledger = Ledger::open(Rc::new(MemoryKeep::default()));
        let mut give = |purchase: Purchase| {
            ledger.give(&purchase, &coins(), PartialRefund::KeepAll, 1).unwrap();
            ledger.balance("coins")
        };
        assert_eq!(give(purchase(5, refund(Share::Whole))), 0);
        assert_eq!(give(purchase(1, None)), 0, "signed before the refund");
        assert_eq!(give(purchase(6, None)), 300, "the refund was reversed");
    }

    /// Xcode's second purchase after "delete all transactions" has the id of the first.
    #[test]
    fn an_id_that_xcode_uses_again_is_another_purchase() {
        let mut ledger = Ledger::open(Rc::new(MemoryKeep::default()));
        let mut give = |purchase: Purchase| {
            ledger.give(&purchase, &coins(), PartialRefund::KeepAll, 1).unwrap();
            ledger.balance("coins")
        };
        assert_eq!(give(purchase(1, None)), 300);
        assert_eq!(give(Purchase { bought_at: 2, ..purchase(2, None) }), 600);
        assert_eq!(give(Purchase { environment: Environment::Sandbox, ..purchase(3, None) }), 900);
        assert_eq!(give(Purchase { environment: Environment::Sandbox, bought_at: 9, ..purchase(4, None) }), 900, "the App Store does not");
    }

    #[test]
    fn a_book_that_cannot_be_read_now_is_not_written_over() {
        struct Locked(MemoryKeep, Cell<bool>);
        impl Keep for Locked {
            fn load(&self) -> Result<Option<String>, String> {
                if self.1.get() { Err("locked".into()) } else { self.0.load() }
            }
            fn save(&self, text: &str) -> Result<(), String> {
                self.0.save(text)
            }
        }
        let keep = MemoryKeep::default();
        Ledger::open(Rc::new(keep.clone())).give(&purchase(1, None), &coins(), PartialRefund::KeepAll, 1).unwrap();
        let locked = Rc::new(Locked(keep.clone(), Cell::new(true)));
        let mut ledger = Ledger::open(Rc::clone(&locked) as Rc<dyn Keep>);
        assert_eq!(ledger.give(&purchase(1, None), &coins(), PartialRefund::KeepAll, 1).unwrap_err().why, Why::NotStored);
        assert_eq!(keep.saves(), 1);
        locked.1.set(false);
        ledger.give(&purchase(1, None), &coins(), PartialRefund::KeepAll, 1).unwrap();
        assert_eq!(ledger.balance("coins"), 300);
    }

    #[test]
    fn nobody_spends_what_is_not_there() {
        let mut ledger = Ledger::open(Rc::new(MemoryKeep::default()));
        ledger.give(&purchase(1, None), &coins(), PartialRefund::KeepAll, 1).unwrap();
        assert_eq!(ledger.spend("coins", 250), Ok(true));
        assert_eq!(ledger.spend("coins", 51), Ok(false));
        ledger.give(&purchase(2, refund(Share::Whole)), &coins(), PartialRefund::KeepAll, 2).unwrap();
        assert_eq!(ledger.balance("coins"), -250, "it was spent before it was refunded");
        assert_eq!(ledger.spend("coins", 1), Ok(false));
    }
}
