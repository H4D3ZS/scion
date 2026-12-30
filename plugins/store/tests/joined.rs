//! **The app's half and the server's half, joined:** the real [`Desk`] behind the real [`Store`], over fake stores whose purchases
//! are signed, with JSON in between. What each half makes of the other is not assumed anywhere here.
//!
//! What it says nothing about: HTTP itself, and how Apple and Google really answer.

#[allow(dead_code, reason = "the tests of the server use the rest")]
#[path = "../../store-server/tests/common/mod.rs"]
mod common;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use common::{Shape, Signer};
use scion_core::Runtime;
use scion_plugin_store::{
    Account, Answer, Ask, Bought, Catalog, Environment, FakeStore, Held, HttpServer, Later, Loss, MemoryKeep, Note, Outcome, PaywallState, ProductKind, Proof,
    Purchase, Refusal, Said, Server, Setup, Share, Shop, Stage, Store, StoreError, Which, Why, now, paywall_state,
};
use scion_store_server::apple::Verifier;
use scion_store_server::book::Book;
use scion_store_server::play::{OneTime, Subscription};
use scion_store_server::route::{ACCOUNT_PATH, Desk, PLAY_PATH};
use scion_store_server::{Doubt, Wrong};
use serde_json::{Value, json};

const PRODUCTS: &str = "[store.products]\nmonthly = \"subscription pro P1M play=pro/monthly\"\nyearly = \"subscription pro P1Y play=pro/yearly\"\nbasic = \"subscription basic P1M\"\n\
    lifetime = \"unlock pro\"\ncoins = \"consumable coins 100\"\ngems = \"consumable gems 5\"\n";
const ADA: &str = "6f9619ff-8b86-4011-b42d-00c04fc964ff";
const BOB: &str = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";
const DAY: u64 = 86_400_000;

fn catalog() -> Catalog {
    Catalog::read(PRODUCTS).unwrap()
}

