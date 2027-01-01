//! Firebase Cloud Messaging, over its HTTP v1 API.
//!
//! ```no_run
//! use scion_push_server::fcm::{Account, Address, Message};
//!
//! # fn main() -> Result<(), scion_push_server::Refused> {
//! let account = Account::new(&std::env::var("FCM_ACCOUNT").unwrap_or_default())?;
//! let _sign_in = account.sign_in(1_767_052_800)?; // send it, then `fcm::read_access(&body, now)`
//! let access = "ya29…";
//! let request = Message::alert("Your order is on its way", "Arrives by 18:00")
//!     .channel("orders")
//!     .link("shop://orders/42")
//!     .to(&account, &Address::Installation("fid".into()), "n-7", access)?;
//! // Send `request`, then: `fcm::read(status, &body, retry_after)`.
//! # Ok(()) }
//! ```

use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{LINK, MESSAGE, Next, Refused, Request, name_whom, one_line_each, pkcs8, renewed, signed, unsigned};

const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// A service account of a Firebase project. On a machine of Google's use its own identity instead, and only the
/// project's id from here: a key file is what leaks.
pub struct Account {
    project_id: String,
    email: String,
    pair: RsaKeyPair,
}

#[derive(Deserialize)]
struct AccountFile {
    project_id: String,
    client_email: String,
    private_key: String,
}

/// An access token, and until when it is good.
#[derive(Clone, PartialEq, Eq)]
pub struct Access {
    /// For [`Message::to`].
    pub token: String,
    /// In seconds since 1970, a minute early.
    pub until: u64,
    /// When it was read, in seconds since 1970.
    pub made: u64,
}

impl Access {
    /// What to do after [`Next::Renew`] for a request that had the token `refused`: [`Next::Renew`] is to send it again,
    /// after a new [`Account::sign_in`] if `refused` is still this one, and [`Next::Stop`] that Google refuses a token that
    /// it has just given.
    #[must_use]
    pub fn renew(&self, refused: &str, now: u64) -> Next {
        renewed(Some((self.made, self.token.as_str())), refused, now)
    }
}

impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Access").field("until", &self.until).finish_non_exhaustive()
    }
}

impl Account {
    /// Reads the JSON file of a service account. It is a secret, unlike the `google-services.json` of an app.
    ///
    /// # Errors
    /// [`Refused::Key`] when it is no such file.
    pub fn new(json: &str) -> Result<Self, Refused> {
        let file: AccountFile =
            serde_json::from_str(json).map_err(|_| Refused::Key("it is not the JSON file of a service account"))?;
        let pair = RsaKeyPair::from_pkcs8(&pkcs8(&file.private_key)?).map_err(|_| Refused::Key("it is no RSA key"))?;
        if file.project_id.is_empty() || file.project_id.contains(['/', '?', '#']) {
            return Err(Refused::Key("it names no project"));
        }
        Ok(Self { project_id: file.project_id, email: file.client_email, pair })
    }

    /// The request for an access token, at `now` in seconds since 1970. It lasts an hour.
    ///
    /// # Errors
    /// [`Refused::Key`] when it cannot be signed.
    pub fn sign_in(&self, now: u64) -> Result<Request, Refused> {
        let claims = json!({ "iss": self.email, "scope": SCOPE, "aud": TOKEN_URL, "iat": now, "exp": now + 3600 });
        let text = unsigned(&json!({ "alg": "RS256", "typ": "JWT" }), &claims);
        let mut signature = vec![0; self.pair.public().modulus_len()];
        self.pair
            .sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), text.as_bytes(), &mut signature)
            .map_err(|_| Refused::Key("it could not be signed with"))?;
        Ok(Request {
            method: "POST",
            url: TOKEN_URL.to_owned(),
            headers: vec![("content-type", "application/x-www-form-urlencoded".to_owned())],
            // Every character of the token is one that a form takes as it is.
            body: format!("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={}", signed(&text, &signature)),
        })
    }
}

/// Reads the answer to [`Account::sign_in`].
///
/// # Errors
/// [`Refused::Wrong`] with what Google said.
pub fn read_access(body: &str, now: u64) -> Result<Access, Refused> {
    let answer: Value = serde_json::from_str(body).unwrap_or_default();
    match (answer["access_token"].as_str(), answer["expires_in"].as_u64()) {
        (Some(token), Some(secs)) => Ok(Access { token: token.to_owned(), until: now + secs.saturating_sub(60), made: now }),
        _ => Err(Refused::Wrong(format!("Google gave no access: {}", answer["error_description"].as_str().unwrap_or("no reason")))),
    }
}

