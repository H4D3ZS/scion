//! The one thing an app says to its server about purchases, and what it hears back.
//!
//! `POST /store/purchases` with a [`Claim`], in the session of the user who is signed in. The purchase has an id
//! of its own, so the same claim can be sent a hundred times and needs no idempotency key.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::access::Fact;
use crate::{ProductId, ProductKind, Proof, Purchase, Shop};

/// "This was bought here. Is it so, and what does it open?"
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// Where.
    pub shop: Shop,
    /// What the server checks. It believes nothing else in here.
    pub proof: Proof,
    /// Play's purchase token, for its API. Empty for Apple, whose proof has the id in it.
    #[serde(default)]
    pub token: String,
    /// What was bought, so that the server asks the right one of Play's two APIs.
    pub products: Vec<ProductId>,
    /// Its kind, for the same reason.
    pub kind: ProductKind,
}

impl Claim {
    /// The claim for `purchase`.
    #[must_use]
    pub fn of(purchase: &Purchase, kind: ProductKind) -> Self {
        let token = if purchase.shop == Shop::Play { purchase.id.as_str().to_owned() } else { String::new() };
        let products = purchase.items.iter().map(|item| item.product.clone()).collect();
        Self { shop: purchase.shop, proof: purchase.proof.clone(), token, products, kind }
    }
}

/// "Yes, it is stored." Only now does the app finish the purchase with its store.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Claimed {
    /// Whether the server told the store itself, so that the app must not.
    pub is_settled: bool,
    /// Everything the server knows about this account. Each is marked as the server's.
    pub facts: Vec<Fact>,
    /// What is counted, by name: coins. The server's number replaces the phone's.
    pub balances: BTreeMap<String, i64>,
    /// Rises with every change. The app ignores an answer older than the one it has.
    pub version: u64,
}

/// "No." The app grants nothing and finishes nothing, and shows a way to reach a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The signature is not the store's. HTTP 422.
    Signature,
    /// It is from a test world, and this server is for the real one, or the other way round. HTTP 422.
    Environment,
    /// It is for another app. HTTP 422.
    Bundle,
    /// It belongs to another account of this app. A person decides. HTTP 409.
    BelongsToAnotherAccount,
}

impl Refusal {
    /// The status an HTTP server answers with.
    #[must_use]
    pub const fn http_status(self) -> u16 {
        match self {
            Self::BelongsToAnotherAccount => 409,
            Self::Signature | Self::Environment | Self::Bundle => 422,
        }
    }
}

/// The body of a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    /// Why.
    pub reason: Refusal,
}