/// `2026-12-01T00:00:00Z`.
fn written(ms: u64) -> String {
    let days = i64::try_from(ms / DAY).unwrap() + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let (day, month) = (of_year - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    let year = era * 400 + year + i64::from(month < 3);
    let s = ms % DAY / 1000;
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", s / 3600, s / 60 % 60, s % 60, ms % 1000)
}

/// What Google says about a token, from what the fake Play has.
fn googles(purchase: &Purchase, now: u64) -> Value {
    let items = &purchase.items;
    if purchase.kind == Some(ProductKind::Subscription) {
        // One that another plan took the place of has no end of its own any more: it is over.
        let until = purchase.until.unwrap_or(purchase.bought_at);
        let line = |id: &str| {
            let (product, plan) = id.split_once('/').map_or((id, None), |(product, plan)| (product, Some(plan)));
            json!({ "productId": product, "expiryTime": written(until), "autoRenewingPlan": { "autoRenewEnabled": true }, "offerDetails": { "basePlanId": plan } })
        };
        return json!({ "subscriptionState": if until > now { "SUBSCRIPTION_STATE_ACTIVE" } else { "SUBSCRIPTION_STATE_EXPIRED" }, "startTime": written(purchase.bought_at),
            "lineItems": items.iter().map(|item| line(item.product.as_str())).collect::<Vec<_>>(), "externalAccountIdentifiers": { "obfuscatedExternalAccountId": purchase.account } });
    }
    let gone = purchase.taken.filter(|taken| taken.loss == Loss::Refund);
    let state = match (purchase.stage, gone.map(|taken| taken.share)) {
        (Stage::Pending, _) => "PENDING",
        (_, Some(Share::Whole)) => "CANCELLED",
        _ => "PURCHASED",
    };
    let line = |item: &scion_plugin_store::Item| json!({ "productId": item.product, "productOfferDetails": { "quantity": item.quantity, "refundableQuantity": item.quantity } });
    json!({ "productLineItem": items.iter().map(line).collect::<Vec<_>>(), "purchaseStateContext": { "purchaseState": state }, "purchaseCompletionTime": written(purchase.bought_at),
        "obfuscatedExternalAccountId": purchase.account })
}

/// The shop's server, and the two stores as it sees them.
#[derive(Clone)]
struct Town {
    desk: Rc<RefCell<Desk>>,
    signer: Rc<Signer>,
    google: Arc<Mutex<BTreeMap<String, Value>>>,
    is_down: Rc<Cell<bool>>,
    /// How many answers do not arrive. The server has done what it was asked.
    lost: Rc<Cell<usize>>,
    questions: Rc<Cell<usize>>,
}

impl Town {
    fn new() -> Self {
        let signer = Rc::new(Signer::new(&Shape::default()));
        let google: Arc<Mutex<BTreeMap<String, Value>>> = Arc::default();
        let asked = Arc::clone(&google);
        let ask = move |token: &str, is_subscription: bool| {
            let (now, said) = asked.lock().unwrap().get(token).cloned().map(|said| (said["now"].as_u64().unwrap(), said["said"].clone())).ok_or(Doubt::Failed(Wrong::Form("no such token")))?;
            if is_subscription { serde_json::from_value::<Subscription>(said).unwrap().told(token, now) } else { serde_json::from_value::<OneTime>(said).unwrap().told(token, now) }
        };
        let apple = Verifier::new("dev.scion.demo", 42).with_root(&signer.root);
        let desk = Desk { catalog: catalog(), apple, package: "dev.scion.demo".into(), google: Box::new(ask), book: Book::default() };
        Self { desk: Rc::new(RefCell::new(desk)), signer, google, is_down: Rc::default(), lost: Rc::default(), questions: Rc::default() }
    }

    /// A store in which everything can be bought. One for each customer of Apple or Google.
    fn store(&self, which: Which) -> FakeStore {
        let fake = if which == Which::Play { FakeStore::play(&catalog()) } else { FakeStore::app_store(&catalog()) };
        let signer = Rc::clone(&self.signer);
        fake.always(Answer::Buys).signed_by(Environment::Production, move |purchase| {
            let kind = match purchase.kind {
                Some(ProductKind::Consumable) => "Consumable",
                Some(ProductKind::Subscription) => "Auto-Renewable Subscription",
                _ => "Non-Consumable",
            };
            let mut said = json!({
                "transactionId": purchase.id.as_str(), "originalTransactionId": purchase.line.as_str(), "bundleId": "dev.scion.demo", "productId": purchase.items[0].product, "type": kind,
                "quantity": purchase.items[0].quantity, "purchaseDate": purchase.bought_at, "signedDate": purchase.signed_at, "expiresDate": purchase.until, "environment": "Production",
                "appAccountToken": purchase.account.as_ref().map(|account| account.to_uppercase()),
            });
            if let Some(taken) = purchase.taken {
                (said["revocationDate"], said["revocationReason"]) = (taken.at.into(), 0.into());
            }
            Proof::Jws(signer.sign(&said))
        })
    }

    fn phone(&self, fake: &FakeStore, account: Option<&'static str>) -> Phone {
        self.phone_with(fake, &MemoryKeep::default(), account)
    }

    fn phone_with(&self, fake: &FakeStore, keep: &MemoryKeep, account: Option<&'static str>) -> Phone {
        let session = Rc::new(Cell::new(account));
        let wire = Wire { town: self.clone(), fake: fake.clone(), session: Rc::clone(&session) };
        let fake = fake.clone().watching(keep);
        let mut rt = Runtime::new();
        let setup = Setup {
            shop: Some(Rc::new(fake.clone())),
            keep: Some(Rc::new(keep.clone())),
            server: Some(Rc::new(wire)),
            account: account.and_then(Account::issued),
            ..Setup::default()
        };
        let store = rt.build(|cx| Store::open_with(cx, catalog(), setup));
        let mut phone = Phone { town: self.clone(), rt, store, fake, keep: keep.clone(), session };
        phone.settle();
        phone
    }

    fn coins(&self, account: &str) -> i64 {
        self.desk.borrow().book.balance(account, Environment::Production, "coins")
    }

    fn has_pro(&self, account: &str, now: u64) -> bool {
        let desk = self.desk.borrow();
        desk.book.entitlement(&desk.catalog, account, Environment::Production, "pro", now).access.is_open()
    }

    /// Google sends what it says of everything that this store has.
    fn google_says(&self, phone: &mut Phone, voided: bool) {
        let fake = phone.fake.clone();
        let (at, purchases) = phone.rt.enter(|| (Shop::now_ms(&fake), fake.purchases()));
        self.google_knows(&purchases, at);
        for purchase in purchases {
            let about = if voided { json!({ "purchaseToken": purchase.id.as_str(), "productType": 2 }) } else { json!({ "purchaseToken": purchase.id.as_str(), "notificationType": 1 }) };
            let kind = if voided { "voidedPurchaseNotification" } else { "oneTimeProductNotification" };
            let said = json!({ "packageName": "dev.scion.demo", kind: about }).to_string();
            let body = json!({ "message": { "data": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, said), "messageId": "1" } }).to_string();
            assert_eq!(self.desk.borrow_mut().answer(None, "POST", PLAY_PATH, &body, at).status, 200);
        }
    }

    fn google_knows(&self, purchases: &[Purchase], at: u64) {
        let mut google = self.google.lock().unwrap();
        for purchase in purchases.iter().filter(|purchase| purchase.shop == Which::Play) {
            google.insert(purchase.id.as_str().to_owned(), json!({ "now": at, "said": googles(purchase, at) }));
        }
    }
}

