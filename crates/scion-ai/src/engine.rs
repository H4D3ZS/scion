//! The unified [`LlmEngine`] trait and engine capability reporting.

use crate::types::{AiError, CancelToken, ChatRequest, CompletionStats, StreamChunk};

/// Active inference accelerator a backend is running on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Accelerator {
    /// Apple Foundation Models (on-device Apple Intelligence, iOS 26/27).
    AppleFoundationModels,
    /// Apple Metal GPU (llama.cpp / candle).
    Metal,
    /// Android Vulkan GPU.
    Vulkan,
    /// ARM NEON CPU path.
    CpuNeon,
    /// A remote / LAN endpoint.
    Remote,
}

/// What an [`LlmEngine`] is, and whether it can answer now.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineCapabilities {
    /// Maximum context window in tokens.
    pub context_window: u32,
    /// Active accelerator.
    pub accelerator: Accelerator,
    /// Estimated resident RAM footprint in bytes (0 for remote).
    pub estimated_ram_bytes: u64,
    /// `Ok` when it can be asked. Otherwise why not: [`AiError::Unsupported`] or [`AiError::Blocked`].
    /// An engine that cannot answer says so here, before anyone waits for it.
    pub ready: Result<(), AiError>,
}

/// Boxed streaming callback invoked for each decoded [`StreamChunk`] on the inference thread.
pub type ChunkSink = Box<dyn FnMut(StreamChunk) + Send>;

/// Executor-agnostic streaming LLM backend. The remote SSE client answers; the hybrid router asks
/// others; the mock is for tests. The two on-device engines report themselves unsupported.
///
/// `stream_chat` runs synchronously on the calling (inference) thread, invoking `on_chunk` for each
/// decoded delta; callers typically drive it from a background thread via [`crate::AiEffect`].
pub trait LlmEngine: Send + Sync + 'static {
    /// Streams a chat completion, invoking `on_chunk` per delta. A complete answer ends with
    /// [`StreamChunk::Done`] and `Ok`; anything else is an `Err`, with no chunk after it.
    ///
    /// # Errors
    /// When there is no complete answer.
    fn stream_chat(
        &self,
        req: ChatRequest,
        cancel: CancelToken,
        on_chunk: ChunkSink,
    ) -> Result<CompletionStats, AiError>;

    /// Computes embeddings for `texts`.
    ///
    /// # Errors
    /// When there are none.
    fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, AiError>;

    /// Reports this engine's capabilities.
    fn capabilities(&self) -> EngineCapabilities;
}
