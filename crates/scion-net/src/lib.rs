//! `scion::net`: `async` HTTP, Server-Sent Events and WebSockets for Scion apps.
//!
//! App code is the same everywhere: `fetch(Request::get(url)).await`, `sse(..)`, `ws::connect(..)`,
//! awaited inside `cx.spawn` on the UI thread so results go straight into signals. The bytes move
//! through a platform [`Transport`] registered at launch: `NSURLSession` (HTTP/2 and HTTP/3,
//! system TLS) on iOS, the Android runner's network bridge, or the built-in std transport
//! ([`host::HostTransport`], plain `http://` / `ws://`) for desktop previews and tests. An OTA
//! guest running in `wasmi` reaches the same platform transport through [`bridge`], so AOT and
//! interpreted builds run identical networking code. Apps link no TLS stack of their own.
//!
//! ```no_run
//! use scion_net::{Request, fetch};
//! # async fn demo() -> Result<(), scion_net::NetError> {
//! let res = fetch(Request::get("https://api.example.com/me").header("Accept", "application/json")).await?;
//! assert!(res.ok());
//! # Ok(()) }
//! ```
//!
//! `fetch` sends once and says what the connection did. A [`Client`] is what an app talks to its server with: it
//! sends identical reads once, tries again where that does no harm, ends every request at a deadline and
//! answers with a [`Failure`], as a query of the app does.

pub mod bridge;
pub mod client;
pub mod host;
pub mod reconnect;
pub mod sse;
pub mod ws;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use scion_core::secrets::public_url;

pub use client::{Answer, Client, Retry};
pub use scion_core::Failure;
pub use sse::{SseEvent, SseStream, sse};

/// HTTP method.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    /// GET
    Get,
    /// POST
    Post,
    /// PUT
    Put,
    /// PATCH
    Patch,
    /// DELETE
    Delete,
}

impl Method {
    /// The method token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

/// An HTTP request. Its `Debug` leaves out what may be secret: the values of headers, the query and the body.
#[derive(Clone, PartialEq)]
pub struct Request {
    /// Method.
    pub method: Method,
    /// Absolute URL.
    pub url: String,
    /// Header pairs, in order.
    pub headers: Vec<(String, String)>,
    /// Body bytes.
    pub body: Vec<u8>,
    /// Connect and idle timeout: the request fails with [`NetError::Timeout`] when connecting, or
    /// waiting for the next bytes, takes longer. Long-lived streams (SSE) stay open while data
    /// keeps arriving.
    pub timeout: Duration,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &public_url(&self.url))
            .field("headers", &header_names(&self.headers))
            .field("body_len", &self.body.len())
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// The names of `headers`, for a log. Any of the values can be a session.
pub(crate) fn header_names(headers: &[(String, String)]) -> Vec<&str> {
    headers.iter().map(|(name, _)| name.as_str()).collect()
}

/// `text` as one part of a URL: a path segment, or a name or value of the query. Use it for whatever the app did
/// not write itself, or an id of `../admin` becomes another path.
///
/// It cannot help with a whole segment of `.` or `..`: URL parsers read `%2E%2E` as `..` too. Refuse those.
#[must_use]
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl Request {
    /// A request with a 30s timeout.
    pub fn new(method: Method, url: impl Into<String>) -> Self {
        Self { method, url: url.into(), headers: Vec::new(), body: Vec::new(), timeout: Duration::from_secs(30) }
    }
    /// GET `url`.
    pub fn get(url: impl Into<String>) -> Self {
        Self::new(Method::Get, url)
    }
    /// POST `url`.
    pub fn post(url: impl Into<String>) -> Self {
        Self::new(Method::Post, url)
    }
    /// PUT `url`.
    pub fn put(url: impl Into<String>) -> Self {
        Self::new(Method::Put, url)
    }
    /// PATCH `url`.
    pub fn patch(url: impl Into<String>) -> Self {
        Self::new(Method::Patch, url)
    }
    /// DELETE `url`.
    pub fn delete(url: impl Into<String>) -> Self {
        Self::new(Method::Delete, url)
    }
    /// Adds a header.
    #[must_use]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
    /// Adds `name=value` to the query, both [encoded](encode).
    #[must_use]
    pub fn query(mut self, name: &str, value: impl std::fmt::Display) -> Self {
        self.url.push(if self.url.contains('?') { '&' } else { '?' });
        self.url.push_str(&encode(name));
        self.url.push('=');
        self.url.push_str(&encode(&value.to_string()));
        self
    }
    /// Names what a POST or PATCH does (`Idempotency-Key`), so that a server that remembers the name does it once
    /// however often the request arrives. Only then does a [`Client`] try it again.
    #[must_use]
    pub fn idempotency_key(self, key: impl Into<String>) -> Self {
        self.header("Idempotency-Key", key)
    }
    /// Sets the body.
    #[must_use]
    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }
    /// Sets a JSON body and `Content-Type: application/json`.
    ///
    /// # Errors
    /// When `value` cannot be serialized.
    #[cfg(feature = "json")]
    pub fn json(self, value: &impl serde::Serialize) -> Result<Self, NetError> {
        let body = serde_json::to_vec(value).map_err(|e| NetError::Decode(e.to_string()))?;
        Ok(self.header("Content-Type", "application/json").body(body))
    }
    /// Sets the timeout.
    #[must_use]
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// An HTTP response. Its `Debug` leaves out what may be secret, as that of [`Request`] does: a login answers with
/// a session in a header or in the body.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Response {
    /// Status code.
    pub status: u16,
    /// Header pairs (names lower-cased).
    pub headers: Vec<(String, String)>,
    /// Body bytes.
    pub body: Vec<u8>,
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("headers", &header_names(&self.headers))
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl Response {
    /// Whether the status is 2xx.
    #[must_use]
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// A header value by case-insensitive name.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    /// Itself when the server did what was asked, else what the status means for a request of `method`.
    ///
    /// A gateway that gave up does not know what happened behind it. For a write that is
    /// [`Failure::Inconclusive`]. A 202 passes, and says only that the server has taken the work on.
    ///
    /// # Errors
    /// For every status that is not 2xx.
    pub fn outcome(self, method: Method) -> Result<Self, Failure> {
        self.refusal(method).map_or(Ok(self), Err)
    }

    /// What the status means when it is not 2xx.
    pub(crate) fn refusal(&self, method: Method) -> Option<Failure> {
        let text = format!("the server answered {}", self.status);
        match self.status {
            200..=299 => None,
            401 | 403 | 407 | 511 => Some(Failure::Blocked(text)),
            405 | 501 => Some(Failure::Unsupported(text)),
            408 | 502 | 504 if method != Method::Get => Some(Failure::Inconclusive(text)),
            _ => Some(Failure::Failed(text)),
        }
    }
    /// The body as UTF-8 text (lossy).
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    /// Decodes the body as JSON.
    ///
    /// # Errors
    /// [`NetError::Decode`] when the body is not valid JSON for `T`.
    #[cfg(feature = "json")]
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, NetError> {
        serde_json::from_slice(&self.body).map_err(|e| NetError::Decode(e.to_string()))
    }
}

/// Why a request failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    /// No transport is registered, or it cannot handle the URL.
    Unsupported(String),
    /// The connection was lost, or what came over it made no sense. The request may have arrived.
    Transport(String),
    /// The timeout elapsed.
    Timeout,
    /// Cancelled (the task or its owning view went away).
    Cancelled,
    /// The body could not be decoded.
    Decode(String),
    /// There was never a connection, so nothing was sent: the phone is offline, the name is unknown, or nobody
    /// listens there. A transport says this only when it is certain, and [`Self::Transport`] otherwise.
    Unreachable(String),
}