/// The way between a phone and the server.
struct Wire {
    town: Town,
    fake: FakeStore,
    /// Whose session the requests have.
    session: Rc<Cell<Option<&'static str>>>,
}

impl Server for Wire {
    fn ask(&self, ask: Ask) -> Later<Held> {
        let town = &self.town;
        town.questions.set(town.questions.get() + 1);
        if town.is_down.get() {
            return now(Err(StoreError::new(Why::Offline, "the server is down")));
        }
        let at = Shop::now_ms(&self.fake);
        town.google_knows(&self.fake.purchases(), at);
        let reply = town.desk.borrow_mut().answer(self.session.get(), "POST", ACCOUNT_PATH, &serde_json::to_string(&ask).unwrap(), at);
        if town.lost.get() > 0 {
            town.lost.set(town.lost.get() - 1);
            return now(Err(StoreError::new(Why::NoAnswer, "the answer was lost")));
        }
        now(HttpServer::read(reply.status, reply.body.as_bytes()))
    }
}

struct Phone {
    town: Town,
    rt: Runtime,
    store: Store,
    fake: FakeStore,
    keep: MemoryKeep,
    session: Rc<Cell<Option<&'static str>>>,
}

impl Phone {
    fn settle(&mut self) {
        for _ in 0..12 {
            self.rt.flush_mutations();
        }
    }

    fn with<T>(&mut self, act: impl FnOnce(&Store) -> T) -> T {
        let made = self.rt.enter(|| act(&self.store));
        self.settle();
        made
    }

    fn pass(&mut self, ms: u64) {
        self.rt.advance_clock(ms);
        self.settle();
    }

    fn look(&mut self) {
        self.with(Store::look);
    }

    fn restart(self) -> Self {
        let Self { town, rt, store, fake, keep, session } = self;
        rt.enter(|| store.now_ms());
        drop((rt, store));
        town.phone_with(&fake, &keep, session.get())
    }

    fn sign_in(&mut self, account: Option<&'static str>) {
        self.session.set(account);
        self.with(|store| store.sign_in(account.and_then(Account::issued)));
    }

    fn buy(&mut self, product: &str) -> Result<Bought, StoreError> {
        self.with(|store| store.buy(product));
        match self.with(Store::said) {
            Some(Said::Purchase(_, end)) => end,
            other => panic!("{other:?}"),
        }
    }

    /// What somebody who spends hears.
    fn spend(&mut self, units: u32) -> Result<bool, Why> {
        let heard = Rc::new(RefCell::new(None));
        let hears = Rc::clone(&heard);
        self.with(|store| store.spend("coins", units, move |end| *hears.borrow_mut() = Some(end)));
        let end = heard.borrow_mut().take().expect("whoever spends hears something");
        end.map_err(|error| error.why)
    }

    fn restore(&mut self) -> Result<usize, StoreError> {
        self.with(Store::restore);
        match self.with(Store::said) {
            Some(Said::Restore(end)) => end,
            other => panic!("{other:?}"),
        }
    }

