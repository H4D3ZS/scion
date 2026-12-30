//! StoreKit 2, typed: what Apple's store can do, in Apple's words.
//!
//! **Most apps want `scion-plugin-store`**, which is over this and over Play, and which knows when to finish a
//! purchase and what an answer that was lost means. This crate decides nothing. It is for what only Apple has.
//!
//! Every call is awaited in `cx.spawn` and ends in one of six ways: `Ok`, or a [`NativeFailure`] whose
//! [`Outcome`] says which of the other five.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::sync::Arc;

use scion_plugin::{Contract, Method, wire};
pub use scion_plugin::{Events, NativeFailure, Outcome, Plugin, Reply, ScriptedNative, Support};
pub use scion_store_contract::apple::{Renewal, Transaction};
use scion_store_contract::{Checked, Offer, OfferKind, Payment, Period, Phase, Price, Product, ProductId, ProductKind, Purchase, Terms, apple};
use serde::Deserialize;
use serde_json::{Value, json};

/// The name the native half answers to.
pub const SLUG: &str = "storekit2";

/// The adapter, `native/ios/Storekit2Plugin.swift`.
pub const ADAPTER: &str = include_str!("../native/ios/Storekit2Plugin.swift");

/// What this crate and its native half agree on.
pub static CONTRACT: Contract = Contract {
    plugin: SLUG,
    platforms: &["ios"],
    methods: &[
        Method::new("products call ids:text[] -> products:json[]"),
        // A person answers, and a parent can take days.
        Method::new("purchase call product:text quantity:int account:text? offer:json? -> transaction:json").on_main().for_a_person(),
        Method::new("unfinished call -> transactions:json[]"),
        Method::new("finish call id:text -> nothing"),
        Method::new("owned call -> transactions:json[]"),
        // Finished long ago, or while the app was closed.
        Method::new("refunded call -> transactions:json[]"),
        // Whether it was installed for a test. Without an answer nobody can tell.
        Method::new("is_test call -> yes:bool?"),
        Method::new("statuses call groups:text[] -> statuses:json[]"),
        // Apple asks for the password.
        Method::new("restore call -> transactions:json[]").on_main().for_a_person(),
        Method::new("refund call id:text -> nothing").on_main().for_a_person(),
        Method::new("manage call group:text? -> nothing").on_main().for_a_person(),
        Method::new("redeem call -> nothing").on_main().for_a_person(),
        Method::new("events stream -> kind:text value:json"),
    ],
    permissions: &[],
    hooks: &[],
    views: &[],
};

fn unreadable(what: &str) -> NativeFailure {
    NativeFailure::new(Outcome::Inconclusive, "unreadable_reply", format!("the adapter sent {what} that nobody can read"))
}

/// Those that can be read. **One that cannot must not hide the others**: it is said in the log, and it was not finished, so Apple
/// brings it again to a newer version of the app.
fn readable<T>(all: impl Iterator<Item = Result<T, NativeFailure>>) -> Vec<T> {
    let or_say = |one: Result<T, NativeFailure>| one.map_err(|failure| eprintln!("scion-plugin-storekit2: {}", failure.message)).ok();
    all.filter_map(or_say).collect()
}

/// A transaction with the proof that came with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    /// What Apple says.
    pub transaction: Transaction,
    /// The same, signed. For a server.
    pub jws: String,
    /// Why StoreKit does not believe it. `None`: it does.
    pub refused: Option<String>,
}

impl Signed {
    fn read(value: &Value) -> Result<Self, NativeFailure> {
        let transaction = serde_json::from_value(value["json"].clone()).map_err(|_| unreadable("a transaction"))?;
        Ok(Self { transaction, jws: wire::field(value, "jws")?, refused: wire::field(value, "refused")? })
    }

    fn one(reply: Value) -> Result<Self, NativeFailure> {
        Self::read(&reply["transaction"])
    }

