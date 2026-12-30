//! What Google can be asked about a purchase, and what it says by itself.
//!
//! **A message of Google is a hint, and so is what a phone says**: both have a token, and the state is asked for with it.
//! The names are those of the Google Play Developer API, version 3, as its own description had them on 30 December 2026.

mod messages;
mod time;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::signature::{RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY, UnparsedPublicKey};
use scion_store_contract::access::{Fact, Source, Standing};
use scion_store_contract::{Checked, Environment, Item, Loss, Ownership, ProductId, ProductKind, Proof, Purchase, Share, Shop, Stage, Taken};
use serde::Deserialize;

use crate::apple::api::{Call, escaped};
use crate::der::bare_key;
use crate::{Doubt, Wrong};
pub use messages::{Message, Notice, message};

/// Checks Google's signature over the purchase that a phone sent, with the app's public key from Play Console.
///
/// It says that Play made this text for this app, and nothing about whether it was paid back since. Ask Google for that.
///
/// # Errors
/// When the key cannot be read, or the signature does not fit.
pub fn check_signature(json: &str, signature: &str, public_key: &str) -> Result<(), Doubt> {
    let decode = |text: &str, what| STANDARD.decode(text.trim()).map_err(|_| Doubt::from(Wrong::Form(what)));
    let info = decode(public_key, "the public key is not base64")?;
    let signature = decode(signature, "the signature is not base64")?;
    let key = bare_key(&info).ok_or(Doubt::Failed(Wrong::Form("that is no public key")))?;
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA1_FOR_LEGACY_USE_ONLY, key).verify(json.as_bytes(), &signature).map_err(|_| Wrong::Signature.into())
}

const API: &str = "https://androidpublisher.googleapis.com/androidpublisher/v3/applications";

/// `GET` for a subscription: [`Subscription`]. Send it with `Authorization: Bearer <access token>` of a service account
/// that was invited in Play Console. Its key belongs in the server's secrets and never in an app or in `scion.toml`.
#[must_use]
pub fn subscription(package: &str, token: &str) -> Call {
    get(format!("{API}/{}/purchases/subscriptionsv2/tokens/{}", escaped(package), escaped(token)))
}

/// `GET` for something that was bought once: [`OneTime`].
#[must_use]
pub fn one_time(package: &str, token: &str) -> Call {
    get(format!("{API}/{}/purchases/productsv2/tokens/{}", escaped(package), escaped(token)))
}

/// `GET` for what was refunded or charged back since `from_ms`: [`Voided`]. **Google looks back 30 days only.** Subscriptions
/// are in it, and refunds of a part of a quantity.
#[must_use]
pub fn voided(package: &str, from_ms: u64, page: Option<&str>) -> Call {
    let page = page.map_or_else(String::new, |page| format!("&token={}", escaped(page)));
    get(format!("{API}/{}/purchases/voidedpurchases?type=1&includeQuantityBasedPartialRefund=true&startTime={from_ms}{page}", escaped(package)))
}

/// `POST` to say that something was delivered. Within three days, or Google pays it back.
#[must_use]
pub fn acknowledge(package: &str, product: &str, token: &str, is_subscription: bool) -> Call {
    let kind = if is_subscription { "subscriptions" } else { "products" };
    post(format!("{API}/{}/purchases/{kind}/{}/tokens/{}:acknowledge", escaped(package), escaped(product), escaped(token)))
}

/// `POST` to use up what can be bought again. It is acknowledged with that.
#[must_use]
pub fn consume(package: &str, product: &str, token: &str) -> Call {
    post(format!("{API}/{}/purchases/products/{}/tokens/{}:consume", escaped(package), escaped(product), escaped(token)))
}

fn get(url: String) -> Call {
    Call { method: "GET", url, body: None }
}

fn post(url: String) -> Call {
    Call { method: "POST", url, body: Some("{}".to_owned()) }
}

const ACKNOWLEDGED: &str = "ACKNOWLEDGEMENT_STATE_ACKNOWLEDGED";

/// `SubscriptionPurchaseV2`, less what nobody here needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Subscription {
    /// Such as `SUBSCRIPTION_STATE_ACTIVE`.
    pub subscription_state: String,
    /// When it began.
    pub start_time: Option<String>,
    /// What is in it.
    pub line_items: Vec<LineItem>,
    /// **The token of the plan this one took the place of.** Unless the server retires that one, two people can use one
    /// subscription.
    pub linked_purchase_token: Option<String>,
    /// Whether somebody said that it was delivered.
    pub acknowledgement_state: String,
    /// Whose it is.
    pub external_account_identifiers: Option<Identifiers>,
    /// Present for a license tester, who paid nothing.
    pub test_purchase: Option<serde_json::Value>,
}