    fn coins(&mut self) -> i64 {
        self.with(|store| store.balance("coins"))
    }

    fn has(&mut self, name: &str) -> bool {
        self.with(|store| store.has(name))
    }

    fn note(&mut self) -> Option<Note> {
        match self.with(|store| paywall_state(store, "pro")) {
            PaywallState::Selling { note, .. } => note,
            other => panic!("{other:?}"),
        }
    }

    fn is_clean(&mut self) {
        let fake = self.fake.clone();
        assert_eq!(self.rt.enter(|| fake.faults()), Vec::<String>::new());
        assert_eq!(fake.unsettled(), 0, "something was given and not finished");
    }
}

fn both(test: impl Fn(Town, FakeStore)) {
    for which in [Which::AppStore, Which::Play] {
        let town = Town::new();
        let fake = town.store(which);
        test(town, fake);
    }
}

// ---- 1: what was spent stays spent ----

#[test]
fn what_was_spent_stays_spent() {
    both(|town, fake| {
        let mut phone = town.phone(&fake, Some(ADA));
        assert_eq!((phone.buy("lifetime"), phone.buy("coins")), (Ok(Bought::Given), Ok(Bought::Given)));
        assert_eq!((phone.coins(), town.coins(ADA)), (100, 100));
        assert_eq!(phone.spend(60), Ok(true));
        assert_eq!(phone.spend(60), Ok(false), "there are 40");
        phone.look();
        assert_eq!((phone.coins(), town.coins(ADA)), (40, 40));
        let mut phone = phone.restart();
        assert_eq!(phone.coins(), 40);
        phone.is_clean();
    });
}

/// The server took them and the answer did not arrive. Nobody got anything for them, so the next one is that one.
#[test]
fn a_spending_without_an_answer_is_not_taken_twice() {
    for restarts in [false, true] {
        let town = Town::new();
        let mut phone = town.phone(&town.store(Which::AppStore), Some(ADA));
        phone.buy("coins").unwrap();
        town.lost.set(1);
        assert_eq!(phone.spend(30), Err(Why::NoAnswer));
        assert_eq!(town.coins(ADA), 70);
        if restarts {
            phone = phone.restart();
        }
        assert_eq!(phone.spend(30), Ok(true));
        assert_eq!((phone.coins(), town.coins(ADA)), (70, 70), "restarted: {restarts}");
        assert_eq!(phone.spend(30), Ok(true), "the one after that is another one");
        assert_eq!((phone.coins(), town.coins(ADA)), (40, 40));
        // It never got there: nothing was taken.
        town.is_down.set(true);
        assert_eq!(phone.spend(40), Err(Why::Offline));
        town.is_down.set(false);
        phone.look();
        assert_eq!((phone.coins(), town.coins(ADA)), (40, 40));
        phone.is_clean();
    }
}

/// Two taps, and two hints. They are not one spending because they look the same.
#[test]
fn two_spendings_at_once_are_two() {
    let town = Town::new();
    let mut phone = town.phone(&town.store(Which::AppStore), Some(ADA));
    phone.buy("coins").unwrap();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (first, second) = (Rc::clone(&heard), Rc::clone(&heard));
    phone.with(move |store| {
        store.spend("coins", 30, move |end| first.borrow_mut().push(end));
        store.spend("coins", 30, move |end| second.borrow_mut().push(end));
    });
    assert_eq!(*heard.borrow(), [Ok(true), Ok(true)]);
    assert_eq!((phone.coins(), town.coins(ADA)), (40, 40));
}

#[test]
fn two_phones_do_not_spend_the_same_coins() {
    let town = Town::new();
    let mut first = town.phone(&town.store(Which::AppStore), Some(ADA));
    let mut second = town.phone(&town.store(Which::Play), Some(ADA));
    first.buy("coins").unwrap();
    second.look();
    assert_eq!((first.coins(), second.coins()), (100, 100));
    assert_eq!((first.spend(100), second.spend(100)), (Ok(true), Ok(false)));
    assert_eq!((second.coins(), town.coins(ADA)), (0, 0));
}