impl NetError {
    /// What happened, for a log or a message.
    ///
    /// A `NetError` cannot be printed with `{}`, on purpose. [`Failure`] takes anything printable with `?`
    /// and calls it failed, and what failed may be sent again: a request whose deadline passed would be
    /// repeated by `load_with_retry` although nobody knows whether the first one arrived. `?` into a
    /// [`Failure`] keeps the state instead (see the `From` below).
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::Unsupported(m) => format!("unsupported: {m}"),
            Self::Transport(m) => format!("network error: {m}"),
            Self::Timeout => "timed out".to_string(),
            Self::Cancelled => "cancelled".to_string(),
            Self::Decode(m) => format!("decode error: {m}"),
            Self::Unreachable(m) => format!("server not reached: {m}"),
        }
    }
}

/// With the state it has, for a request whose method is not known here: as for a write. A deadline that
/// passed and a connection that was lost are [`Failure::Inconclusive`], so [`Failure::may_retry`] is false and
/// nothing sends the request again by itself. Where the method is known, [`NetError::outcome`] says more: an
/// answer to a read that cannot be decoded is a plain failure.
impl From<NetError> for Failure {
    fn from(error: NetError) -> Self {
        error.outcome(Method::Post)
    }
}

impl NetError {
    /// What it means for a request of `method`.
    ///
    /// A deadline that passed and a connection that was lost are [`Failure::Inconclusive`]: nothing says what became
    /// of the request, and it is not sent again without asking. One that never left waits for a connection, which
    /// is [`Failure::Blocked`]. An answer to a read that cannot be decoded is a [`Failure::Failed`]; after a write
    /// the server said yes to something.
    ///
    /// `?` into a [`Failure`] answers as for a write, which is the careful reading. Use this with `map_err` for a
    /// read, where an answer that cannot be decoded may be asked for again.
    #[must_use]
    pub fn outcome(&self, method: Method) -> Failure {
        let text = self.text();
        match self {
            Self::Unsupported(_) => Failure::Unsupported(text),
            Self::Unreachable(_) => Failure::Blocked(text),
            Self::Decode(_) if method == Method::Get => Failure::Failed(text),
            Self::Timeout | Self::Cancelled | Self::Transport(_) | Self::Decode(_) => Failure::Inconclusive(text),
        }
    }
}

