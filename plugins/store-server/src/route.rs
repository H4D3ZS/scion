//! The three routes of a server that sells something.
//!
//! [`Desk::answer`] knows nothing of sockets, as the server of `scion new --architecture fullstack` does not, so it moves
//! unchanged into the web framework you deploy. `examples/server.rs` puts it on a socket for development.

use scion_store_contract::catalog::Catalog;
use scion_store_contract::claim::{Act, Ask, Claim, MOST_NAMES, Refusal, Refused};
use scion_store_contract::{Checked, Environment, ProductKind, Proof, Shop};
use serde::Deserialize;

use crate::apple::{At, Means, Notification, Verifier};
use crate::book::{Book, Matter, MatterKind, NotTaken};
use crate::play::{self, Notice, Told};
use crate::{Doubt, Wrong};

/// Where an app sends each [`Ask`].
pub const ACCOUNT_PATH: &str = "/store/account";
/// Where App Store Connect sends version 2 of its notifications, for production and for the sandbox.
pub const APPLE_PATH: &str = "/store/apple";
/// Where Pub/Sub pushes the real-time developer notifications of Play.
pub const PLAY_PATH: &str = "/store/play";

/// More than anything an app, Apple or Google sends. A web framework should stop reading there too.
pub const LONGEST_BODY: usize = 512 * 1024;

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
    /// What is sold, from the same `scion.toml` that the app has. **Bring it here before the app that sells something new**, and
    /// leave a product in it when it is not sold any more: people still have it.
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
        if body.len() > LONGEST_BODY {
            return refusal(413, "that is too long");
        }
        match (method, path) {
            ("POST", ACCOUNT_PATH) => match account {
                Some(account) => self.account(account, body, now),
                None => refusal(401, "sign in first"),
            },
            ("POST", APPLE_PATH) => self.apple(body, now),
            ("POST", PLAY_PATH) => self.play(body, now),
            (_, ACCOUNT_PATH | APPLE_PATH | PLAY_PATH) => refusal(405, "only POST is allowed"),
            _ => refusal(404, "there is nothing here"),
        }
    }

    fn account(&mut self, account: &str, body: &str, now: u64) -> Reply {
        let Ok(ask) = serde_json::from_str::<Ask>(body) else { return refusal(400, "that is no question") };
        if ask.about.len() > MOST_NAMES {
            return refusal(400, "that is too much at once");
        }
        if ask.account.is_some_and(|theirs| !theirs.eq_ignore_ascii_case(account)) {
            return refusal(401, "the session is another account's");
        }
        let world = match &ask.act {
            None => ask.world,
            Some(Act::Spend(spend)) => {
                // Whether it could be spent is in the names below.
                self.book.spend(account, ask.world, spend);
                ask.world
            }
            Some(Act::Purchase(claim)) => match self.claim(account, claim, now) {
                Ok(world) => world,
                Err(NotTaken::Refused(reason)) => return json(reason.http_status(), &Refused { reason }),
                Err(NotTaken::Inconclusive(_)) => return refusal(503, "ask again"),
            },
        };
        json(200, &self.book.held(account, world, &ask.about))
    }

    /// Takes in a purchase, and says in which world it is.
    fn claim(&mut self, account: &str, claim: &Claim, now: u64) -> Result<Environment, NotTaken> {
        let (told, customer) = match (claim.shop, &claim.proof, &claim.token) {
            (Shop::AppStore, Proof::Jws(jws), _) => self.apple.transaction(jws, At::Signed).and_then(|transaction| {
                let customer = transaction.app_transaction_id.clone();
                let purchase = transaction.into_purchase(String::new(), Checked::Verified).map_err(|_| Doubt::Failed(Wrong::Form("no purchase")))?;
                Ok((Told { purchase, status: Vec::new(), replaces: None }, customer))
            }),
            (Shop::Play, _, Some(token)) if !token.as_str().is_empty() => {
                (self.google)(token.as_str(), claim.kind == ProductKind::Subscription).map(|told| (told, None))
            }
            // Such as from the fake store, which signs nothing.
            _ => Err(Wrong::Signature.into()),
        }
        .map_err(|doubt| match doubt {
            Doubt::Inconclusive(why) => NotTaken::Inconclusive(why),
            Doubt::Failed(wrong) => NotTaken::Refused(reason(&wrong)),
        })?;
        self.book.claim(&self.catalog, account, &told, now)?;
        self.book.belongs_to(&told.purchase, customer.as_deref());
        Ok(told.purchase.environment)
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
        match self.apple.notification(&body.signed_payload, At::Now(now)).and_then(|notification| self.take(&notification, now)) {
            Ok(()) => stored(),
            Err(Doubt::Inconclusive(_)) => refusal(503, "send it again"),
            Err(Doubt::Failed(_)) => refusal(400, "that is not signed for this app"),
        }
    }

    /// Takes in a notification that was checked, from the route or from Apple's history of them. The history can be taken in as
    /// a whole after this server was away or came back from a backup: what is known changes nothing.
    ///
    /// # Errors
    /// [`Doubt::Inconclusive`] when it is about a product that [`Self::catalog`] does not have.
    pub fn take(&mut self, notification: &Notification, now: u64) -> Result<(), Doubt> {
        let transaction = notification.data.as_ref().and_then(|data| data.transaction.clone());
        let app = notification.app_data.as_ref().and_then(|data| data.customer.clone());
        let customer = transaction.as_ref().and_then(|transaction| transaction.app_transaction_id.clone()).or(app);
        let purchase = transaction.and_then(|transaction| transaction.into_purchase(String::new(), Checked::Verified).ok());
        let means = notification.means();
        let mut accounts = Vec::new();
        let id = purchase.as_ref().map(|purchase| purchase.id.clone());
        if let (Means::Record | Means::AsksAboutUse, Some(purchase)) = (means, purchase) {
            let told = Told { purchase, status: notification.standing(now).into_iter().collect(), replaces: None };
            self.book.hear(&self.catalog, &told, now)?;
            self.book.belongs_to(&told.purchase, customer.as_deref());
            accounts.extend(self.book.owner_of(&told.purchase));
        }
        let kind = match means {
            Means::ConsentWithdrawn => MatterKind::ConsentWithdrawn,
            Means::AsksAboutUse => MatterKind::AsksAboutUse,
            Means::Record | Means::Nothing => return Ok(()),
        };
        self.book.open_matter(&notification.notification_uuid, Matter { kind, at: now, accounts, customer, purchase: id });
        Ok(())
    }

    fn play(&mut self, body: &str, now: u64) -> Reply {
        let Ok(message) = play::message(body, &self.package) else { return refusal(400, "that is no notification for this app") };
        let (token, is_subscription) = match message.notice {
            Notice::Subscription { token, .. } => (token, true),
            Notice::OneTime { token, .. } => (token, false),
            Notice::Voided { token, is_subscription } => (token, is_subscription),
            Notice::Test | Notice::Other => return stored(),
        };
        match (self.google)(token.as_str(), is_subscription).and_then(|told| self.book.hear(&self.catalog, &told, now)) {
            // The second: nobody has such a purchase, and it does not get better.
            Ok(()) | Err(Doubt::Failed(_)) => stored(),
            // Pub/Sub sends it again. While a purchase waits for cash there is nothing to write down.
            Err(Doubt::Inconclusive(why)) if why.contains("PENDING") => stored(),
            Err(Doubt::Inconclusive(_)) => refusal(503, "send it again"),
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

fn stored() -> Reply {
    json(200, &serde_json::json!({ "stored": true }))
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
