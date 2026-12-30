//! The app's own books: what was given for which purchase, one for each account of the app and each world of the store. One
//! document, written in one piece.
//!
//! Two rules of money are types here and not advice:
//!
//! - **Given once.** A purchase that is in the book gives nothing a second time, whichever way it arrives.
//! - **Written down, then finished.** [`Shop::settle`](crate::Shop::settle) takes a [`Granted`], and only
//!   `Ledger::give` makes one, after the document was saved.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use scion_platform::secure;
use scion_store_contract::access::{Entitlement, Fact, Facts, PartialRefund, Source};
use scion_store_contract::claim::{Act, Held, Spend};
use scion_store_contract::catalog::Line;
use scion_store_contract::tally::{Tally, key};
use scion_store_contract::{Environment, Ownership, Period, ProductId, ProductKind, Purchase, PurchaseId, Share, Shop, Stage, Taken, play};
use serde::{Deserialize, Serialize};

use crate::error::{StoreError, Why};
use crate::shop::Account;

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
        let books: Option<Books> = self.text.borrow().as_deref().and_then(|text| serde_json::from_str(text).ok());
        books.is_some_and(|books| books.books.values().any(|book| book.tally.has(purchase)))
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

/// What was done with a purchase beside counting it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    /// Whether the store knows that it was delivered.
    is_settled: bool,
    /// Until when it wants to know, if it gives the money back otherwise.
    settle_by: Option<u64>,
    /// Whether the app's own part was done, and not undone since.
    is_delivered: bool,
    /// Whether the app's server has heard that it was taken back.
    is_refund_heard: bool,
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

/// What the app has to do itself for a purchase now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// It is new, or a refund of it was reversed.
    Deliver,
    /// It was delivered, and the store took it back.
    TakeBack,
    Nothing,
}

/// A spending that the server was asked for, without an answer yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Asked {
    spend: Spend,
    /// The answer came later, and nobody got anything for it: the next one of the same kind costs nothing.
    is_paid: bool,
}

/// What one account has, in one world of the store.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    facts: Facts,
    tally: Tally,
    told: BTreeMap<String, Told>,
    open: BTreeMap<ProductId, (Open, u64)>,
    /// `shop line`: whether it was believed, or refused.
    lines: BTreeMap<String, bool>,
    /// What the app's server counts. The tally then has only what was given before there was a server.
    served: Option<BTreeMap<String, i64>>,
    /// The world the server found the purchases in.
    world: Option<Environment>,
    /// What the server has said that it has, and what no store brings again: to hand it in again if the server loses it.
    handed: Vec<(String, Act)>,
    asked: Vec<Asked>,
}

/// So many of each kind are kept to be handed in again. A transaction of Apple is about 4 KB of text.
const KEPT: usize = 16;

/// Every book of this phone. One text, written in one piece.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Books {
    /// The world of Apple that this app was in last.
    place: Option<Environment>,
    /// By [`At`].
    books: BTreeMap<String, Book>,
    /// `shop line`: the account that had a purchase first which names nobody.
    owners: BTreeMap<String, String>,
}

/// Which book: whose, and in which world. **A purchase from TestFlight is not one in the App Store**, and what one account of the
/// app bought is not the next one's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct At {
    pub(crate) account: Option<Account>,
    /// `None` at Play, where a phone cannot tell a tester from a customer.
    pub(crate) place: Option<Environment>,
}

impl At {
    fn name(&self) -> String {
        let place = self.place.map_or_else(|| "Play".to_owned(), |place| format!("{place:?}"));
        format!("{} {place}", self.account.as_ref().map_or("-", Account::as_str))
    }
}

fn line_of(shop: Shop, line: &PurchaseId) -> String {
    format!("{shop:?} {}", line.as_str())
}

/// Proof that a purchase was given and written down. Nothing else can finish one.
#[derive(Debug)]
pub struct Granted {
    at: At,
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

/// The books, and where they are kept.
pub(crate) struct Ledger {
    keep: Rc<dyn Keep>,
    /// `None` until they could be read.
    books: Option<Books>,
}

type Kept<T> = Result<T, StoreError>;

impl Ledger {
    /// The books in `keep`. If they cannot be read now, [`Self::read`] tries again.
    pub(crate) fn open(keep: Rc<dyn Keep>) -> Self {
        let mut ledger = Self { keep, books: None };
        let _ = ledger.read();
        ledger
    }

