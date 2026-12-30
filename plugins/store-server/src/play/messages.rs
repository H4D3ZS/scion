//! Real-time developer notifications, as Google's Pub/Sub pushes them.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use scion_store_contract::PurchaseId;
use serde::Deserialize;

use crate::{Doubt, Wrong};

/// What a message is about. **It is a hint**: ask Google for the state, with the token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// A subscription changed. The number of its type says how, and new numbers come every year.
    Subscription {
        /// Its token.
        token: PurchaseId,
        /// 2 renewed, 3 cancelled, 5 on hold, 12 revoked, 13 expired, 20 a purchase that waited was cancelled, ...
        kind: i64,
    },
    /// Something that is bought once was bought (1), or was cancelled while it waited (2).
    OneTime {
        /// Its token.
        token: PurchaseId,
        /// Which of the two.
        kind: i64,
    },
    /// It was paid back.
    Voided {
        /// Its token.
        token: PurchaseId,
        /// Whether it is a subscription.
        is_subscription: bool,
    },
    /// Somebody pressed the button in Play Console.
    Test,
    /// Something this version does not know.
    Other,
}

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// Pub/Sub's number for it. The same one arrives more than once. **It is not signed**, so nothing may be left out because a
    /// number was seen before.
    pub id: String,
    /// The app.
    pub package: String,
    /// What it is about.
    pub notice: Notice,
}

#[derive(Deserialize)]
struct Push {
    message: Pushed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pushed {
    data: String,
    message_id: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Developer {
    package_name: String,
    subscription_notification: Option<About>,
    one_time_product_notification: Option<About>,
    voided_purchase_notification: Option<About>,
    test_notification: Option<serde_json::Value>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct About {
    purchase_token: String,
    notification_type: i64,
    /// 1 a subscription, 2 bought once.
    product_type: i64,
}

/// Reads the body that Pub/Sub posts.
///
/// **Anybody can post one.** It gives nothing by itself, because Google is asked, and each one costs a question to Google. So turn
/// on authentication for the push subscription, and check the token in `Authorization` before this: Google's signature, the
/// audience, and the service account in `email` with `email_verified`. A secret in the address is the least.
///
/// # Errors
/// When it is no such body, or about another app.
pub fn message(body: &str, package: &str) -> Result<Message, Doubt> {
    let form = |what| Doubt::from(Wrong::Form(what));
    let push: Push = serde_json::from_str(body).map_err(|_| form("that is no push of Pub/Sub"))?;
    let data = STANDARD.decode(push.message.data).map_err(|_| form("the data is not base64"))?;
    let said: Developer = serde_json::from_slice(&data).map_err(|_| form("the data is no notification"))?;
    if said.package_name != package {
        return Err(Wrong::App(said.package_name).into());
    }
    let notice = match said {
        Developer { subscription_notification: Some(about), .. } => Notice::Subscription { token: about.purchase_token.into(), kind: about.notification_type },
        Developer { one_time_product_notification: Some(about), .. } => Notice::OneTime { token: about.purchase_token.into(), kind: about.notification_type },
        Developer { voided_purchase_notification: Some(about), .. } => Notice::Voided { token: about.purchase_token.into(), is_subscription: about.product_type == 1 },
        Developer { test_notification: Some(_), .. } => Notice::Test,
        _ => Notice::Other,
    };
    Ok(Message { id: push.message.message_id, package: said.package_name, notice })
}
