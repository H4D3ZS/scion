//! JSON-over-HTTP client shared by every Tier A plugin, built on `scion_platform::http::Api`.
//!
//! Secrets stay inside [`Redacted`] and are only expanded into a request at send time.

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use scion_core::Redacted;
use scion_platform::SecureStorage;
use scion_platform::http::{Api, HttpMethod, HttpRequest, HttpResponse};
use serde_json::Value;

use crate::PluginError;

/// Longest response body kept inside [`PluginError::Http`].
const MAX_ERROR_BODY_CHARS: usize = 512;

/// How a request is authenticated. `{SECRET_NAME}` inside `template` is replaced with the matching
/// secret; a rule whose secret is empty is skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthRule {
    /// Sends `name: template`.
    Header {
        /// Header name.
        name: &'static str,
        /// Header value template.
        template: &'static str,
    },
    /// Sends `Authorization: Basic base64(template)`.
    Basic {
        /// `user:password` template.
        template: &'static str,
    },
    /// Appends `name=template` to the query string.
    Query {
        /// Query parameter name.
        name: &'static str,
        /// Value template.
        template: &'static str,
    },
    /// Adds a `name` field to JSON object and form bodies.
    Body {
        /// Field name.
        name: &'static str,
        /// Value template.
        template: &'static str,
    },
}

