//! One server and how an app talks to it.
//!
//! ```no_run
//! # use scion_net::{Client, Failure};
//! # #[derive(serde::Serialize, serde::Deserialize)] struct Place { id: u32, name: String }
//! # async fn demo(api: Client) -> Result<(), Failure> {
//! // One socket, however many screens ask for the same at once.
//! let found: Vec<Place> = api.json(api.get("/places").query("q", "são paulo")).await?;
//! // A write is tried again only when the server can tell that it is the same one.
//! let place = Place { id: 7, name: "Lisbon".into() };
//! let saved: Place = api.json(api.post("/places").idempotency_key("phone-1-17").json(&place)?).await?;
//! # Ok(()) }
//! ```
//!
//! Every request ends in one of six ways, and `Result<_, Failure>` is all of them. The one that matters here is
//! [`Failure::Inconclusive`]: a write that was still out at the deadline may have been made. A client never sends
//! such a request again by itself, not even a read. Whether to ask once more is for the app or its user.
//!
//! Dropping the future cancels the request and closes its connection, unless another caller waits for the same
//! answer. A client belongs to the UI thread; its clock is the one of the app, which a test moves by hand.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::pin::{Pin, pin};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use scion_core::{Failure, sleep_ms};

use crate::reconnect::ReconnectPolicy;
use crate::{Method, NetError, Request, Response, fetch};

/// No request is sent more often than this, whatever a [`Retry`] says.
pub const MAX_ATTEMPTS: u32 = 5;

/// How long a request may take in all: every attempt and every pause between them. A query of the app gives up
/// after 60 s ([`scion_core::QUERY_DEADLINE_MS`]), so the client is the one that can say what happened.
pub const DEADLINE: Duration = Duration::from_secs(45);

/// When a request is sent again.
///
/// Only after a clear no: the server answered that it is busy or broken, or it was never reached. No answer is not a
/// no, so a request that timed out or lost its connection is not sent again.
///
/// And only where arriving twice makes no difference: reads, PUT and DELETE, and a POST or PATCH with an
/// [idempotency key](Request::idempotency_key). The pause before the next attempt is a random part of a time that
/// doubles, so that a server that comes back does not meet everybody at once. `Retry-After` is obeyed up to
/// `longest_pause`; a server that asks for more has answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retry {
    /// How often it is sent, the first time included. At most [`MAX_ATTEMPTS`]; 1 is no retry.
    pub attempts: u32,
    /// The longest first pause.
    pub first_pause: Duration,
    /// The longest pause.
    pub longest_pause: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Self { attempts: 3, first_pause: Duration::from_millis(500), longest_pause: Duration::from_secs(8) }
    }
}

impl Retry {
    /// Sends once.
    pub const NEVER: Self = Self { attempts: 1, first_pause: Duration::ZERO, longest_pause: Duration::ZERO };

    /// How long to wait after `attempt` (from 1), or `None` to leave it at that.
    fn pause(&self, attempt: u32, asked_for: Option<Duration>) -> Option<Duration> {
        if attempt >= self.attempts.min(MAX_ATTEMPTS) {
            return None;
        }
        if let Some(wait) = asked_for {
            return (wait <= self.longest_pause).then_some(wait);
        }
        let ms = |time: Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
        let policy = ReconnectPolicy {
            initial_delay_ms: ms(self.first_pause),
            max_delay_ms: ms(self.longest_pause),
            max_attempts: None,
        };
        policy.delay_for_attempt(attempt).map(|most| Duration::from_millis(jitter(most)))
    }
}

/// A random time from 1 to `ms`, or 0 for 0. Give it what [`ReconnectPolicy`] says before waiting that long.
#[must_use]
pub fn jitter(ms: u64) -> u64 {
    if ms == 0 {
        return 0;
    }
    // The standard library's only source of randomness: each `RandomState` hashes differently.
    1 + RandomState::new().build_hasher().finish() % ms
}

/// An answer and which request it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The client's requests are numbered as they are made. An answer with a lower number than one that was
    /// already used is the older of the two, whichever came first.
    pub number: u64,
    /// What the server said.
    pub response: Response,
}

type Work = Pin<Box<dyn Future<Output = Result<Answer, Failure>>>>;

/// Several callers wait for one request. Whoever is polled drives it, and it wakes all of them, so the others go
/// on when one of them is dropped.
struct Flight {
    request: Request,
    work: RefCell<Work>,
    result: RefCell<Option<Result<Answer, Failure>>>,
    bell: Arc<Bell>,
}

#[derive(Default)]
struct Bell(Mutex<Vec<Waker>>);

impl Bell {
    fn tell(&self, waker: &Waker) {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !waiting.iter().any(|known| known.will_wake(waker)) {
            waiting.push(waker.clone());
        }
    }