/// Whom a message is for.
#[derive(Clone, PartialEq, Eq)]
pub enum Address {
    /// A Firebase installation id, which newer versions of the library give.
    Installation(String),
    /// A registration token, which Google has deprecated and still takes.
    Token(String),
    /// Everybody who subscribed to a topic.
    Topic(String),
}

/// Without the id or the token: either is what it takes to reach the phone.
impl std::fmt::Debug for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Installation(_) => f.write_str("Installation([redacted])"),
            Self::Token(_) => f.write_str("Token([redacted])"),
            Self::Topic(topic) => f.debug_tuple("Topic").field(topic).finish(),
        }
    }
}

/// One message, before it is addressed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    /// Title and text. Without them the app gets the data alone and shows nothing by itself.
    shown: Option<(String, String)>,
    image: Option<String>,
    channel: Option<String>,
    /// Takes the place of the one with the same tag.
    collapse: Option<String>,
    ttl_secs: Option<u64>,
    can_wait: bool,
    data: Map<String, Value>,
    whom: Option<String>,
}

impl Message {
    /// Something the user sees. Google's code shows it while the app is closed, and **no code of the app runs**.
    #[must_use]
    pub fn alert(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self { shown: Some((title.into(), body.into())), ..Self::default() }
    }

    /// Data for the app, which decides what to show. It is a hint, as Apple's silent push is.
    #[must_use]
    pub fn background() -> Self {
        Self { can_wait: true, ..Self::default() }
    }

    /// The channel, which the app declared. One that it did not goes to the app's default.
    #[must_use]
    pub fn channel(mut self, id: &str) -> Self {
        self.channel = Some(id.to_owned());
        self
    }

    /// The address of a picture, which Google's code fetches.
    #[must_use]
    pub fn image(mut self, url: &str) -> Self {
        self.image = Some(url.to_owned());
        self
    }

    /// Takes the place of the one with the same id, on its way and on the phone.
    #[must_use]
    pub fn collapse(mut self, id: &str) -> Self {
        self.collapse = Some(id.to_owned());
        self
    }

    /// Gives up after so many seconds. Four weeks without it.
    #[must_use]
    pub fn expires_in(mut self, secs: u64) -> Self {
        self.ttl_secs = Some(secs);
        self
    }

    /// Lets the phone sleep on.
    #[must_use]
    pub fn can_wait(mut self) -> Self {
        self.can_wait = true;
        self
    }

    /// Where a tap leads.
    #[must_use]
    pub fn link(self, link: &str) -> Self {
        self.data(LINK, link)
    }

    /// A value for the app. Google takes text only, so anything else becomes its JSON.
    #[must_use]
    pub fn data(mut self, key: &str, value: impl Into<Value>) -> Self {
        let text = match value.into() {
            Value::String(text) => text,
            other => other.to_string(),
        };
        self.data.insert(key.to_owned(), Value::String(text));
        self
    }

    /// Names whom it is for, by an id that the app knows as `push::signed_in`, and no address: it is in the payload. The app drops
    /// it when somebody else has the phone by then.
    #[must_use]
    pub fn only_for(mut self, person: &str) -> Self {
        self.whom = Some(person.to_owned());
        self
    }