/// A request body.
#[derive(Clone, Copy, Debug)]
pub enum Body<'a> {
    /// No body.
    Empty,
    /// `application/json`.
    Json(&'a Value),
    /// `application/x-www-form-urlencoded`.
    Form(&'a [(&'a str, &'a str)]),
    /// `text/plain`.
    Text(&'a str),
    /// Raw bytes; the caller sets `Content-Type`.
    Bytes(&'a [u8]),
}

/// JSON-over-HTTP client holding a base URL, auth rules and redacted secrets.
#[derive(Clone)]
pub struct RestClient {
    http: Arc<dyn Api>,
    base_url: String,
    auth: &'static [AuthRule],
    secrets: Vec<(&'static str, Redacted<String>)>,
    headers: Vec<(String, Redacted<String>)>,
}

impl fmt::Debug for RestClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestClient")
            .field("base_url", &self.base_url)
            .field("secrets", &self.secrets)
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}

impl RestClient {
    /// Creates a client for `base_url`. An empty `base_url` must be replaced with
    /// [`RestClient::with_base_url`] before the first request.
    pub fn new(
        http: Arc<dyn Api>,
        base_url: impl Into<String>,
        auth: &'static [AuthRule],
        secrets: Vec<(&'static str, Redacted<String>)>,
    ) -> Self {
        Self {
            http,
            base_url: base_url.into(),
            auth,
            secrets,
            headers: Vec::new(),
        }
    }

    /// Replaces the base URL.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Adds a header to every request, overriding any header of the same name.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), Redacted::new(value.into())));
        self
    }

    /// Sends a request and decodes the JSON response (`Value::Null` when the body is empty).
    pub fn json(
        &self,
        method: HttpMethod,
        path: &str,
        query: &[(&str, &str)],
        body: Body<'_>,
    ) -> Result<Value, PluginError> {
        let response = self.checked(method, path, query, body)?;
        if response.body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&response.body).map_err(|e| PluginError::Decode(e.to_string()))
    }

    /// Like [`RestClient::json`], for endpoints that may acknowledge an event with plain text such
    /// as `ok`, which comes back as a JSON string.
    pub fn json_or_text(
        &self,
        method: HttpMethod,
        path: &str,
        query: &[(&str, &str)],
        body: Body<'_>,
    ) -> Result<Value, PluginError> {
        let response = self.checked(method, path, query, body)?;
        if response.body.is_empty() {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_slice(&response.body).unwrap_or_else(|_| {
            Value::String(String::from_utf8_lossy(&response.body).into_owned())
        }))
    }

    /// Sends a request and returns the response as text.
    pub fn text(
        &self,
        method: HttpMethod,
        path: &str,
        query: &[(&str, &str)],
        body: Body<'_>,
    ) -> Result<String, PluginError> {
        let response = self.checked(method, path, query, body)?;
        String::from_utf8(response.body).map_err(|e| PluginError::Decode(e.to_string()))
    }

    /// Sends a request and maps a non-2xx status to [`PluginError::Http`].
    pub(crate) fn checked(
        &self,
        method: HttpMethod,
        path: &str,
        query: &[(&str, &str)],
        body: Body<'_>,
    ) -> Result<HttpResponse, PluginError> {
        let response = self.send(method, path, query, &[], body)?;
        if response.is_success() {
            return Ok(response);
        }
        Err(PluginError::Http {
            status: response.status,
            body: String::from_utf8_lossy(&response.body)
                .chars()
                .take(MAX_ERROR_BODY_CHARS)
                .collect(),
        })
    }

    /// Sends a request and returns the response as-is, whatever its status.
    pub fn send(
        &self,
        method: HttpMethod,
        path: &str,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
        body: Body<'_>,
    ) -> Result<HttpResponse, PluginError> {
        let base = validate_base_url(&self.base_url)?;
        let mut url = format!("{base}{}", self.expand_path(path)?);
        for (name, value) in query {
            push_query(&mut url, name, value);
        }

        let mut request_headers: Vec<(String, String)> =
            vec![("Accept".into(), "application/json".into())];
        let mut body_fields: Vec<(&str, String)> = Vec::new();
        for rule in self.auth {
            match rule {
                AuthRule::Header { name, template } => {
                    if let Some(value) = self.expand(template) {
                        set_header(&mut request_headers, name, &value)?;
                    }
                }
                AuthRule::Basic { template } => {
                    if let Some(value) = self.expand(template) {
                        let encoded = format!("Basic {}", base64(value.as_bytes()));
                        set_header(&mut request_headers, "Authorization", &encoded)?;
                    }
                }
                AuthRule::Query { name, template } => {
                    if let Some(value) = self.expand(template) {
                        push_query(&mut url, name, &value);
                    }
                }
                AuthRule::Body { name, template } => {
                    if let Some(value) = self.expand(template) {
                        body_fields.push((name, value));
                    }
                }
            }
        }

        let (content_type, bytes) = encode_body(body, &body_fields)?;
        if let Some(content_type) = content_type {
            set_header(&mut request_headers, "Content-Type", content_type)?;
        }
        for (name, value) in &self.headers {
            set_header(&mut request_headers, name, value.expose())?;
        }
        for (name, value) in headers {
            set_header(&mut request_headers, name, value)?;
        }

        let response = self.http.send(HttpRequest {
            method,
            url,
            headers: request_headers,
            body: bytes,
        })?;
        Ok(response)
    }

    fn secret(&self, name: &str) -> Option<&str> {
        self.secrets
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.expose().as_str())
            .filter(|value| !value.is_empty())
    }

    /// Expands `{SECRET}` placeholders, or returns `None` when a referenced secret is empty.
    fn expand(&self, template: &str) -> Option<String> {
        expand_placeholders(template, |name| self.secret(name).map(str::to_string)).ok()
    }

    /// Expands `{SECRET}` placeholders inside a path, percent-encoding each secret.
    fn expand_path(&self, path: &str) -> Result<String, PluginError> {
        expand_placeholders(path, |name| self.secret(name).map(percent_encode))
            .map_err(|name| PluginError::MissingCredential(name.to_string()))
    }
}

/// Loads the secret `key` from secure storage, trimming surrounding whitespace.
pub fn load_secret<S: SecureStorage>(
    storage: &S,
    key: &str,
) -> Result<Option<Redacted<String>>, PluginError> {
    let Some(bytes) = storage
        .get(key)
        .map_err(|_| PluginError::Storage(format!("secure storage could not read '{key}'")))?
    else {
        return Ok(None);
    };
    let text = String::from_utf8(bytes)
        .map_err(|_| PluginError::Storage(format!("secret '{key}' is not valid UTF-8")))?;
    let trimmed = text.trim();
    Ok((!trimmed.is_empty()).then(|| Redacted::new(trimmed.to_string())))
}

/// Percent-encodes `value` as a single path segment or query value, rejecting values that would
/// change which resource the path names.
pub fn path_param(name: &str, value: &str) -> Result<String, PluginError> {
    if matches!(value, "" | "." | "..") {
        return Err(PluginError::Configuration(format!(
            "path parameter '{name}' must not be empty or a dot segment"
        )));
    }
    Ok(percent_encode(value))
}

/// Replaces every `{name}` in `template`, or returns the first name `lookup` cannot resolve.
fn expand_placeholders(
    template: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<String, &str> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        let Some((name, tail)) = after.split_once('}') else {
            break;
        };
        out.push_str(before);
        out.push_str(&lookup(name).ok_or(name)?);
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

/// Accepts `https://` anywhere and `http://` only for loopback and private-network hosts, so
/// credentials never cross the internet in plaintext. Returns the URL without a trailing slash.
fn validate_base_url(base_url: &str) -> Result<&str, PluginError> {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(PluginError::Configuration(
            "base URL is not set; call with_base_url(\"https://...\")".into(),
        ));
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("", base));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let secure = scheme == "https" || (scheme == "http" && is_private_host(authority));
    if !secure || authority.is_empty() || authority.contains('@') {
        return Err(PluginError::Configuration(format!(
            "base URL '{base}' must use https:// (plain http:// is only for local development)"
        )));
    }
    Ok(base)
}

fn is_private_host(authority: &str) -> bool {
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback(),
        Err(_) => host == "localhost" || host.ends_with(".local"),
    }
}