    /// Reads the books, if that has not worked yet. Until then nothing is given, because a book that starts empty would
    /// give everything a second time, and write over the one that is there.
    pub(crate) fn read(&mut self) -> Kept<()> {
        if self.books.is_some() {
            return Ok(());
        }
        let text = self.keep.load().map_err(|why| StoreError::new(Why::NotStored, format!("the book cannot be read: {why}")))?;
        let books = text.as_deref().map(serde_json::from_str);
        self.books = Some(match books {
            Some(Ok(books)) => books,
            Some(Err(_)) => {
                // The stores hand over again what was not finished, and list what is owned. Only balances are lost.
                self.keep.set_aside(text.as_deref().unwrap_or_default());
                Books::default()
            }
            None => Books::default(),
        });
        Ok(())
    }

    fn change_all<T>(&mut self, change: impl FnOnce(&mut Books) -> T) -> Kept<T> {
        self.read()?;
        let mut next = self.books.clone().unwrap_or_default();
        let made = change(&mut next);
        if self.books.as_ref() != Some(&next) {
            let not_stored = |why: String| StoreError::new(Why::NotStored, format!("the book cannot be saved: {why}"));
            let text = serde_json::to_string(&next).map_err(|e| not_stored(e.to_string()))?;
            self.keep.save(&text).map_err(not_stored)?;
            self.books = Some(next);
        }
        Ok(made)
    }

    fn change<T>(&mut self, at: &At, change: impl FnOnce(&mut Book) -> T) -> Kept<T> {
        self.change_all(|books| change(books.books.entry(at.name()).or_default()))
    }

    fn book(&self, at: &At) -> Option<&Book> {
        self.books.as_ref()?.books.get(&at.name())
    }

    // ---- Which book ----

    /// The world of Apple this app was in last. A new one is taken for the real one.
    pub(crate) fn place(&self) -> Environment {
        self.books.as_ref().and_then(|books| books.place).unwrap_or(Environment::Production)
    }

    /// This app is in another world now. What `account` had started goes with it, so that a lost answer is not forgotten.
    pub(crate) fn move_to(&mut self, account: Option<&Account>, place: Environment) -> Kept<()> {
        let from = At { account: account.cloned(), place: Some(self.place()) };
        let to = At { place: Some(place), ..from.clone() };
        self.change_all(|books| {
            if from != to {
                let open = books.books.get_mut(&from.name()).map(|book| std::mem::take(&mut book.open)).unwrap_or_default();
                if !open.is_empty() {
                    books.books.entry(to.name()).or_default().open.extend(open);
                }
            }
            books.place = Some(place);
        })
    }

    /// `account` signed in, and has from now on what was bought on this phone before anybody had.
    pub(crate) fn adopt(&mut self, account: &Account) -> Kept<()> {
        self.change_all(|books| {
            let nobodys: Vec<String> = books.books.keys().filter(|name| name.starts_with("- ")).cloned().collect();
            for name in nobodys {
                let Some(Book { facts, tally, told, open, lines, .. }) = books.books.remove(&name) else { continue };
                let line = format!("{}{}", account.as_str(), &name[1..]);
                let theirs = books.books.entry(line).or_default();
                facts.iter().for_each(|fact| {
                    theirs.facts.learn(fact.clone());
                });
                theirs.tally.join(tally);
                for (key, was) in told {
                    theirs.told.entry(key).or_insert(was);
                }
                theirs.open.extend(open);
                for (line, is_believed) in lines {
                    if is_believed {
                        books.owners.entry(line.clone()).or_insert_with(|| account.as_str().to_owned());
                    }
                    theirs.lines.entry(line).or_insert(is_believed);
                }
            }
        })
    }