/// One plan of a subscription.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LineItem {
    /// The product.
    pub product_id: String,
    /// When it ends or renews.
    pub expiry_time: Option<String>,
    /// Absent for a prepaid plan.
    pub auto_renewing_plan: Option<AutoRenewing>,
    /// Which of its plans it is.
    pub offer_details: Option<PlanDetails>,
}

/// Which plan of a product somebody has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlanDetails {
    /// The base plan.
    pub base_plan_id: Option<String>,
}

impl LineItem {
    /// `pro/yearly`, as [`Catalog::of_store`](scion_store_contract::catalog::Catalog::of_store) reads it.
    fn product(&self) -> ProductId {
        match self.offer_details.as_ref().and_then(|details| details.base_plan_id.as_deref()) {
            Some(plan) => format!("{}/{plan}", self.product_id).as_str().into(),
            None => self.product_id.as_str().into(),
        }
    }
}

/// Whether a plan renews.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoRenewing {
    /// Absent means no.
    pub auto_renew_enabled: bool,
}

/// The account that the app named.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Identifiers {
    /// As it was given to Play. Absent when it was bought outside the app.
    pub obfuscated_external_account_id: Option<String>,
}

/// `ProductPurchaseV2`, less what nobody here needs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OneTime {
    /// What was bought.
    pub product_line_item: Vec<ProductLine>,
    /// How far it is.
    pub purchase_state_context: Option<PurchaseState>,
    /// When it was paid.
    pub purchase_completion_time: Option<String>,
    /// Whether somebody said that it was delivered.
    pub acknowledgement_state: String,
    /// Whose it is.
    pub obfuscated_external_account_id: Option<String>,
    /// Present for a license tester, who paid nothing.
    pub test_purchase_context: Option<serde_json::Value>,
}

/// One product of a purchase.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProductLine {
    /// The product.
    pub product_id: String,
    /// How many.
    pub product_offer_details: Option<ProductOffer>,
}

/// How many were bought, and how many of them are left.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProductOffer {
    /// Up to ten.
    pub quantity: Option<u32>,
    /// How many were not refunded.
    pub refundable_quantity: Option<u32>,
}

/// How far a purchase is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PurchaseState {
    /// `PURCHASED`, `PENDING` or `CANCELLED`.
    pub purchase_state: String,
}

/// The purchases that were paid back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Voided {
    /// Each.
    pub voided_purchases: Vec<VoidedPurchase>,
    /// For the next page.
    pub token_pagination: Option<Page>,
}

/// A purchase that was paid back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoidedPurchase {
    /// Its token.
    pub purchase_token: String,
    /// When, in milliseconds since 1970, as text.
    pub voided_time_millis: String,
    /// How many of them, if not all.
    pub voided_quantity: Option<u32>,
}

/// Where a list goes on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Page {
    /// The next page.
    pub next_page_token: Option<String>,
}

fn blank(token: &str, items: Vec<Item>, now: u64) -> Purchase {
    Purchase {
        shop: Shop::Play,
        environment: Environment::Production,
        id: token.into(),
        line: token.into(),
        items,
        kind: None,
        group: None,
        stage: Stage::Bought,
        bought_at: 0,
        until: None,
        signed_at: now,
        taken: None,
        ownership: Ownership::Purchased,
        account: None,
        is_settled: false,
        proof: Proof::None,
        checked: Checked::Verified,
    }
}

const fn world(is_test: bool) -> Environment {
    if is_test { Environment::Sandbox } else { Environment::Production }
}

/// How a subscription stands. **`CANCELED` is active until its date**: taking it away before breaks Play's rules.
#[must_use]
pub fn standing(state: &str) -> Standing {
    match state {
        "SUBSCRIPTION_STATE_ACTIVE" | "SUBSCRIPTION_STATE_CANCELED" => Standing::Active,
        "SUBSCRIPTION_STATE_IN_GRACE_PERIOD" => Standing::Grace,
        "SUBSCRIPTION_STATE_ON_HOLD" => Standing::OnHold,
        "SUBSCRIPTION_STATE_PAUSED" => Standing::Paused,
        "SUBSCRIPTION_STATE_EXPIRED" => Standing::Expired,
        // Also PENDING and PENDING_PURCHASE_CANCELED, which never gave anything.
        _ => Standing::Unknown,
    }
}

