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
