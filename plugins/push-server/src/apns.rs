//! Apple's push service.
//!
//! ```no_run
//! use scion_push_server::apns::{Alert, Environment, Key, Push};
//!
//! # fn main() -> Result<(), scion_push_server::Refused> {
//! let pem = std::env::var("APNS_KEY").unwrap_or_default();
//! let mut key = Key::new(&pem, "ABC123DEFG", "TEAM123456")?;
//! let now = 1_767_052_800;
//! let shipped = Alert::new("Your order is on its way", "Arrives by 18:00")
//!     .category("order")
//!     .thread("order-42")
//!     .link("shop://orders/42");
//! let request = Push::alert("com.example.shop", Environment::Production, shipped)
//!     .collapse("order-42")
//!     .expires(now + 6 * 60 * 60)
//!     .to("0fa1…", "6b0f6f3e-7a2c-4c5e-9b57-1f0f6c1f3a11", &key.bearer(now)?)?;
//! // Send `request` over HTTP/2, then: `apns::read(status, &body)`.
//! # Ok(()) }
//! ```

use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{LINK, MESSAGE, Next, Refused, Request, name_whom, one_line_each, pkcs8, renewed, signed, unsigned, within_limit};

/// Which of Apple's two services a token is from. The app says it with the token (`DeviceToken::service`);
/// never find out by trying, because Apple disconnects who sends to the wrong one often.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    /// Builds signed for development, and the Simulator.
    Development,
    /// The App Store, TestFlight and ad hoc distribution.
    Production,
}

impl Environment {
    const fn host(self) -> &'static str {
        match self {
            Self::Development => "api.sandbox.push.apple.com",
            Self::Production => "api.push.apple.com",
        }
    }
}

/// A signing key of an Apple team, and the token made with it.
pub struct Key {
    pair: EcdsaKeyPair,
    key_id: String,
    team_id: String,
    made: Option<(u64, String)>,
}

/// Apple refuses a token after an hour.
const RENEW_SECS: u64 = 50 * 60;

impl Key {
    /// Reads the `.p8` file that Apple gave out for push. The ones for App Store Connect and for purchases look the
    /// same and are others.
    ///
    /// # Errors
    /// [`Refused::Key`] when it is no such key.
    pub fn new(pem: &str, key_id: impl Into<String>, team_id: impl Into<String>) -> Result<Self, Refused> {
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8(pem)?, &SystemRandom::new())
            .map_err(|_| Refused::Key("it is no P-256 key"))?;
        Ok(Self { pair, key_id: key_id.into(), team_id: team_id.into(), made: None })
    }

    /// The token for `authorization`, at `now` in seconds since 1970. The same one for 50 minutes.
    ///
    /// # Errors
    /// [`Refused::Key`] when it cannot be signed.
    pub fn bearer(&mut self, now: u64) -> Result<String, Refused> {
        if let Some((made, token)) = &self.made
            && (*made..*made + RENEW_SECS).contains(&now)
        {
            return Ok(token.clone());
        }
        let text = unsigned(&json!({ "alg": "ES256", "kid": self.key_id }), &json!({ "iss": self.team_id, "iat": now }));
        let signature =
            self.pair.sign(&SystemRandom::new(), text.as_bytes()).map_err(|_| Refused::Key("it could not be signed with"))?;
        let token = signed(&text, signature.as_ref());
        self.made = Some((now, token.clone()));
        Ok(token)
    }

    /// What to do after [`Next::Renew`] for a request that had the token `refused`: [`Next::Renew`] is to send it again
    /// with [`Self::bearer`], which is a new token if nobody has renewed it since, and [`Next::Stop`] that a token made a
    /// moment ago is too old for Apple.
    pub fn renew(&mut self, refused: &str, now: u64) -> Next {
        let next = renewed(self.made.as_ref().map(|(at, token)| (*at, token.as_str())), refused, now);
        if next == Next::Renew && self.made.as_ref().is_some_and(|(_, token)| token == refused) {
            self.made = None;
        }
        next
    }
}

