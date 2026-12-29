//! HTTP client interface ([`Api`]) used by the generated Tier A plugins.
//!
//! Interface only: Scion ships a debug mock ([`MockHttp`]) and no iOS or Android implementation.
//! Bring your own, or use `scion::net`, which calls the OS HTTP stack on both platforms.
//!
//! `send` is blocking and executor-agnostic: run it on a background thread via
//! `scion_core::Effect::task` so decoded responses flow back into `Store<B>` through the
//! `MainThreadWaker`.

#[cfg(debug_assertions)]
use std::collections::HashMap;
#[cfg(debug_assertions)]
use std::sync::Mutex;

use scion_core::secrets::public_url;

use crate::PlatformError;

/// HTTP request method.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HttpMethod {
    /// `GET`.
    Get,
    /// `POST`.
    Post,
    /// `PUT`.
    Put,
    /// `PATCH`.
    Patch,
    /// `DELETE`.
    Delete,
    /// `HEAD`.
    Head,
}

impl HttpMethod {
    /// The uppercase method token.
    pub fn as_str(self) -> &'static str {
        match self {
            HttpMethod::Get => "GET",
            HttpMethod::Post => "POST",
            HttpMethod::Put => "PUT",
            HttpMethod::Patch => "PATCH",
            HttpMethod::Delete => "DELETE",
            HttpMethod::Head => "HEAD",
        }
    }
}

/// An outgoing HTTP request. Its `Debug` leaves out what may be secret: the values of headers, the query and the
/// body.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// Request method.
    pub method: HttpMethod,
    /// Absolute `https://` (or `http://` on LAN) URL.
    pub url: String,
    /// Header name/value pairs.
    pub headers: Vec<(String, String)>,
    /// Raw request body.
    pub body: Vec<u8>,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &public_url(&self.url))
            .field("headers", &header_names(&self.headers))
            .field("body_len", &self.body.len())
            .finish()
    }
}

/// The names of `headers`, for a log. Any of the values can be a session.
fn header_names(headers: &[(String, String)]) -> Vec<&str> {
    headers.iter().map(|(name, _)| name.as_str()).collect()
}

impl HttpRequest {
    /// A bodyless `GET`.
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    /// A `POST` with a body.
    pub fn post(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers: Vec::new(),
            body,
        }
    }

    /// Adds a header, returning `self` for chaining.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// An HTTP response. Its `Debug` leaves out the values of headers and the body.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response headers.
    pub headers: Vec<(String, String)>,
    /// Raw response body.
    pub body: Vec<u8>,
}

impl std::fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("headers", &header_names(&self.headers))
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl HttpResponse {
    /// `true` for a 2xx status.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// HTTP transport you supply. `send` blocks until the response arrives (run it on a background
/// task). Only [`MockHttp`] implements it, in debug builds; for ready-made requests use
/// `scion::net`.
pub trait Api: Send + Sync + 'static {
    /// Performs `request`, returning the response or a [`PlatformError`].
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, PlatformError>;
}

/// Deterministic host mock: scripted `url -> response`, recording every request.
#[cfg(debug_assertions)]
pub struct MockHttp {
    responses: HashMap<String, Result<HttpResponse, PlatformError>>,
    recorded: Mutex<Vec<HttpRequest>>,
    default_status: u16,
}

#[cfg(debug_assertions)]
impl Default for MockHttp {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(debug_assertions)]
impl MockHttp {
    /// Creates a mock returning an empty `200` for any unscripted URL.
    pub fn new() -> Self {
        Self {
            responses: HashMap::new(),
            recorded: Mutex::new(Vec::new()),
            default_status: 200,
        }
    }

    /// Scripts a successful response (status + body) for `url`.
    pub fn with_response(mut self, url: impl Into<String>, status: u16, body: Vec<u8>) -> Self {
        self.responses.insert(
            url.into(),
            Ok(HttpResponse {
                status,
                headers: Vec::new(),
                body,
            }),
        );
        self
    }

    /// Scripts a transport failure for `url`.
    pub fn with_failure(mut self, url: impl Into<String>, error: PlatformError) -> Self {
        self.responses.insert(url.into(), Err(error));
        self
    }

    /// Returns the requests sent so far, in order.
    pub fn recorded_requests(&self) -> Vec<HttpRequest> {
        self.recorded.lock().expect("mock http lock").clone()
    }
}

#[cfg(debug_assertions)]
impl Api for MockHttp {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, PlatformError> {
        self.recorded
            .lock()
            .expect("mock http lock")
            .push(request.clone());
        match self.responses.get(&request.url) {
            Some(result) => result.clone(),
            None => Ok(HttpResponse {
                status: self.default_status,
                headers: Vec::new(),
                body: Vec::new(),
            }),
        }
    }
}
