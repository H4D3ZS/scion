//! The `PluginClient` seam between Safe Rust plugin APIs and native adapters, the registry platform
//! hosts link adapters into, and a deterministic mock.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

use serde_json::{Value, json};

use crate::PluginError;

/// Tells a stream whether to keep delivering events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamControl {
    /// Keep delivering events.
    Continue,
    /// Stop the stream and return.
    Stop,
}

/// Bridge to a plugin's native adapter.
///
/// Both methods block, exactly like `scion_platform::http::Api::send`: run them on a background
/// task through `scion_core::Effect::task`.
pub trait PluginClient: Send + Sync + 'static {
    /// Invokes `method` with JSON `args` and returns its JSON result.
    fn call(&self, method: &str, args: &Value) -> Result<Value, PluginError>;

    /// Invokes the streaming `method`, passing each JSON event to `on_event` until it returns
    /// [`StreamControl::Stop`] or the native stream ends.
    fn stream(
        &self,
        method: &str,
        args: &Value,
        on_event: &mut dyn FnMut(Value) -> StreamControl,
    ) -> Result<(), PluginError>;
}

type Registry = RwLock<HashMap<String, Arc<dyn PluginClient>>>;

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(Registry::default)
}

/// Registers the native adapter for plugin `slug`, replacing any earlier one. Platform hosts call
/// this once at startup.
pub fn link(slug: impl Into<String>, client: Arc<dyn PluginClient>) {
    registry()
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(slug.into(), client);
}

/// Returns the native adapter registered for plugin `slug`.
pub fn linked(slug: &str) -> Result<Arc<dyn PluginClient>, PluginError> {
    registry()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(slug)
        .cloned()
        .ok_or_else(|| PluginError::NotLinked(slug.to_string()))
}

/// Deterministic [`PluginClient`] with scripted responses that records every invocation.
///
/// An unscripted `call` returns `{"ok": true, "method": "<method>"}`; an unscripted `stream` ends
/// without events.
#[derive(Default)]
pub struct MockPluginClient {
    responses: HashMap<String, Result<Value, PluginError>>,
    events: HashMap<String, Vec<Value>>,
    calls: Mutex<Vec<(String, Value)>>,
}

impl MockPluginClient {
    /// Creates a mock with no scripted responses.
    pub fn new() -> Self {
        Self::default()
    }

    /// Scripts the result of calling `method`.
    pub fn with_response(mut self, method: impl Into<String>, response: Value) -> Self {
        self.responses.insert(method.into(), Ok(response));
        self
    }

    /// Scripts a failure for `method`, whether it is called or streamed.
    pub fn with_failure(mut self, method: impl Into<String>, error: PluginError) -> Self {
        self.responses.insert(method.into(), Err(error));
        self
    }

    /// Scripts the events delivered by streaming `method`.
    pub fn with_events(mut self, method: impl Into<String>, events: Vec<Value>) -> Self {
        self.events.insert(method.into(), events);
        self
    }

    /// Returns every `(method, args)` invocation so far, in order.
    pub fn recorded_calls(&self) -> Vec<(String, Value)> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, method: &str, args: &Value) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((method.to_string(), args.clone()));
    }
}

impl PluginClient for MockPluginClient {
    fn call(&self, method: &str, args: &Value) -> Result<Value, PluginError> {
        self.record(method, args);
        match self.responses.get(method) {
            Some(result) => result.clone(),
            None => Ok(json!({ "ok": true, "method": method })),
        }
    }