// ---- 2: a server that forgot ----

#[test]
fn a_server_from_a_backup_is_told_again_and_eats_nothing() {
    both(|town, fake| {
        let mut phone = town.phone(&fake, Some(ADA));
        phone.buy("coins").unwrap();
        let backup = serde_json::to_string(&town.desk.borrow().book).unwrap();
        phone.buy("coins").unwrap();
        assert_eq!(phone.spend(150), Ok(true));
        town.desk.borrow_mut().book = serde_json::from_str(&backup).unwrap();
        assert_eq!(town.coins(ADA), 100);
        assert_eq!(phone.buy("coins"), Ok(Bought::Given));
        assert_eq!((phone.coins(), town.coins(ADA)), (150, 150), "three packs less what was spent");
        // Nothing is left of it at all.
        town.desk.borrow_mut().book = Book::default();
        phone.look();
        assert_eq!((phone.coins(), town.coins(ADA)), (150, 150));
        assert_eq!(phone.fake.charges("coins"), 3);
        phone.is_clean();
    });
}

/// It has the coins that this pays for only after it was told of them again.
#[test]
fn a_spending_at_a_server_that_forgot_is_not_turned_down() {
    let town = Town::new();
    let mut phone = town.phone(&town.store(Which::AppStore), Some(ADA));
    phone.buy("coins").unwrap();
    town.desk.borrow_mut().book = Book::default();
    assert_eq!(phone.spend(80), Ok(true));
    assert_eq!((phone.coins(), town.coins(ADA)), (20, 20));
}

// ---- 3: a server that is older than the app ----

#[test]
fn a_server_with_an_old_catalogue_takes_nothing_it_does_not_know() {
    both(|town, fake| {
        let old: String = PRODUCTS.lines().filter(|line| !line.starts_with("coins")).map(|line| format!("{line}\n")).collect();
        town.desk.borrow_mut().catalog = Catalog::read(&old).unwrap();
        let mut phone = town.phone(&fake, Some(ADA));
        phone.buy("gems").unwrap();
        assert_eq!(phone.buy("coins"), Ok(Bought::Confirming));
        assert_eq!((phone.coins(), phone.fake.unsettled()), (0, 1), "it comes again");
        town.desk.borrow_mut().catalog = catalog();
        phone.pass(31_000);
        assert_eq!((phone.coins(), town.coins(ADA)), (100, 100));
        assert!(matches!(phone.with(Store::said), Some(Said::Purchase(_, Ok(Bought::Given)))), "and nobody reads that it is being confirmed");
        phone.is_clean();
    });
}

// ---- 4 and 9: what the server refuses ----

#[test]
fn what_the_server_refuses_is_closed_also_when_it_says_so_late() {
    let town = Town::new();
    let fake = town.store(Which::AppStore);
    let mut ada = town.phone(&fake, Some(ADA));
    ada.buy("monthly").unwrap();
    drop(ada);
    // Bob has the phone, and nobody told the server yet.
    town.is_down.set(true);
    let mut bob = town.phone(&fake, Some(BOB));
    town.is_down.set(false);
    bob.pass(31_000);
    assert!(!bob.has("pro"), "{:?}", bob.with(|store| store.entitlement("pro")));
    assert_eq!(bob.restore().unwrap_err().why, Why::Refused(Refusal::BelongsToAnotherAccount));
    assert_eq!(bob.note(), Some(Note::OtherAccount));
    // Once refused, it does not open again on a train.
    town.is_down.set(true);
    bob.look();
    let mut bob = bob.restart();
    bob.look();
    assert!(!bob.has("pro"));
}

#[test]
fn what_opened_offline_and_was_refused_later_closes() {
    let town = Town::new();
    // Sold before the app named accounts: the server has given it to Ada.
    let fake = town.store(Which::AppStore);
    let mut nobody = town.phone(&fake, None);
    nobody.buy("lifetime").unwrap();
    assert!(nobody.has("pro"), "Apple's signature opens it until somebody signs in");
    drop(nobody);
    let mut ada = town.phone(&fake, Some(ADA));
    assert!(ada.has("pro") && town.has_pro(ADA, Shop::now_ms(&ada.fake)));
    drop(ada);
    town.is_down.set(true);
    let mut bob = town.phone(&fake, Some(BOB));
    assert!(bob.has("pro"), "nobody could say yet whose it is");
    town.is_down.set(false);
    bob.pass(31_000);
    assert!(!bob.has("pro"));
}