    fn ring(&self) {
        // Outside the lock, since a waker may poll at once.
        let waiting = std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner));
        waiting.into_iter().for_each(Waker::wake);
    }
}

impl Wake for Bell {
    fn wake(self: Arc<Self>) {
        self.ring();
    }
}

impl Flight {
    fn poll(&self, cx: &mut Context<'_>) -> Poll<Result<Answer, Failure>> {
        if let Some(result) = &*self.result.borrow() {
            return Poll::Ready(result.clone());
        }
        // Before the work, which may finish on another thread while it is being polled.
        self.bell.tell(cx.waker());
        let waker = Waker::from(Arc::clone(&self.bell));
        let polled = self.work.borrow_mut().as_mut().poll(&mut Context::from_waker(&waker));
        let Poll::Ready(result) = polled else { return Poll::Pending };
        self.result.replace(Some(result.clone()));
        self.bell.ring();
        Poll::Ready(result)
    }
}

struct Inner {
    base: String,
    headers: RefCell<Vec<(String, String)>>,
    retry: Retry,
    deadline: Duration,
    last_number: Cell<u64>,
    flights: RefCell<Vec<Weak<Flight>>>,
}

/// A server of the app. Clones are the same client. See the [module](self).
#[derive(Clone)]
pub struct Client(Rc<Inner>);

impl Client {
    /// The server at `base`, such as `https://api.example.com/v1`.
    #[must_use]
    pub fn new(base: impl Into<String>) -> Self {
        Self::with(base, Retry::default(), DEADLINE)
    }

    /// [`Self::new`] with its own retries and deadline.
    #[must_use]
    pub fn with(base: impl Into<String>, retry: Retry, deadline: Duration) -> Self {
        Self(Rc::new(Inner {
            base: base.into().trim_end_matches('/').to_owned(),
            headers: RefCell::new(Vec::new()),
            retry,
            deadline,
            last_number: Cell::new(0),
            flights: RefCell::new(Vec::new()),
        }))
    }

    /// Sends `name: value` with every request made from now on, or with none for `None`: the session, a language.
    pub fn set_header(&self, name: &str, value: Option<&str>) {
        let mut headers = self.0.headers.borrow_mut();
        headers.retain(|(known, _)| !known.eq_ignore_ascii_case(name));
        headers.extend(value.map(|value| (name.to_owned(), value.to_owned())));
    }

    /// A request to `path` below the base address, with the client's headers. Whatever `path` is, it goes to this
    /// server, so the session cannot leave with it. Put what users typed through [`encode`](crate::encode).
    #[must_use]
    pub fn request(&self, method: Method, path: &str) -> Request {
        let slash = if path.starts_with('/') || path.is_empty() { "" } else { "/" };
        let mut request = Request::new(method, format!("{}{slash}{path}", self.0.base));
        request.headers.clone_from(&self.0.headers.borrow());
        request
    }

    /// GET `path`.
    #[must_use]
    pub fn get(&self, path: &str) -> Request {
        self.request(Method::Get, path)
    }
    /// POST `path`.
    #[must_use]
    pub fn post(&self, path: &str) -> Request {
        self.request(Method::Post, path)
    }
    /// PUT `path`.
    #[must_use]
    pub fn put(&self, path: &str) -> Request {
        self.request(Method::Put, path)
    }
    /// PATCH `path`.
    #[must_use]
    pub fn patch(&self, path: &str) -> Request {
        self.request(Method::Patch, path)
    }
    /// DELETE `path`.
    #[must_use]
    pub fn delete(&self, path: &str) -> Request {
        self.request(Method::Delete, path)
    }

    /// Sends `request` and gives back whatever the server answered, a refusal too: `Ok` here means that there is an
    /// answer. For a caller that reads the status, such as one that syncs and has to see a 409.
    ///
    /// Two reads that are the same to the last header and are out at once are one request. The second caller gets
    /// the answer of the first, by the deadline of the first.
    pub fn exchange(&self, request: Request) -> impl Future<Output = Result<Answer, Failure>> + use<> {
        let flight = self.join(request);
        std::future::poll_fn(move |cx| flight.poll(cx))
    }

    /// Sends `request`. `Ok` when the server did what was asked. See [`Response::outcome`].
    pub fn send(&self, request: Request) -> impl Future<Output = Result<Answer, Failure>> + use<> {
        let method = request.method;
        let exchange = self.exchange(request);
        async move {
            let Answer { number, response } = exchange.await?;
            Ok(Answer { number, response: response.outcome(method)? })
        }
    }