/// What the user sees. **On a locked phone too**: put nothing private in it, or have a service extension decrypt it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Alert {
    title: String,
    subtitle: String,
    body: String,
    aps: Map<String, Value>,
    beside: Map<String, Value>,
}

impl Alert {
    /// A title and a text, with the phone's sound.
    #[must_use]
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        let aps = Map::from_iter([("sound".to_owned(), json!("default"))]);
        Self { title: title.into(), body: body.into(), aps, ..Self::default() }
    }

    fn set(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.aps.insert(key.to_owned(), value.into());
        self
    }

    /// A line between title and text.
    #[must_use]
    pub fn subtitle(mut self, text: impl Into<String>) -> Self {
        self.subtitle = text.into();
        self
    }

    /// No sound, or the name of a file in the app.
    #[must_use]
    pub fn sound(mut self, file: Option<&str>) -> Self {
        match file {
            Some(file) => self.set("sound", file),
            None => {
                self.aps.remove("sound");
                self
            }
        }
    }

    /// The number on the app's icon.
    #[must_use]
    pub fn badge(self, count: u32) -> Self {
        self.set("badge", count)
    }

    /// The buttons: a category that the app declared.
    #[must_use]
    pub fn category(self, id: &str) -> Self {
        self.set("category", id)
    }

    /// Groups it with others of the same thread.
    #[must_use]
    pub fn thread(self, id: &str) -> Self {
        self.set("thread-id", id)
    }

    /// `passive`, `active`, `time-sensitive` or `critical`.
    #[must_use]
    pub fn level(self, level: Level) -> Self {
        self.set("interruption-level", level.key())
    }

    /// Lets the app's service extension change it first. The text has to be fit to be seen as it is, because the
    /// extension may not run in time.
    #[must_use]
    pub fn changeable(self) -> Self {
        self.set("mutable-content", 1)
    }

    /// A picture on the web, which the app's service extension fetches and adds (`scion open ios --new-extension notify`).
    /// Without the extension the alert comes without it.
    #[must_use]
    pub fn image(self, url: &str) -> Self {
        self.changeable().data("image", url)
    }

    /// Where a tap leads.
    #[must_use]
    pub fn link(self, link: &str) -> Self {
        self.data(LINK, link)
    }

    /// A value for the app.
    #[must_use]
    pub fn data(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.beside.insert(key.to_owned(), value.into());
        self
    }
}

/// How much an alert may interrupt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Into the list alone.
    Passive,
    /// As usual.
    Active,
    /// Through a Focus. The app needs the entitlement.
    TimeSensitive,
    /// Through silence. Apple gives the entitlement on request.
    Critical,
}

impl Level {
    const fn key(self) -> &'static str {
        match self {
            Self::Passive => "passive",
            Self::Active => "active",
            Self::TimeSensitive => "time-sensitive",
            Self::Critical => "critical",
        }
    }
}

/// What happens to a Live Activity.
#[derive(Clone, Debug, PartialEq)]
pub enum Activity {
    /// It shows this state from now on.
    Update {
        /// The state, with the names of the activity's type in the app.
        state: Value,
        /// When it is out of date, in seconds since 1970.
        stale: Option<u64>,
    },
    /// It is over, with a last state.
    End {
        /// The last state.
        state: Value,
        /// When it leaves the Lock Screen: at most four hours after the end.
        dismiss: Option<u64>,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Alert(Alert),
    Background(Map<String, Value>),
    Activity { what: Activity, now: u64 },
    Widgets,
}

/// One message, before it is addressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Push {
    bundle_id: String,
    environment: Environment,
    kind: Kind,
    priority: u8,
    expires: Option<u64>,
    collapse: Option<String>,
    whom: Option<String>,
}

impl Push {
    fn new(bundle_id: &str, environment: Environment, kind: Kind, priority: u8) -> Self {
        Self { bundle_id: bundle_id.to_owned(), environment, kind, priority, expires: None, collapse: None, whom: None }
    }

