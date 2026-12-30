//! What is for sale.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{Period, Price};

/// The id of a product, as App Store Connect and Play Console have it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProductId(String);

impl ProductId {
    /// The id.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<T: Into<String>> From<T> for ProductId {
    fn from(id: T) -> Self {
        Self(id.into())
    }
}

impl fmt::Display for ProductId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What kind of thing a product is. It decides what happens after it was bought.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductKind {
    /// Used up, and can be bought again: coins, credits.
    Consumable,
    /// Bought once and kept.
    Unlock,
    /// Renews by itself until somebody stops it.
    Subscription,
    /// Ends on a date and does not renew.
    Pass,
}

/// How a phase of an offer is paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Payment {
    /// Nothing is paid.
    FreeTrial,
    /// Each period is paid when it starts.
    EachPeriod,
    /// All periods are paid at once.
    UpFront,
}

/// One stretch of a subscription at one price.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phase {
    /// What one period costs.
    pub price: Price,
    /// How long one period is.
    pub period: Period,
    /// How many periods it lasts. `None`: until it is stopped.
    pub times: Option<u32>,
    /// How it is paid.
    pub payment: Payment,
}

/// Where an offer comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferKind {
    /// For new customers. Apple applies it by itself; on Play it is one of the offers to choose from.
    Introductory,
    /// For customers the app chooses. Apple wants a signature of the app's server.
    Promotional,
    /// Apple's, for people who left.
    WinBack,
    /// Play's price without an offer. Every subscription has at least one.
    BasePlan,
}

/// One way to buy a subscription.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// The id in the store's console. `None` for Apple's introductory offer, which has none.
    pub id: Option<String>,
    /// Play's base plan that it belongs to.
    pub base_plan: Option<String>,
    /// What Play wants back to sell it. Only good until the connection to the store changes.
    pub token: Option<String>,
    /// Where it comes from.
    pub kind: OfferKind,
    /// What is paid and for how long, in order. Play's end with the price it settles at.
    pub phases: Vec<Phase>,
}

/// What a subscription adds to a product.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terms {
    /// The group in which a customer has one at a time. On Play the product itself is that.
    pub group: String,
    /// How long one period is.
    pub period: Period,
    /// The offers of the store for this account.
    pub offers: Vec<Offer>,
    /// Whether the introductory offer is open to this account. `None` where the store does not say, and Apple's
    /// answer cannot report an error: show the ordinary price beside it.
    pub is_new_customer: Option<bool>,
}

/// Something for sale, in the words and the price of the store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Product {
    /// Its id.
    pub id: ProductId,
    /// What it is.
    pub kind: ProductKind,
    /// Its name in the customer's language.
    pub name: String,
    /// What it is good for, in the customer's language.
    pub description: String,
    /// What it costs. For a subscription, one period without an offer.
    pub price: Price,
    /// Whether a family can share it.
    pub is_family_shareable: bool,
    /// For a subscription.
    pub terms: Option<Terms>,
}