fn push_query(url: &mut String, name: &str, value: &str) {
    url.push(if url.contains('?') { '&' } else { '?' });
    url.push_str(&percent_encode(name));
    url.push('=');
    url.push_str(&percent_encode(value));
}

fn set_header(
    headers: &mut Vec<(String, String)>,
    name: &str,
    value: &str,
) -> Result<(), PluginError> {
    if name.is_empty() || name.contains(char::is_control) || value.contains(char::is_control) {
        return Err(PluginError::Configuration(format!(
            "header '{}' contains a control character",
            name.escape_debug()
        )));
    }
    headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
    headers.push((name.to_string(), value.to_string()));
    Ok(())
}

fn encode_body(
    body: Body<'_>,
    fields: &[(&str, String)],
) -> Result<(Option<&'static str>, Vec<u8>), PluginError> {
    match body {
        Body::Empty => Ok((None, Vec::new())),
        Body::Bytes(bytes) => Ok((None, bytes.to_vec())),
        Body::Text(text) => Ok((Some("text/plain;charset=UTF-8"), text.as_bytes().to_vec())),
        Body::Json(value) => {
            let mut value = value.clone();
            for (name, secret) in fields {
                let Some(object) = value.as_object_mut() else {
                    return Err(PluginError::Configuration(
                        "this operation needs a JSON object body".into(),
                    ));
                };
                object.insert((*name).to_string(), Value::String(secret.clone()));
            }
            let bytes =
                serde_json::to_vec(&value).map_err(|e| PluginError::Decode(e.to_string()))?;
            Ok((Some("application/json"), bytes))
        }
        Body::Form(pairs) => {
            let injected = fields.iter().map(|(name, value)| (*name, value.as_str()));
            let encoded: Vec<String> = pairs
                .iter()
                .copied()
                .filter(|(name, _)| !fields.iter().any(|(field, _)| field == name))
                .chain(injected)
                .map(|(name, value)| format!("{}={}", percent_encode(name), percent_encode(value)))
                .collect();
            Ok((
                Some("application/x-www-form-urlencoded"),
                encoded.join("&").into_bytes(),
            ))
        }
    }
}

fn percent_encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