    /// [`Self::send`], and what the server said as a `T`.
    ///
    /// An answer that is no `T` is a failure of a read. After a write it is [`Failure::Inconclusive`]: the server
    /// said yes to something.
    #[cfg(feature = "json")]
    pub fn json<T: serde::de::DeserializeOwned>(
        &self,
        request: Request,
    ) -> impl Future<Output = Result<T, Failure>> + use<T> {
        let method = request.method;
        let send = self.send(request);
        async move { send.await?.response.json().map_err(|why| why.outcome(method)) }
    }

    fn join(&self, request: Request) -> Rc<Flight> {
        let mut flights = self.0.flights.borrow_mut();
        flights.retain(|flight| flight.strong_count() > 0);
        if request.method == Method::Get {
            let same = |flight: &Rc<Flight>| flight.request == request && flight.result.borrow().is_none();
            if let Some(flight) = flights.iter().filter_map(Weak::upgrade).find(same) {
                return flight;
            }
        }
        let number = self.0.last_number.get() + 1;
        self.0.last_number.set(number);
        let work: Work = Box::pin(answered(request.clone(), self.0.retry, self.0.deadline, number));
        let flight = Rc::new(Flight {
            request,
            work: RefCell::new(work),
            result: RefCell::new(None),
            bell: Arc::default(),
        });
        flights.push(Rc::downgrade(&flight));
        flight
    }
}

/// Sends `request` until there is an answer to keep, or the deadline.
async fn answered(request: Request, retry: Retry, deadline: Duration, number: u64) -> Result<Answer, Failure> {
    let method = request.method;
    // What the last attempt came to, while the next one waits to be sent.
    let last = RefCell::new(None);
    let mut work = pin!(attempts(request, retry, &last));
    let mut over = pin!(sleep_ms(u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX)));
    let response = std::future::poll_fn(|cx| {
        if let Poll::Ready(result) = work.as_mut().poll(cx) {
            return Poll::Ready(result.map_err(|why| why.outcome(method)));
        }
        if over.as_mut().poll(cx).is_pending() {
            return Poll::Pending;
        }
        // Nothing is out during a pause, so the last attempt has the last word.
        Poll::Ready(match last.take() {
            Some(result) => result.map_err(|why: NetError| why.outcome(method)),
            None => Err(Failure::Inconclusive(format!("no answer in {} s", deadline.as_secs_f32()))),
        })
    })
    .await?;
    Ok(Answer { number, response })
}

async fn attempts(
    request: Request,
    retry: Retry,
    last: &RefCell<Option<Result<Response, NetError>>>,
) -> Result<Response, NetError> {
    let mut attempt = 1;
    loop {
        let result = fetch(request.clone()).await;
        let pause = if is_repeatable(&request) && may_differ(&result, request.method) {
            retry.pause(attempt, retry_after(&result))
        } else {
            None
        };
        let Some(pause) = pause else { return result };
        last.replace(Some(result));
        sleep_ms(u64::try_from(pause.as_millis()).unwrap_or(u64::MAX)).await;
        last.take();
        attempt += 1;
    }
}

/// Whether arriving twice is the same as arriving once.
fn is_repeatable(request: &Request) -> bool {
    match request.method {
        Method::Get | Method::Put | Method::Delete => true,
        Method::Post | Method::Patch => {
            request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("Idempotency-Key"))
        }
    }
}

/// Whether this attempt certainly came to nothing and the next one could end differently.
fn may_differ(result: &Result<Response, NetError>, method: Method) -> bool {
    match result {
        // After a gateway gave up on a write, nobody knows what happened behind it.
        Ok(response) => {
            matches!(response.status, 408 | 425 | 429 | 500 | 502..=504)
                && response.refusal(method).is_some_and(|failure| failure.may_retry())
        }
        Err(NetError::Unreachable(_)) => true,
        Err(
            NetError::Timeout
            | NetError::Transport(_)
            | NetError::Unsupported(_)
            | NetError::Cancelled
            | NetError::Decode(_),
        ) => false,
    }
}

