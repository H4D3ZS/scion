//! Typed chat/embedding data structures, streaming chunks, stats, errors, and the cancel token.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long a model may be silent unless the request says otherwise. The same as a `Query`'s.
pub const SILENCE_LIMIT: Duration = Duration::from_secs(60);

/// Role of a chat message in a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatRole {
    /// System / developer instruction.
    System,
    /// End-user message.
    User,
    /// Model-generated message.
    Assistant,
    /// Tool/function result fed back to the model.
    Tool,
}

/// A single chat message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessage {
    /// Author role.
    pub role: ChatRole,
    /// UTF-8 message content.
    pub content: String,
}

impl ChatMessage {
    /// Convenience constructor.
    pub fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }

    /// A system message.
    pub fn system(content: impl Into<String>) -> Self {
        Self::new(ChatRole::System, content)
    }

    /// A user message.
    pub fn user(content: impl Into<String>) -> Self {
        Self::new(ChatRole::User, content)
    }
}

/// Declarative tool/function the model may call, described by a JSON Schema string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSpec {
    /// Tool name.
    pub name: String,
    /// Human/model-readable description.
    pub description: String,
    /// JSON Schema (as a string) describing the tool's arguments.
    pub schema_json: String,
}

/// A chat completion request.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatRequest {
    /// Ordered conversation history.
    pub messages: Vec<ChatMessage>,
    /// Tools the model may call.
    pub tools: Vec<ToolSpec>,
    /// Sampling temperature (`0.0..=2.0`).
    pub temperature: f32,
    /// Maximum tokens to generate (`None` = engine default).
    pub max_tokens: Option<u32>,
    /// Cap on reasoning (`<think>`) tokens for reasoning models (Qwen3 / DeepSeek-R1), so a
    /// mobile device emits the final answer promptly. `None` = unbounded. [`crate::HybridRouterEngine`]
    /// routes by it. [`crate::RemoteOpenAiEngine`] does not send it: the protocol has no field for it.
    pub thinking_budget: Option<u32>,
    /// How long the model may be silent before the request is over. Every chunk starts it again.
    pub silence_limit: Duration,
}

impl ChatRequest {
    /// Builds a request from a message list with engine defaults.
    pub fn new(messages: Vec<ChatMessage>) -> Self {
        Self {
            messages,
            tools: Vec::new(),
            temperature: 0.7,
            max_tokens: None,
            thinking_budget: None,
            silence_limit: SILENCE_LIMIT,
        }
    }

    /// Sets how long the model may be silent before the request is over.
    pub fn with_silence_limit(mut self, limit: Duration) -> Self {
        self.silence_limit = limit;
        self
    }

    /// Sets the thinking budget (reasoning-token cap).
    pub fn with_thinking_budget(mut self, budget: u32) -> Self {
        self.thinking_budget = Some(budget);
        self
    }
}

/// A streamed output chunk from [`crate::LlmEngine::stream_chat`].
#[derive(Clone, Debug, PartialEq)]
pub enum StreamChunk {
    /// A reasoning (`<think>`) delta, surfaced separately so the UI can show/hide it and so the
    /// `thinking_budget` can truncate it.
    ThinkingDelta(String),
    /// A visible answer token delta.
    Token(String),
    /// The model requested a tool call.
    ToolCall {
        /// Opaque tool-call id (for correlating the result).
        id: String,
        /// Tool name.
        name: String,
        /// JSON-encoded arguments.
        arguments_json: String,
    },
    /// The answer is complete. Nothing follows.
    Done(CompletionStats),
    /// There is no answer, or the one so far is cut off. Nothing follows. Engines return this as their
    /// `Err`; [`crate::AiEffect`] passes it on as a chunk, so a store never waits for a stream that ended.
    Failed(AiError),
}

/// Timing + token accounting for one completion. The remote engine counts chunks as `generated_tokens`
/// and leaves the other three at zero, which there means not measured.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CompletionStats {
    /// Prompt tokens consumed.
    pub prompt_tokens: u32,
    /// Tokens generated (visible + reasoning).
    pub generated_tokens: u32,
    /// Time-to-first-token in milliseconds.
    pub ttft_ms: u32,
    /// Decode throughput in tokens/second.
    pub tokens_per_sec: f32,
}

/// Why a request has no answer: [`scion_core::Failure`], under the name this crate has for it, so an app
/// handles a request to a model as it handles any other operation.
///
/// What a screen does next depends on which one it is. `Unsupported` hides the feature and `Blocked` says
/// what to do: a connection, an API key, a model file. `Failed` lets the user ask again. So does
/// `Inconclusive`, but only the user: the model may have answered, and charged for it, and
/// [`AiError::may_retry`] is false for it.
///
/// `?` turns any error that can be printed into `Failed`. An error that means no answer came, such as a
/// deadline that passed, goes through [`AiError::inconclusive`] first.
pub use scion_core::Failure as AiError;

/// A cheap, cloneable, thread-safe cancellation flag for an in-flight stream.
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// Creates an un-cancelled token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Signals cancellation; in-flight streams observe it and stop promptly.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Returns `true` once [`Self::cancel`] has been called.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}
