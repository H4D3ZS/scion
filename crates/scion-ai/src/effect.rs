//! [`AiEffect`] bridges a streaming [`LlmEngine`] into a `scion_core::Store<B>` via
//! `Effect::task` + `TaskHandle` + the host `MainThreadWaker` — background inference threads push
//! decoded deltas straight into `Bloc::reduce` with zero polling and zero bridge serialization.

use std::sync::Arc;

use scion_core::{Effect, TaskHandle};

use crate::engine::{ChunkSink, LlmEngine};
use crate::types::{CancelToken, ChatRequest, StreamChunk};

/// Namespace for AI-oriented [`Effect`] constructors.
pub struct AiEffect;

impl AiEffect {
    /// Spawns a background chat stream on `engine`, mapping each [`StreamChunk`] to a store event
    /// via `map_chunk` and dispatching it onto the UI thread. Returns an [`Effect`] to return from
    /// `Bloc::reduce`.
    ///
    /// The inference runs on the runtime's background task spawner (or inline when headless); the
    /// `cancel` token aborts it mid-stream. `E: Send` because events cross the thread boundary.
    pub fn stream_chat<E, F>(
        engine: Arc<dyn LlmEngine>,
        req: ChatRequest,
        cancel: CancelToken,
        map_chunk: F,
    ) -> Effect<E>
    where
        E: Send + 'static,
        F: Fn(StreamChunk) -> E + Send + 'static,
    {
        Effect::task(move |handle: TaskHandle<E>| {
            let sink: ChunkSink = Box::new(move |chunk: StreamChunk| {
                handle.dispatch(map_chunk(chunk));
            });
            // Errors (unavailable / cancelled / backend) end the stream; the final mapped event, if
            // any, is produced by the engine's own terminal chunk before returning.
            let _ = engine.stream_chat(req, cancel, sink);
        })
    }
}