/// What Google said about a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    /// The purchase.
    pub purchase: Purchase,
    /// How each plan in it stands, for a subscription.
    pub status: Vec<Fact>,
    /// The token of the plan it took the place of. That one ends now, or two people share one subscription.
    pub replaces: Option<String>,
}

impl Subscription {
    /// The purchase, and how it stands, as Google said it at `now`.
    ///
    /// # Errors
    /// *Failed* when there is no product in it, and *inconclusive* while it waits for the money.
    pub fn told(self, token: &str, now: u64) -> Result<Told, Doubt> {
        if self.line_items.is_empty() {
            return Err(Wrong::Form("a subscription without a product").into());
        }
        let standing = standing(&self.subscription_state);
        if standing == Standing::Unknown {
            return Err(Doubt::Inconclusive(format!("the subscription is in {}", self.subscription_state)));
        }
        // **Each plan ends by itself.** After a change at the renewal the old one is still in the list, with a date in the past.
        // One without a date is not theirs yet: it begins when the other ends.
        let ends = |item: &LineItem| item.expiry_time.as_deref().and_then(time::parse);
        let theirs: Vec<(&LineItem, u64)> = self.line_items.iter().filter_map(|item| Some((item, ends(item)?))).collect();
        let Some(until) = theirs.iter().map(|(_, until)| *until).max() else {
            return Err(Doubt::Inconclusive("the subscription does not say when it ends".to_owned()));
        };
        let items = theirs.iter().map(|(item, _)| Item { product: item.product(), quantity: 1 }).collect();
        let purchase = Purchase {
            environment: world(self.test_purchase.is_some()),
            kind: Some(ProductKind::Subscription),
            bought_at: self.start_time.as_deref().and_then(time::parse).unwrap_or(now),
            until: Some(until),
            account: self.external_account_identifiers.and_then(|identifiers| identifiers.obfuscated_external_account_id),
            is_settled: self.acknowledgement_state == ACKNOWLEDGED,
            ..blank(token, items, now)
        };
        let fact = |(item, until): &(&LineItem, u64)| Fact {
            shop: Shop::Play,
            line: purchase.line.clone(),
            purchase: purchase.id.clone(),
            product: item.product(),
            standing,
            until: Some(*until),
            renews: Some(item.auto_renewing_plan.as_ref().is_some_and(|plan| plan.auto_renew_enabled)),
            ownership: Ownership::Purchased,
            bought_at: purchase.bought_at,
            said_at: now,
            heard_at: now,
            source: Source::Server,
        };
        let status = theirs.iter().map(fact).collect();
        Ok(Told { purchase, status, replaces: self.linked_purchase_token })
    }
}

impl OneTime {
    /// The purchase, as Google said it at `now`.
    ///
    /// # Errors
    /// *Failed* when there is no product in it, and *inconclusive* while it waits for the money.
    pub fn told(self, token: &str, now: u64) -> Result<Told, Doubt> {
        let quantity = |line: &ProductLine| line.product_offer_details.as_ref().and_then(|offer| offer.quantity).unwrap_or(1).max(1);
        let items: Vec<Item> = self.product_line_item.iter().map(|line| Item { product: line.product_id.as_str().into(), quantity: quantity(line) }).collect();
        if items.is_empty() {
            return Err(Wrong::Form("a purchase without a product").into());
        }
        let bought_at = self.purchase_completion_time.as_deref().and_then(time::parse).unwrap_or(now);
        let state = self.purchase_state_context.map(|context| context.purchase_state).unwrap_or_default();
        let left = |line: &ProductLine| line.product_offer_details.as_ref().and_then(|offer| offer.refundable_quantity).unwrap_or(u32::MAX).min(quantity(line));
        let of: u32 = items.iter().map(|item| item.quantity).sum();
        let gone = of - self.product_line_item.iter().map(left).sum::<u32>();
        let taken = match state.as_str() {
            "PURCHASED" if gone == 0 => None,
            "PURCHASED" => Some(Taken { at: now, loss: Loss::Refund, share: if gone == of { Share::Whole } else { Share::Items { gone, of } } }),
            "CANCELLED" => Some(Taken { at: now, loss: Loss::Refund, share: Share::Whole }),
            other => return Err(Doubt::Inconclusive(format!("the purchase is in the state `{other}`"))),
        };
        let purchase = Purchase {
            environment: world(self.test_purchase_context.is_some()),
            bought_at,
            taken,
            account: self.obfuscated_external_account_id,
            is_settled: self.acknowledgement_state == ACKNOWLEDGED,
            ..blank(token, items, now)
        };
        Ok(Told { purchase, status: Vec::new(), replaces: None })
    }
}