    /// Something the user sees, at once.
    #[must_use]
    pub fn alert(bundle_id: &str, environment: Environment, alert: Alert) -> Self {
        Self::new(bundle_id, environment, Kind::Alert(alert), 10)
    }

    /// A hint that shows nothing and starts the app if the phone likes: two or three an hour at most, and never the
    /// only way for the app to learn something.
    #[must_use]
    pub fn background(bundle_id: &str, environment: Environment, data: Map<String, Value>) -> Self {
        // Apple refuses this kind with priority 10.
        Self::new(bundle_id, environment, Kind::Background(data), 5)
    }

    /// Changes a Live Activity at `now`, in seconds since 1970. Address it with the token of that activity, and not with
    /// the phone's. An older one that arrives late is dropped by its time.
    #[must_use]
    pub fn activity(bundle_id: &str, environment: Environment, what: Activity, now: u64) -> Self {
        Self::new(bundle_id, environment, Kind::Activity { what, now }, 10)
    }

    /// Has the phone ask the app's widgets for new content (iOS 26). Address it with the token of the widgets.
    #[must_use]
    pub fn widgets(bundle_id: &str, environment: Environment) -> Self {
        Self::new(bundle_id, environment, Kind::Widgets, 5)
    }

    /// Lets the phone wait for a good moment.
    #[must_use]
    pub fn can_wait(mut self) -> Self {
        self.priority = 5;
        self
    }

    /// Gives up at a time, in seconds since 1970. Without it Apple tries once.
    #[must_use]
    pub fn expires(mut self, at: u64) -> Self {
        self.expires = Some(at);
        self
    }

    /// Takes the place of the one on the phone with the same id. 64 bytes at most.
    #[must_use]
    pub fn collapse(mut self, id: &str) -> Self {
        self.collapse = Some(id.to_owned());
        self
    }

    /// Names whom it is for, by an id that the app knows as `push::signed_in`, and no address: it is in the payload. The app drops
    /// it when somebody else has the phone by then. A Live Activity has no room for it, and its token is of one activity.
    #[must_use]
    pub fn only_for(mut self, person: &str) -> Self {
        self.whom = Some(person.to_owned());
        self
    }

    /// The request for one phone. `id` is a UUID of this message to this phone, and stays when it is sent again.
    /// `bearer` is [`Key::bearer`]'s.
    ///
    /// # Errors
    /// When Apple would refuse it for its form.
    pub fn to(&self, token: &str, id: &str, bearer: &str) -> Result<Request, Refused> {
        let wrong = |why: &str| Err(Refused::Wrong(why.to_owned()));
        // It goes into the address.
        if token.is_empty() || !token.chars().all(|c| c.is_ascii_hexdigit()) {
            return wrong("the token is not in hexadecimal digits");
        }
        if self.collapse.as_ref().is_some_and(|id| id.is_empty() || id.len() > 64) {
            return wrong("a collapse id has 1 to 64 bytes");
        }
        let (kind, topic) = match &self.kind {
            Kind::Alert(_) => ("alert", self.bundle_id.clone()),
            Kind::Background(_) => ("background", self.bundle_id.clone()),
            Kind::Activity { .. } => ("liveactivity", format!("{}.push-type.liveactivity", self.bundle_id)),
            Kind::Widgets => ("widgets", format!("{}.push-type.widgets", self.bundle_id)),
        };
        let mut headers = vec![
            ("authorization", format!("bearer {bearer}")),
            ("apns-push-type", kind.to_owned()),
            ("apns-topic", topic),
            ("apns-id", id.to_owned()),
            ("apns-priority", self.priority.to_string()),
        ];
        headers.extend(self.expires.map(|at| ("apns-expiration", at.to_string())));
        headers.extend(self.collapse.clone().map(|id| ("apns-collapse-id", id)));
        Ok(Request {
            method: "POST",
            url: format!("https://{}/3/device/{token}", self.environment.host()),
            headers: one_line_each(headers)?,
            body: within_limit(self.payload(id)?.to_string())?,
        })
    }

