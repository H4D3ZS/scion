//! Apple's own words: the transaction and the renewal, which have the same JSON on the phone
//! (`Transaction.jsonRepresentation`), in the App Store Server API and in its notifications.
//!
//! There is one decoder for the three, and it ignores what it does not know, as Apple asks.

use serde::{Deserialize, Serialize};

use crate::access::{Fact, Source, Standing};
use crate::{Checked, Environment, Item, Loss, Ownership, ProductKind, Proof, Purchase, Share, Shop, Stage, Taken};

/// `JWSTransactionDecodedPayload`, less what nobody here needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Transaction {
    /// The id of this transaction.
    pub transaction_id: String,
    /// The first one of the line.
    pub original_transaction_id: String,
    /// The app.
    pub bundle_id: String,
    /// The customer's download of the app, the same in every purchase of theirs. Apple names it, and no account of the app, when a
    /// parent takes back the consent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_transaction_id: Option<String>,
    /// The product.
    pub product_id: String,
    /// The subscription group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subscription_group_identifier: Option<String>,
    /// When it was bought or renewed.
    pub purchase_date: u64,
    /// When a subscription ends or renews.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_date: Option<u64>,
    /// How many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantity: Option<u32>,
    /// `Consumable`, `Non-Consumable`, `Auto-Renewable Subscription` or `Non-Renewing Subscription`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The account the app named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_account_token: Option<String>,
    /// `PURCHASED`, `FAMILY_SHARED` or `ASSIGNED`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_app_ownership_type: Option<String>,
    /// When Apple signed this.
    pub signed_date: u64,
    /// When it was taken back.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revocation_date: Option<u64>,
    /// 0 another reason, 1 a problem with the app, 2 an upgrade into a bundle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revocation_reason: Option<i64>,
    /// `REFUND_FULL`, `REFUND_PRORATED`, `FAMILY_REVOKE` or `ASSIGNMENT_REVOKE`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revocation_type: Option<String>,
    /// How much was refunded, in thousandths of a percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revocation_percentage: Option<u32>,
    /// Whether the customer moved to another product of the group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_upgraded: Option<bool>,
    /// `Production`, `Sandbox`, `Xcode` or `LocalTesting`.
    pub environment: String,
    /// The price in **thousandths** of the currency. The Swift property of the same name has whole units, which
    /// is why only this JSON is read. Not for accounting.
    #[serde(rename = "price", skip_serializing_if = "Option::is_none")]
    pub price_milliunits: Option<i64>,
    /// ISO 4217.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

/// `JWSRenewalInfoDecodedPayload`, less what nobody here needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Renewal {
    /// The line.
    pub original_transaction_id: String,
    /// What it is now.
    pub product_id: String,
    /// What it renews to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_renew_product_id: Option<String>,
    /// 1 when it renews.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_renew_status: Option<i64>,
    /// Why it ended: 1 cancelled, 2 a payment, 3 a higher price was not accepted, 4 not for sale any more,
    /// 5 something else, 6 it left a bundle **and goes on alone**.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration_intent: Option<i64>,
    /// When the time that Apple gives ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grace_period_expires_date: Option<u64>,
    /// Whether Apple goes on trying to charge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_in_billing_retry_period: Option<bool>,
    /// 0: a higher price waits for the customer's word. 1: they said yes, or did not have to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_increase_status: Option<i64>,
    /// The win-back offers open to them, the best first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eligible_win_back_offer_ids: Option<Vec<String>>,
    /// When Apple signed this.
    pub signed_date: u64,
    /// As in [`Transaction`].
    pub environment: String,
}

