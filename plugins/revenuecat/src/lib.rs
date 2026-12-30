//! RevenueCat behind the API of `scion-plugin-store`.
//!
//! ```no_run
//! # use scion_core::Runtime;
//! use std::rc::Rc;
//! use scion_plugin_revenuecat::RevenueCat;
//! use scion_plugin_store::{Catalog, Setup, Store};
//! # let mut rt = Runtime::new();
//! # rt.build(|cx| {
//! # let catalog = Catalog::default();
//! // The public key of the app at RevenueCat, one for each store, and the account if somebody is signed in.
//! let shop = Rc::new(RevenueCat::new("appl_public_key", None));
//! let store = Store::open_with(cx, catalog, Setup { shop: Some(shop), ..Setup::default() });
//! # });
//! ```
//!
//! **What changes with it.** RevenueCat's SDK finishes and acknowledges purchases itself, after its servers have them, so
//! the rule "written down here, then finished" is theirs to keep and not this app's. What was bought once stays in their
//! list, so a crash before it was given loses nothing: the next start gives it. Whether somebody has access comes from
//! their servers, and is as old as their last answer.
//!
//! It costs a share of the revenue above a limit, and another company is in the path of every purchase and in the privacy
//! policy. An app with one store, or with a server of its own, does not need it.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::sync::Arc;
use std::task::{Context, Poll};