// ---- 6: what the account has, on every phone of it ----

#[test]
fn a_new_phone_and_the_other_platform_have_what_the_account_has() {
    both(|town, fake| {
        let other = town.store(if Shop::shop(&fake) == Which::Play { Which::AppStore } else { Which::Play });
        let mut phone = town.phone(&fake, Some(ADA));
        phone.buy("coins").unwrap();
        phone.buy("lifetime").unwrap();
        phone.spend(20).unwrap();
        for store in [&fake, &other] {
            let mut new = town.phone(store, Some(ADA));
            assert_eq!((new.coins(), new.has("pro")), (80, true));
            assert!(new.restore().unwrap() > 0);
            assert_eq!((new.coins(), new.has("pro")), (80, true));
        }
        let mut bob = town.phone(&other, Some(BOB));
        assert_eq!((bob.restore(), bob.coins(), bob.has("pro")), (Ok(0), 0, false));
    });
}

/// Play stops to list it and says nothing. The server hears it from Google.
#[test]
fn a_refund_that_only_the_server_heard_of_closes_the_door() {
    let town = Town::new();
    let mut phone = town.phone(&town.store(Which::Play), Some(ADA));
    phone.buy("lifetime").unwrap();
    phone.buy("coins").unwrap();
    phone.fake.refund("lifetime", Share::Whole);
    phone.fake.refund("coins", Share::Whole);
    phone.look();
    assert!(phone.has("pro"), "an empty list takes nothing away");
    let town_again = town.clone();
    town_again.google_says(&mut phone, true);
    phone.look();
    assert_eq!((phone.has("pro"), phone.coins()), (false, 0));
}

/// And the other way round: Apple told the phone, and its notification did not arrive.
#[test]
fn a_refund_that_only_the_phone_heard_of_reaches_the_server() {
    let town = Town::new();
    let mut phone = town.phone(&town.store(Which::AppStore), Some(ADA));
    phone.buy("lifetime").unwrap();
    phone.buy("coins").unwrap();
    let Phone { town, rt, store, fake, keep, session } = phone;
    rt.enter(|| store.now_ms());
    drop((rt, store));
    let mut rt = Runtime::new();
    rt.enter(|| {
        fake.refund("lifetime", Share::Whole);
        fake.refund("coins", Share::Whole);
        fake.forget_events();
    });
    rt.flush_mutations();
    drop(rt);
    let mut phone = town.phone_with(&fake, &keep, session.get());
    assert_eq!((phone.has("pro"), phone.coins(), town.coins(ADA)), (false, 0, 0));
    assert_eq!(phone.restore(), Ok(0), "what was taken back is not there to restore");
}

#[test]
fn nobody_reads_that_there_is_nothing_while_nobody_could_say() {
    let town = Town::new();
    let mut phone = town.phone(&town.store(Which::Play), Some(ADA));
    town.is_down.set(true);
    assert_eq!(phone.restore().unwrap_err().why, Why::Offline);
    assert_eq!(phone.note(), Some(Note::NotRestored));
    town.is_down.set(false);
    assert_eq!((phone.restore(), phone.note()), (Ok(0), Some(Note::NothingToRestore)));
}

// ---- 14: accounts ----

#[test]
fn two_accounts_on_one_phone_have_their_own() {
    both(|town, fake| {
        let mut phone = town.phone(&fake, Some(ADA));
        phone.buy("coins").unwrap();
        phone.buy("lifetime").unwrap();
        phone.sign_in(None);
        assert_eq!((phone.coins(), phone.has("pro")), (0, false), "signed out");
        phone.sign_in(Some(BOB));
        assert_eq!((phone.coins(), phone.has("pro")), (0, false));
        assert_eq!(phone.buy("coins"), Ok(Bought::Given));
        assert_eq!(phone.spend(10), Ok(true));
        phone.sign_in(Some(ADA));
        assert_eq!((phone.coins(), phone.has("pro")), (100, true));
        assert_eq!((town.coins(ADA), town.coins(BOB)), (100, 90));
        phone.is_clean();
    });
}

