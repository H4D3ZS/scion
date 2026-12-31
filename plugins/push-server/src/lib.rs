//! The server's half of notifications, for a server in Rust.
//!
//! ```text
//! phone ── its token, at every launch ──► devices::Devices
//! event ──► apns::Push or fcm::Message ──► Request ──► your HTTP client ──► Apple or Google
//!                                 what to do now ◄── read(status, body)
//! ```
//!
//! - [`apns`] and [`fcm`] build the requests and read the answers. **They send nothing**: use the HTTP client that
//!   the server has. Apple takes HTTP/2 only.
//! - [`Next`] is what to do after an answer. Two of Apple's delete a token and one that sounds like it does not.
//! - After [`Next::Renew`], [`apns::Key::renew`] says whether a new token would help. Without it, one message to many phones makes a
//!   token for each answer, which Apple refuses, and a server whose clock is wrong goes on for ever.
//! - [`devices::Devices`] is which phone belongs to whom: a phone changes hands, and the messages must not follow.
//!
//! Both services answer that they *took* a message. Neither says here that anybody saw it.
//!
//! **This crate never belongs in an app.** Whoever has Apple's key or Google's service account can write to every
//! user, and what is in an app can be read by anybody who has it.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::Value;

pub mod apns;
pub mod devices;
pub mod fcm;

/// The key of a payload that says where a tap leads: a deep link of the app, on both phones.
pub const LINK: &str = "link";
/// The key of a payload that names the message, for the receipt an app sends.
pub const MESSAGE: &str = "nid";
/// The key of a payload that names the person it is for, as the app knows them (`push::signed_in`). A phone changes hands, and
/// the app drops what is for somebody else.
pub const WHOM: &str = "scion_for";
/// The most bytes that either service takes in a payload.
pub const MOST_BYTES: usize = 4096;

/// One HTTP request for the server to send.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    /// Always `POST`.
    pub method: &'static str,
    /// Where to.
    pub url: String,
    /// The headers, names in lower case.
    pub headers: Vec<(&'static str, String)>,
    /// The body.
    pub body: String,
}

/// Without what must not be in a log: the address has the phone's token in it, and a header the key's.
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let host = self.url.split('/').nth(2).unwrap_or_default();
        f.debug_struct("Request").field("host", &host).field("bytes", &self.body.len()).finish_non_exhaustive()
    }
}

/// What to do after an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Next {
    /// It was taken. Whether it arrived is not known: record it as *inconclusive* until the app says so.
    Accepted,
    /// The app is gone from that phone. Delete the token, with [`devices::Devices::retire`], unless the app has
    /// reported it since `since_ms`.
    Retire {
        /// When the service learned it, in milliseconds since 1970. Apple says; Google does not.
        since_ms: Option<u64>,
    },
    /// The access token is too old. Ask [`apns::Key::renew`] or [`fcm::Access::renew`] with the one that was refused, and send
    /// the same request again if the answer is this again. **Not without asking**: many answers of one minute are about one
    /// token, and one that was made just now and is refused will be refused for ever.
    Renew,
    /// Send the same request again after so many seconds, and wait twice as long each time.
    Retry {
        /// The least to wait.
        after_secs: u64,
    },
    /// Something in this request is wrong, and stays wrong. Do not send it again, **and do not delete the
    /// token**: a build that was signed for the other service gives this for every user.
    Fix(String),
    /// The key or the account is refused, so everything will be. Stop sending with it and tell a person.
    Stop(String),
}

/// Why a request could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The key is no key of the kind the service wants.
    Key(&'static str),
    /// The payload has more than [`MOST_BYTES`]. Send an id, and let the app fetch the rest.
    TooLong(usize),
    /// Something in it is not allowed.
    Wrong(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Key(why) => write!(f, "the key cannot be used: {why}"),
            Self::TooLong(bytes) => write!(f, "the payload has {bytes} bytes, and {MOST_BYTES} is the most"),
            Self::Wrong(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Refused {}

/// Apple refuses a token that is made anew more often than this, and one that is younger is not too old: then the clock
/// of the server is wrong, or the key.
const RENEW_AT_MOST_SECS: u64 = 20 * 60;

/// What to do when the token `refused`, which was used for a request, is too old. `made` is when the one in use was made,
/// and what it is.
fn renewed(made: Option<(u64, &str)>, refused: &str, now: u64) -> Next {
    match made {
        Some((at, token)) if token == refused && now.checked_sub(at).is_some_and(|age| age < RENEW_AT_MOST_SECS) => {
            Next::Stop(format!(
                "a token that is {} seconds old was refused as too old: the clock of this server is wrong, or the key",
                now - at
            ))
        }
        _ => Next::Renew,
    }
}

/// The headers, if each is one line. An id that somebody else chose must not add a header of its own.
fn one_line_each(headers: Vec<(&'static str, String)>) -> Result<Vec<(&'static str, String)>, Refused> {
    let is_wrong = |value: &str| value.is_empty() || value.trim() != value || !value.bytes().all(|byte| (b' '..=b'~').contains(&byte));
    if let Some((name, _)) = headers.iter().find(|(_, value)| is_wrong(value)) {
        return Err(Refused::Wrong(format!("the header `{name}` is empty, or has a character that no header has")));
    }
    Ok(headers)
}

/// Writes into `data` whom the message is for, if somebody is named.
fn name_whom(data: &mut serde_json::Map<String, Value>, whom: Option<&str>) -> Result<(), Refused> {
    if data.contains_key(WHOM) {
        return Err(Refused::Wrong(format!("`{WHOM}` is whom the message is for: say it with `only_for`")));
    }
    match whom {
        Some("") => Err(Refused::Wrong("`only_for` names nobody".to_owned())),
        Some(name) => {
            data.insert(WHOM.to_owned(), Value::from(name));
            Ok(())
        }
        None => Ok(()),
    }
}

fn within_limit(body: String) -> Result<String, Refused> {
    if body.len() > MOST_BYTES { Err(Refused::TooLong(body.len())) } else { Ok(body) }
}

/// The bytes of a PEM private key in PKCS#8.
fn pkcs8(pem: &str) -> Result<Vec<u8>, Refused> {
    let inside = pem
        .split_once("-----BEGIN PRIVATE KEY-----")
        .and_then(|(_, rest)| rest.split_once("-----END PRIVATE KEY-----"))
        .ok_or(Refused::Key("it does not begin with BEGIN PRIVATE KEY"))?;
    let text: String = inside.0.chars().filter(|c| !c.is_whitespace()).collect();
    STANDARD.decode(text).map_err(|_| Refused::Key("it is not base64"))
}

/// `header.claims`, which is what gets signed.
fn unsigned(header: &Value, claims: &Value) -> String {
    let part = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
    format!("{}.{}", part(header), part(claims))
}

fn signed(unsigned: &str, signature: &[u8]) -> String {
    format!("{unsigned}.{}", URL_SAFE_NO_PAD.encode(signature))
}
