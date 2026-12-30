//! App Store Server Notifications, version 2.

use scion_store_contract::access::{Fact, Source};
use scion_store_contract::apple::{self, Renewal, Transaction};
use serde::Deserialize;

/// What Apple says without being asked. Types that are not known here are kept as they are: Apple adds some each year.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notification {
    /// Such as `DID_RENEW`.
    pub notification_type: String,
    /// Such as `BILLING_RECOVERY`.
    pub subtype: Option<String>,
    /// Its own number. The same one arrives more than once.
    #[serde(rename = "notificationUUID")]
    pub notification_uuid: String,
    /// When Apple signed it. It can arrive 157 hours later, and after a newer one.
    pub signed_date: u64,
    /// What it is about. Absent in a summary and in a few others.
    pub data: Option<Data>,
    /// The customer's download of the app, in place of a purchase. In `RESCIND_CONSENT`.
    pub app_data: Option<AppData>,
}

/// Which customer's app a notification is about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppData {
    /// The number of the app. Absent in the sandbox.
    pub app_apple_id: Option<u64>,
    /// The app.
    pub bundle_id: String,
    /// `Production` or `Sandbox`.
    pub environment: String,
    /// The app transaction, signed by itself.
    pub signed_app_transaction_info: Option<String>,
    /// The customer, from the app transaction, after it was checked. Every purchase of theirs has the same one.
    #[serde(skip)]
    pub customer: Option<String>,
}

/// What a notification is about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Data {
    /// The number of the app. Absent in the sandbox.
    pub app_apple_id: Option<u64>,
    /// The app.
    pub bundle_id: String,
    /// `Production` or `Sandbox`.
    pub environment: String,
    /// How the subscription stands: 1 active, 2 expired, 3 retry, 4 grace, 5 revoked.
    pub status: Option<i64>,
    /// The transaction, signed by itself.
    pub signed_transaction_info: Option<String>,
    /// The renewal, signed by itself.
    pub signed_renewal_info: Option<String>,
    /// The transaction, after it was checked. It is never read from the message.
    #[serde(skip)]
    pub transaction: Option<Transaction>,
    /// The renewal, after it was checked.
    #[serde(skip)]
    pub renewal: Option<Renewal>,
}

/// What a notification asks of the server beside writing down what is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Means {
    /// Write it down. The transaction and the status in it say everything about access.
    Record,
    /// A parent took back the consent to a child's use of the app. What has to follow is a question of law and not of code, so it
    /// waits for a person: [`Matter`](crate::book::Matter).
    ConsentWithdrawn,
    /// A customer asks for the money back, and Apple asks what they used. Answer only if they agreed to that, within
    /// twelve hours. It waits for a person too.
    AsksAboutUse,
    /// Nothing about access. Store it, and let somebody look at a kind that is new.
    Nothing,
}

impl Notification {
    /// What it asks for.
    #[must_use]
    pub fn means(&self) -> Means {
        match self.notification_type.as_str() {
            "RESCIND_CONSENT" => Means::ConsentWithdrawn,
            "CONSUMPTION_REQUEST" => Means::AsksAboutUse,
            "TEST" | "PRICE_CHANGE" | "METADATA_UPDATE" | "MIGRATION" | "EXTERNAL_PURCHASE_TOKEN" | "UNCLAIM_SEATS" => Means::Nothing,
            // A new kind that carries a transaction is still news about it.
            _ if self.data.as_ref().is_some_and(|data| data.transaction.is_some()) => Means::Record,
            _ => Means::Nothing,
        }
    }

    /// How the subscription in it stands, if it is about one.
    #[must_use]
    pub fn standing(&self, now: u64) -> Option<Fact> {
        let data = self.data.as_ref()?;
        let (state, transaction, renewal) = (data.status?, data.transaction.clone()?, data.renewal.as_ref()?);
        let mut fact = apple::status(state, transaction, renewal, now, Source::Server).ok()?;
        fact.said_at = fact.said_at.max(self.signed_date);
        Some(fact)
    }
}