/// `Retry-After` in seconds. Its other form, a date, is not read: the phone's clock may be wrong.
fn retry_after(result: &Result<Response, NetError>) -> Option<Duration> {
    let seconds = result.as_ref().ok()?.header("Retry-After")?.trim().parse().ok()?;
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode;

    #[test]
    fn retries_are_capped_whatever_the_policy_says() {
        let greedy = Retry { attempts: u32::MAX, ..Retry::default() };
        assert!(greedy.pause(MAX_ATTEMPTS - 1, None).is_some());
        assert_eq!(greedy.pause(MAX_ATTEMPTS, None), None);
        assert_eq!(Retry::NEVER.pause(1, None), None);
    }

    #[test]
    fn a_pause_is_random_and_never_longer_than_said() {
        let retry = Retry { attempts: MAX_ATTEMPTS, ..Retry::default() };
        let pauses: Vec<_> = (0..200).map(|_| retry.pause(4, None).expect("there is a fifth attempt")).collect();
        assert!(pauses.iter().all(|p| !p.is_zero() && *p <= Duration::from_secs(4)), "{pauses:?}");
        assert!(pauses.iter().any(|p| *p != pauses[0]), "everybody comes back at once");
        assert_eq!((jitter(0), jitter(1)), (0, 1));
    }

    #[test]
    fn a_server_that_says_when_is_obeyed_or_believed() {
        let retry = Retry::default();
        assert_eq!(retry.pause(1, Some(Duration::from_secs(8))), Some(Duration::from_secs(8)));
        assert_eq!(retry.pause(1, Some(Duration::from_secs(9))), None);
    }

    #[test]
    fn a_path_cannot_leave_the_server() {
        let api = Client::new("https://api.example.com/");
        api.set_header("Authorization", Some("Bearer t"));
        for (path, url) in [
            ("/me", "https://api.example.com/me"),
            ("me", "https://api.example.com/me"),
            ("@evil.example/me", "https://api.example.com/@evil.example/me"),
            (".evil.example", "https://api.example.com/.evil.example"),
            ("https://evil.example", "https://api.example.com/https://evil.example"),
        ] {
            assert_eq!(api.get(path).url, url);
        }
        assert_eq!(api.get(&format!("/places/{}", encode("../admin?x"))).url, "https://api.example.com/places/..%2Fadmin%3Fx");
        assert_eq!(api.get("/p").query("q", "a&b=ç").query("n", 2).url, "https://api.example.com/p?q=a%26b%3D%C3%A7&n=2");
        api.set_header("authorization", None);
        assert!(api.get("/me").headers.is_empty());
    }

    #[test]
    fn a_request_in_a_log_has_no_secret_in_it() {
        let request = Request::post("https://x.example/login?code=s3cret").header("Authorization", "Bearer s3cret").body("s3cret");
        let shown = format!("{request:?}");
        assert!(!shown.contains("s3cret") && shown.contains("Authorization") && shown.contains("https://x.example/login"), "{shown}");
    }

    #[test]
    fn a_response_in_a_log_has_no_secret_in_it() {
        let response = Response {
            status: 200,
            headers: vec![("set-cookie".into(), "s3cret".into())],
            body: b"s3cret".to_vec(),
        };
        let shown = format!("{:?}", Answer { number: 1, response });
        assert!(!shown.contains("s3cret") && !shown.contains("115, 51") && shown.contains("set-cookie"), "{shown}");
    }

    #[test]
    fn only_a_clear_no_is_sent_again() {
        let answered = |status| Ok(Response { status, ..Response::default() });
        for (result, read, write) in [
            (answered(200), false, false),
            (answered(404), false, false),
            (answered(503), true, true),
            (answered(504), true, false),
            (Err(NetError::Unreachable("refused".into())), true, true),
            (Err(NetError::Timeout), false, false),
            (Err(NetError::Transport("reset".into())), false, false),
        ] {
            let again = (may_differ(&result, Method::Get), may_differ(&result, Method::Put));
            assert_eq!(again, (read, write), "{result:?}");
        }
    }

    #[test]
    fn six_outcomes_and_only_an_answer_that_did_it_passes() {
        let answered = |status, method| Response { status, ..Response::default() }.outcome(method).err();
        let (read, write) = (Method::Get, Method::Post);
        assert_eq!(answered(204, write), None);
        for (status, method, want) in [
            (302, read, "Failed"),
            (401, read, "Blocked"),
            (409, write, "Failed"),
            (500, write, "Failed"),
            (501, write, "Unsupported"),
            (504, read, "Failed"),
            (504, write, "Inconclusive"),
        ] {
            let failure = format!("{:?}", answered(status, method));
            assert!(failure.starts_with(&format!("Some({want}")), "{status} {}: {failure}", method.as_str());
        }
        assert!(matches!(NetError::Timeout.outcome(read), Failure::Inconclusive(_)));
        assert!(matches!(NetError::Transport("reset".into()).outcome(read), Failure::Inconclusive(_)));
        assert!(matches!(NetError::Decode("no json".into()).outcome(read), Failure::Failed(_)));
        assert!(matches!(NetError::Decode("no json".into()).outcome(write), Failure::Inconclusive(_)));
        assert!(matches!(NetError::Unreachable("offline".into()).outcome(write), Failure::Blocked(_)));
        assert!(matches!(NetError::Transport("reset".into()).outcome(write), Failure::Inconclusive(_)));
        assert!(matches!(NetError::Unsupported("ws".into()).outcome(write), Failure::Unsupported(_)));
    }
}