impl Transaction {
    /// The purchase, or why this cannot be one.
    ///
    /// # Errors
    /// When there is no id or no product in it, which no transaction of Apple lacks.
    pub fn into_purchase(self, jws: String, checked: Checked) -> Result<Purchase, String> {
        if self.transaction_id.is_empty() || self.product_id.is_empty() {
            return Err("a transaction without an id or a product".to_owned());
        }
        let line = if self.original_transaction_id.is_empty() { self.transaction_id.clone() } else { self.original_transaction_id.clone() };
        let taken = match self.revocation_date {
            Some(at) => Some(Taken { at, loss: self.loss(), share: self.share() }),
            // Its successor is another transaction of the same line.
            None if self.is_upgraded == Some(true) => Some(Taken { at: self.signed_date, loss: Loss::Upgrade, share: Share::Whole }),
            None => None,
        };
        Ok(Purchase {
            shop: Shop::AppStore,
            environment: environment(&self.environment),
            kind: kind(&self.kind),
            id: self.transaction_id.into(),
            line: line.into(),
            items: vec![Item { product: self.product_id.into(), quantity: self.quantity.unwrap_or(1).max(1) }],
            group: self.subscription_group_identifier,
            stage: Stage::Bought,
            bought_at: self.purchase_date,
            until: self.expires_date,
            signed_at: self.signed_date,
            taken,
            ownership: match self.in_app_ownership_type.as_deref() {
                Some("FAMILY_SHARED") => Ownership::FamilyShared,
                Some("ASSIGNED") => Ownership::Assigned,
                _ => Ownership::Purchased,
            },
            account: self.app_account_token,
            is_settled: false,
            proof: Proof::Jws(jws),
            checked,
        })
    }

    fn loss(&self) -> Loss {
        match (self.revocation_reason, self.revocation_type.as_deref()) {
            (Some(2), _) => Loss::Upgrade,
            (_, Some("FAMILY_REVOKE" | "ASSIGNMENT_REVOKE")) => Loss::Withdrawn,
            // An older system does not say, and a family cannot refund.
            (_, None) if self.in_app_ownership_type.as_deref() == Some("FAMILY_SHARED") => Loss::Withdrawn,
            _ => Loss::Refund,
        }
    }

    fn share(&self) -> Share {
        match (self.revocation_type.as_deref(), self.revocation_percentage) {
            (Some("REFUND_FULL" | "FAMILY_REVOKE" | "ASSIGNMENT_REVOKE"), _) | (None, None) => Share::Whole,
            (_, Some(share)) if share >= 100_000 => Share::Whole,
            (_, Some(share)) => Share::Part(share),
            // A part, and nobody says how much: the least that can be meant.
            (_, None) => Share::Part(0),
        }
    }
}

/// Which world a purchase belongs to. What is not known is not production.
#[must_use]
pub fn environment(name: &str) -> Environment {
    match name {
        "Production" => Environment::Production,
        "Sandbox" => Environment::Sandbox,
        "Xcode" | "LocalTesting" => Environment::Xcode,
        "Fake" => Environment::Fake,
        _ => Environment::Unknown,
    }
}

/// The kind of product Apple's word means.
#[must_use]
pub fn kind(name: &str) -> Option<ProductKind> {
    match name {
        "Consumable" => Some(ProductKind::Consumable),
        "Non-Consumable" => Some(ProductKind::Unlock),
        "Auto-Renewable Subscription" => Some(ProductKind::Subscription),
        "Non-Renewing Subscription" => Some(ProductKind::Pass),
        _ => None,
    }
}

/// How a subscription stands, by the number the server API gives and the word the phone gives. A number that is
/// not known is [`Standing::Unknown`], which takes nothing away.
#[must_use]
pub const fn standing(state: i64) -> Standing {
    match state {
        1 => Standing::Active,
        2 => Standing::Expired,
        3 => Standing::Retry,
        4 => Standing::Grace,
        5 => Standing::Revoked,
        _ => Standing::Unknown,
    }
}

