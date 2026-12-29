//! [`AiEffect`] bridges a streaming [`LlmEngine`] into a `scion_core::Store<B>` via
//! `Effect::task` + `TaskHandle` + the host `MainThreadWaker`: a background thread pushes decoded
//! deltas straight into `Bloc::reduce`.
//!
//! Every request ends, and the store hears how: the last chunk is [`StreamChunk::Done`] or
//! [`StreamChunk::Failed`], and there is exactly one of them.

use std::sync::Arc;

use scion_core::{Effect, TaskHandle};

use crate::engine::LlmEngine;
use crate::types::{CancelToken, ChatRequest, StreamChunk};

/// Namespace for AI-oriented [`Effect`] constructors.
pub struct AiEffect;

impl AiEffect {
    /// Spawns a background chat stream on `engine`, mapping each [`StreamChunk`] to a store event
    /// via `map_chunk` and dispatching it onto the UI thread. Returns an [`Effect`] to return from
    /// `Bloc::reduce`.
    ///
    /// `Failed` comes as [`AiError::Unsupported`](crate::AiError::Unsupported) or `Blocked` at once when
    /// the engine cannot be asked, and as `Inconclusive` when it is silent for longer than
    /// [`ChatRequest::silence_limit`] or `cancel` stops it. A silent engine is told to stop and is not
    /// waited for; what it still says is dropped.
    ///
    /// `silence_limit` is time on the wall, not on the `VirtualClock`: what it bounds is a thread that
    /// waits for a network or a model. A wasm guest has no second thread, so there the engine itself has
    /// to return.
    ///
    /// Chunks of a request that was cancelled can still be on their way when the next one starts. Give
    /// each request a number, put it in the event, and ignore other numbers.
    ///
    /// The inference runs on the runtime's background task spawner (or inline when headless). `E: Send`
    /// because events cross the thread boundary.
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
            let send = move |chunk| handle.dispatch(map_chunk(chunk));
            match engine.capabilities().ready {
                Ok(()) => watched::run(engine, req, &cancel, send),
                Err(why) => send(StreamChunk::Failed(why)),
            }
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod watched {
    use std::sync::Arc;
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::{Duration, Instant};

    use crate::engine::LlmEngine;
    use crate::types::{AiError, CancelToken, ChatRequest, CompletionStats, StreamChunk};

    /// How soon a cancelled request is noticed while the model is silent.
    const CANCEL_CHECK: Duration = Duration::from_millis(50);

    enum Heard {
        Chunk(StreamChunk),
        Returned(Result<CompletionStats, AiError>),
    }

    /// Runs the engine on a thread of its own, so that one that never returns cannot keep the store waiting.
    pub(super) fn run(engine: Arc<dyn LlmEngine>, req: ChatRequest, cancel: &CancelToken, send: impl Fn(StreamChunk)) {
        if cancel.is_cancelled() {
            return send(StreamChunk::Failed(AiError::NotExecuted("cancelled before it was sent".into())));
        }
        let limit = req.silence_limit;
        let stop = CancelToken::new();
        let (said, heard) = channel();
        let engine_stop = stop.clone();
        let thread = std::thread::Builder::new().name("scion-ai".into()).spawn(move || {
            let chunks = said.clone();
            // A failed send means that nobody waits any more: the request is over, which `stop` also says.
            let result = engine.stream_chat(req, engine_stop, Box::new(move |chunk| drop(chunks.send(Heard::Chunk(chunk)))));
            drop(said.send(Heard::Returned(result)));
        });
        if let Err(error) = thread {
            return send(StreamChunk::Failed(AiError::NotExecuted(format!("no thread for the model: {error}"))));
        }
        let mut last_word = Instant::now();
        let end = loop {
            if cancel.is_cancelled() {
                break StreamChunk::Failed(AiError::Inconclusive("cancelled before the answer was complete".into()));
            }
            match heard.recv_timeout(CANCEL_CHECK.min(limit.saturating_sub(last_word.elapsed()))) {
                Ok(Heard::Chunk(end @ (StreamChunk::Done(_) | StreamChunk::Failed(_)))) => break end,
                Ok(Heard::Chunk(chunk)) => {
                    send(chunk);
                    last_word = Instant::now();
                }
                Ok(Heard::Returned(Ok(stats))) => break StreamChunk::Done(stats),
                Ok(Heard::Returned(Err(why))) => break StreamChunk::Failed(why),
                Err(RecvTimeoutError::Timeout) if last_word.elapsed() >= limit => {
                    let limit = limit.as_secs_f32();
                    break StreamChunk::Failed(AiError::Inconclusive(format!("the model was silent for {limit} s")));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    break StreamChunk::Failed(AiError::Failed("the engine stopped without an answer".into()));
                }
            }
        };
        stop.cancel();
        send(end);
    }
}

#[cfg(target_arch = "wasm32")]
mod watched {
    use std::sync::{Arc, Mutex};

    use crate::engine::LlmEngine;
    use crate::types::{AiError, CancelToken, ChatRequest, StreamChunk};

    /// Runs the engine in place. It still ends with exactly one `Done` or `Failed`.
    pub(super) fn run(
        engine: Arc<dyn LlmEngine>,
        req: ChatRequest,
        cancel: &CancelToken,
        send: impl Fn(StreamChunk) + Send + 'static,
    ) {
        if cancel.is_cancelled() {
            return send(StreamChunk::Failed(AiError::NotExecuted("cancelled before it was sent".into())));
        }
        let out = Arc::new(Mutex::new((send, false)));
        let chunks = Arc::clone(&out);
        let result = engine.stream_chat(req, cancel.clone(), Box::new(move |chunk| say(&chunks, chunk)));
        say(&out, result.map_or_else(StreamChunk::Failed, StreamChunk::Done));
    }

    fn say(out: &Mutex<(impl Fn(StreamChunk), bool)>, chunk: StreamChunk) {
        if let Ok(mut out) = out.lock()
            && !out.1
        {
            out.1 = matches!(chunk, StreamChunk::Done(_) | StreamChunk::Failed(_));
            (out.0)(chunk);
        }
    }
}
