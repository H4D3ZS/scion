//! [`HybridRouterEngine`]: an ordered chain of engines (for example a model on the local network, then
//! one in the cloud) that asks the next one when the one before has no answer.

use std::sync::{Arc, Mutex};

use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
use crate::types::{AiError, CancelToken, ChatRequest, CompletionStats};

/// Thinking-budget threshold (tokens) above which a request is considered "heavy reasoning" and
/// escalated to a remote backend when [`HybridRouterEngine::with_heavy_reasoning_escalation`] is set.
pub const HEAVY_REASONING_THRESHOLD: u32 = 2048;

/// Routes a request across an ordered chain of [`LlmEngine`]s.
///
/// It asks the first engine that is ready, and the next one when that one says no before its first chunk.
/// Once a chunk is out, a failure is the answer: two halves from two models are not one answer. So is an
/// [`AiError::Inconclusive`]: the request may have been answered and charged for, and whether to send it
/// again is for the user to say. With `escalate_heavy_reasoning`, a request whose `thinking_budget` exceeds [`HEAVY_REASONING_THRESHOLD`]
/// starts at the first [`Accelerator::Remote`] engine, and the others follow in their order.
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

    /// The chain in the order in which `req` tries it.
    fn order(&self, req: &ChatRequest) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.chain.len()).collect();
        if self.escalate_heavy_reasoning && req.thinking_budget.unwrap_or(0) > HEAVY_REASONING_THRESHOLD {
            // Stable: only remote engines move to the front.
            order.sort_by_key(|index| self.chain[*index].capabilities().accelerator != Accelerator::Remote);
        }
        order
    }
}

/// What the whole chain says when no engine answered, with every reason. The state is the one with the
/// most hope left: a chain with one server that is down is not unsupported.
fn no_answer(tried: &[(Accelerator, AiError)]) -> AiError {
    let reasons: Vec<String> = tried.iter().map(|(engine, why)| format!("{engine:?}: {}", why.message())).collect();
    let text = if reasons.is_empty() { "the router has no engine".to_string() } else { reasons.join("; ") };
    let any = |is: fn(&AiError) -> bool| tried.iter().any(|(_, why)| is(why));
    if any(|why| matches!(why, AiError::Failed(_))) {
        AiError::Failed(text)
    } else if any(|why| matches!(why, AiError::Blocked(_) | AiError::NotExecuted(_))) {
        AiError::Blocked(text)
    } else {
        AiError::Unsupported(text)
    }
}

/// The caller's sink, lent to one engine after the other.
struct Relay {
    sink: ChunkSink,
    has_spoken: bool,
}

impl LlmEngine for HybridRouterEngine {
    fn stream_chat(
        &self,
        req: ChatRequest,
        cancel: CancelToken,
        on_chunk: ChunkSink,
    ) -> Result<CompletionStats, AiError> {
        let relay = Arc::new(Mutex::new(Relay { sink: on_chunk, has_spoken: false }));
        let mut tried = Vec::new();
        for index in self.order(&req) {
            if cancel.is_cancelled() {
                return Err(AiError::NotExecuted("cancelled before it was sent".into()));
            }
            let engine = &self.chain[index];
            let EngineCapabilities { accelerator, ready, .. } = engine.capabilities();
            if let Err(why) = ready {
                tried.push((accelerator, why));
                continue;
            }
            let lent = Arc::clone(&relay);
            let sink: ChunkSink = Box::new(move |chunk| {
                if let Ok(mut relay) = lent.lock() {
                    relay.has_spoken = true;
                    (relay.sink)(chunk);
                }
            });
            match engine.stream_chat(req.clone(), cancel.clone(), sink) {
                Ok(stats) => return Ok(stats),
                Err(why) => {
                    let has_spoken = relay.lock().map_or(true, |relay| relay.has_spoken);
                    if has_spoken || cancel.is_cancelled() || matches!(why, AiError::Inconclusive(_)) {
                        return Err(why);
                    }
                    tried.push((accelerator, why));
                }
            }
        }
        Err(no_answer(&tried))
    }

    /// Asks the first engine that is ready and no other: vectors of two models cannot be compared.
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
        self.capabilities().ready?;
        let ready = self.chain.iter().find(|engine| engine.capabilities().ready.is_ok());
        ready.map_or_else(|| Err(no_answer(&[])), |engine| engine.embed(texts))
    }

    /// Those of the first engine that is ready.
    fn capabilities(&self) -> EngineCapabilities {
        let mut tried = Vec::new();
        for engine in &self.chain {
            let capabilities = engine.capabilities();
            match capabilities.ready {
                Ok(()) => return capabilities,
                Err(why) => tried.push((capabilities.accelerator, why)),
            }
        }
        EngineCapabilities {
            context_window: 0,
            accelerator: Accelerator::Remote,
            estimated_ram_bytes: 0,
            ready: Err(no_answer(&tried)),
        }
    }
}
