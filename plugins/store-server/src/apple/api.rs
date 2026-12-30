//! The App Store Server API: requests to send with any HTTP client, and what its answers mean.
//!
//! What comes back is signed as everything else is. Read it with [`Verifier`](super::Verifier).

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use scion_store_contract::Environment;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

/// The In-App Purchase key of App Store Connect. It is not the key that uploads builds.
pub struct Key {
    id: String,
    issuer: String,
    bundle_id: String,
    pair: EcdsaKeyPair,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Key").field("id", &self.id).finish_non_exhaustive()
    }
}

impl Key {
    /// The key from the text of its `.p8` file, for one app. Keep the file where the server keeps its secrets.
    ///
    /// # Errors
    /// When the text is no key. The error does not repeat any of it.
    pub fn from_p8(pem: &str, key_id: &str, issuer_id: &str, bundle_id: &str) -> Result<Self, &'static str> {
        let body: String = pem.lines().filter(|line| !line.starts_with("-----")).flat_map(str::chars).filter(|c| !c.is_whitespace()).collect();
        let der = STANDARD.decode(body).map_err(|_| "the key is not in PEM")?;
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &SystemRandom::new()).map_err(|_| "that is no P-256 key in PKCS#8")?;
        Ok(Self { id: key_id.to_owned(), issuer: issuer_id.to_owned(), bundle_id: bundle_id.to_owned(), pair })
    }

    /// The bearer token for one request, good for five minutes from `now_ms`. Apple refuses more than sixty.
    ///
    /// # Errors
    /// When the system has no random numbers.
    pub fn token(&self, now_ms: u64) -> Result<String, &'static str> {
        let now = now_ms / 1000;
        let header = json!({ "alg": "ES256", "kid": self.id, "typ": "JWT" });
        let claims = json!({ "iss": self.issuer, "iat": now, "exp": now + 300, "aud": "appstoreconnect-v1", "bid": self.bundle_id });
        let part = |value: serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!("{}.{}", part(header), part(claims));
        let signature = self.pair.sign(&SystemRandom::new(), signed.as_bytes()).map_err(|_| "the system has no random numbers")?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

/// A request to send, with `Authorization: Bearer <token>`.
#[derive(Clone, PartialEq, Eq)]
pub struct Call {
    /// `GET`, `POST` or `PUT`.
    pub method: &'static str,
    /// Where to.
    pub url: String,
    /// JSON, if there is a body.
    pub body: Option<String>,
}

/// The address up to the token of a purchase in it: a log is read by more people than may ask about a purchase.
impl std::fmt::Debug for Call {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let url = self.url.split_inclusive("/tokens/").next().unwrap_or_default();
        f.debug_struct("Call").field("method", &self.method).field("url", &url).finish_non_exhaustive()
    }
}

/// An id of Apple's, which is a number. Nothing else gets into an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Id(String);

impl Id {
    /// The id, if it is one.
    #[must_use]
    pub fn new(id: &str) -> Option<Self> {
        (!id.is_empty() && id.len() <= 24 && id.bytes().all(|b| b.is_ascii_digit())).then(|| Self(id.to_owned()))
    }
}

/// Where a transaction can be asked for. A world of tests on a developer's machine has no server.
const fn host(environment: Environment) -> Option<&'static str> {
    match environment {
        Environment::Production => Some("https://api.storekit.apple.com"),
        Environment::Sandbox => Some("https://api.storekit-sandbox.apple.com"),
        _ => None,
    }
}

impl Call {
    fn new(environment: Environment, method: &'static str, path: &str, body: Option<serde_json::Value>) -> Option<Self> {
        Some(Self { method, url: format!("{}{path}", host(environment)?), body: body.map(|body| body.to_string()) })
    }

    /// One transaction: [`TransactionInfo`].
    #[must_use]
    pub fn transaction(environment: Environment, id: &Id) -> Option<Self> {
        Self::new(environment, "GET", &format!("/inApps/v1/transactions/{}", id.0), None)
    }

    /// Everything the customer of this transaction bought: [`History`]. Go on with its `revision` while it says that
    /// there is more.
    #[must_use]
    pub fn history(environment: Environment, id: &Id, revision: Option<&str>) -> Option<Self> {
        let page = revision.map_or_else(String::new, |revision| format!("?revision={}", escaped(revision)));
        Self::new(environment, "GET", &format!("/inApps/v2/history/{}{page}", id.0), None)
    }

    /// How the subscriptions of this customer stand now: [`Statuses`]. **The answer to every doubt about one.**
    #[must_use]
    pub fn statuses(environment: Environment, id: &Id) -> Option<Self> {
        Self::new(environment, "GET", &format!("/inApps/v1/subscriptions/{}", id.0), None)
    }

    /// The notifications of that time: [`Notifications`]. After an outage, or each day for those that failed.
    #[must_use]
    pub fn notifications(environment: Environment, from_ms: u64, until_ms: u64, only_failures: bool, page: Option<&str>) -> Option<Self> {
        let page = page.map_or_else(String::new, |page| format!("?paginationToken={}", escaped(page)));
        let body = json!({ "startDate": from_ms, "endDate": until_ms, "onlyFailures": only_failures });
        Self::new(environment, "POST", &format!("/inApps/v1/notifications/history{page}"), Some(body))
    }

    /// Ties a purchase that was made outside the app, such as with an offer code, to an account.
    #[must_use]
    pub fn set_account(environment: Environment, original_id: &Id, account_uuid: &str) -> Option<Self> {
        let body = json!({ "appAccountToken": account_uuid });
        Self::new(environment, "PUT", &format!("/inApps/v1/transactions/{}/appAccountToken", original_id.0), Some(body))
    }

