//! Google Play Billing 9, typed: what Play's store can do, in Play's words.
//!
//! **Most apps want `scion-plugin-store`**, which is over this and over the App Store, and which knows that a purchase
//! nobody acknowledges is paid back. This crate decides nothing. It is for what only Play has.
//!
//! Every call is awaited in `cx.spawn` and ends in one of six ways: `Ok`, or a [`NativeFailure`] whose
//! [`Outcome`] says which of the other five.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::sync::Arc;

use scion_plugin::{Contract, Method, wire};
pub use scion_plugin::{Events, NativeFailure, Outcome, Plugin, Reply, ScriptedNative, Support};
pub use scion_store_contract::play::PlayPurchase;
use scion_store_contract::{Offer, OfferKind, Payment, Period, Phase, Price, Product, ProductId, ProductKind, Terms};
use serde_json::{Value, json};

/// The name the native half answers to.
pub const SLUG: &str = "play-billing";

/// The adapter, `native/android/PlayBillingPlugin.java`.
pub const ADAPTER: &str = include_str!("../native/android/PlayBillingPlugin.java");

/// The library the adapter is written for. Google takes version 9 until 31 August 2028.
pub const LIBRARY: &str = "com.android.billingclient:billing:9.2.1";

/// What this crate and its native half agree on.
pub static CONTRACT: Contract = Contract {
    plugin: SLUG,
    platforms: &["android"],
    methods: &[
        Method::new("products call one_time:text[] subscriptions:text[] -> products:json[] missing:json[]"),
        // A person answers, and cash can take days.
        Method::new("purchase call product:text subscription:bool base_plan:text? offer_token:text? account:text? replaces:text? mode:int? -> purchases:json[]")
            .on_main()
            .for_a_person(),
        Method::new("owned call -> purchases:json[]"),
        Method::new("acknowledge call token:text -> nothing"),
        Method::new("consume call token:text -> nothing"),
        Method::new("messages call -> token:text?").on_main().for_a_person(),
        Method::new("manage call product:text? -> nothing").on_main(),
        Method::new("supports call feature:text -> yes:bool"),
        Method::new("country call -> country:text"),
        Method::new("events stream -> purchases:json[]"),
    ],
    permissions: &[],
    hooks: &[],
    views: &[],
};

fn unreadable(what: &str) -> NativeFailure {
    NativeFailure::new(Outcome::Inconclusive, "unreadable_reply", format!("the adapter sent {what} that nobody can read"))
}

fn purchases(reply: Value) -> Result<Vec<PlayPurchase>, NativeFailure> {
    // One that nobody can read must not hide the others. It is not acknowledged, so Play goes on listing it.
    let read = |value| serde_json::from_value(value).map_err(|_| eprintln!("scion-plugin-play-billing: {}", unreadable("a purchase").message)).ok();
    Ok(wire::list::<Value>(&reply, "purchases")?.into_iter().filter_map(read).collect())
}

/// What Play has of what was asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Each as [`product`] reads it.
    pub products: Vec<Value>,
    /// The ids Play did not bring, each with its reason as a number of `UnfetchedProduct.StatusCode`.
    pub missing: Vec<Value>,
}

/// How a plan takes the place of another. The numbers are Play's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replacement {
    /// Now, and what is left becomes time.
    WithTimeProration = 1,
    /// Now, and the difference is paid. Only to a dearer plan.
    ChargeProratedPrice = 2,
    /// Now, and the new price is paid at the next renewal.
    WithoutProration = 3,
    /// Now, for the full price.
    ChargeFullPrice = 5,
    /// When the old one ends.
    Deferred = 6,
}

/// What to buy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    /// The product at Play.
    pub product: String,
    /// Whether it is a subscription. Play keeps the two apart.
    pub is_subscription: bool,
    /// The base plan, if the product has several.
    pub base_plan: Option<String>,
    /// The offer, by its token. Without one it is the plan at its ordinary price.
    pub offer_token: Option<String>,
    /// Up to 64 characters that name the account to the app's server. **An email address gets the purchase blocked.**
    pub account: Option<String>,
    /// The token of the plan it replaces, and how.
    pub replaces: Option<(String, Replacement)>,
}

/// Google Play Billing.
#[derive(Clone)]
pub struct PlayBilling {
    native: Plugin,
}

