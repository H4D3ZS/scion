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

pub mod bridge;
pub mod host;
pub mod reconnect;
pub mod sse;
pub mod ws;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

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

/// An HTTP request.
#[derive(Clone, Debug, PartialEq)]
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

/// An HTTP response.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    /// Status code.
    pub status: u16,
    /// Header pairs (names lower-cased).
    pub headers: Vec<(String, String)>,
    /// Body bytes.
    pub body: Vec<u8>,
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
    /// Connection, TLS or protocol failure.
    Transport(String),
    /// The timeout elapsed.
    Timeout,
    /// Cancelled (the task or its owning view went away).
    Cancelled,
    /// The body could not be decoded.
    Decode(String),
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(m) => write!(f, "unsupported: {m}"),
            Self::Transport(m) => write!(f, "network error: {m}"),
            Self::Timeout => f.write_str("timed out"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Decode(m) => write!(f, "decode error: {m}"),
        }
    }
}

impl std::error::Error for NetError {}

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