    fn list(reply: Value) -> Result<Vec<Self>, NativeFailure> {
        Ok(readable(wire::list::<Value>(&reply, "transactions")?.iter().map(Self::read)))
    }

    /// The purchase in it.
    ///
    /// # Errors
    /// When it has no id or no product.
    pub fn into_purchase(self) -> Result<Purchase, NativeFailure> {
        let checked = self.refused.map_or(Checked::Verified, Checked::Refused);
        self.transaction.into_purchase(self.jws, checked).map_err(|why| NativeFailure::new(Outcome::Inconclusive, "unreadable_reply", why))
    }
}

/// How one subscription stands.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Status {
    /// 1 active, 2 expired, 3 retry, 4 grace, 5 revoked. Any other: see [`apple::standing`].
    pub state: i64,
    /// Its last transaction.
    pub transaction: Transaction,
    /// What happens next.
    pub renewal: Renewal,
    /// Why StoreKit does not believe one of the two. `None`: it does. **Open nothing on one that has this.**
    #[serde(default)]
    pub refused: Option<String>,
}

impl Status {
    fn read(value: Value) -> Result<Self, NativeFailure> {
        serde_json::from_value(value).map_err(|_| unreadable("a status"))
    }
}

/// What comes without being asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A purchase from anywhere, a renewal, a refund. Every unfinished one also comes once at the start.
    Transaction(Box<Signed>),
    /// A subscription stands differently.
    Status(Box<Status>),
    /// The country of the account changed.
    Storefront,
    /// Somebody tapped this product in the App Store. iOS 16.4.
    Intent(ProductId),
    /// Something of this kind that nobody can read. The next one may be fine.
    Unreadable(String),
    /// Something a newer adapter says.
    Other(String),
}

impl Event {
    fn read(event: Value) -> Result<Self, NativeFailure> {
        let kind: String = wire::field(&event, "kind").unwrap_or_default();
        let value = event["value"].clone();
        let read = match kind.as_str() {
            "transaction" => Signed::read(&value).map(|signed| Self::Transaction(Box::new(signed))),
            "status" => Status::read(value).map(|status| Self::Status(Box::new(status))),
            "storefront" => Ok(Self::Storefront),
            "intent" => value.as_str().map(|product| Self::Intent(product.into())).ok_or_else(|| unreadable("an intent")),
            _ => Ok(Self::Other(kind.clone())),
        };
        // An error would end the stream.
        Ok(read.unwrap_or_else(|failure| {
            eprintln!("scion-plugin-storekit2: {}", failure.message);
            Self::Unreadable(kind)
        }))
    }
}

/// An offer to buy with. The signatures are the app's server's; the key for them never is in an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyOffer<'a> {
    /// A promotional offer.
    Promotional {
        /// Its id.
        id: &'a str,
        /// The signature.
        jws: &'a str,
    },
    /// Whether the introductory offer applies.
    Introductory {
        /// The signature.
        jws: &'a str,
    },
    /// An offer for people who left. iOS 18.
    WinBack {
        /// Its id.
        id: &'a str,
    },
}

/// StoreKit 2.
#[derive(Clone)]
pub struct Storekit2 {
    native: Plugin,
}

impl Storekit2 {
    /// Has the native half checked when the app starts. Call it before `run_app`.
    pub fn declare() {
        scion_plugin::declare(&CONTRACT);
    }

    /// StoreKit in this app. Without an adapter in the build every call ends as *blocked*.
    #[must_use]
    pub const fn connect() -> Self {
        Self { native: Plugin::connect(&CONTRACT) }
    }

    /// Over a native half that a test writes, which records what it is asked.
    #[must_use]
    pub fn scripted(native: ScriptedNative) -> (Self, Arc<ScriptedNative>) {
        let (native, script) = native.connect(&CONTRACT);
        (Self { native }, script)
    }

    /// What of the contract can be used here.
    #[must_use]
    pub fn support(&self) -> Arc<Support> {
        self.native.support()
    }

