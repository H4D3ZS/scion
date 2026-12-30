//! What an app says to its server about purchases, and what it hears back. **One question and one answer.**
//!
//! `POST /store/account` with an [`Ask`], in the session of the user who is signed in. The answer is always a [`Held`]:
//! everything that this account has. So there is one way in which a phone learns something from the server, and a phone that
//! has nothing to hand in asks the same question without an [`Act`]: when it starts, when somebody comes back to it, and
//! for "restore".
//!
//! | The phone | hears | and then |
//! |---|---|---|
//! | hands in a purchase | 200, with its name in [`Held::known`] | the server has it. The phone gives it and finishes it with its store |
//! | | 200 without the name, 503, 401, nothing, anything else | nobody has it. It stays unfinished, and is handed in again |
//! | | 409 or 422 with a [`Refused`] | it is not given and not finished, and what the phone had opened for it closes |
//! | spends | 200, with its name in [`Held::known`] | it is spent, once for each [`Spend::id`] |
//! | | 200 without the name | there was not so much, and nothing was spent |
//! | asks | 200 | what it reads replaces what it believed about balances |
//!
//! **The name in the answer is the receipt.** A server with an old catalogue, one that came back from a backup, or something
//! in between that answers 200 to everything does not have the name, so nothing is finished that nobody wrote down. The
//! phone also names what it was told before. What is missing in the answer was lost by the server, and is handed in again.
//!
//! There is no number of a version: a phone has one question under way at a time, and the last answer is the newest.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::access::Fact;
use crate::{Environment, ProductKind, Proof, Purchase, PurchaseId, Shop};

/// The question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// The account that the app believes is signed in. A server whose session has another one answers 401 and does nothing, or
    /// a purchase would go to whoever signed in a moment ago.
    #[serde(default)]
    pub account: Option<String>,
    /// In which world to look. A phone with Play does not know whether its customer is a tester: it says what the server
    /// said last.
    pub world: Environment,
    /// Names of purchases ([`crate::tally::key`]) and of spendings ([`Spend::name`]). The answer says which of them the
    /// server has. At most [`MOST_NAMES`].
    #[serde(default)]
    pub about: Vec<String>,
    /// What to do first.
    #[serde(default)]
    pub act: Option<Act>,
}

/// The longest list in [`Ask::about`].
pub const MOST_NAMES: usize = 256;

/// What a phone can have a server do. Both can be sent a hundred times, and are done once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    /// "This was bought here."
    Purchase(Claim),
    /// "Take this out of the balance."
    Spend(Spend),
}

/// "This was bought here. Is it so, and what does it open?"
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// Where.
    pub shop: Shop,
    /// What the server checks. It believes nothing else in here.
    pub proof: Proof,
    /// Play's purchase token, for its API. `None` for Apple, whose proof has the id in it.
    #[serde(default)]
    pub token: Option<PurchaseId>,
    /// Its kind, so that the server asks the right one of Play's two APIs.
    pub kind: ProductKind,
}

impl Claim {
    /// The claim for `purchase`.
    #[must_use]
    pub fn of(purchase: &Purchase, kind: ProductKind) -> Self {
        let token = (purchase.shop == Shop::Play).then(|| purchase.id.clone());
        Self { shop: purchase.shop, proof: purchase.proof.clone(), token, kind }
    }
}

/// Something that is taken out of a balance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spend {
    /// Made up by the phone, once for each spending. It is the same when the question is asked again.
    pub id: String,
    /// What, such as `coins`.
    pub what: String,
    /// How many.
    pub units: u32,
}

impl Spend {
    /// Its name in [`Ask::about`] and [`Held::known`]. The amount is a part of it, so that one id cannot be used for more.
    #[must_use]
    pub fn name(&self) -> String {
        format!("spent {} {} {}", self.id, self.units, self.what)
    }
}

/// The answer: everything that the account has in one world. Nothing in it can be left out, so that an answer of something
/// else than the server is not read as an empty one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// The world it is about: that of the purchase that was handed in, or the one that was asked for.
    pub world: Environment,
    /// Every line of purchases, from either store.
    pub facts: Vec<Fact>,
    /// What is counted, by name. It replaces what the phone believed.
    pub balances: BTreeMap<String, i64>,
    /// Those of [`Ask::about`] that this server has for this account. **What is not here, it does not have.**
    pub known: Vec<String>,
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
    /// A newer server says a word that this app does not know. HTTP 422.
    #[serde(other)]
    Unknown,
}

impl Refusal {
    /// The status an HTTP server answers with.
    #[must_use]
    pub const fn http_status(self) -> u16 {
        match self {
            Self::BelongsToAnotherAccount => 409,
            Self::Signature | Self::Environment | Self::Bundle | Self::Unknown => 422,
        }
    }
}

/// The body of a refusal. A 409 or a 422 without it is somebody else's, and says nothing about the purchase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    /// Why.
    pub reason: Refusal,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_of_somebody_else_is_no_empty_one() {
        for text in ["{}", "null", r#"{"stored":true}"#, r#"{"world":"production","facts":[],"balances":{}}"#] {
            assert!(serde_json::from_str::<Held>(text).is_err(), "{text}");
        }
        assert_eq!(serde_json::from_str::<Refused>(r#"{"reason":"something_of_2028"}"#).unwrap().reason, Refusal::Unknown);
    }

    #[test]
    fn a_token_is_not_printed() {
        let token = "abcdefghijklmnopqrstuvwxyz0123456789";
        let claim = Claim { shop: Shop::Play, proof: Proof::None, token: Some(token.into()), kind: ProductKind::Unlock };
        let ask = Ask { account: None, world: Environment::Production, about: vec![], act: Some(Act::Purchase(claim)) };
        assert!(!format!("{ask:?}").contains("ijkl"), "{ask:?}");
        assert!(serde_json::to_string(&ask).unwrap().contains(token));
    }
}
