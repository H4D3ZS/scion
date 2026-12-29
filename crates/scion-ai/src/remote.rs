//! LAN / cloud OpenAI-compatible SSE backend (`remote-openai` feature).
//!
//! Targets any OpenAI-compatible `/v1/chat/completions` (SSE) and `/v1/embeddings` endpoint (a local
//! `llama-server`, AMD Lemonade, FastAPI, or OpenAI) behind the [`LlmEngine`] trait.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use scion_core::Redacted;
use serde_json::Value;

use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
use crate::types::{
    AiError, CancelToken, ChatRequest, ChatRole, CompletionStats, SILENCE_LIMIT, StreamChunk,
};

/// How long to wait for a server that does not take the connection.
const CONNECT_LIMIT: Duration = Duration::from_secs(10);

/// What a request that got no response says about the server. The error's own text is not repeated: it
/// holds the address, and an address can hold a password.
fn refusal(error: ureq::Error) -> AiError {
    use ureq::ErrorKind;
    let kind = match error {
        ureq::Error::Status(401 | 403, _) => return AiError::Blocked("the model server refused the API key".into()),
        ureq::Error::Status(code, _) => return AiError::Failed(format!("the model server answered HTTP {code}")),
        ureq::Error::Transport(transport) => transport.kind(),
    };
    match kind {
        ErrorKind::Dns | ErrorKind::ConnectionFailed | ErrorKind::ProxyConnect | ErrorKind::ProxyUnauthorized => {
            AiError::Blocked("the model server cannot be reached".into())
        }
        ErrorKind::InvalidUrl | ErrorKind::UnknownScheme | ErrorKind::InvalidProxyUrl => {
            AiError::Blocked("the address of the model server is not valid".into())
        }
        ErrorKind::BadStatus | ErrorKind::BadHeader | ErrorKind::TooManyRedirects => {
            AiError::Failed("what answered is not a model server".into())
        }
        _ => AiError::Inconclusive("the model server was asked and did not answer".into()),
    }
}

/// The delta in one event of a chat stream, if it has one.
fn delta(event: &Value) -> Option<StreamChunk> {
    let delta = event.get("choices")?.get(0)?.get("delta")?;
    let text = |key: &str| delta.get(key).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_string);
    text("content").map(StreamChunk::Token).or_else(|| text("reasoning_content").map(StreamChunk::ThinkingDelta))
}

/// Remote OpenAI-compatible engine. It reports itself ready without asking the server: whether that can
/// be reached is known when a request is made.
#[derive(Clone, Debug)]
pub struct RemoteOpenAiEngine {
    base_url: String,
    api_key: Option<Redacted<String>>,
    model: String,
    context_window: u32,
}

impl RemoteOpenAiEngine {
    /// Builds an engine for `base_url` (e.g. `http://192.168.1.10:8080`) and `model`.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            api_key: None,
            model: model.into(),
            context_window: 8192,
        }
    }

    /// Sets a bearer API key.
    pub fn with_api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(Redacted::new(key.into()));
        self
    }

    /// Sends `body` and returns the response once its head is there. `silence` bounds each read after that.
    fn post(&self, path: &str, body: Value, silence: Duration) -> Result<ureq::Response, AiError> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(CONNECT_LIMIT)
            .timeout_read(silence)
            .timeout_write(silence)
            .build();
        let url = format!("{}{path}", self.base_url.trim_end_matches('/'));
        let mut request = agent.post(&url);
        if let Some(key) = &self.api_key {
            request = request.set("authorization", &format!("Bearer {}", key.expose()));
        }
        request.send_json(body).map_err(refusal)
    }

    /// An error message of the server, which may quote the key it was sent.
    fn quoted(&self, message: &str) -> String {
        match &self.api_key {
            Some(key) if !key.expose().is_empty() => message.replace(key.expose().as_str(), scion_core::REDACTION_PLACEHOLDER),
            _ => message.to_string(),
        }
    }

    fn role_str(role: ChatRole) -> &'static str {
        match role {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
            ChatRole::Tool => "tool",
        }
    }

    fn chat_body(&self, req: &ChatRequest, stream: bool) -> Value {
        let messages: Vec<Value> = req
            .messages
            .iter()
            .map(|m| {
                serde_json::json!({ "role": Self::role_str(m.role), "content": m.content })
            })
            .collect();
        let mut body = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "temperature": req.temperature,
            "stream": stream,
        });
        if let Some(limit) = req.max_tokens {
            body["max_tokens"] = limit.into();
        }
        body
    }
}

impl LlmEngine for RemoteOpenAiEngine {
    fn stream_chat(
        &self,
        req: ChatRequest,
        cancel: CancelToken,
        mut on_chunk: ChunkSink,
    ) -> Result<CompletionStats, AiError> {
        // Sent without them, the model would answer as if there were none.
        if !req.tools.is_empty() {
            return Err(AiError::Unsupported("the remote engine cannot send tools yet".into()));
        }
        let response = self.post("/v1/chat/completions", self.chat_body(&req, true), req.silence_limit)?;
        let mut generated = 0u32;
        let mut is_complete = false;
        for line in BufReader::new(response.into_reader()).lines() {
            if cancel.is_cancelled() {
                return Err(AiError::Inconclusive("cancelled before the answer was complete".into()));
            }
            let line = line.map_err(|_| AiError::Inconclusive("the connection to the model server was lost".into()))?;
            let Some(data) = line.strip_prefix("data:").map(str::trim) else {
                continue;
            };
            if data == "[DONE]" {
                is_complete = true;
                break;
            }
            let Ok(event) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if let Some(error) = event.get("error").filter(|error| !error.is_null()) {
                let message = error.get("message").and_then(Value::as_str).unwrap_or("the model server gave no reason");
                return Err(AiError::Failed(self.quoted(message)));
            }
            if let Some(chunk) = delta(&event) {
                generated += 1;
                on_chunk(chunk);
            }
            // Not every server sends `[DONE]` after the last one.
            is_complete |= !event["choices"][0]["finish_reason"].is_null();
        }
        if !is_complete {
            return Err(AiError::Inconclusive("the connection closed before the answer was complete".into()));
        }
        let stats = CompletionStats {
            prompt_tokens: 0,
            generated_tokens: generated,
            ttft_ms: 0,
            tokens_per_sec: 0.0,
        };
        on_chunk(StreamChunk::Done(stats));
        Ok(stats)
    }

    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
        let body = serde_json::json!({ "model": self.model, "input": texts });
        let lost = || AiError::Failed("the model server's answer is not a list of embeddings".into());
        let answer: Value = self.post("/v1/embeddings", body, SILENCE_LIMIT)?.into_json().map_err(|_| lost())?;
        let rows = answer.get("data").and_then(Value::as_array).ok_or_else(lost)?;
        let vector = |row: &Value| -> Option<Vec<f32>> {
            row.get("embedding")?.as_array()?.iter().map(|x| x.as_f64().map(|x| x as f32)).collect()
        };
        rows.iter().map(|row| vector(row).ok_or_else(lost)).collect()
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            context_window: self.context_window,
            accelerator: Accelerator::Remote,
            estimated_ram_bytes: 0,
            ready: Ok(()),
        }
    }
}