    /// Whether `purchase` is for whoever is at `at`, as far as a phone can tell. One that names nobody is for whoever has it first.
    pub(crate) fn is_theirs(&self, at: &At, purchase: &Purchase) -> bool {
        // The members of a family each have one, and it cannot name them.
        if purchase.ownership == Ownership::FamilyShared {
            return true;
        }
        let first = || self.books.as_ref()?.owners.get(&line_of(purchase.shop, &purchase.line)).map(String::as_str);
        let owner = purchase.account.as_deref().or_else(first);
        owner.is_none_or(|owner| at.account.as_ref().is_some_and(|account| account.as_str().eq_ignore_ascii_case(owner)))
    }

    /// Notes that whoever is at `at` had `purchase` first, before anybody could give it.
    pub(crate) fn seen(&mut self, at: &At, purchase: &Purchase) -> Kept<()> {
        self.change_all(|books| books.is_first(at, purchase))
    }

    /// Whether somebody else had the line first.
    pub(crate) fn is_anothers(&self, at: &At, shop: Shop, line: &PurchaseId) -> bool {
        let owner = self.books.as_ref().and_then(|books| books.owners.get(&line_of(shop, line)));
        owner.is_some_and(|owner| at.account.as_ref().is_none_or(|account| account.as_str() != owner))
    }

    // ---- What is given ----

    /// Gives what `purchase` gives, unless that was done, or takes back what a refund takes, unless that was done.
    /// `items` are its products as the app sells them. With `is_served` the app's server has it, and says what it opens and
    /// counts: here it is only noted.
    ///
    /// # Errors
    /// When it could not be written down. Then nothing was given, and the purchase must not be finished.
    pub(crate) fn give(&mut self, at: &At, purchase: &Purchase, items: &[(Line, u32)], partial: PartialRefund, is_served: bool, now: u64) -> Kept<Granted> {
        let is_consumed = items.iter().any(|(line, _)| line.kind == ProductKind::Consumable);
        let name = line_of(purchase.shop, &purchase.line);
        self.change_all(|books| {
            books.is_first(at, purchase);
            let book = books.books.entry(at.name()).or_default();
            book.lines.insert(name, true);
            if is_served {
                book.tally.give(purchase, &uncounted(items), partial);
            } else {
                book.learn_from(purchase, items, partial, now);
                book.tally.give(purchase, items, partial);
            }
            for (line, _) in items {
                book.open.remove(&line.id);
            }
            let told = book.told.entry(key(purchase)).or_default();
            told.is_delivered = !is_gone(purchase, partial) && (told.is_delivered || purchase.stage == Stage::Bought);
            told.is_refund_heard = is_served && purchase.is_taken();
            told.is_settled |= purchase.is_settled;
            if purchase.shop == Shop::Play && !told.is_settled && told.settle_by.is_none() {
                let prepaid = items.iter().find(|(line, _)| line.is_prepaid).and_then(|(line, _)| line.period);
                told.settle_by = Some(play::settle_by(purchase.bought_at, prepaid));
            }
        })?;
        // What the list says that it came in, and not what the book says: Apple brings a purchase again that nobody
        // finished, and the book may think that somebody had.
        Ok(Granted { at: at.clone(), key: key(purchase), id: purchase.id.clone(), is_consumed, is_settled: purchase.is_settled })
    }

    /// What the app itself has to do for `purchase`, beside what the book does.
    pub(crate) fn step(&self, at: &At, purchase: &Purchase, partial: PartialRefund) -> Step {
        let is_delivered = self.book(at).and_then(|book| book.told.get(&key(purchase))).is_some_and(|told| told.is_delivered);
        match (is_gone(purchase, partial), is_delivered) {
            (false, false) if purchase.stage == Stage::Bought => Step::Deliver,
            (true, true) => Step::TakeBack,
            _ => Step::Nothing,
        }
    }

    /// Opens what `purchase` opens until the server has answered. What it had refused stays closed.
    pub(crate) fn open_meanwhile(&mut self, at: &At, purchase: &Purchase, items: &[(Line, u32)], partial: PartialRefund, now: u64) -> Kept<()> {
        let name = line_of(purchase.shop, &purchase.line);
        self.change(at, |book| {
            if book.lines.get(&name) != Some(&false) {
                book.lines.insert(name, true);
                book.learn_from(purchase, items, partial, now);
            }
        })
    }

