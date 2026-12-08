//! LAN / cloud OpenAI-compatible SSE backend (`remote-openai` feature).
//!
//! Targets any OpenAI-compatible `/v1/chat/completions` (SSE) and `/v1/embeddings` endpoint —
//! AMD Lemonade SDK server, local `llama-server`, FastAPI, or OpenAI — behind the same
//! [`LlmEngine`] trait so apps switch between on-device and LAN/cloud models seamlessly.

use std::io::{BufRead, BufReader};

use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
use crate::types::{AiError, CancelToken, ChatRequest, ChatRole, CompletionStats, StreamChunk};

/// Parses a single SSE `data:` payload from a chat-completions stream into a [`StreamChunk`].
///
/// Returns `None` for the `[DONE]` sentinel, comments, or chunks with no content delta. Exposed
/// for host testing of the stream decoder without a live endpoint.
pub fn parse_chat_sse_data(data: &str) -> Option<StreamChunk> {
    let data = data.trim();
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    let delta = value.get("choices")?.get(0)?.get("delta")?;
    if let Some(content) = delta.get("content").and_then(|c| c.as_str()) {
        if !content.is_empty() {
            return Some(StreamChunk::Token(content.to_string()));
        }
    }
    if let Some(reasoning) = delta.get("reasoning_content").and_then(|c| c.as_str()) {
        if !reasoning.is_empty() {
            return Some(StreamChunk::ThinkingDelta(reasoning.to_string()));
        }
    }
    None
}

/// Remote OpenAI-compatible engine.
#[derive(Clone, Debug)]
pub struct RemoteOpenAiEngine {
    base_url: String,
    api_key: Option<String>,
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
        self.api_key = Some(key.into());
        self
    }

    fn role_str(role: ChatRole) -> &'static str {
        match role {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
            ChatRole::Tool => "tool",
        }
    }

    fn chat_body(&self, req: &ChatRequest, stream: bool) -> serde_json::Value {
        let messages: Vec<serde_json::Value> = req
            .messages
            .iter()
            .map(|m| {
                serde_json::json!({ "role": Self::role_str(m.role), "content": m.content })
            })
            .collect();
        serde_json::json!({
            "model": self.model,
            "messages": messages,
            "temperature": req.temperature,
            "stream": stream,
        })
    }
}

impl LlmEngine for RemoteOpenAiEngine {
    fn stream_chat(
        &self,
        req: ChatRequest,
        cancel: CancelToken,
        mut on_chunk: ChunkSink,
    ) -> Result<CompletionStats, AiError> {
        let url = format!("{}/v1/chat/completions", self.base_url.trim_end_matches('/'));
        let mut request = ureq::post(&url).set("content-type", "application/json");
        if let Some(key) = &self.api_key {
            request = request.set("authorization", &format!("Bearer {key}"));
        }
        let response = request
            .send_json(self.chat_body(&req, true))
            .map_err(|e| AiError::Backend(format!("remote chat request failed: {e}")))?;

        let reader = BufReader::new(response.into_reader());
        let mut generated = 0u32;
        for line in reader.lines() {
            if cancel.is_cancelled() {
                return Err(AiError::Cancelled);
            }
            let line = line.map_err(|e| AiError::Backend(format!("remote read error: {e}")))?;
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            if let Some(chunk) = parse_chat_sse_data(data) {
                generated += 1;
                on_chunk(chunk);
            }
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
        let url = format!("{}/v1/embeddings", self.base_url.trim_end_matches('/'));
        let mut request = ureq::post(&url).set("content-type", "application/json");
        if let Some(key) = &self.api_key {
            request = request.set("authorization", &format!("Bearer {key}"));
        }
        let body = serde_json::json!({ "model": self.model, "input": texts });
        let response = request
            .send_json(body)
            .map_err(|e| AiError::Backend(format!("remote embed request failed: {e}")))?;
        let value: serde_json::Value = response
            .into_json()
            .map_err(|e| AiError::Backend(format!("remote embed decode failed: {e}")))?;
        let data = value
            .get("data")
            .and_then(|d| d.as_array())
            .ok_or_else(|| AiError::Backend("remote embed: missing data".into()))?;
        let mut out = Vec::with_capacity(data.len());
        for item in data {
            let embedding = item
                .get("embedding")
                .and_then(|e| e.as_array())
                .ok_or_else(|| AiError::Backend("remote embed: missing embedding".into()))?;
            out.push(
                embedding
                    .iter()
                    .filter_map(|v| v.as_f64().map(|f| f as f32))
                    .collect(),
            );
        }
        Ok(out)
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            context_window: self.context_window,
            accelerator: Accelerator::Remote,
            estimated_ram_bytes: 0,
            available: true,
        }
    }
}