    /// The request for `address`. `id` names this message, for the receipt.
    ///
    /// # Errors
    /// When Google would refuse it for its form.
    pub fn to(&self, account: &Account, address: &Address, id: &str, access: &str) -> Result<Request, Refused> {
        // Names that Google keeps for itself.
        let taken = |key: &&String| {
            key.is_empty() || ["from", "message_type", "collapse_key"].contains(&key.as_str()) || key.starts_with("google") || key.starts_with("gcm")
        };
        if let Some(key) = self.data.keys().find(taken) {
            return Err(Refused::Wrong(format!("`{key}` is a name that Google keeps for itself")));
        }
        let mut data = self.data.clone();
        name_whom(&mut data, self.whom.as_deref())?;
        data.insert(MESSAGE.to_owned(), json!(id));
        // It is measured without the rest of the request.
        let bytes = data.iter().map(|(key, value)| key.len() + value.as_str().map_or(0, str::len)).sum::<usize>()
            + self.shown.as_ref().map_or(0, |(title, body)| title.len() + body.len());
        if bytes > crate::MOST_BYTES {
            return Err(Refused::TooLong(bytes));
        }

        let mut android = Map::new();
        android.insert("priority".to_owned(), json!(if self.can_wait { "NORMAL" } else { "HIGH" }));
        let mut shown = Map::new();
        if let Some(id) = &self.collapse {
            android.insert("collapse_key".to_owned(), json!(id));
            shown.insert("tag".to_owned(), json!(id));
        }
        if let Some(channel) = &self.channel {
            shown.insert("channel_id".to_owned(), json!(channel));
        }
        if let Some(secs) = self.ttl_secs {
            android.insert("ttl".to_owned(), json!(format!("{secs}s")));
        }
        let mut message = Map::new();
        let (key, value) = match address {
            Address::Installation(id) => ("fid", id),
            Address::Token(token) => ("token", token),
            Address::Topic(topic) => ("topic", topic),
        };
        message.insert(key.to_owned(), json!(value));
        if let Some((title, body)) = &self.shown {
            let mut notification = json!({ "title": title, "body": body });
            if let Some(image) = &self.image {
                notification["image"] = json!(image);
            }
            message.insert("notification".to_owned(), notification);
            if !shown.is_empty() {
                android.insert("notification".to_owned(), Value::Object(shown));
            }
        }
        message.insert("data".to_owned(), Value::Object(data));
        message.insert("android".to_owned(), Value::Object(android));
        Ok(Request {
            method: "POST",
            url: format!("https://fcm.googleapis.com/v1/projects/{}/messages:send", account.project_id),
            headers: one_line_each(vec![("authorization", format!("Bearer {access}")), ("content-type", "application/json".to_owned())])?,
            body: json!({ "message": message }).to_string(),
        })
    }
}