    /// Somebody who has to know said that `purchase` is not this account's, or not genuine. What was opened for it closes, and a
    /// status of it opens nothing.
    pub(crate) fn refuse(&mut self, at: &At, purchase: &Purchase) -> Kept<()> {
        let name = line_of(purchase.shop, &purchase.line);
        self.change_all(|books| {
            if at.account.as_ref().is_some_and(|account| books.owners.get(&name).is_some_and(|owner| owner == account.as_str())) {
                books.owners.remove(&name);
            }
            let book = books.books.entry(at.name()).or_default();
            book.facts.forget(purchase.shop, &purchase.line);
            book.lines.insert(name, false);
            book.handed.retain(|(name, _)| *name != key(purchase));
        })
    }

    /// Takes in how a subscription stands. **What a phone hears opens something only if the purchase itself was believed**: a status
    /// comes without a proof of its own.
    pub(crate) fn learn(&mut self, at: &At, fact: Fact, now: u64) -> Kept<()> {
        let is_known = self.book(at).and_then(|book| book.lines.get(&line_of(fact.shop, &fact.line)).copied());
        let is_believed = match is_known {
            Some(is_believed) => is_believed || fact.source == Source::Server,
            None if fact.source == Source::Server => true,
            // It says why the door is closed, to somebody on a new phone. Not to one account about another.
            None => at.account.is_none() && !self.is_anothers(at, fact.shop, &fact.line) && !fact.is_open(now),
        };
        if !is_believed {
            return Ok(());
        }
        self.change(at, |book| {
            book.facts.learn(fact);
        })
    }

    /// Another plan took the place of the one bought with `old` at Play, which gives nothing more by itself.
    pub(crate) fn replaced(&mut self, at: &At, old: &PurchaseId, now: u64) -> Kept<()> {
        self.change(at, |book| book.facts.only(old, &[], now))
    }

    // ---- The app's server ----

    /// Takes in what the app's server answered. It is the newest there is: only one question is under way at a time.
    pub(crate) fn hear(&mut self, at: &At, held: &Held, now: u64) -> Kept<()> {
        self.change(at, |book| {
            book.world = Some(held.world);
            book.served = Some(held.balances.clone());
            for fact in &held.facts {
                book.lines.insert(line_of(fact.shop, &fact.line), true);
                if fact.shop == Shop::Play {
                    // What the phone made of a list without a date.
                    book.facts.yield_to_server(&fact.line);
                }
                book.facts.learn(Fact { source: Source::Server, heard_at: now, ..fact.clone() });
            }
            // It counts them from now on.
            for name in &held.known {
                book.tally.let_go(name);
            }
        })
    }

    /// In which world to ask the server.
    pub(crate) fn world(&self, at: &At) -> Environment {
        at.place.or_else(|| self.book(at)?.world).unwrap_or(Environment::Production)
    }

    /// Keeps what the server has taken, if no store brings it again.
    pub(crate) fn hand(&mut self, at: &At, name: String, act: Act) -> Kept<()> {
        self.change(at, |book| {
            if book.handed.iter().any(|(known, _)| *known == name) {
                return;
            }
            let kind = std::mem::discriminant(&act);
            book.handed.push((name, act));
            let same = |act: &Act| std::mem::discriminant(act) == kind;
            if book.handed.iter().filter(|(_, act)| same(act)).count() > KEPT
                && let Some(oldest) = book.handed.iter().position(|(_, act)| same(act))
            {
                book.handed.remove(oldest);
            }
        })
    }

    /// What the server was given, in that order.
    pub(crate) fn handed(&self, at: &At) -> Vec<(String, Act)> {
        self.book(at).map(|book| book.handed.clone()).unwrap_or_default()
    }

    /// Stops to hand something in again.
    pub(crate) fn drop_handed(&mut self, at: &At, name: &str) -> Kept<()> {
        self.change(at, |book| book.handed.retain(|(known, _)| known != name))
    }