/// Called by a transport, on any thread, with each chunk of a streamed body.
pub type ChunkSink = Box<dyn FnMut(&[u8]) + Send>;
/// Called by a transport, on any thread, once a request finishes.
pub type Done = Box<dyn FnOnce(Result<Response, NetError>) + Send>;

/// A platform network stack.
pub trait Transport: Send + Sync {
    /// Starts `request`; `on_chunk` receives body bytes as they arrive when streaming (SSE),
    /// `done` the final result (its body is empty when it was streamed). Returns a cancel
    /// function.
    fn start(&self, request: Request, on_chunk: Option<ChunkSink>, done: Done) -> Box<dyn FnOnce() + Send>;

    /// Opens a WebSocket (see [`ws`]).
    fn websocket(&self, _url: &str, _events: ws::EventSink) -> Result<Box<dyn ws::Socket>, NetError> {
        Err(NetError::Unsupported("WebSockets on this transport".into()))
    }

    /// Opens a WebSocket whose handshake carries `headers`, reporting [`ws::SocketEvent::Opened`]
    /// once the handshake succeeds.
    ///
    /// The default is for transports that only have [`Self::websocket`]: it refuses headers
    /// rather than dropping them, and reports the socket as open right away because the transport
    /// cannot tell when it is.
    fn open_websocket(
        &self,
        url: &str,
        headers: &[(String, String)],
        mut events: ws::EventSink,
    ) -> Result<Box<dyn ws::Socket>, NetError> {
        if !headers.is_empty() {
            return Err(NetError::Unsupported(
                "WebSocket headers on this transport".into(),
            ));
        }
        events(ws::SocketEvent::Opened);
        self.websocket(url, events)
    }
}

static TRANSPORT: OnceLock<Mutex<Option<Arc<dyn Transport>>>> = OnceLock::new();

/// Registers the platform transport (the iOS and Android mounters do this at launch).
pub fn set_transport(transport: Arc<dyn Transport>) {
    *TRANSPORT.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(PoisonError::into_inner) = Some(transport);
}

/// The registered transport, else the std host transport.
#[must_use]
pub fn transport() -> Arc<dyn Transport> {
    TRANSPORT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| Arc::new(host::HostTransport))
}

pub(crate) struct Slot<T> {
    pub(crate) value: Option<T>,
    pub(crate) waker: Option<Waker>,
}

pub(crate) type Shared<T> = Arc<Mutex<Slot<T>>>;

pub(crate) fn shared<T>() -> Shared<T> {
    Arc::new(Mutex::new(Slot { value: None, waker: None }))
}

pub(crate) fn fill<T>(slot: &Shared<T>, value: T) {
    let waker = {
        let mut s = slot.lock().unwrap_or_else(PoisonError::into_inner);
        s.value = Some(value);
        s.waker.take()
    };
    if let Some(w) = waker {
        w.wake();
    }
}

/// The future returned by [`fetch`]. Dropping it cancels the request.
pub struct Fetch {
    slot: Shared<Result<Response, NetError>>,
    cancel: Option<Box<dyn FnOnce() + Send>>,
}

impl Future for Fetch {
    type Output = Result<Response, NetError>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut s = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(result) = s.value.take() {
            drop(s);
            self.cancel = None;
            return Poll::Ready(result);
        }
        s.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Fetch {
    /// Waits on this thread, for `longest` at most. For a background task, which has a thread and no
    /// [`Runtime`](scion_core::Runtime). On the UI thread it would freeze the app: await it there.
    ///
    /// # Errors
    /// [`NetError::Timeout`] when `longest` is over, and the request is then cancelled.
    pub fn wait(mut self, longest: Duration) -> Result<Response, NetError> {
        struct Unpark(std::thread::Thread);
        impl std::task::Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let started = std::time::Instant::now();
        loop {
            if let Poll::Ready(result) = Pin::new(&mut self).poll(&mut cx) {
                return result;
            }
            let Some(left) = longest.checked_sub(started.elapsed()).filter(|left| !left.is_zero()) else {
                return Err(NetError::Timeout);
            };
            std::thread::park_timeout(left);
        }
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel();
        }
    }
}

/// Sends `request` through the platform transport.
pub fn fetch(request: Request) -> Fetch {
    let slot = shared();
    let filled = Arc::clone(&slot);
    let cancel = transport().start(request, None, Box::new(move |r| fill(&filled, r)));
    Fetch { slot, cancel: Some(cancel) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_build_and_responses_decode() {
        let r = Request::post("http://x/y").header("A", "1").json(&serde_json::json!({"n": 1})).unwrap();
        assert_eq!(r.method.as_str(), "POST");
        assert_eq!(r.headers, vec![("A".into(), "1".into()), ("Content-Type".into(), "application/json".into())]);
        let res = Response { status: 201, headers: vec![("content-type".into(), "application/json".into())], body: br#"{"n":2}"#.to_vec() };
        assert!(res.ok());
        assert_eq!(res.header("Content-Type"), Some("application/json"));
        assert_eq!(res.json::<serde_json::Value>().unwrap()["n"], 2);
        assert!(matches!(res.json::<Vec<u8>>(), Err(NetError::Decode(_))));
    }
}