use scion_plugin::{Contract, Method, NativeFailure, Outcome, Plugin, Reply, ScriptedNative, wire};
use scion_plugin_store::{
    Checked, Environment, Event, Events, Fact, Granted, Item, Later, Line, Loss, Order, Ownership, Period, Price, Product, ProductKind, Proof, Purchase,
    PurchaseId, Share, Shelf, Shop, Source, Stage, Standing, StoreError, Taken, Terms, Which, Why, now,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// The name the native half answers to.
pub const SLUG: &str = "revenuecat";

/// What this crate and its native half agree on.
pub static CONTRACT: Contract = Contract {
    plugin: SLUG,
    platforms: &["ios", "android"],
    methods: &[
        Method::new("configure call key:text user:text? -> nothing").on_main(),
        Method::new("products call ids:text[] -> products:json[]"),
        Method::new("purchase call product:text -> info:json").on_main().for_a_person(),
        Method::new("restore call -> info:json").on_main().for_a_person(),
        Method::new("customer call -> info:json"),
        Method::new("manage call -> nothing").on_main(),
        Method::new("events stream -> info:json"),
    ],
    permissions: &[],
    hooks: &[],
    views: &[],
};

/// The two adapters.
pub const ADAPTERS: [&str; 2] = [include_str!("../native/ios/RevenuecatPlugin.swift"), include_str!("../native/android/RevenuecatPlugin.java")];

/// What RevenueCat knows about a customer, as both adapters write it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Info {
    said_at: u64,
    entitlements: Vec<Held>,
    purchases: Vec<Bought>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Held {
    product: String,
    /// The base plan at Play.
    plan: Option<String>,
    active: bool,
    until: Option<u64>,
    renews: bool,
    /// A payment failed.
    unpaid: bool,
    family: bool,
    bought_at: u64,
    sandbox: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
struct Bought {
    id: String,
    product: String,
    at: u64,
    sandbox: bool,
}

fn info(reply: Value) -> Result<Info, NativeFailure> {
    let unreadable = |_| NativeFailure::new(Outcome::Inconclusive, "unreadable_reply", "the adapter sent a customer that nobody can read");
    serde_json::from_value(reply["info"].clone()).map_err(unreadable)
}

/// Everything about one product is one line: RevenueCat does not say which purchase an entitlement rests on.
fn line(product: &str) -> PurchaseId {
    format!("revenuecat {product}").into()
}

const HERE: Which = if cfg!(target_os = "android") { Which::Play } else { Which::AppStore };

impl Info {
    /// A copy of an app buys in one world, so one purchase says it for all of them.
    fn environment(&self) -> Environment {
        let is_test = self.purchases.iter().any(|bought| bought.sandbox) || self.entitlements.iter().any(|held| held.sandbox);
        if is_test { Environment::Sandbox } else { Environment::Production }
    }

    /// What was bought once. RevenueCat keeps the list, so all of it can come each time.
    ///
    /// **Whether an unlock is open is the entitlement's to say.** Both are about one line, so what is said of the entitlement closes
    /// it, and a purchase whose entitlement ended was taken back.
    fn purchases(&self) -> Vec<Purchase> {
        let is_over = |product: &str| {
            let mut held = self.entitlements.iter().filter(|held| held.product == product).peekable();
            held.peek().is_some() && held.all(|held| !held.active)
        };
        let purchase = |bought: &Bought| Purchase {
            shop: HERE,
            environment: self.environment(),
            id: bought.id.as_str().into(),
            line: line(&bought.product),
            items: vec![Item { product: bought.product.as_str().into(), quantity: 1 }],
            kind: None,
            group: None,
            stage: Stage::Bought,
            bought_at: bought.at,
            until: None,
            signed_at: self.said_at,
            taken: is_over(&bought.product).then_some(Taken { at: self.said_at, loss: Loss::Refund, share: Share::Whole }),
            ownership: Ownership::Purchased,
            account: None,
            is_settled: true,
            proof: Proof::None,
            checked: Checked::Verified,
        };
        self.purchases.iter().filter(|bought| !bought.id.is_empty()).map(purchase).collect()
    }

    fn facts(&self, heard_at: u64) -> Vec<Fact> {
        let fact = |held: &Held| Fact {
            shop: HERE,
            line: line(&held.product),
            purchase: format!("revenuecat {} {}", held.product, held.bought_at).as_str().into(),
            product: held.product.as_str().into(),
            standing: match (held.active, held.unpaid) {
                (true, false) => Standing::Active,
                (true, true) => Standing::Grace,
                (false, true) => Standing::Retry,
                (false, false) => Standing::Expired,
            },
            until: held.until,
            renews: Some(held.renews),
            ownership: if held.family { Ownership::FamilyShared } else { Ownership::Purchased },
            bought_at: held.bought_at,
            said_at: self.said_at,
            heard_at,
            // Their servers said it.
            source: Source::Server,
        };
        self.entitlements.iter().map(fact).collect()
    }
}

/// RevenueCat's SDK as a store.
#[derive(Clone)]
pub struct RevenueCat {
    native: Plugin,
    key: String,
    user: Option<String>,
}

impl RevenueCat {
    /// RevenueCat with the **public** key of the app. The secret one belongs on a server.
    #[must_use]
    pub fn new(public_key: impl Into<String>, user: Option<String>) -> Self {
        Self { native: Plugin::connect(&CONTRACT), key: public_key.into(), user }
    }

    /// Over a native half that a test writes, which records what it is asked.
    #[must_use]
    pub fn scripted(native: ScriptedNative) -> (Self, Arc<ScriptedNative>) {
        let (native, script) = native.connect(&CONTRACT);
        (Self { native, key: "key".to_owned(), user: None }, script)
    }

    /// Each call says who it is for first. The adapter does it once.
    fn configure(&self) -> Reply<()> {
        self.native.ask("configure", &json!({ "key": self.key, "user": self.user }), wire::nothing)
    }

    fn about(&self, method: &'static str, args: Value) -> Later<Info> {
        let (ready, native) = (self.configure(), self.native.clone());
        Box::pin(async move {
            ready.await?;
            Ok(native.ask(method, &args, info).await?)
        })
    }
}

/// `pro/monthly` of Play is `pro:monthly` at RevenueCat.
fn theirs(line: &Line) -> String {
    match (HERE, &line.base_plan) {
        (Which::Play, Some(plan)) => format!("{}:{plan}", line.play),
        (Which::Play, None) => line.play.clone(),
        (Which::AppStore, _) => line.apple.clone(),
    }
}

fn product(value: &Value, line: &Line) -> Option<Product> {
    let text = |name: &str| value[name].as_str().map(str::to_owned);
    let price = Price::from_micros(text("display")?, value["micros"].as_u64()?, text("currency")?);
    let period = text("period").and_then(|period| Period::parse(&period));
    let terms = match line.kind {
        ProductKind::Subscription => Some(Terms { group: line.opens.clone(), period: period?, offers: Vec::new(), is_new_customer: None }),
        _ => None,
    };
    let (name, description) = (text("name")?, text("description")?);
    Some(Product { id: line.id.clone(), kind: line.kind, name, description, price, is_family_shareable: false, terms })
}

impl Shop for RevenueCat {
    fn shop(&self) -> Which {
        HERE
    }

    fn products(&self, lines: &[Line]) -> Later<Shelf> {
        let (ready, native, lines) = (self.configure(), self.native.clone(), lines.to_vec());
        Box::pin(async move {
            ready.await?;
            let ids: Vec<String> = lines.iter().map(theirs).collect();
            let found = native.ask("products", &json!({ "ids": ids }), |reply| wire::list::<Value>(&reply, "products")).await?;
            let mut shelf = Shelf::default();
            for line in &lines {
                let known = found.iter().find(|value| value["id"].as_str() == Some(&theirs(line)));
                match known.and_then(|value| product(value, line)) {
                    Some(product) => shelf.products.push(product),
                    None => shelf.missing.push(line.id.clone()),
                }
            }
            Ok(shelf)
        })
    }

    fn purchase(&self, line: &Line, order: &Order) -> Later<Purchase> {
        if order.offer.is_some() || order.replaces.is_some() || order.quantity > 1 {
            return now(Err(StoreError::new(Why::Unsupported, "RevenueCat chooses offers and plans by its own offerings")));
        }
        let (asked, id) = (self.about("purchase", json!({ "product": theirs(line) })), if HERE == Which::Play { line.play.clone() } else { line.apple.clone() });
        let is_counted = line.kind == ProductKind::Consumable;
        Box::pin(async move {
            let info = asked.await?;
            let last = info.purchases().into_iter().filter(|purchase| purchase.product().is_some_and(|product| product.as_str() == id)).max_by_key(|purchase| purchase.bought_at);
            if let Some(last) = last {
                return Ok(last);
            }
            let environment = info.environment();
            // A subscription is not in that list. What it opens is in the facts, which are asked for right after.
            let held = info.facts(info.said_at).into_iter().find(|fact| fact.product.as_str() == id).filter(|_| !is_counted);
            let held = held.ok_or_else(|| StoreError::new(Why::NoAnswer, "RevenueCat said yes and does not list the purchase yet"))?;
            Ok(Purchase {
                shop: HERE,
                environment,
                id: held.purchase,
                line: held.line,
                items: vec![Item { product: held.product, quantity: 1 }],
                kind: None,
                group: None,
                stage: Stage::Bought,
                bought_at: held.bought_at,
                until: held.until,
                signed_at: held.said_at,
                taken: None,
                ownership: held.ownership,
                account: None,
                is_settled: true,
                proof: Proof::None,
                checked: Checked::Verified,
            })
        })
    }

    fn unfinished(&self) -> Later<Vec<Purchase>> {
        now(Ok(Vec::new()))
    }

    fn owned(&self) -> Later<Vec<Purchase>> {
        let asked = self.about("customer", json!({}));
        Box::pin(async move { Ok(asked.await?.purchases()) })
    }

    fn statuses(&self, _: &[String]) -> Later<Vec<Fact>> {
        let (asked, at) = (self.about("customer", json!({})), self.now_ms());
        Box::pin(async move { Ok(asked.await?.facts(at)) })
    }

    /// Their SDK has done it.
    fn settle(&self, _: &Granted) -> Later<()> {
        now(Ok(()))
    }

    fn restore(&self) -> Later<Vec<Purchase>> {
        let asked = self.about("restore", json!({}));
        Box::pin(async move { Ok(asked.await?.purchases()) })
    }

    fn events(&self) -> Box<dyn Events> {
        Box::new(Listener { events: self.native.listen("events", &json!({ "key": self.key, "user": self.user }), info), waiting: Vec::new() })
    }

    fn manage(&self, _: Option<&Line>) -> Later<()> {
        let (ready, native) = (self.configure(), self.native.clone());
        Box::pin(async move {
            ready.await?;
            Ok(native.ask("manage", &json!({}), wire::nothing).await?)
        })
    }
}

struct Listener {
    events: scion_plugin::Events<Info>,
    waiting: Vec<Event>,
}

impl Events for Listener {
    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Event, StoreError>>> {
        loop {
            if let Some(event) = self.waiting.pop() {
                return Poll::Ready(Some(Ok(event)));
            }
            match std::task::ready!(std::pin::pin!(self.events.next()).poll(cx)) {
                None => return Poll::Ready(None),
                Some(Err(failure)) => return Poll::Ready(Some(Err(failure.into()))),
                Some(Ok(info)) => {
                    self.waiting = info.purchases().into_iter().map(Event::Purchase).collect();
                    self.waiting.extend(info.facts(info.said_at).into_iter().map(Event::Status));
                }
            }
        }
    }
}
