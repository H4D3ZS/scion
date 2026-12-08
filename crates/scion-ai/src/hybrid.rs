//! [`HybridRouterEngine`]: an ordered chain of engines (e.g. Apple Foundation Models -> local
//! llama -> remote OpenAI) with automatic availability fallback and optional heavy-reasoning
//! escalation to a remote backend.

use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
use crate::types::{AiError, CancelToken, ChatRequest, CompletionStats};

/// Thinking-budget threshold (tokens) above which a request is considered "heavy reasoning" and
/// escalated to a remote backend when [`HybridRouterEngine::escalate_heavy_reasoning`] is set.
pub const HEAVY_REASONING_THRESHOLD: u32 = 2048;

/// Routes a request across an ordered chain of [`LlmEngine`]s.
///
/// By default it picks the first engine whose [`EngineCapabilities::available`] is `true`
/// (falling through on `Unavailable`). With `escalate_heavy_reasoning`, a request whose
/// `thinking_budget` exceeds [`HEAVY_REASONING_THRESHOLD`] is routed to the first available
/// [`Accelerator::Remote`] engine instead, keeping heavy reasoning off constrained mobile silicon.
pub struct HybridRouterEngine {
    chain: Vec<Box<dyn LlmEngine>>,
    escalate_heavy_reasoning: bool,
}

impl HybridRouterEngine {
    /// Builds a router over `chain` (highest priority first).
    pub fn new(chain: Vec<Box<dyn LlmEngine>>) -> Self {
        Self {
            chain,
            escalate_heavy_reasoning: false,
        }
    }

    /// Enables automatic escalation of heavy-reasoning requests to a remote backend.
    pub fn with_heavy_reasoning_escalation(mut self, enabled: bool) -> Self {
        self.escalate_heavy_reasoning = enabled;
        self
    }

    /// Returns the index of the engine selected for `req`, or `None` if none is available.
    fn select_index(&self, req: &ChatRequest) -> Option<usize> {
        if self.escalate_heavy_reasoning
            && req.thinking_budget.unwrap_or(0) > HEAVY_REASONING_THRESHOLD
            && let Some(idx) = self.chain.iter().position(|e| {
                let caps = e.capabilities();
                caps.available && caps.accelerator == Accelerator::Remote
            })
        {
            return Some(idx);
        }
        self.chain
            .iter()
            .position(|e| e.capabilities().available)
    }
}

impl LlmEngine for HybridRouterEngine {
    fn stream_chat(
        &self,
        req: ChatRequest,
        cancel: CancelToken,
        on_chunk: ChunkSink,
    ) -> Result<CompletionStats, AiError> {
        let start = self.select_index(&req).ok_or(AiError::AllBackendsFailed)?;
        // Try the selected engine, then fall through the remainder of the chain on failure.
        let mut sink = Some(on_chunk);
        for engine in &self.chain[start..] {
            if !engine.capabilities().available {
                continue;
            }
            let on_chunk = sink.take().expect("sink present for the first attempt");
            match engine.stream_chat(req.clone(), cancel.clone(), on_chunk) {
                Ok(stats) => return Ok(stats),
                Err(AiError::Cancelled) => return Err(AiError::Cancelled),
                Err(_) => {
                    // Reinstate a fresh no-op-safe sink is impossible (it was consumed); subsequent
                    // engines cannot reuse the moved sink, so a mid-stream failure is terminal for
                    // this attempt. Availability fallback is handled before streaming starts.
                    return Err(AiError::AllBackendsFailed);
                }
            }
        }
        Err(AiError::AllBackendsFailed)
    }

    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
        for engine in &self.chain {
            if engine.capabilities().available {
                return engine.embed(texts);
            }
        }
        Err(AiError::AllBackendsFailed)
    }

    fn capabilities(&self) -> EngineCapabilities {
        self.chain
            .iter()
            .map(|e| e.capabilities())
            .find(|c| c.available)
            .unwrap_or(EngineCapabilities {
                context_window: 0,
                accelerator: Accelerator::Remote,
                estimated_ram_bytes: 0,
                available: false,
            })
    }
}
