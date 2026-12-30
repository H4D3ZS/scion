//! What Google Play gives a phone, and the deadline it sets.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{Checked, Environment, Item, Ownership, Period, ProductKind, Proof, Purchase, PurchaseId, Shop, Stage};

/// One purchase, as the adapter reads it from the billing library.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayPurchase {
    /// The key, and the only one: a purchase can lack an order id.
    pub token: String,
    /// `GPA.…`, for a support desk. Absent for promotions and rewards.
    pub order_id: Option<String>,
    /// What was bought.
    pub products: Vec<String>,
    /// How many of them.
    pub quantity: u32,
    /// `getPurchaseState`: 1 bought, 2 pending, 0 not said.
    pub state: i64,
    /// Whether Play was told that it was delivered.
    pub acknowledged: bool,
    /// Whether it is on hold or paused.
    pub suspended: bool,
    /// Whether it renews.
    pub auto_renewing: bool,
    /// When it was bought.
    pub time: u64,
    /// The account the app named.
    pub account: Option<String>,
    /// The purchase, byte for byte.
    pub json: String,
    /// Google's signature over it.
    pub signature: String,
}

/// Without the token, the text and the signature: who has them can ask about the purchase.
impl fmt::Debug for PlayPurchase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlayPurchase")
            .field("token", &PurchaseId::from(self.token.as_str()))
            .field("products", &self.products)
            .field("quantity", &self.quantity)
            .field("state", &self.state)
            .field("acknowledged", &self.acknowledged)
            .field("suspended", &self.suspended)
            .field("time", &self.time)
            .finish_non_exhaustive()
    }
}

impl PlayPurchase {
    /// The purchase, heard at `now`. Play does not sign the time at which it answers, so that is when it was said.
    ///
    /// # Errors
    /// When there is no token or no product, or when Play does not say how far it is.
    pub fn into_purchase(self, kind: Option<ProductKind>, now: u64) -> Result<Purchase, String> {
        if self.token.is_empty() || self.products.is_empty() {
            return Err("a purchase without a token or a product".to_owned());
        }
        let stage = match self.state {
            1 if self.suspended => Stage::Suspended,
            1 => Stage::Bought,
            2 => Stage::Pending,
            other => return Err(format!("a purchase in the state {other}, which says nothing")),
        };
        let quantity = self.quantity.max(1);
        Ok(Purchase {
            shop: Shop::Play,
            // The phone cannot tell a license tester from a customer. The server can.
            environment: Environment::Production,
            id: self.token.clone().into(),
            line: self.token.into(),
            items: self.products.into_iter().map(|product| Item { product: product.into(), quantity }).collect(),
            kind,
            group: None,
            stage,
            bought_at: self.time,
            until: None,
            signed_at: now,
            taken: None,
            ownership: Ownership::Purchased,
            account: self.account,
            is_settled: self.acknowledged,
            proof: Proof::Play { json: self.json, signature: self.signature },
            checked: Checked::Unchecked,
        })
    }
}

const THREE_DAYS_MS: u64 = 3 * 86_400_000;

/// When Play gives the money back for a purchase nobody acknowledged: three days after it, and for a prepaid plan
/// shorter than a week after half of the plan. Apple has no such deadline.
#[must_use]
pub fn settle_by(bought_at: u64, prepaid: Option<Period>) -> u64 {
    let within = match prepaid.map(Period::about_ms) {
        Some(plan) if plan < 7 * 86_400_000 => plan / 2,
        _ => THREE_DAYS_MS,
    };
    bought_at.saturating_add(within)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Unit;

    fn purchase(state: i64) -> PlayPurchase {
        PlayPurchase { token: "t".into(), products: vec!["coins".into()], quantity: 3, state, time: 5, ..PlayPurchase::default() }
    }

    #[test]
    fn what_opens_a_purchase_is_not_printed() {
        let secret = "abcdefghijklmnopqrstuvwxyz0123456789";
        let purchase = PlayPurchase { token: secret.into(), json: secret.into(), signature: secret.into(), ..purchase(1) };
        assert!(!format!("{purchase:?}").contains("ijkl"), "{purchase:?}");
    }

    #[test]
    fn three_of_something_are_three() {
        let bought = purchase(1).into_purchase(None, 9).unwrap();
        assert_eq!((bought.items[0].quantity, bought.stage, bought.signed_at), (3, Stage::Bought, 9));
        assert_eq!(purchase(2).into_purchase(None, 9).unwrap().stage, Stage::Pending);
        assert!(purchase(0).into_purchase(None, 9).is_err(), "not said is not bought");
        let held = PlayPurchase { suspended: true, ..purchase(1) };
        assert_eq!(held.into_purchase(None, 9).unwrap().stage, Stage::Suspended);
    }

    #[test]
    fn a_short_prepaid_plan_has_half_of_itself() {
        let day = 86_400_000;
        assert_eq!(settle_by(0, None), 3 * day);
        assert_eq!(settle_by(0, Some(Period::new(3, Unit::Day))), 3 * day / 2);
        assert_eq!(settle_by(0, Some(Period::new(1, Unit::Week))), 3 * day);
    }
}