    fn stream(
        &self,
        method: &str,
        args: &Value,
        on_event: &mut dyn FnMut(Value) -> StreamControl,
    ) -> Result<(), PluginError> {
        self.record(method, args);
        if let Some(Err(error)) = self.responses.get(method) {
            return Err(error.clone());
        }
        for event in self.events.get(method).into_iter().flatten() {
            if on_event(event.clone()) == StreamControl::Stop {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_links_and_reports_missing_adapters() {
        assert_eq!(
            linked("unit-test-missing").err(),
            Some(PluginError::NotLinked("unit-test-missing".into()))
        );
        link("unit-test-linked", Arc::new(MockPluginClient::new()));
        assert!(linked("unit-test-linked").is_ok());
    }

    #[test]
    fn mock_stream_stops_when_asked_and_surfaces_failures() {
        let mock = MockPluginClient::new()
            .with_events("scan", vec![json!(1), json!(2), json!(3)])
            .with_failure("denied", PluginError::NotLinked("x".into()));
        let mut seen = Vec::new();
        mock.stream("scan", &json!({}), &mut |event| {
            seen.push(event);
            if seen.len() == 2 {
                StreamControl::Stop
            } else {
                StreamControl::Continue
            }
        })
        .unwrap();
        assert_eq!(seen, [json!(1), json!(2)]);
        assert!(
            mock.stream("denied", &json!({}), &mut |_| StreamControl::Continue)
                .is_err()
        );
        assert_eq!(mock.recorded_calls().len(), 2);
    }
}

/// The reference native plugin: the device [`scion_platform::SecureStorage`] behind the
/// [`PluginClient`] JSON contract, so a host, a test or a generated plugin crate can reach the
/// Keychain / Keystore the same way it reaches any vendor SDK.
///
/// Methods: `set {"key", "value_base64"}` -> `{"ok": true}`; `get {"key"}` ->
/// `{"value_base64": "..."}` or `{"value_base64": null}`; `delete {"key"}` -> `{"ok": true}`.
/// Platform hosts link it as `"secure-storage"` with [`link_secure_storage`].
#[derive(Clone, Copy, Debug, Default)]
pub struct SecureStorageClient;

/// Registers [`SecureStorageClient`] under the slug `secure-storage`.
pub fn link_secure_storage() {
    link("secure-storage", Arc::new(SecureStorageClient));
}

impl SecureStorageClient {
    fn key(args: &Value) -> Result<&str, PluginError> {
        args.get("key")
            .and_then(Value::as_str)
            .filter(|k| !k.is_empty())
            .ok_or_else(|| PluginError::Configuration("secure-storage: `key` is required".to_string()))
    }
}

impl PluginClient for SecureStorageClient {
    fn call(&self, method: &str, args: &Value) -> Result<Value, PluginError> {
        let mut store = scion_platform::secure::open().map_err(PluginError::Platform)?;
        let key = Self::key(args)?;
        match method {
            "set" => {
                let encoded = args
                    .get("value_base64")
                    .and_then(Value::as_str)
                    .ok_or_else(|| PluginError::Configuration("secure-storage.set: `value_base64` is required".to_string()))?;
                let value = base64::decode(encoded)
                    .ok_or_else(|| PluginError::Configuration("secure-storage.set: `value_base64` is not base64".to_string()))?;
                store.set(key, &value).map_err(PluginError::Platform)?;
                Ok(json!({ "ok": true }))
            }
            "get" => {
                let value = store.get(key).map_err(PluginError::Platform)?;
                Ok(json!({ "value_base64": value.map(|v| base64::encode(&v)) }))
            }
            "delete" => {
                store.delete(key).map_err(PluginError::Platform)?;
                Ok(json!({ "ok": true }))
            }
            other => Err(PluginError::Native {
                code: "unknown_method".to_string(),
                message: format!("secure-storage has no `{other}`"),
            }),
        }
    }

    fn stream(&self, method: &str, _args: &Value, _on_event: &mut dyn FnMut(Value) -> StreamControl) -> Result<(), PluginError> {
        Err(PluginError::Native {
            code: "unknown_method".to_string(),
            message: format!("secure-storage has no stream `{method}`"),
        })
    }
}

/// Standard base64 (RFC 4648, padded), enough for the JSON contract without a dependency.
pub mod base64 {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    /// Encodes `bytes`.
    #[must_use]
    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    /// Decodes `text`; `None` when it is not valid base64.
    #[must_use]
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let text = text.trim_end_matches('=');
        let mut out = Vec::with_capacity(text.len() * 3 / 4);
        let mut buffer = 0u32;
        let mut bits = 0u32;
        for c in text.bytes() {
            let value = ALPHABET.iter().position(|&a| a == c)? as u32;
            buffer = (buffer << 6) | value;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push(((buffer >> bits) & 0xFF) as u8);
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod secure_storage_tests {
    use super::*;

    #[test]
    fn secure_storage_round_trips_through_the_plugin_contract() {
        let client = SecureStorageClient;
        let value = base64::encode("tok\u{e9}n".as_bytes());
        assert_eq!(client.call("set", &json!({ "key": "session", "value_base64": value })), Ok(json!({ "ok": true })));
        let read = client.call("get", &json!({ "key": "session" })).unwrap();
        assert_eq!(base64::decode(read["value_base64"].as_str().unwrap()).unwrap(), "tok\u{e9}n".as_bytes());
        assert_eq!(client.call("delete", &json!({ "key": "session" })), Ok(json!({ "ok": true })));
        assert_eq!(client.call("get", &json!({ "key": "session" })), Ok(json!({ "value_base64": null })));
        assert!(matches!(client.call("set", &json!({ "key": "k" })), Err(PluginError::Configuration(_))));
        assert!(matches!(client.call("get", &json!({})), Err(PluginError::Configuration(_))));
        assert!(matches!(client.call("rotate", &json!({ "key": "k" })), Err(PluginError::Native { .. })));
        link_secure_storage();
        assert!(linked("secure-storage").is_ok());
    }

    #[test]
    fn base64_matches_rfc_4648_vectors() {
        for (plain, encoded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64::encode(plain.as_bytes()), encoded);
            assert_eq!(base64::decode(encoded).unwrap(), plain.as_bytes());
        }
        assert_eq!(base64::decode("Zm9v!"), None);
    }
}
