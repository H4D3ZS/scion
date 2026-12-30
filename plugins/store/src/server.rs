//! The app's own server, if it has one. It decides what an account has; the phone brings it the proof.

use scion_net::{NetError, Request, fetch};
use scion_store_contract::claim::{Ask, Held, Refused};

use crate::error::{StoreError, Why};
use crate::shop::Later;

/// Who counts and keeps what the accounts of the app have. `scion_store_contract::claim` says what each answer means.
pub trait Server {
    /// Puts `ask` to the server. Whatever is in it can be done twice, so the engine sends it again as often as it has to.
    ///
    /// [`Why::Refused`]: the server knows the purchase and says no. Every other error: nobody knows whether it was stored, so
    /// it is not finished, and it is sent again.
    fn ask(&self, ask: Ask) -> Later<Held>;
}

type Headers = Box<dyn Fn() -> Vec<(String, String)>>;

/// A server that takes an [`Ask`] as JSON over HTTPS, such as the route in `scion-store-server`.
pub struct HttpServer {
    url: String,
    headers: Headers,
}

impl HttpServer {
    /// `POST`s to `url`, with what `headers` gives at that moment: the session of the user who is signed in. Tell the store too
    /// when somebody else signs in: [`Store::sign_in`](crate::Store::sign_in).
    #[must_use]
    pub fn new(url: impl Into<String>, headers: impl Fn() -> Vec<(String, String)> + 'static) -> Self {
        Self { url: url.into(), headers: Box::new(headers) }
    }

    /// What an answer over HTTP means. For a server that is reached some other way, or for a test.
    ///
    /// # Errors
    /// [`Why::Refused`] for a 409 or a 422 that says why, and [`Why::NoAnswer`] for everything else that is no [`Held`]. A
    /// page of somebody in between, whatever its status is, says nothing about the purchase.
    pub fn read(status: u16, body: &[u8]) -> Result<Held, StoreError> {
        if let (409 | 422, Ok(refused)) = (status, serde_json::from_slice::<Refused>(body)) {
            return Err(StoreError::new(Why::Refused(refused.reason), format!("the server refused the purchase: {status}")));
        }
        let no_answer = |text| StoreError::new(Why::NoAnswer, text);
        if !(200..=299).contains(&status) {
            // Also a 401: somebody has to sign in, and the purchase waits for that.
            return Err(no_answer(format!("the server answered {status}")));
        }
        serde_json::from_slice(body).map_err(|error| no_answer(format!("the server answered {status}, and not what an account has: {error}")))
    }
}

impl Server for HttpServer {
    fn ask(&self, ask: Ask) -> Later<Held> {
        let request = (self.headers)().into_iter().fold(Request::post(&self.url), |request, (name, value)| request.header(name, value));
        Box::pin(async move {
            let request = request.json(&ask).map_err(|error| lost(&error))?;
            let response = fetch(request).await.map_err(|error| lost(&error))?;
            Self::read(response.status, &response.body)
        })
    }
}

fn lost(error: &NetError) -> StoreError {
    let why = if matches!(error, NetError::Unreachable(_)) { Why::Offline } else { Why::NoAnswer };
    StoreError::new(why, error.text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_store_contract::claim::Refusal;

    #[test]
    fn only_the_apps_own_server_takes_or_refuses() {
        let why = |status, body: &str| HttpServer::read(status, body.as_bytes()).map_err(|error| error.why);
        assert_eq!(why(409, r#"{"reason":"belongs_to_another_account"}"#), Err(Why::Refused(Refusal::BelongsToAnotherAccount)));
        for (status, body) in [(200, "{}"), (200, "<html>Sign in to the hotel</html>"), (204, ""), (409, "{}"), (422, "no"), (401, "{}"), (503, "{}")] {
            assert_eq!(why(status, body), Err(Why::NoAnswer), "{status} {body}");
        }
        assert!(why(200, r#"{"world":"production","facts":[],"balances":{"coins":5},"known":[]}"#).is_ok());
    }
}