    /// Whether the server has to be told of a refund that it may not have heard of.
    pub(crate) fn is_refund_new(&self, at: &At, purchase: &Purchase) -> bool {
        purchase.is_taken() && !self.book(at).and_then(|book| book.told.get(&key(purchase))).is_some_and(|told| told.is_refund_heard)
    }

    // ---- Spending ----

    /// Takes `units` of `name` out of what this phone counts, or says that there are not so many.
    ///
    /// # Errors
    /// As [`Self::give`]. Then nothing was spent.
    pub(crate) fn spend(&mut self, at: &At, name: &str, units: u32) -> Kept<bool> {
        self.change(at, |book| book.tally.spend(name, units))
    }

    /// How much of `name` this phone counts itself although there is a server: from the time before there was one.
    pub(crate) fn own(&self, at: &At, name: &str) -> u32 {
        self.book(at).map_or(0, |book| u32::try_from(book.tally.balance(name).max(0)).unwrap_or(u32::MAX))
    }

    /// Writes down that the server is asked to spend, before it is. If the answer to the same question was lost before, it is that
    /// one again, unless it is among `under_way`. The second value: it is paid already.
    pub(crate) fn begin_spend(&mut self, at: &At, name: &str, units: u32, under_way: &BTreeSet<String>, new_id: impl FnOnce() -> String) -> Kept<(Spend, bool)> {
        self.change(at, |book| {
            let is_same = |asked: &&Asked| asked.spend.what == name && asked.spend.units == units && !under_way.contains(&asked.spend.id);
            if let Some(asked) = book.asked.iter().find(is_same) {
                return (asked.spend.clone(), asked.is_paid);
            }
            let spend = Spend { id: new_id(), what: name.to_owned(), units };
            book.asked.push(Asked { spend: spend.clone(), is_paid: false });
            (spend, false)
        })
    }

    /// The answer to a spending came, and whoever asked hears it now. `own` of what the phone counts goes with it.
    pub(crate) fn end_spend(&mut self, at: &At, spend: &Spend, own: u32) -> Kept<()> {
        self.change(at, |book| {
            book.asked.retain(|asked| asked.spend.id != spend.id);
            book.tally.spend(&spend.what, own);
        })
    }

    /// The names of the spendings without an answer.
    pub(crate) fn asked(&self, at: &At) -> Vec<Spend> {
        self.book(at).map(|book| book.asked.iter().map(|asked| asked.spend.clone()).collect()).unwrap_or_default()
    }

    /// The server says now what became of `spend`, and nobody waits for it any more.
    pub(crate) fn resolve_spend(&mut self, at: &At, spend: &Spend, is_paid: bool) -> Kept<()> {
        self.change(at, |book| {
            if is_paid {
                book.asked.iter_mut().filter(|asked| asked.spend.id == spend.id).for_each(|asked| asked.is_paid = true);
            } else {
                book.asked.retain(|asked| asked.spend.id != spend.id);
            }
        })
    }

    // ---- What is on its way ----

    /// Notes that the store knows.
    ///
    /// # Errors
    /// As [`Self::give`]. The store is then told again, which does no harm.
    pub(crate) fn settled(&mut self, granted: &Granted) -> Kept<()> {
        self.change(&granted.at, |book| {
            if let Some(told) = book.told.get_mut(&granted.key) {
                (told.is_settled, told.settle_by) = (true, None);
            }
        })
    }

    /// Notes that a purchase of `product` was started and has not ended. The stronger doubt stays.
    pub(crate) fn mark_open(&mut self, at: &At, product: &ProductId, open: Open, now: u64) -> Kept<()> {
        self.change(at, |book| {
            let entry = book.open.entry(product.clone()).or_insert((open, now));
            if open == Open::NoAnswer {
                entry.0 = open;
            }
        })
    }

    /// Forgets that `products` wait. If they come, they are delivered all the same.
    pub(crate) fn dismiss<'a>(&mut self, at: &At, products: impl IntoIterator<Item = &'a ProductId>) -> Kept<()> {
        self.change(at, |book| {
            for product in products {
                book.open.remove(product);
            }
        })
    }

    // ---- What there is ----

