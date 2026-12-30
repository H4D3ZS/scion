//! The three routes of a server that sells something.
//!
//! [`Desk::answer`] knows nothing of sockets, as the server of `scion new --architecture fullstack` does not, so it moves
//! unchanged into the web framework you deploy. `examples/server.rs` puts it on a socket for development.

use scion_store_contract::catalog::Catalog;
use scion_store_contract::claim::{Claim, Refusal, Refused};
use scion_store_contract::{Checked, ProductKind, Proof, Shop};
use serde::Deserialize;

use crate::apple::{At, Means, Notification, Verifier};
use crate::book::Book;
use crate::play::{self, Notice, Told};
use crate::{Doubt, Wrong};

/// Where an app sends its [`Claim`]s.
pub const CLAIM_PATH: &str = "/store/purchases";
/// Where App Store Connect sends version 2 of its notifications, for production and for the sandbox.
pub const APPLE_PATH: &str = "/store/apple";
/// Where Pub/Sub pushes the real-time developer notifications of Play.
pub const PLAY_PATH: &str = "/store/play";

/// An answer to a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// HTTP status.
    pub status: u16,
    /// JSON.
    pub body: String,
}

/// Asks Google about a token, with [`play::subscription`] and [`play::one_time`] and the server's own HTTP client.
///
/// `Err(Doubt::Inconclusive)` when Google did not answer: nothing is granted, and whoever asked is told to come again.
pub type AskGoogle = Box<dyn Fn(&str, bool) -> Result<Told, Doubt> + Send + Sync>;

/// Everything the three routes need.
pub struct Desk {
    /// What is sold, from the same `scion.toml` that the app has.
    pub catalog: Catalog,
    /// Checks what Apple signs.
    pub apple: Verifier,
    /// The app's package name at Play.
    pub package: String,
    /// Asks Google.
    pub google: AskGoogle,
    /// What is known. Keep it in the database, and change it in one transaction with the answer.
    pub book: Book,
}

impl Desk {
    /// Answers `method` on `path`. `account` is the UUID of the user whose session the request has, which the server
    /// checked before, and `now` the time in milliseconds since 1970.
    pub fn answer(&mut self, account: Option<&str>, method: &str, path: &str, body: &str, now: u64) -> Reply {
        match (method, path) {
            ("POST", CLAIM_PATH) => match account {
                Some(account) => self.claim(account, body, now),
                None => refusal(401, "sign in first"),
            },
            ("POST", APPLE_PATH) => self.apple(body, now),
            ("POST", PLAY_PATH) => self.play(body, now),
            (_, CLAIM_PATH | APPLE_PATH | PLAY_PATH) => refusal(405, "only POST is allowed"),
            _ => refusal(404, "there is nothing here"),
        }
    }

    fn claim(&mut self, account: &str, body: &str, now: u64) -> Reply {
        let Ok(claim) = serde_json::from_str::<Claim>(body) else { return refusal(400, "that is no claim") };
        let checked = match (&claim.shop, &claim.proof) {
            (Shop::AppStore, Proof::Jws(jws)) => self.apple.transaction(jws, At::Now(now)).and_then(|transaction| {
                let purchase = transaction.into_purchase(String::new(), Checked::Verified).map_err(|_| Doubt::Failed(Wrong::Form("no purchase")))?;
                Ok(Told { purchase, status: None, replaces: None })
            }),
            (Shop::Play, _) if !claim.token.is_empty() => (self.google)(&claim.token, claim.kind == ProductKind::Subscription),
            // Such as from the fake store, which signs nothing.
            _ => Err(Wrong::Signature.into()),
        };
        let told = match checked {
            Ok(told) => told,
            Err(Doubt::Inconclusive(_)) => return refusal(503, "ask again"),
            Err(Doubt::Failed(wrong)) => return refused(reason(&wrong)),
        };
        let environment = told.purchase.environment;
        if let Err(why) = self.book.claim(&self.catalog, account, &told.purchase, told.status, now) {
            return refused(why);
        }
        if let Some(old) = told.replaces {
            self.book.retire(environment, Shop::Play, &old, now);
        }
        json(200, &self.book.of(account, environment))
    }

    /// `400`: it is not Apple's, and Apple is not told more. `503`: Apple tries again, five times over days. `200`: this
    /// server has it, also when it had it before.
    fn apple(&mut self, body: &str, now: u64) -> Reply {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            signed_payload: String,
        }
        let Ok(body) = serde_json::from_str::<Body>(body) else { return refusal(400, "that is no notification") };
        let notification = match self.apple.notification(&body.signed_payload, At::Now(now)) {
            Ok(notification) => notification,
            Err(Doubt::Inconclusive(_)) => return refusal(503, "send it again"),
            Err(Doubt::Failed(_)) => return refusal(400, "that is not signed for this app"),
        };
        self.take(&notification, now);
        json(200, &serde_json::json!({ "stored": true }))
    }

    /// Takes in a notification that was checked, from the route or from Apple's history of them. `false`: it was known.
    pub fn take(&mut self, notification: &Notification, now: u64) -> bool {
        let transaction = notification.data.as_ref().and_then(|data| data.transaction.clone());
        let purchase = transaction.and_then(|transaction| transaction.into_purchase(String::new(), Checked::Verified).ok());
        match (notification.means(), purchase) {
            (Means::Record | Means::AsksAboutUse, Some(purchase)) => {
                self.book.hear(&self.catalog, &notification.notification_uuid, &purchase, notification.standing(now), now)
            }
            _ => self.book.note(&notification.notification_uuid),
        }
    }

    fn play(&mut self, body: &str, now: u64) -> Reply {
        let stored = || json(200, &serde_json::json!({ "stored": true }));
        let Ok(message) = play::message(body, &self.package) else { return refusal(400, "that is no notification for this app") };
        let (token, is_subscription) = match message.notice {
            Notice::Subscription { token, .. } => (token, true),
            Notice::OneTime { token, .. } => (token, false),
            Notice::Voided { token, is_subscription } => (token, is_subscription),
            Notice::Test | Notice::Other => {
                self.book.note(&message.id);
                return stored();
            }
        };
        match (self.google)(&token, is_subscription) {
            Ok(told) => {
                let environment = told.purchase.environment;
                if self.book.hear(&self.catalog, &message.id, &told.purchase, told.status, now)
                    && let Some(old) = told.replaces
                {
                    self.book.retire(environment, Shop::Play, &old, now);
                }
                stored()
            }
            // Pub/Sub sends it again. While a purchase waits for cash there is nothing to write down.
            Err(Doubt::Inconclusive(why)) if why.contains("PENDING") => stored(),
            Err(Doubt::Inconclusive(_)) => refusal(503, "send it again"),
            Err(Doubt::Failed(_)) => stored(),
        }
    }
}

fn reason(wrong: &Wrong) -> Refusal {
    match wrong {
        Wrong::App(_) => Refusal::Bundle,
        Wrong::Environment(_) => Refusal::Environment,
        _ => Refusal::Signature,
    }
}

fn refused(reason: Refusal) -> Reply {
    json(reason.http_status(), &Refused { reason })
}

fn refusal(status: u16, why: &str) -> Reply {
    json(status, &serde_json::json!({ "error": why }))
}

fn json(status: u16, body: &impl serde::Serialize) -> Reply {
    match serde_json::to_string(body) {
        Ok(body) => Reply { status, body },
        Err(_) => Reply { status: 500, body: "{}".to_owned() },
    }
}
