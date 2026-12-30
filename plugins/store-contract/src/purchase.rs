//! One purchase, whichever store it was made in.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{ProductId, ProductKind};

/// Where something was bought.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shop {
    /// Apple's App Store.
    AppStore,
    /// Google Play.
    Play,
}

/// Which of a store's worlds a purchase belongs to. Two of them are never mixed: a purchase in a test world
/// cost nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    /// Real money.
    Production,
    /// Apple's sandbox, also what TestFlight and App Review buy in; on Play a license tester.
    Sandbox,
    /// Signed by Xcode on a developer's machine.
    Xcode,
    /// Invented by the fake store.
    Fake,
    /// A world this version does not know. It is not production.
    Unknown,
}

/// The number that a store gives one purchase: Apple's `transactionId`, Play's `purchaseToken`.
///
/// Whoever has a purchase token can ask about the purchase, so a long id is cut in `Debug`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PurchaseId(String);

impl PurchaseId {
    /// The whole id.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<T: Into<String>> From<T> for PurchaseId {
    fn from(id: T) -> Self {
        Self(id.into())
    }
}

impl fmt::Debug for PurchaseId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.char_indices().nth(8) {
            Some((at, _)) if self.0.len() > 24 => write!(f, "{}…", &self.0[..at]),
            _ => f.write_str(&self.0),
        }
    }
}

/// What a server can check: Apple's signed text, or Play's text and its signature. It is not printed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof {
    /// Apple's transaction as a JWS.
    Jws(String),
    /// Play's purchase as it came, and Google's signature over it.
    Play {
        /// The JSON, byte for byte.
        json: String,
        /// Base64.
        signature: String,
    },
    /// Nothing a server would take.
    None,
}

impl fmt::Debug for Proof {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Jws(_) => "Jws(…)",
            Self::Play { .. } => "Play(…)",
            Self::None => "None",
        })
    }
}

/// What the phone itself could say about the signature.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Checked {
    /// The system checked it, and that it belongs to this device.
    Verified,
    /// The system checked it, and it is not right. Nothing is granted and nothing is finished.
    Refused(String),
    /// Nobody on this phone checked it. Play leaves that to a server.
    Unchecked,
}

/// How far a purchase is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// It is paid.
    Bought,
    /// Play has it and waits for the money: cash, or a parent. It can take days, or never end.
    Pending,
    /// Play has it and it gives nothing now: on hold, or paused.
    Suspended,
}

/// How somebody came to have it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ownership {
    /// They bought it.
    #[default]
    Purchased,
    /// Somebody in the family did.
    FamilyShared,
    /// An organisation did.
    Assigned,
}

/// Why a store took a purchase back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Loss {
    /// The money went back.
    Refund,
    /// The customer moved to a bundle that has this in it, and another purchase follows. **It is not a loss.**
    Upgrade,
    /// The family does not share it any more, or an organisation took it back.
    Withdrawn,
}

/// How much of a purchase was taken back. Everything but [`Self::Whole`] is a part, and `[store] partial_refund` says what follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Share {
    /// All of it.
    Whole,
    /// Some, in thousandths of a percent: 50000 is half. What access follows is the app's decision.
    Part(u32),
    /// So many of the items that were bought together. Play refunds two packs of three that way.
    Items {
        /// How many went back.
        gone: u32,
        /// How many there were.
        of: u32,
    },
}

/// That a store took a purchase back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// When, in milliseconds since 1970.
    pub at: u64,
    /// Why.
    pub loss: Loss,
    /// How much.
    pub share: Share,
}

/// One product in a purchase.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// Which.
    pub product: ProductId,
    /// How many. A customer of Play can choose up to ten.
    pub quantity: u32,
}

/// One purchase, or one period of a subscription.
///
/// There is no function from here to "has access": [`crate::access`] looks at everything that is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Purchase {
    /// Where.
    pub shop: Shop,
    /// In which of its worlds.
    pub environment: Environment,
    /// Its id. What it gives is given once for each.
    pub id: PurchaseId,
    /// The first purchase of the same thing. Renewals share it. On Play every one is its own.
    pub line: PurchaseId,
    /// What was bought. One item from Apple; Play can sell several at once.
    pub items: Vec<Item>,
    /// What kind of thing it is, where the store says so. Play does not.
    pub kind: Option<ProductKind>,
    /// Apple's subscription group.
    pub group: Option<String>,
    /// How far it is.
    pub stage: Stage,
    /// When it was bought, in milliseconds since 1970.
    pub bought_at: u64,
    /// When what was paid for ends.
    pub until: Option<u64>,
    /// When the store said this. What was said later counts.
    pub signed_at: u64,
    /// Whether, when and why it was taken back.
    pub taken: Option<Taken>,
    /// How somebody came to have it.
    pub ownership: Ownership,
    /// The account of the app that it was bought for, if the app said so.
    pub account: Option<String>,
    /// Whether the store was told already that it was delivered.
    pub is_settled: bool,
    /// What a server can check.
    pub proof: Proof,
    /// What the phone could check.
    pub checked: Checked,
}

impl Purchase {
    /// The first item. A purchase without one is refused when it is read.
    #[must_use]
    pub fn product(&self) -> Option<&ProductId> {
        self.items.first().map(|item| &item.product)
    }

    /// Whether the store took it back for good. An upgrade into a bundle is not that.
    #[must_use]
    pub fn is_taken(&self) -> bool {
        self.taken.is_some_and(|taken| taken.loss != Loss::Upgrade)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_opens_a_purchase_is_not_printed() {
        let token = "abcdefghijklmnopqrstuvwxyz0123456789";
        assert_eq!(format!("{:?}", PurchaseId::from(token)), "abcdefgh…");
        assert_eq!(format!("{:?}", PurchaseId::from("2000000123")), "2000000123");
        let proof = Proof::Play { json: token.into(), signature: token.into() };
        assert!(!format!("{proof:?} {:?}", Proof::Jws(token.into())).contains("abc"));
    }
}