    /// What is left of `name`. It is below zero when something was refunded that had been spent.
    pub(crate) fn balance(&self, at: &At, name: &str) -> i64 {
        self.book(at).map_or(0, |book| book.tally.balance(name) + book.served.as_ref().and_then(|served| served.get(name)).copied().unwrap_or(0))
    }

    /// Whether somebody has one of the products that `opens` names. See [`Facts::entitlement`].
    pub(crate) fn entitlement(&self, at: &At, opens: impl Fn(&ProductId) -> bool, now: u64, opened: u64) -> Entitlement {
        self.book(at).map_or_else(Entitlement::nothing, |book| book.facts.entitlement(opens, now, opened))
    }

    /// Everything that is open now.
    pub(crate) fn open_facts(&self, at: &At, now: u64) -> Vec<Fact> {
        self.book(at).map(|book| book.facts.open(now).cloned().collect()).unwrap_or_default()
    }

    /// Whether anything is counted here.
    pub(crate) fn has_a_balance(&self, at: &At) -> bool {
        let served = self.book(at).and_then(|book| book.served.as_ref()).into_iter().flat_map(BTreeMap::values);
        served.into_iter().any(|balance| *balance > 0)
    }

    /// Whether a purchase of `product` was started and has not ended.
    pub(crate) fn is_open(&self, at: &At, product: &ProductId) -> Option<Open> {
        self.book(at)?.open.get(product).map(|(open, _)| *open)
    }

    /// The purchase that `product` rests on now.
    pub(crate) fn latest(&self, at: &At, product: &ProductId) -> Option<PurchaseId> {
        let facts = self.book(at)?.facts.iter();
        facts.filter(|fact| fact.product == *product).max_by_key(|fact| fact.bought_at).map(|fact| fact.purchase.clone())
    }

    /// When the next thing ends by itself.
    pub(crate) fn next_end(&self, at: &At, now: u64) -> Option<u64> {
        self.book(at)?.facts.next_end(now)
    }

    /// Whether the purchase was given.
    pub(crate) fn has(&self, at: &At, purchase: &Purchase) -> bool {
        self.book(at).is_some_and(|book| book.tally.has(purchase))
    }

    /// The purchases that were given and that Play does not know of, with the time at which it gives the money
    /// back. Anything here for more than a minute is a fault worth looking at.
    pub(crate) fn owed_to_play(&self) -> Vec<(String, u64)> {
        let told = self.books.iter().flat_map(|books| books.books.values()).flat_map(|book| &book.told);
        told.filter(|(_, told)| !told.is_settled).filter_map(|(key, told)| Some((key.clone(), told.settle_by?))).collect()
    }
}

impl Books {
    /// A purchase that names nobody is for whoever has it first. The members of a family each have one.
    fn is_first(&mut self, at: &At, purchase: &Purchase) {
        if let Some(account) = at.account.as_ref().filter(|_| purchase.ownership != Ownership::FamilyShared) {
            self.owners.entry(line_of(purchase.shop, &purchase.line)).or_insert_with(|| account.as_str().to_owned());
        }
    }
}

impl Book {
    fn learn_from(&mut self, purchase: &Purchase, items: &[(Line, u32)], partial: PartialRefund, now: u64) {
        for (line, _) in items {
            let lasts = line.period.map(Period::about_ms);
            if let Some(fact) = Fact::of(purchase, &line.id, line.kind, lasts, partial, now) {
                self.facts.learn(fact);
            }
        }
        if purchase.shop == Shop::Play {
            let products: Vec<ProductId> = items.iter().map(|(line, _)| line.id.clone()).collect();
            self.facts.only(&purchase.line, &products, now);
        }
    }
}

/// `items` without what is counted, for a phone whose server counts.
fn uncounted(items: &[(Line, u32)]) -> Vec<(Line, u32)> {
    items.iter().map(|(line, quantity)| (Line { units: 0, ..line.clone() }, *quantity)).collect()
}

/// Whether nothing of `purchase` is left.
fn is_gone(purchase: &Purchase, partial: PartialRefund) -> bool {
    let is_whole = |taken: Taken| taken.share == Share::Whole || partial == PartialRefund::EndAccess;
    purchase.is_taken() && purchase.taken.is_some_and(is_whole)
}