    fn payload(&self, id: &str) -> Result<Value, Refused> {
        let beside = |data: &Map<String, Value>, aps: Value| {
            if data.contains_key("aps") {
                return Err(Refused::Wrong("`aps` is Apple's: a value of the app goes under another name".to_owned()));
            }
            let mut payload = data.clone();
            name_whom(&mut payload, self.whom.as_deref())?;
            payload.insert(MESSAGE.to_owned(), json!(id));
            payload.insert("aps".to_owned(), aps);
            Ok(Value::Object(payload))
        };
        if self.whom.is_some() && matches!(self.kind, Kind::Widgets | Kind::Activity { .. }) {
            return Err(Refused::Wrong("the payload of a widget or a Live Activity names nobody".to_owned()));
        }
        match &self.kind {
            Kind::Alert(alert) => {
                if alert.title.is_empty() && alert.body.is_empty() {
                    return Err(Refused::Wrong("an alert needs a title or a text".to_owned()));
                }
                let mut said = Map::new();
                for (key, text) in [("title", &alert.title), ("subtitle", &alert.subtitle), ("body", &alert.body)] {
                    if !text.is_empty() {
                        said.insert(key.to_owned(), json!(text));
                    }
                }
                let mut aps = alert.aps.clone();
                aps.insert("alert".to_owned(), Value::Object(said));
                beside(&alert.beside, Value::Object(aps))
            }
            Kind::Background(data) => beside(data, json!({ "content-available": 1 })),
            Kind::Widgets => Ok(json!({ "aps": { "content-changed": true } })),
            Kind::Activity { what, now } => {
                let (event, state, key, time) = match what {
                    Activity::Update { state, stale } => ("update", state, "stale-date", stale),
                    Activity::End { state, dismiss } => ("end", state, "dismissal-date", dismiss),
                };
                let mut aps = json!({ "timestamp": now, "event": event, "content-state": state });
                if let Some(time) = time {
                    aps[key] = json!(time);
                }
                Ok(json!({ "aps": aps }))
            }
        }
    }
}

