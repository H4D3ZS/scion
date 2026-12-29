//! Deterministic [`LlmEngine`] for host tests, `scion verify`, and `scion mcp`: scripted thinking
//! deltas, answer tokens, and tool calls with no network or model weights.

use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
use crate::types::{AiError, CancelToken, ChatRequest, CompletionStats, StreamChunk};

/// A scripted, deterministic mock engine.
#[derive(Clone, Debug)]
pub struct MockLlmEngine {
    thinking: Vec<String>,
    answer: Vec<String>,
    tool_calls: Vec<(String, String, String)>,
    ready: Result<(), AiError>,
    fails_with: Option<AiError>,
    accelerator: Accelerator,
    context_window: u32,
}

impl Default for MockLlmEngine {
    fn default() -> Self {
        Self {
            thinking: Vec::new(),
            answer: vec!["Hello".to_string(), " world".to_string()],
            tool_calls: Vec::new(),
            ready: Ok(()),
            fails_with: None,
            accelerator: Accelerator::CpuNeon,
            context_window: 4096,
        }
    }
}

impl MockLlmEngine {
    /// A ready mock emitting a short default answer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the scripted visible answer tokens.
    pub fn with_answer(mut self, tokens: impl IntoIterator<Item = String>) -> Self {
        self.answer = tokens.into_iter().collect();
        self
    }

    /// Sets scripted reasoning (`<think>`) deltas, emitted before the answer and subject to the
    /// request's `thinking_budget`.
    pub fn with_thinking(mut self, tokens: impl IntoIterator<Item = String>) -> Self {
        self.thinking = tokens.into_iter().collect();
        self
    }

    /// Adds a scripted tool call emitted before the answer tokens.
    pub fn with_tool_call(
        mut self,
        id: impl Into<String>,
        name: impl Into<String>,
        arguments_json: impl Into<String>,
    ) -> Self {
        self.tool_calls
            .push((id.into(), name.into(), arguments_json.into()));
        self
    }

    /// Marks the engine unavailable (so a [`crate::HybridRouterEngine`] falls through to the next).
    pub fn unavailable(mut self) -> Self {
        self.ready = Err(AiError::Unsupported("mock engine marked unavailable".into()));
        self
    }

    /// Says it is ready, sends what it was given, and then fails. An engine without an answer
    /// (`with_answer([])`) fails before its first chunk.
    pub fn failing_with(mut self, why: AiError) -> Self {
        self.fails_with = Some(why);
        self
    }

    /// Overrides the reported accelerator.
    pub fn with_accelerator(mut self, accelerator: Accelerator) -> Self {
        self.accelerator = accelerator;
        self
    }
}

impl LlmEngine for MockLlmEngine {
    fn stream_chat(
        &self,
        req: ChatRequest,
        cancel: CancelToken,
        mut on_chunk: ChunkSink,
    ) -> Result<CompletionStats, AiError> {
        self.ready.clone()?;
        let mut generated = 0u32;

        // Reasoning deltas, capped by the thinking budget.
        let think_limit = req
            .thinking_budget
            .map(|b| b as usize)
            .unwrap_or(usize::MAX);
        for delta in self.thinking.iter().take(think_limit) {
            if cancel.is_cancelled() {
                return Err(AiError::Inconclusive("cancelled before the answer was complete".into()));
            }
            generated += 1;
            on_chunk(StreamChunk::ThinkingDelta(delta.clone()));
        }

        // Tool calls.
        for (id, name, args) in &self.tool_calls {
            if cancel.is_cancelled() {
                return Err(AiError::Inconclusive("cancelled before the answer was complete".into()));
            }
            on_chunk(StreamChunk::ToolCall {
                id: id.clone(),
                name: name.clone(),
                arguments_json: args.clone(),
            });
        }

        // Visible answer tokens.
        for tok in &self.answer {
            if cancel.is_cancelled() {
                return Err(AiError::Inconclusive("cancelled before the answer was complete".into()));
            }
            generated += 1;
            on_chunk(StreamChunk::Token(tok.clone()));
        }
        if let Some(why) = &self.fails_with {
            return Err(why.clone());
        }

        let stats = CompletionStats {
            prompt_tokens: req.messages.iter().map(|m| m.content.len() as u32 / 4).sum(),
            generated_tokens: generated,
            ttft_ms: 1,
            tokens_per_sec: 999.0,
        };
        on_chunk(StreamChunk::Done(stats));
        Ok(stats)
    }

    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
        self.ready.clone()?;
        // Deterministic 8-dim pseudo-embedding from a byte rolling hash.
        Ok(texts
            .iter()
            .map(|t| {
                let mut v = [0f32; 8];
                for (i, b) in t.bytes().enumerate() {
                    v[i % 8] += (b as f32) / 255.0;
                }
                v.to_vec()
            })
            .collect())
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            context_window: self.context_window,
            accelerator: self.accelerator,
            estimated_ram_bytes: 0,
            ready: self.ready.clone(),
        }
    }
}