    /// The products with these ids. **One that Apple does not know is left out without an error, and offline all of them
    /// are**: that is what StoreKit does in Xcode 26.3.
    pub fn products(&self, ids: &[&str]) -> Reply<Vec<Value>> {
        self.native.ask("products", &json!({ "ids": ids }), |reply| wire::list(&reply, "products"))
    }

    /// Shows the sheet. A transaction in it can be one that StoreKit does not believe: see [`Signed::refused`].
    pub fn purchase(&self, product: &str, quantity: u32, account: Option<&str>, offer: Option<ApplyOffer<'_>>) -> Reply<Signed> {
        let offer = offer.map(|offer| match offer {
            ApplyOffer::Promotional { id, jws } => json!({ "kind": "promotional", "id": id, "jws": jws }),
            ApplyOffer::Introductory { jws } => json!({ "kind": "introductory", "jws": jws }),
            ApplyOffer::WinBack { id } => json!({ "kind": "win_back", "id": id }),
        });
        let args = json!({ "product": product, "quantity": quantity, "account": account, "offer": offer });
        self.native.ask("purchase", &args, Signed::one)
    }

    /// What was bought and not finished.
    pub fn unfinished(&self) -> Reply<Vec<Signed>> {
        self.native.ask("unfinished", &json!({}), Signed::list)
    }

    /// Finishes a transaction. **Only after what it gives was given and written down**: Apple does not bring it again.
    pub fn finish(&self, id: &str) -> Reply<()> {
        self.native.ask("finish", &json!({ "id": id }), wire::nothing)
    }

    /// What this Apple account has now. **It cannot report an error**, so an empty list proves nothing.
    pub fn owned(&self) -> Reply<Vec<Signed>> {
        self.native.ask("owned", &json!({}), Signed::list)
    }

    /// Everything that Apple took back, also consumables that were finished. In Apple's words it is in the history of this
    /// customer, whether the app was open then or not.
    pub fn refunded(&self) -> Reply<Vec<Signed>> {
        self.native.ask("refunded", &json!({}), Signed::list)
    }

    /// Whether this copy of the app buys in the sandbox, as one from TestFlight does. `None`: it has no receipt that would say so.
    /// **In Xcode's own world of tests it is `false`**, as in the App Store.
    pub fn is_test(&self) -> Reply<Option<bool>> {
        self.native.ask("is_test", &json!({}), |reply| wire::field(&reply, "yes"))
    }

    /// How the subscriptions of these groups stand, one for each member of the family. The one that gives most counts.
    pub fn statuses(&self, groups: &[String]) -> Reply<Vec<Status>> {
        self.native.ask("statuses", &json!({ "groups": groups }), |reply| {
            Ok(readable(wire::list::<Value>(&reply, "statuses")?.into_iter().map(Status::read)))
        })
    }

    /// Asks Apple again, with the password. Only from a tap.
    pub fn restore(&self) -> Reply<Vec<Signed>> {
        self.native.ask("restore", &json!({}), Signed::list)
    }

    /// Apple's sheet to ask for the money back. `Ok`: Apple has the request.
    pub fn refund(&self, id: &str) -> Reply<()> {
        self.native.ask("refund", &json!({ "id": id }), wire::nothing)
    }

    /// Apple's screen for the subscriptions of `group`, or for all of them. Before iOS 17 it is always all.
    pub fn manage(&self, group: Option<&str>) -> Reply<()> {
        self.native.ask("manage", &json!({ "group": group }), wire::nothing)
    }

    /// Apple's sheet for an offer code. iOS 16.
    pub fn redeem(&self) -> Reply<()> {
        self.native.ask("redeem", &json!({}), wire::nothing)
    }

    /// Everything that comes by itself. Listen from the start of the app.
    pub fn events(&self) -> Events<Event> {
        self.native.listen("events", &json!({}), Event::read)
    }
}