/// What Apple's answer means.
#[must_use]
pub fn read(status: u16, body: &str) -> Next {
    let answer: Value = serde_json::from_str(body).unwrap_or_default();
    let reason = answer["reason"].as_str().unwrap_or_default();
    let said = || format!("{status} {reason}");
    match (status, reason) {
        (200, _) => Next::Accepted,
        (410, _) => Next::Retire { since_ms: answer["timestamp"].as_u64() },
        (403, "ExpiredProviderToken") => Next::Renew,
        (403, _) => Next::Stop(said()),
        // Making tokens too often. The one there is stays good.
        (429, "TooManyProviderTokenUpdates") => Next::Retry { after_secs: 20 * 60 },
        (429, _) => Next::Retry { after_secs: 60 },
        (500..=599, _) => Next::Retry { after_secs: 15 * 60 },
        _ => Next::Fix(said()),
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use ring::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, UnparsedPublicKey};

    use super::*;

    /// A key like Apple's, made here.
    fn key() -> (Key, Vec<u8>) {
        let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new()).unwrap();
        let pem = format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", STANDARD.encode(made.as_ref()));
        let key = Key::new(&pem, "KEY1234567", "TEAM123456").unwrap();
        let public = key.pair.public_key().as_ref().to_vec();
        (key, public)
    }

    fn body(push: &Push) -> Value {
        serde_json::from_str(&push.to("0fa1", "id-1", "jwt").unwrap().body).unwrap()
    }

    #[test]
    fn the_token_is_signed_and_lasts_fifty_minutes() {
        let (mut key, public) = key();
        let first = key.bearer(1000).unwrap();
        let parts: Vec<&str> = first.split('.').collect();
        let read = |part: &str| serde_json::from_slice::<Value>(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap();
        assert_eq!(read(parts[0]), json!({ "alg": "ES256", "kid": "KEY1234567" }));
        assert_eq!(read(parts[1]), json!({ "iss": "TEAM123456", "iat": 1000 }));
        let text = format!("{}.{}", parts[0], parts[1]);
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        assert!(UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public).verify(text.as_bytes(), &signature).is_ok());

        assert_eq!(key.bearer(1000 + RENEW_SECS - 1).unwrap(), first);
        assert_ne!(key.bearer(1000 + RENEW_SECS).unwrap(), first);
        // A clock that was set back must not leave a token from the future in use.
        let later = key.bearer(1000 + RENEW_SECS).unwrap();
        assert_ne!(key.bearer(500).unwrap(), later);
        assert!(matches!(Key::new("-----BEGIN RSA PRIVATE KEY-----", "a", "b"), Err(Refused::Key(_))));
    }

    /// One message to a hundred phones, and the token ran out: a hundred answers say so.
    #[test]
    fn a_hundred_refusals_make_one_new_token_and_a_fresh_one_that_is_refused_ends_it() {
        let (mut key, _) = key();
        let old = key.bearer(1000).unwrap();
        let now = 1000 + RENEW_SECS - 1;
        let made: std::collections::BTreeSet<String> = (0..100)
            .map(|_| {
                assert_eq!(key.renew(&old, now), Next::Renew);
                key.bearer(now).unwrap()
            })
            .collect();
        assert_eq!(made.len(), 1);
        // The clock of the server is an hour behind, so Apple takes none that it makes.
        let fresh = key.bearer(now).unwrap();
        assert!(matches!(key.renew(&fresh, now + 5), Next::Stop(why) if why.contains("clock")));
        assert_eq!(key.bearer(now + 5).unwrap(), fresh, "and it makes no other one");
    }

    #[test]
    fn an_alert_has_the_link_beside_aps_and_the_headers_of_its_kind() {
        let alert = Alert::new("On its way", "By 18:00").category("order").thread("order-42").link("shop://orders/42").changeable();
        let push = Push::alert("com.example.shop", Environment::Production, alert).collapse("order-42").expires(99);
        assert_eq!(
            body(&push),
            json!({
                "aps": {
                    "alert": { "title": "On its way", "body": "By 18:00" },
                    "sound": "default", "category": "order", "thread-id": "order-42", "mutable-content": 1
                },
                "link": "shop://orders/42", "nid": "id-1"
            })
        );
        let request = push.to("0fA1", "id-1", "jwt").unwrap();
        assert_eq!(request.url, "https://api.push.apple.com/3/device/0fA1");
        for header in [("apns-push-type", "alert"), ("apns-topic", "com.example.shop"), ("apns-priority", "10"), ("apns-expiration", "99"), ("apns-collapse-id", "order-42"), ("authorization", "bearer jwt")] {
            assert!(request.headers.contains(&(header.0, header.1.to_owned())), "{header:?}");
        }
        assert!(!format!("{request:?}").contains("0fA1") && !format!("{request:?}").contains("jwt"));
    }

    #[test]
    fn a_picture_needs_the_extension_and_says_so_to_ios() {
        let push = Push::alert("com.example.shop", Environment::Production, Alert::new("a", "b").image("https://example.com/a.png"));
        assert_eq!((&body(&push)["image"], &body(&push)["aps"]["mutable-content"]), (&json!("https://example.com/a.png"), &json!(1)));
    }

    #[test]
    fn a_silent_push_has_the_priority_apple_takes_and_nothing_to_show() {
        let push = Push::background("com.example.shop", Environment::Development, Map::new());
        assert_eq!(body(&push), json!({ "aps": { "content-available": 1 }, "nid": "id-1" }));
        let request = push.to("0f", "id-1", "jwt").unwrap();
        assert!(request.url.starts_with("https://api.sandbox.push.apple.com/"));
        assert!(request.headers.contains(&("apns-priority", "5".to_owned())));
    }

    #[test]
    fn a_live_activity_and_widgets_have_topics_of_their_own() {
        let update = Activity::Update { state: json!({ "stops": 2 }), stale: Some(50) };
        let push = Push::activity("com.example.shop", Environment::Production, update, 7);
        assert_eq!(body(&push), json!({ "aps": { "timestamp": 7, "event": "update", "content-state": { "stops": 2 }, "stale-date": 50 } }));
        let topic = |push: &Push| push.to("0f", "i", "j").unwrap().headers.into_iter().find(|(name, _)| *name == "apns-topic").unwrap().1;
        assert_eq!(topic(&push), "com.example.shop.push-type.liveactivity");
        assert_eq!(topic(&Push::widgets("com.example.shop", Environment::Production)), "com.example.shop.push-type.widgets");
    }

    #[test]
    fn what_apple_would_refuse_is_refused_here() {
        let push = |alert| Push::alert("com.example.shop", Environment::Production, alert);
        let fine = push(Alert::new("a", "b"));
        assert!(fine.to("0f/../../x", "i", "j").is_err(), "a token is part of the address");
        assert!(fine.clone().collapse(&"x".repeat(65)).to("0f", "i", "j").is_err());
        for id in ["", "a\r\nauthorization: bearer x", "a\nb", "a\0", "\u{e9}"] {
            assert!(fine.to("0f", id, "j").is_err() && fine.to("0f", "i", id).is_err(), "{id:?} would be a header");
            assert!(fine.clone().collapse(id).to("0f", "i", "j").is_err(), "{id:?} would be a header");
        }
        assert_eq!(body(&fine.clone().only_for("user-7"))["scion_for"], "user-7");
        assert!(body(&fine).get("scion_for").is_none());
        assert!(fine.clone().only_for("").to("0f", "i", "j").is_err() && push(Alert::new("a", "b").data("scion_for", "x")).to("0f", "i", "j").is_err());
        assert!(Push::widgets("com.example.shop", Environment::Production).only_for("user-7").to("0f", "i", "j").is_err());
        assert!(push(Alert::new("", "")).to("0f", "i", "j").is_err());
        assert!(push(Alert::new("a", "b").data("aps", 1)).to("0f", "i", "j").is_err());
        assert!(matches!(push(Alert::new("a", "b".repeat(5000))).to("0f", "i", "j"), Err(Refused::TooLong(_))));
    }

    /// The one that matters most: after a build with the wrong entitlement every token is "bad", and deleting on
    /// that answer would lose every user.
    #[test]
    fn a_bad_token_is_no_reason_to_delete_and_a_gone_app_is() {
        let of = |status, reason: &str| read(status, &json!({ "reason": reason, "timestamp": 5 }).to_string());
        assert_eq!(read(200, ""), Next::Accepted);
        assert_eq!(of(410, "Unregistered"), Next::Retire { since_ms: Some(5) });
        assert_eq!(of(410, "ExpiredToken"), Next::Retire { since_ms: Some(5) });
        for mine in ["BadDeviceToken", "DeviceTokenNotForTopic", "TopicDisallowed", "PayloadEmpty"] {
            assert!(matches!(of(400, mine), Next::Fix(why) if why.contains(mine)), "{mine}");
        }
        assert!(matches!(of(413, "PayloadTooLarge"), Next::Fix(_)));
        assert_eq!(of(403, "ExpiredProviderToken"), Next::Renew);
        for key in ["InvalidProviderToken", "Forbidden", "BadEnvironmentKeyIdInToken"] {
            assert!(matches!(of(403, key), Next::Stop(_)), "{key}");
        }
        assert_eq!(of(429, "TooManyRequests"), Next::Retry { after_secs: 60 });
        assert_eq!(read(503, "<html>"), Next::Retry { after_secs: 900 });
    }
}