/// The app changed the session and forgot the store, or the other way round.
#[test]
fn a_session_of_somebody_else_gets_nothing() {
    let town = Town::new();
    let mut phone = town.phone(&town.store(Which::AppStore), Some(ADA));
    phone.session.set(Some(BOB));
    assert_eq!(phone.buy("coins"), Ok(Bought::Confirming));
    assert_eq!((town.coins(ADA), town.coins(BOB), phone.fake.unsettled()), (0, 0, 1));
    phone.session.set(Some(ADA));
    phone.pass(31_000);
    assert_eq!((town.coins(ADA), phone.coins()), (100, 100));
    phone.is_clean();
}

/// What waits for the server when Ada signs out is not handed in as Bob's.
#[test]
fn what_waits_for_one_account_is_not_given_to_the_next() {
    both(|town, fake| {
        let mut phone = town.phone(&fake, Some(ADA));
        town.is_down.set(true);
        assert_eq!(phone.buy("coins"), Ok(Bought::Confirming));
        phone.sign_in(Some(BOB));
        town.is_down.set(false);
        phone.pass(DAY);
        assert_eq!((phone.coins(), town.coins(ADA), town.coins(BOB), phone.fake.unsettled()), (0, 0, 0, 1));
        phone.sign_in(Some(ADA));
        assert_eq!((phone.coins(), town.coins(ADA)), (100, 100));
        phone.is_clean();
    });
}

/// A purchase from outside the app, such as a code, names nobody. It is Ada's, whose phone had it first.
#[test]
fn what_names_nobody_stays_with_whoever_had_it_first() {
    both(|town, fake| {
        let mut phone = town.phone(&fake, Some(ADA));
        town.is_down.set(true);
        let elsewhere = phone.fake.clone();
        phone.with(|_| elsewhere.buy_elsewhere("coins"));
        phone.look();
        phone.sign_in(Some(BOB));
        town.is_down.set(false);
        phone.look();
        phone.pass(DAY);
        assert_eq!((phone.coins(), town.coins(BOB), phone.fake.unsettled()), (0, 0, 1));
        phone.sign_in(Some(ADA));
        assert_eq!((phone.coins(), town.coins(ADA)), (100, 100));
        phone.is_clean();
    });
}

/// The app sold something before it had a server. Apple does not bring finished coins again, so the phone goes on counting them.
#[test]
fn coins_from_before_there_was_a_server_are_not_lost() {
    let town = Town::new();
    let fake = town.store(Which::AppStore);
    let keep = MemoryKeep::default();
    let mut rt = Runtime::new();
    let setup = Setup { shop: Some(Rc::new(fake.clone())), keep: Some(Rc::new(keep.clone())), ..Setup::default() };
    let store = rt.build(|cx| Store::open_with(cx, catalog(), setup));
    (0..8).for_each(|_| drop(rt.flush_mutations()));
    rt.enter(|| store.buy("coins"));
    (0..8).for_each(|_| drop(rt.flush_mutations()));
    rt.enter(|| store.now_ms());
    drop((rt, store));
    let mut phone = town.phone_with(&fake, &keep, Some(ADA));
    assert_eq!((phone.coins(), town.coins(ADA)), (100, 0));
    phone.buy("coins").unwrap();
    assert_eq!((phone.coins(), town.coins(ADA)), (200, 100));
    assert_eq!(phone.spend(150), Ok(true), "a hundred of the phone's and fifty of the server's");
    assert_eq!((phone.coins(), town.coins(ADA)), (50, 50));
    // The refund of the old pack: the server takes it over, and it is worth nothing there.
    let mut phone = phone.restart();
    assert_eq!(phone.coins(), 50);
    phone.is_clean();
}

// ---- 5 and 13: plans at Play ----