/// Whether anything can be given for `purchase` at all.
pub(crate) const fn is_paid(purchase: &Purchase) -> bool {
    !matches!(purchase.stage, Stage::Pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_store_contract::catalog::Catalog;
    use scion_store_contract::{Checked, Item, Loss, Proof};

    fn coins() -> Vec<(Line, u32)> {
        let catalog = Catalog::read("[store.products]\ncoins = \"consumable coins 100\"\n").unwrap();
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

    const AT: At = At { account: None, place: Some(Environment::Xcode) };

    const fn refund(share: Share) -> Option<Taken> {
        Some(Taken { at: 5, loss: Loss::Refund, share })
    }

    #[test]
    fn three_packs_are_given_once_also_after_a_crash() {
        let keep = MemoryKeep::default();
        let mut ledger = Ledger::open(Rc::new(keep.clone()));
        for _ in 0..3 {
            ledger.give(&AT, &purchase(1, None), &coins(), PartialRefund::KeepAll, false, 1).unwrap();
        }
        assert_eq!(ledger.balance(&AT, "coins"), 300);
        let mut again = Ledger::open(Rc::new(keep));
        again.give(&AT, &purchase(9, None), &coins(), PartialRefund::KeepAll, false, 9).unwrap();
        assert_eq!(again.balance(&AT, "coins"), 300);
    }

    #[test]
    fn what_was_not_written_down_was_not_given_and_cannot_be_finished() {
        let keep = MemoryKeep::default();
        keep.break_down(true);
        let mut ledger = Ledger::open(Rc::new(keep.clone()));
        let error = ledger.give(&AT, &purchase(1, None), &coins(), PartialRefund::KeepAll, false, 1).unwrap_err();
        assert_eq!((error.why, ledger.balance(&AT, "coins")), (Why::NotStored, 0));
        keep.break_down(false);
        ledger.give(&AT, &purchase(1, None), &coins(), PartialRefund::KeepAll, false, 1).unwrap();
        assert_eq!(ledger.balance(&AT, "coins"), 300);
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
                ledger.give(&AT, &purchase, &coins(), partial, false, 1).unwrap();
                ledger.balance(&AT, "coins")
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
            ledger.give(&AT, &purchase, &coins(), PartialRefund::KeepAll, false, 1).unwrap();
            ledger.balance(&AT, "coins")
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
            ledger.give(&AT, &purchase, &coins(), PartialRefund::KeepAll, false, 1).unwrap();
            ledger.balance(&AT, "coins")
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
        Ledger::open(Rc::new(keep.clone())).give(&AT, &purchase(1, None), &coins(), PartialRefund::KeepAll, false, 1).unwrap();
        let locked = Rc::new(Locked(keep.clone(), Cell::new(true)));
        let mut ledger = Ledger::open(Rc::clone(&locked) as Rc<dyn Keep>);
        assert_eq!(ledger.give(&AT, &purchase(1, None), &coins(), PartialRefund::KeepAll, false, 1).unwrap_err().why, Why::NotStored);
        assert_eq!(keep.saves(), 1);
        locked.1.set(false);
        ledger.give(&AT, &purchase(1, None), &coins(), PartialRefund::KeepAll, false, 1).unwrap();
        assert_eq!(ledger.balance(&AT, "coins"), 300);
    }

    #[test]
    fn nobody_spends_what_is_not_there() {
        let mut ledger = Ledger::open(Rc::new(MemoryKeep::default()));
        ledger.give(&AT, &purchase(1, None), &coins(), PartialRefund::KeepAll, false, 1).unwrap();
        assert_eq!(ledger.spend(&AT, "coins", 250), Ok(true));
        assert_eq!(ledger.spend(&AT, "coins", 51), Ok(false));
        ledger.give(&AT, &purchase(2, refund(Share::Whole)), &coins(), PartialRefund::KeepAll, false, 2).unwrap();
        assert_eq!(ledger.balance(&AT, "coins"), -250, "it was spent before it was refunded");
        assert_eq!(ledger.spend(&AT, "coins", 1), Ok(false));
    }
}