/// The fact in one status of a subscription: its latest transaction, its renewal, and how it stands.
///
/// # Errors
/// As [`Transaction::into_purchase`].
pub fn status(state: i64, transaction: Transaction, renewal: &Renewal, now: u64, source: Source) -> Result<Fact, String> {
    let said_at = renewal.signed_date.max(transaction.signed_date);
    let purchase = transaction.into_purchase(String::new(), Checked::Unchecked)?;
    let standing = match standing(state) {
        // It left a bundle and goes on alone; its next transaction says until when.
        Standing::Expired if renewal.expiration_intent == Some(6) => Standing::Unknown,
        // It moved into a bundle.
        Standing::Revoked if purchase.taken.is_some_and(|taken| taken.loss == Loss::Upgrade) => Standing::Active,
        standing => standing,
    };
    let until = if standing == Standing::Grace { renewal.grace_period_expires_date.or(purchase.until) } else { purchase.until };
    let product = purchase.product().cloned().ok_or("a status without a product")?;
    Ok(Fact {
        shop: Shop::AppStore,
        line: purchase.line,
        purchase: purchase.id,
        product,
        standing,
        until,
        renews: renewal.auto_renew_status.map(|status| status == 1),
        ownership: purchase.ownership,
        bought_at: purchase.bought_at,
        said_at,
        heard_at: now,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(value: serde_json::Value) -> Transaction {
        serde_json::from_value(value).unwrap()
    }

    fn monthly() -> serde_json::Value {
        json!({
            "transactionId": "2", "originalTransactionId": "1", "bundleId": "dev.scion.demo", "productId": "monthly",
            "subscriptionGroupIdentifier": "g", "purchaseDate": 100, "expiresDate": 900, "quantity": 1,
            "type": "Auto-Renewable Subscription", "inAppOwnershipType": "PURCHASED", "signedDate": 110,
            "environment": "Xcode", "price": 9990, "currency": "USD", "somethingNew": { "of": "2027" },
        })
    }

    fn with(changes: serde_json::Value) -> serde_json::Value {
        let mut all = monthly();
        for (key, value) in changes.as_object().unwrap() {
            all[key] = value.clone();
        }
        all
    }

    #[test]
    fn a_transaction_is_read_and_new_fields_are_ignored() {
        let transaction = read(monthly());
        assert_eq!(transaction.price_milliunits, Some(9990));
        let purchase = transaction.into_purchase("a.b.c".into(), Checked::Verified).unwrap();
        assert_eq!((purchase.id.as_str(), purchase.line.as_str()), ("2", "1"));
        assert_eq!((purchase.until, purchase.kind, purchase.environment), (Some(900), Some(ProductKind::Subscription), Environment::Xcode));
        assert!(read(json!({ "productId": "x" })).into_purchase(String::new(), Checked::Verified).is_err());
    }

    /// Ending access whenever there is a `revocationDate` cuts off a customer who has just upgraded.
    #[test]
    fn an_upgrade_into_a_bundle_is_no_loss() {
        let lost = |changes| read(with(changes)).into_purchase(String::new(), Checked::Verified).unwrap();
        let upgraded = lost(json!({ "revocationDate": 500, "revocationReason": 2 }));
        assert_eq!(upgraded.taken.map(|taken| taken.loss), Some(Loss::Upgrade));
        assert!(!upgraded.is_taken());
        assert!(lost(json!({ "revocationDate": 500, "revocationReason": 1 })).is_taken());
        assert_eq!(lost(json!({ "isUpgraded": true })).taken.map(|taken| taken.loss), Some(Loss::Upgrade));
        let family = lost(json!({ "revocationDate": 500, "inAppOwnershipType": "FAMILY_SHARED" }));
        assert_eq!(family.taken.map(|taken| taken.loss), Some(Loss::Withdrawn));
    }

    #[test]
    fn a_part_of_a_refund_is_a_part() {
        let share = |changes| read(with(changes)).into_purchase(String::new(), Checked::Verified).unwrap().taken.unwrap().share;
        let at = 500;
        assert_eq!(share(json!({ "revocationDate": at, "revocationType": "REFUND_PRORATED", "revocationPercentage": 50000 })), Share::Part(50_000));
        assert_eq!(share(json!({ "revocationDate": at, "revocationType": "REFUND_PRORATED" })), Share::Part(0));
        assert_eq!(share(json!({ "revocationDate": at, "revocationType": "REFUND_FULL", "revocationPercentage": 100_000 })), Share::Whole);
        assert_eq!(share(json!({ "revocationDate": at })), Share::Whole);
    }

    #[test]
    fn a_status_carries_grace_and_an_unknown_one_takes_nothing() {
        let renewal: Renewal = serde_json::from_value(json!({ "gracePeriodExpiresDate": 1500, "autoRenewStatus": 1, "signedDate": 950 })).unwrap();
        let fact = |state, renewal: &Renewal| status(state, read(monthly()), renewal, 1000, Source::Device).unwrap();
        let grace = fact(4, &renewal);
        assert_eq!((grace.standing, grace.until, grace.renews, grace.said_at), (Standing::Grace, Some(1500), Some(true), 950));
        assert_eq!(fact(9, &renewal).standing, Standing::Unknown);
        let left = Renewal { expiration_intent: Some(6), ..renewal };
        assert_eq!(fact(2, &left).standing, Standing::Unknown, "it left a bundle and goes on alone");
    }
}