    /// The refunds of this customer: [`History`] without its paging by time.
    #[must_use]
    pub fn refunds(environment: Environment, id: &Id, revision: Option<&str>) -> Option<Self> {
        let page = revision.map_or_else(String::new, |revision| format!("?revision={}", escaped(revision)));
        Self::new(environment, "GET", &format!("/inApps/v2/refund/lookup/{}{page}", id.0), None)
    }

    /// Asks Apple to send a notification of the type `TEST`.
    #[must_use]
    pub fn test_notification(environment: Environment) -> Option<Self> {
        Self::new(environment, "POST", "/inApps/v1/notifications/test", None)
    }
}

/// `text` for a query.
pub(crate) fn escaped(text: &str) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
    text.bytes().map(|b| if keep(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The answer to [`Call::transaction`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionInfo {
    /// Signed.
    pub signed_transaction_info: String,
}

/// The answer to [`Call::history`] and [`Call::refunds`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    /// Each signed.
    pub signed_transactions: Vec<String>,
    /// For the next page.
    pub revision: Option<String>,
    /// Whether there is one.
    #[serde(default)]
    pub has_more: bool,
}

/// The answer to [`Call::statuses`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Statuses {
    /// One for each subscription group.
    pub data: Vec<Group>,
}

/// The subscriptions of one group.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// Its id.
    pub subscription_group_identifier: String,
    /// The last transaction of each line.
    pub last_transactions: Vec<Last>,
}

/// How one subscription stands.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Last {
    /// 1 to 5, as [`standing`](scion_store_contract::apple::standing) reads it.
    pub status: i64,
    /// The line.
    pub original_transaction_id: String,
    /// Signed.
    pub signed_transaction_info: String,
    /// Signed.
    pub signed_renewal_info: String,
}

/// The answer to [`Call::notifications`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notifications {
    /// What was sent, as it was when it was sent. **Ask for the present state afterwards.**
    pub notification_history: Vec<Sent>,
    /// For the next page.
    pub pagination_token: Option<String>,
    /// Whether there is one.
    #[serde(default)]
    pub has_more: bool,
}

/// A notification that was sent before.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    /// Signed, as the notification itself.
    pub signed_payload: String,
}

/// Why there is no answer to work with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It is not in this world. Ask the sandbox if this was production, and nobody else after that.
    NotHere,
    /// Too many. Not before this time, in milliseconds since 1970.
    Wait(Option<u64>),
    /// Apple says that the same request can work later.
    TryAgain,
    /// It will not work: Apple's code and text.
    Failed(i64, String),
}

/// Reads an answer. `retry_after` is the header of that name.
///
/// # Errors
/// With what to do about it.
pub fn read<T: DeserializeOwned>(status: u16, retry_after: Option<&str>, body: &str) -> Result<T, Refused> {
    #[derive(Default, Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    struct Said {
        error_code: i64,
        error_message: String,
    }
    if (200..300).contains(&status) {
        return serde_json::from_str(body).map_err(|_| Refused::TryAgain);
    }
    let Said { error_code, error_message } = serde_json::from_str(body).unwrap_or_default();
    Err(match (status, error_code) {
        (_, 4_040_010) => Refused::NotHere,
        // Apple's header is a moment and not a number of seconds.
        (429, _) => Refused::Wait(retry_after.and_then(|text| text.trim().parse().ok())),
        // The codes that end in 1 where another ends in 0 are the ones Apple calls retryable.
        (500.., _) | (_, 4_040_002 | 4_040_004 | 4_040_006) => Refused::TryAgain,
        _ => Refused::Failed(if error_code == 0 { i64::from(status) } else { error_code }, error_message),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_takes_a_number_and_nothing_else() {
        let id = Id::new("2000000123").unwrap();
        let call = Call::transaction(Environment::Production, &id).unwrap();
        assert_eq!((call.method, call.url.as_str()), ("GET", "https://api.storekit.apple.com/inApps/v1/transactions/2000000123"));
        for wrong in ["", "1/../../x", "1?a", "GPA.1", "1111111111111111111111111"] {
            assert_eq!(Id::new(wrong), None, "{wrong}");
        }
        assert_eq!(Call::transaction(Environment::Xcode, &id), None, "nobody can be asked about it");
        let page = Call::history(Environment::Sandbox, &id, Some("a b&c")).unwrap().url;
        assert_eq!(page, "https://api.storekit-sandbox.apple.com/inApps/v2/history/2000000123?revision=a%20b%26c");
    }

    #[test]
    fn answers_say_what_to_do_next() {
        let error = |status, code: i64, retry| read::<TransactionInfo>(status, retry, &json!({ "errorCode": code, "errorMessage": "m" }).to_string()).unwrap_err();
        assert_eq!(error(404, 4_040_010, None), Refused::NotHere);
        assert_eq!(error(429, 4_290_000, Some("1798623435028")), Refused::Wait(Some(1_798_623_435_028)));
        assert_eq!(error(500, 5_000_001, None), Refused::TryAgain);
        assert_eq!(error(400, 4_000_006, None), Refused::Failed(4_000_006, "m".into()));
        assert_eq!(read::<TransactionInfo>(401, None, "Unauthenticated").unwrap_err(), Refused::Failed(401, String::new()));
        assert_eq!(read::<TransactionInfo>(200, None, r#"{"signedTransactionInfo":"a.b.c"}"#).unwrap().signed_transaction_info, "a.b.c");
    }
}
