//! The app's own server, if it has one. It decides what an account has; the phone brings it the proof.

use scion_net::{NetError, Request, fetch};
use scion_store_contract::claim::{Claim, Claimed, Refused};

use crate::error::{StoreError, Why};
use crate::shop::Later;

/// Who can say that a purchase is stored.
pub trait Server {
    /// Sends `claim`. It has the id of the purchase in it, so the engine sends it again as often as it has to.
    ///
    /// The state of the error decides what happens next. [`Why::Refused`]: nothing is given and nothing is finished.
    /// Everything else: it is sent again, and until then the purchase stays unfinished.
    fn claim(&self, claim: Claim) -> Later<Claimed>;
}

type Headers = Box<dyn Fn() -> Vec<(String, String)>>;

/// A server that takes a [`Claim`] as JSON over HTTPS, such as the route in `scion-store-server`.
pub struct HttpServer {
    url: String,
    headers: Headers,
}

impl HttpServer {
    /// `POST`s to `url`, with what `headers` gives at that moment: the session of the user who is signed in.
    #[must_use]
    pub fn new(url: impl Into<String>, headers: impl Fn() -> Vec<(String, String)> + 'static) -> Self {
        Self { url: url.into(), headers: Box::new(headers) }
    }
}

impl Server for HttpServer {
    fn claim(&self, claim: Claim) -> Later<Claimed> {
        let request = (self.headers)().into_iter().fold(Request::post(&self.url), |request, (name, value)| request.header(name, value));
        Box::pin(async move {
            let request = request.json(&claim).map_err(|error| lost(&error))?;
            let response = fetch(request).await.map_err(|error| lost(&error))?;
            match response.status {
                200..=299 => response.json().map_err(|error| lost(&error)),
                409 | 422 => {
                    let reason = response.json::<Refused>().map_or_else(|_| "no reason".to_owned(), |refused| format!("{:?}", refused.reason));
                    Err(StoreError::new(Why::Refused(reason), format!("the server refused the purchase: {}", response.status)))
                }
                // Also a 401: somebody has to sign in, and the purchase waits for that.
                status => Err(StoreError::new(Why::NoAnswer, format!("the server answered {status}"))),
            }
        })
    }
}

fn lost(error: &NetError) -> StoreError {
    let why = if matches!(error, NetError::Unreachable(_)) { Why::Offline } else { Why::NoAnswer };
    StoreError::new(why, error.text())
}