impl PlayBilling {
    /// Has the native half checked when the app starts. Call it before `run_app`.
    pub fn declare() {
        scion_plugin::declare(&CONTRACT);
    }

    /// Play in this app. Without an adapter in the build every call ends as *blocked*.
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

    /// The products with these ids. Ask again before each sale: Play refuses a purchase with old details.
    pub fn products(&self, one_time: &[&str], subscriptions: &[&str]) -> Reply<Found> {
        self.native.ask("products", &json!({ "one_time": one_time, "subscriptions": subscriptions }), |reply| {
            Ok(Found { products: wire::list(&reply, "products")?, missing: wire::list(&reply, "missing")? })
        })
    }

    /// Shows Play's screen. A purchase in the answer can still be **pending**: see [`PlayPurchase::state`].
    pub fn purchase(&self, flow: &Flow) -> Reply<Vec<PlayPurchase>> {
        let (replaces, mode) = flow.replaces.as_ref().map_or((None, None), |(token, mode)| (Some(token), Some(*mode as i64)));
        let args = json!({
            "product": flow.product,
            "subscription": flow.is_subscription,
            "base_plan": flow.base_plan,
            "offer_token": flow.offer_token,
            "account": flow.account,
            "replaces": replaces,
            "mode": mode,
        });
        self.native.ask("purchase", &args, purchases)
    }

    /// What the account has now, also what is on hold or paused, and what nobody has acknowledged.
    pub fn owned(&self) -> Reply<Vec<PlayPurchase>> {
        self.native.ask("owned", &json!({}), purchases)
    }

    /// Says that a purchase was delivered. **Within three days, or Play pays it back.**
    pub fn acknowledge(&self, token: &str) -> Reply<()> {
        self.native.ask("acknowledge", &json!({ "token": token }), wire::nothing)
    }

    /// Uses a purchase up, so that it can be bought again. It acknowledges it too.
    pub fn consume(&self, token: &str) -> Reply<()> {
        self.native.ask("consume", &json!({ "token": token }), wire::nothing)
    }

    /// Lets Play say what it has to say about a payment. The answer is the subscription that it changed, if any.
    pub fn messages(&self) -> Reply<Option<String>> {
        self.native.ask("messages", &json!({}), |reply| wire::field(&reply, "token"))
    }

    /// Opens Play's page for one subscription, or for all of them.
    pub fn manage(&self, product: Option<&str>) -> Reply<()> {
        self.native.ask("manage", &json!({ "product": product }), wire::nothing)
    }

    /// Whether the Play app on this phone has a feature of `BillingClient.FeatureType`.
    pub fn supports(&self, feature: &str) -> Reply<bool> {
        self.native.ask("supports", &json!({ "feature": feature }), |reply| wire::field(&reply, "yes"))
    }

    /// The country of the account. **Google forbids to store it.**
    pub fn country(&self) -> Reply<String> {
        self.native.ask("country", &json!({}), |reply| wire::field(&reply, "country"))
    }

    /// Purchases that end while nobody waits for them.
    pub fn events(&self) -> Events<Vec<PlayPurchase>> {
        self.native.listen("events", &json!({}), purchases)
    }
}

/// Reads one of [`Found::products`], which the app calls `id`, says is a `kind`, and sells with this `base_plan`.
///
/// # Errors
/// *Inconclusive* when it lacks something, and *blocked* when Play Console has another kind of product, or no such plan.
pub fn product(value: &Value, id: ProductId, kind: ProductKind, base_plan: Option<&str>) -> Result<Product, NativeFailure> {
    let not_sold = |why: String| NativeFailure::new(Outcome::Blocked, "not_for_sale", format!("`{id}` {why}"));
    let is_subscription: bool = wire::field(value, "subscription")?;
    if is_subscription != (kind == ProductKind::Subscription) {
        return Err(not_sold(format!("is a {kind:?} in scion.toml and something else in Play Console")));
    }
    let (price, terms) = if is_subscription {
        let offers = wire::list::<Value>(value, "offers")?;
        let is_ours = |offer: &&Value| base_plan.is_none_or(|plan| offer["base_plan"].as_str() == Some(plan));
        let offers: Vec<Offer> = offers.iter().filter(is_ours).map(offer).collect::<Result<_, _>>()?;
        let plain = offers.iter().find(|offer| offer.kind == OfferKind::BasePlan).or_else(|| offers.first());
        // The last phase is the one it settles at.
        let settled = plain.and_then(|offer| offer.phases.last()).ok_or_else(|| not_sold("has no such plan at Play".to_owned()))?.clone();
        let terms = Terms { group: wire::field(value, "id")?, period: settled.period, offers, is_new_customer: None };
        (settled.price, Some(terms))
    } else {
        (price(&value["price"])?, None)
    };
    let (name, description) = (wire::field(value, "name")?, wire::field(value, "description")?);
    Ok(Product { id, kind, name, description, price, is_family_shareable: false, terms })
}