/// Reads one of [`Storekit2::products`], which the app calls `id` and says is a `kind`.
///
/// # Errors
/// *Inconclusive* when it lacks something, and *blocked* when App Store Connect has another kind of product.
pub fn product(value: &Value, id: ProductId, kind: ProductKind) -> Result<Product, NativeFailure> {
    let text = |name: &str| wire::field::<String>(value, name);
    let theirs = text("type")?;
    if apple::kind(&theirs) != Some(kind) {
        let message = format!("`{id}` is a {kind:?} in scion.toml and a `{theirs}` in App Store Connect");
        return Err(NativeFailure::new(Outcome::Blocked, "not_for_sale", message));
    }
    let terms = match &value["subscription"] {
        Value::Null => None,
        terms => Some(Terms {
            group: wire::field(terms, "group")?,
            period: period(terms)?,
            offers: wire::list::<Value>(terms, "offers")?.iter().map(offer).collect::<Result<_, _>>()?,
            is_new_customer: wire::field(terms, "new_customer")?,
        }),
    };
    let is_family_shareable = wire::field(value, "family")?;
    Ok(Product { id, kind, name: text("name")?, description: text("description")?, price: price(value)?, is_family_shareable, terms })
}

fn price(value: &Value) -> Result<Price, NativeFailure> {
    let price = &value["price"];
    let text = |name: &str| wire::field::<String>(price, name);
    Price::new(text("display")?, text("amount")?, text("currency")?).ok_or_else(|| unreadable("a price"))
}

fn period(value: &Value) -> Result<Period, NativeFailure> {
    Period::parse(&wire::field::<String>(value, "period")?).ok_or_else(|| unreadable("a period"))
}

fn offer(value: &Value) -> Result<Offer, NativeFailure> {
    let payment = match value["payment"].as_str() {
        Some("FreeTrial") => Payment::FreeTrial,
        Some("PayUpFront") => Payment::UpFront,
        _ => Payment::EachPeriod,
    };
    let kind = match value["type"].as_str() {
        Some("Introductory") => OfferKind::Introductory,
        Some("WinBack") => OfferKind::WinBack,
        _ => OfferKind::Promotional,
    };
    let times = wire::field::<i64>(value, "times")?;
    let phase = Phase { price: price(value)?, period: period(value)?, times: u32::try_from(times).ok(), payment };
    Ok(Offer { id: wire::field(value, "id")?, base_plan: None, token: None, kind, phases: vec![phase] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_halves_have_one_table() {
        let (store, _) = Storekit2::scripted(ScriptedNative::new().with_table_of(ADAPTER));
        assert_eq!(store.support().gaps(), []);
        assert_eq!(store.support().extra(), Vec::<String>::new());
    }

    #[test]
    fn a_product_that_is_something_else_at_apple_is_not_sold() {
        let value = json!({
            "id": "pro", "type": "Non-Consumable", "name": "Pro", "description": "", "family": false,
            "price": { "display": "9,99 €", "amount": "9.99", "currency": "EUR" },
        });
        assert_eq!(product(&value, "pro".into(), ProductKind::Unlock).unwrap().price.display, "9,99 €");
        let error = product(&value, "pro".into(), ProductKind::Consumable).unwrap_err();
        assert_eq!((error.outcome, error.code.as_str()), (Outcome::Blocked, "not_for_sale"));
    }

    #[test]
    fn a_transaction_apple_does_not_believe_keeps_the_reason() {
        let signed = json!({ "json": { "transactionId": "1", "productId": "pro" }, "jws": "a.b.c", "refused": "invalidSignature" });
        let (store, _) = Storekit2::scripted(ScriptedNative::new().answers("purchase", json!({ "transaction": signed })));
        let purchase = store.purchase("pro", 1, None, None).wait().unwrap().into_purchase().unwrap();
        assert_eq!(purchase.checked, Checked::Refused("invalidSignature".into()));
    }
}
