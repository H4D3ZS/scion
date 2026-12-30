//! **The app's half and the server's half, joined:** the real `Desk` behind the real `Store`, over a fake App Store whose purchases
//! are signed, with JSON in between.
//!
//! The three tests fail, and each names the finding of an independent reading that it shows.

#[allow(dead_code, reason = "the tests of the server use the rest")]
#[path = "../../store-server/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Shape, Signer};
use scion_core::Runtime;
use scion_plugin_store::{
    Answer, Catalog, Claim, Claimed, Environment, FakeStore, Later, MemoryKeep, ProductKind, Proof, START_MS, Server, Setup, Store, StoreError, Why, now,
};
use scion_store_server::Doubt;
use scion_store_server::apple::Verifier;
use scion_store_server::book::Book;
use scion_store_server::route::{CLAIM_PATH, Desk};
use serde_json::json;

const PRODUCTS: &str = "[store.products]\nlifetime = \"unlock pro\"\ncoins = \"consumable coins 100\"\ngems = \"consumable gems 5\"\n";
const ADA: &str = "6f9619ff-8b86-4011-b42d-00c04fc964ff";

struct Wire(Rc<RefCell<Desk>>);

impl Server for Wire {
    fn claim(&self, claim: Claim) -> Later<Claimed> {
        let body = serde_json::to_string(&claim).unwrap();
        let reply = self.0.borrow_mut().answer(Some(ADA), "POST", CLAIM_PATH, &body, START_MS + scion_core::now_ms());
        now(match reply.status {
            200 => Ok(serde_json::from_str(&reply.body).unwrap()),
            409 | 422 => Err(StoreError::new(Why::Refused(reply.body), "the server refused it")),
            status => Err(StoreError::new(Why::NoAnswer, status.to_string())),
        })
    }
}

struct Town {
    desk: Rc<RefCell<Desk>>,
    fake: FakeStore,
}

/// A server that sells `products`, and a store that signs as it wants.
fn town(products: &str) -> Town {
    let signer = Signer::new(&Shape::default());
    let desk = Desk {
        catalog: Catalog::read(products).unwrap(),
        apple: Verifier::new("dev.scion.demo", 42).with_root(&signer.root),
        package: "dev.scion.demo".into(),
        google: Box::new(|_, _| Err(Doubt::Inconclusive("nobody asks Google here".into()))),
        book: Book::default(),
    };
    let sign = move |purchase: &scion_plugin_store::Purchase| {
        let kind = if purchase.kind == Some(ProductKind::Consumable) { "Consumable" } else { "Non-Consumable" };
        Proof::Jws(signer.sign(&json!({
            "transactionId": purchase.id.as_str(), "originalTransactionId": purchase.line.as_str(), "bundleId": "dev.scion.demo", "productId": purchase.items[0].product,
            "type": kind, "quantity": purchase.items[0].quantity, "purchaseDate": purchase.bought_at, "signedDate": purchase.signed_at, "environment": "Production",
        })))
    };
    let fake = FakeStore::app_store(&Catalog::read(PRODUCTS).unwrap()).always(Answer::Buys).signed_by(Environment::Production, sign);
    Town { desk: Rc::new(RefCell::new(desk)), fake }
}

struct Phone {
    rt: Runtime,
    store: Store,
}

impl Phone {
    fn new(town: &Town) -> Self {
        let mut rt = Runtime::new();
        let setup = Setup {
            shop: Some(Rc::new(town.fake.clone())),
            keep: Some(Rc::new(MemoryKeep::default())),
            server: Some(Rc::new(Wire(Rc::clone(&town.desk)))),
            ..Setup::default()
        };
        let store = rt.build(|cx| Store::open_with(cx, Catalog::read(PRODUCTS).unwrap(), setup));
        let mut phone = Self { rt, store };
        phone.with(|_| ());
        phone
    }

    fn with<T>(&mut self, act: impl FnOnce(&Store) -> T) -> T {
        let made = self.rt.enter(|| act(&self.store));
        for _ in 0..10 {
            self.rt.flush_mutations();
        }
        made
    }

    fn coins(&mut self) -> i64 {
        self.with(|store| store.balance("coins"))
    }
}

#[test]
#[ignore = "finding 1: the server's number brings them back, 100 in place of 0"]
fn what_was_spent_stays_spent() {
    let town = town(PRODUCTS);
    let mut phone = Phone::new(&town);
    phone.with(|store| store.buy("lifetime"));
    phone.with(|store| store.buy("coins"));
    assert_eq!(phone.with(|store| store.spend("coins", 100)), Ok(true));
    phone.with(Store::look);
    assert_eq!(phone.coins(), 0);
}

#[test]
#[ignore = "finding 3: it is finished, and nothing was given for it"]
fn a_server_with_an_old_catalogue_takes_nothing_it_does_not_know() {
    let town = town(&PRODUCTS.replace("coins = \"consumable coins 100\"\n", ""));
    let mut phone = Phone::new(&town);
    phone.with(|store| store.buy("gems"));
    phone.with(|store| store.buy("coins"));
    assert!(phone.coins() == 100 || town.fake.unsettled() == 1, "coins {}, unfinished {}", phone.coins(), town.fake.unsettled());
}

#[test]
#[ignore = "finding 6: the phone cannot ask, and shows 0"]
fn a_new_phone_has_what_the_account_has() {
    let town = town(PRODUCTS);
    Phone::new(&town).with(|store| store.buy("coins"));
    let mut new = Phone::new(&town);
    new.with(Store::restore);
    assert_eq!(new.coins(), 100);
}