pub(crate) fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let word = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for i in 0..4 {
            if i <= chunk.len() {
                let index = (word >> (18 - 6 * i)) & 0x3f;
                out.push(char::from(ALPHABET[index as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use scion_platform::MockSecureStorage;
    use scion_platform::http::MockHttp;
    use serde_json::json;

    const AUTH: &[AuthRule] = &[
        AuthRule::Header {
            name: "Authorization",
            template: "Bearer {TOKEN}",
        },
        AuthRule::Query {
            name: "key",
            template: "{KEY}",
        },
        AuthRule::Header {
            name: "X-Optional",
            template: "{ABSENT}",
        },
    ];

    fn client(http: Arc<MockHttp>, auth: &'static [AuthRule]) -> RestClient {
        RestClient::new(
            http,
            "https://api.example.com/",
            auth,
            vec![
                ("TOKEN", Redacted::new("s3cret".into())),
                ("KEY", Redacted::new("a b".into())),
                ("ABSENT", Redacted::new(String::new())),
            ],
        )
    }

    fn header<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
        request
            .headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn expands_secrets_at_send_time_and_skips_empty_ones() {
        let http = Arc::new(MockHttp::new());
        let rest = client(http.clone(), AUTH);
        assert!(!format!("{rest:?}").contains("s3cret"));

        rest.json(HttpMethod::Get, "/v1/{KEY}?x=1", &[("q", "é&")], Body::Empty)
            .unwrap();
        let sent = http.recorded_requests();
        assert_eq!(
            sent[0].url,
            "https://api.example.com/v1/a%20b?x=1&q=%C3%A9%26&key=a%20b"
        );
        assert_eq!(header(&sent[0], "Authorization"), Some("Bearer s3cret"));
        assert_eq!(header(&sent[0], "X-Optional"), None);
        assert!(matches!(
            rest.json(HttpMethod::Get, "/{ABSENT}", &[], Body::Empty),
            Err(PluginError::MissingCredential(_))
        ));
    }

    #[test]
    fn injects_body_fields_into_json_and_form_bodies() {
        const BODY_AUTH: &[AuthRule] = &[AuthRule::Body {
            name: "api_key",
            template: "{TOKEN}",
        }];
        let http = Arc::new(MockHttp::new());
        let rest = client(http.clone(), BODY_AUTH);
        rest.json(HttpMethod::Post, "/e", &[], Body::Json(&json!({"event": "x"})))
            .unwrap();
        rest.json(HttpMethod::Post, "/f", &[], Body::Form(&[("a", "1 2"), ("api_key", "no")]))
            .unwrap();
        assert!(matches!(
            rest.json(HttpMethod::Post, "/e", &[], Body::Json(&json!([1]))),
            Err(PluginError::Configuration(_))
        ));
        let sent = http.recorded_requests();
        let body: Value = serde_json::from_slice(&sent[0].body).unwrap();
        assert_eq!(body, json!({"event": "x", "api_key": "s3cret"}));
        assert_eq!(sent[1].body, b"a=1%202&api_key=s3cret");
    }

    #[test]
    fn maps_statuses_and_bodies_to_typed_errors() {
        let http = Arc::new(
            MockHttp::new()
                .with_response("https://h.example/bad", 503, "é".repeat(2000).into_bytes())
                .with_response("https://h.example/html", 200, b"<html>".to_vec())
                .with_failure("https://h.example/off", scion_platform::PlatformError::Cancelled),
        );
        let rest = RestClient::new(http, "https://h.example", &[], Vec::new());
        let get = |path: &str| rest.json(HttpMethod::Get, path, &[], Body::Empty);
        match get("/bad") {
            Err(error @ PluginError::Http { status: 503, .. }) => {
                assert!(error.is_transient());
                assert!(error.to_string().len() < 1200);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(get("/html"), Err(PluginError::Decode(_))));
        assert!(matches!(get("/off"), Err(PluginError::Platform(_))));
        assert_eq!(get("/empty"), Ok(Value::Null));
        assert_eq!(
            rest.json_or_text(HttpMethod::Get, "/html", &[], Body::Empty),
            Ok(json!("<html>"))
        );
    }

    #[test]
    fn rejects_plaintext_and_deceptive_base_urls() {
        for good in [
            "https://api.example.com/",
            "http://localhost:8090",
            "http://127.0.0.1:8090",
            "http://192.168.1.4",
            "http://[::1]:80/x",
        ] {
            assert!(validate_base_url(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "api.example.com",
            "http://api.example.com",
            "http://localhost@evil.com",
            "http://localhost.evil.com",
            "http://8.8.8.8",
            "ftp://localhost",
            "https://",
            "https://user:pw@example.com",
        ] {
            assert!(validate_base_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_header_injection_and_dot_segments() {
        let rest = client(Arc::new(MockHttp::new()), &[]).with_header("X-A", "1\r\nX-B: 2");
        assert!(matches!(
            rest.json(HttpMethod::Get, "/", &[], Body::Empty),
            Err(PluginError::Configuration(_))
        ));
        assert!(path_param("id", "..").is_err());
        assert!(path_param("id", "").is_err());
        assert_eq!(path_param("id", "a/b{KEY}"), Ok("a%2Fb%7BKEY%7D".into()));
    }

    #[test]
    fn loads_trimmed_secrets() {
        let storage = MockSecureStorage::new()
            .with_item("K", "  v\n")
            .with_item("E", " ")
            .with_item("B", vec![0xff]);
        let loaded = load_secret(&storage, "K").unwrap().unwrap();
        assert_eq!(loaded.expose(), "v");
        assert_eq!(load_secret(&storage, "E"), Ok(None));
        assert_eq!(load_secret(&storage, "missing"), Ok(None));
        assert!(load_secret(&storage, "B").is_err());
    }

    #[test]
    fn base64_matches_rfc4648_vectors() {
        for (input, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), expected);
        }
    }
}