#[test]
fn a_change_of_plan_leaves_one_subscription() {
    let town = Town::new();
    let mut phone = town.phone(&town.store(Which::Play), Some(ADA));
    phone.buy("monthly").unwrap();
    let running = phone.with(|store| store.entitlement("pro").product);
    assert_eq!(running, Some("monthly".into()), "the server knows which plan it is");
    phone.with(|store| store.change_plan("yearly", scion_plugin_store::Move::WithTime));
    assert!(matches!(phone.with(Store::said), Some(Said::Purchase(_, Ok(Bought::Given)))), "{:?}", phone.with(Store::said));
    phone.look();
    assert_eq!(phone.with(|store| store.entitlement("pro").product), Some("yearly".into()));
}

// ---- Everything at once ----

/// Two accounts, three phones, answers that are lost, a server that is away, apps that end. However it goes: what was paid is
/// what the server counts and what was spent, and every phone shows that.
#[test]
fn whatever_happens_every_coin_is_accounted_for() {
    for seed in 1..=60_u64 {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut dice = move |sides: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % sides
        };
        let town = Town::new();
        let stores = [Which::AppStore, Which::Play, Which::AppStore].map(|which| town.store(which));
        // Each customer of a store has their own numbers.
        for (number, store) in (0..).zip(&stores) {
            store.begin_with(number * 1000);
        }
        let mut phones: Vec<Option<Phone>> = stores.iter().map(|store| Some(town.phone(store, Some(ADA)))).collect();
        let mut bought = BTreeMap::from([(ADA, 0_i64), (BOB, 0)]);
        let (mut spent, mut unclear) = (bought.clone(), bought.clone());
        for _ in 0..40 {
            let at = usize::try_from(dice(3)).unwrap();
            let mut phone = phones[at].take().unwrap();
            let who = phone.session.get().unwrap();
            town.lost.set(usize::try_from(dice(4) / 3 * (1 + dice(3))).unwrap());
            town.is_down.set(dice(6) == 0);
            match dice(6) {
                0 | 1 => {
                    let before = phone.fake.charges("coins");
                    let _ = phone.buy("coins");
                    *bought.get_mut(who).unwrap() += 100 * i64::try_from(phone.fake.charges("coins") - before).unwrap();
                }
                2 | 3 => {
                    let units = 10 + 10 * u32::try_from(dice(3)).unwrap();
                    match phone.spend(units) {
                        Ok(true) => *spent.get_mut(who).unwrap() += i64::from(units),
                        Ok(false) => {}
                        Err(_) => *unclear.get_mut(who).unwrap() += i64::from(units),
                    }
                }
                4 => phone.sign_in(Some(if who == ADA { BOB } else { ADA })),
                _ => phone = phone.restart(),
            }
            phones[at] = Some(phone);
        }
        town.lost.set(0);
        town.is_down.set(false);
        for who in [ADA, BOB] {
            // What waits on one phone is on every phone only after that one was used again.
            for phone in phones.iter_mut().flatten() {
                phone.sign_in(Some(who));
                phone.look();
                phone.pass(DAY / 24);
            }
            for phone in phones.iter_mut().flatten() {
                phone.look();
                assert_eq!(phone.coins(), town.coins(who), "seed {seed}: a phone and the server disagree");
            }
            let gone = bought[who] - town.coins(who);
            assert!(gone >= spent[who], "seed {seed}: {who} got something for coins that nobody took: {gone} gone, {} given for", spent[who]);
            assert!(gone <= spent[who] + unclear[who], "seed {seed}: {who} lost coins: {gone} gone, {} given for, {} unclear", spent[who], unclear[who]);
        }
        for phone in phones.iter_mut().flatten() {
            phone.is_clean();
        }
    }
}

/// The signatures are checked: a purchase that nobody signed gets nothing, here as in the server's own tests.
#[test]
fn the_server_here_is_the_real_one() {
    let town = Town::new();
    let fake = town.store(Which::AppStore).signed_by(Environment::Production, |_| Proof::Jws("a.b.c".into()));
    let mut phone = town.phone(&fake, Some(ADA));
    let error = phone.buy("lifetime").unwrap_err();
    assert_eq!((error.outcome(), error.why), (Outcome::Failed, Why::Refused(Refusal::Signature)));
    assert_eq!((phone.has("pro"), phone.fake.unsettled()), (false, 1));
}