fn price(value: &Value) -> Result<Price, NativeFailure> {
    let micros = value["micros"].as_u64().ok_or_else(|| unreadable("a price"))?;
    Ok(Price::from_micros(wire::field::<String>(value, "display")?, micros, wire::field::<String>(value, "currency")?))
}

fn offer(value: &Value) -> Result<Offer, NativeFailure> {
    let phases = wire::list::<Value>(value, "phases")?;
    let phase = |value: &Value| -> Result<Phase, NativeFailure> {
        let period = Period::parse(&wire::field::<String>(value, "period")?).ok_or_else(|| unreadable("a period"))?;
        // 1: until it is stopped. 2: so many times. 3: once.
        let times = match value["recurrence"].as_i64() {
            Some(1) => None,
            Some(3) => Some(1),
            _ => value["times"].as_u64().and_then(|times| u32::try_from(times).ok()),
        };
        let price = price(&value["price"])?;
        let payment = match price.micros() {
            Some(0) => Payment::FreeTrial,
            _ if times == Some(1) => Payment::UpFront,
            _ => Payment::EachPeriod,
        };
        Ok(Phase { price, period, times, payment })
    };
    let id: Option<String> = wire::field(value, "id")?;
    let kind = if id.is_some() { OfferKind::Introductory } else { OfferKind::BasePlan };
    let phases = phases.iter().map(phase).collect::<Result<_, _>>()?;
    Ok(Offer { id, base_plan: wire::field(value, "base_plan")?, token: wire::field(value, "token")?, kind, phases })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_halves_have_one_table() {
        let (play, _) = PlayBilling::scripted(ScriptedNative::new().with_table_of(ADAPTER));
        assert_eq!(play.support().gaps(), []);
        assert_eq!(play.support().extra(), Vec::<String>::new());
    }

    fn phase(micros: u64, period: &str, recurrence: i64) -> Value {
        json!({ "period": period, "times": 0, "recurrence": recurrence, "price": { "display": "x", "micros": micros, "currency": "USD" } })
    }

    fn pro() -> Value {
        json!({
            "id": "pro", "subscription": true, "name": "Pro", "description": "", "offers": [
                { "id": "trial", "base_plan": "monthly", "token": "t1", "phases": [phase(0, "P1W", 3), phase(4_990_000, "P1M", 1)] },
                { "id": null, "base_plan": "monthly", "token": "t2", "phases": [phase(4_990_000, "P1M", 1)] },
                { "id": null, "base_plan": "yearly", "token": "t3", "phases": [phase(49_990_000, "P1Y", 1)] },
            ],
        })
    }

    #[test]
    fn each_line_has_the_price_of_its_plan_and_every_offer() {
        let monthly = product(&pro(), "monthly".into(), ProductKind::Subscription, Some("monthly")).unwrap();
        assert_eq!(monthly.price.amount, "4.99");
        let offers = monthly.terms.unwrap().offers;
        assert_eq!(offers.iter().map(|offer| offer.token.as_deref().unwrap()).collect::<Vec<_>>(), ["t1", "t2"]);
        assert_eq!((offers[0].phases[0].payment, offers[1].kind), (Payment::FreeTrial, OfferKind::BasePlan));
        let yearly = product(&pro(), "yearly".into(), ProductKind::Subscription, Some("yearly")).unwrap();
        assert_eq!(yearly.price.amount, "49.99");
        for (kind, plan) in [(ProductKind::Subscription, Some("weekly")), (ProductKind::Unlock, None)] {
            assert_eq!(product(&pro(), "pro".into(), kind, plan).unwrap_err().outcome, Outcome::Blocked);
        }
    }
}