/// What Google's answer means. `retry_after` is the header of that name, in seconds.
#[must_use]
pub fn read(status: u16, body: &str, retry_after: Option<u64>) -> Next {
    let answer: Value = serde_json::from_str(body).unwrap_or_default();
    let error = &answer["error"];
    let details = error["details"].as_array().into_iter().flatten();
    let code = details.filter_map(|detail| detail["errorCode"].as_str()).next().or(error["status"].as_str()).unwrap_or_default();
    let said = || format!("{status} {code}");
    match (status, code) {
        (200, _) => Next::Accepted,
        (_, "UNREGISTERED") => Next::Retire { since_ms: None },
        (401, "THIRD_PARTY_AUTH_ERROR") => Next::Stop(said()),
        (401, _) => Next::Renew,
        // The phone registered with another project: this account will never reach it.
        (403, "SENDER_ID_MISMATCH") => Next::Fix(said()),
        (403, _) => Next::Stop(said()),
        (429, _) => Next::Retry { after_secs: retry_after.unwrap_or(60) },
        (500..=599, _) => Next::Retry { after_secs: retry_after.unwrap_or(10) },
        // A mistake in the payload gives the same 400 as a token that is none.
        _ => Next::Fix(said()),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use ring::signature::{KeyPair, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};

    use super::*;

    /// A service account with a key that exists for this test alone. Only a computer without the tool skips: one that is there and
    /// makes no key is a failure.
    fn account() -> Option<Account> {
        let made = Command::new("openssl").args(["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"]).output();
        let Ok(made) = made else {
            assert!(std::env::var_os("SCION_REQUIRE_OPENSSL").is_none(), "SCION_REQUIRE_OPENSSL is set and there is no openssl to make a key with");
            eprintln!("skipping: no openssl to make a key with (SCION_REQUIRE_OPENSSL=1 makes this a failure)");
            return None;
        };
        assert!(made.status.success(), "openssl made no key: {}", String::from_utf8_lossy(&made.stderr));
        let key = String::from_utf8(made.stdout).unwrap();
        let file = json!({ "project_id": "shop-1", "client_email": "push@shop-1.example", "private_key": key });
        Some(Account::new(&file.to_string()).unwrap())
    }

    #[test]
    fn the_account_signs_for_google_and_reads_the_access() {
        let Some(account) = account() else { return };
        let request = account.sign_in(1000).unwrap();
        let assertion = request.body.split_once("&assertion=").unwrap().1;
        let (text, signature) = assertion.rsplit_once('.').unwrap();
        let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(text.split_once('.').unwrap().1).unwrap()).unwrap();
        assert_eq!((&claims["aud"], &claims["exp"], &claims["scope"]), (&json!(TOKEN_URL), &json!(4600), &json!(SCOPE)));
        let public = UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, account.pair.public_key().as_ref());
        assert!(public.verify(text.as_bytes(), &URL_SAFE_NO_PAD.decode(signature).unwrap()).is_ok());

        let access = read_access(r#"{"access_token":"ya29","expires_in":3599}"#, 1000).unwrap();
        assert_eq!((access.token.as_str(), access.until), ("ya29", 4539));
        assert!(!format!("{access:?}").contains("ya29"));
        assert_eq!(access.renew("ya28", 1100), Next::Renew, "another request has renewed it since");
        assert_eq!(access.renew("ya29", 1000 + 30 * 60), Next::Renew);
        assert!(matches!(access.renew("ya29", 1100), Next::Stop(_)), "Google refuses what it has just given");
        let debug = format!("{:?} {:?} {:?}", Address::Installation("fid-1".into()), Address::Token("tok-1".into()), Address::Topic("news".into()));
        assert!(!debug.contains("-1") && debug.contains("news"), "{debug}");
        assert!(read_access(r#"{"error":"invalid_grant","error_description":"Invalid JWT"}"#, 0).unwrap_err().to_string().contains("Invalid JWT"));
        assert!(Account::new(r#"{"project_info":{"project_id":"app"}}"#).is_err(), "the app's file is another one");
    }

    #[test]
    fn a_message_has_text_for_data_and_the_channel_of_the_app() {
        let Some(account) = account() else { return };
        let message = Message::alert("On its way", "By 18:00").channel("orders").collapse("order-42").link("shop://orders/42").data("order", 42).expires_in(60);
        let request = message.to(&account, &Address::Installation("fid-1".into()), "n-7", "ya29").unwrap();
        assert_eq!(request.url, "https://fcm.googleapis.com/v1/projects/shop-1/messages:send");
        let body: Value = serde_json::from_str(&request.body).unwrap();
        assert_eq!(
            body["message"],
            json!({
                "fid": "fid-1",
                "notification": { "title": "On its way", "body": "By 18:00" },
                "data": { "link": "shop://orders/42", "order": "42", "nid": "n-7" },
                "android": { "priority": "HIGH", "ttl": "60s", "collapse_key": "order-42", "notification": { "channel_id": "orders", "tag": "order-42" } }
            })
        );
        let silent = Message::background().to(&account, &Address::Token("t".into()), "n", "a").unwrap();
        let silent: Value = serde_json::from_str(&silent.body).unwrap();
        assert!(silent["message"].get("notification").is_none());
        assert_eq!(silent["message"]["android"]["priority"], "NORMAL");
        for key in ["from", "google.x", "gcm"] {
            assert!(Message::background().data(key, 1).to(&account, &Address::Token("t".into()), "n", "a").is_err(), "{key}");
        }
        let long = Message::alert("a", "b".repeat(5000)).to(&account, &Address::Token("t".into()), "n", "a");
        assert!(matches!(long, Err(Refused::TooLong(_))));
    }

    #[test]
    fn a_gone_app_is_retired_and_a_wrong_payload_is_not() {
        let of = |status, code: &str| {
            let body = json!({ "error": { "status": "X", "details": [{ "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError", "errorCode": code }] } });
            read(status, &body.to_string(), None)
        };
        assert_eq!(read(200, "{}", None), Next::Accepted);
        assert_eq!(of(404, "UNREGISTERED"), Next::Retire { since_ms: None });
        assert!(matches!(of(400, "INVALID_ARGUMENT"), Next::Fix(_)));
        assert!(matches!(of(403, "SENDER_ID_MISMATCH"), Next::Fix(_)));
        assert!(matches!(read(403, r#"{"error":{"status":"PERMISSION_DENIED"}}"#, None), Next::Stop(_)));
        assert_eq!(read(401, r#"{"error":{"status":"UNAUTHENTICATED"}}"#, None), Next::Renew);
        assert_eq!(read(429, "", Some(120)), Next::Retry { after_secs: 120 });
        assert_eq!(of(503, "UNAVAILABLE"), Next::Retry { after_secs: 10 });
        assert!(matches!(read(404, "<html>", None), Next::Fix(_)), "a wrong address is not a phone that is gone");
    }

    #[test]
    fn a_message_names_whom_it_is_for() {
        let Some(account) = account() else { return };
        let to = |message: Message| message.to(&account, &Address::Installation("fid".into()), "n-1", "ya29");
        let sent = to(Message::alert("a", "b").only_for("user-7")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&sent.body).unwrap()["message"]["data"]["scion_for"], "user-7");
        assert!(to(Message::alert("a", "b").only_for("")).is_err() && to(Message::alert("a", "b").data("scion_for", "x")).is_err());
        assert!(!to(Message::alert("a", "b")).unwrap().body.contains("scion_for"));
    }
}
