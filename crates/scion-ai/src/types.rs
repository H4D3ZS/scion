//! Typed chat/embedding data structures, streaming chunks, stats, errors, and the cancel token.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
    /// mobile device emits the final answer promptly. `None` = unbounded.
    pub thinking_budget: Option<u32>,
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
        }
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
    /// Terminal chunk with final stats.
    Done(CompletionStats),
}

/// Timing + token accounting for one completion.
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

/// Error surfaced by an [`crate::LlmEngine`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiError {
    /// The engine/backend is unavailable on this device (e.g. Apple FM on an A12 chip).
    Unavailable(String),
    /// The request was cancelled via its [`CancelToken`].
    Cancelled,
    /// Model weights are not loaded.
    ModelNotLoaded,
    /// A backend/runtime error with a message.
    Backend(String),
    /// Every engine in a [`crate::HybridRouterEngine`] chain failed.
    AllBackendsFailed,
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AiError::Unavailable(m) => write!(f, "ai backend unavailable: {m}"),
            AiError::Cancelled => write!(f, "ai request cancelled"),
            AiError::ModelNotLoaded => write!(f, "ai model not loaded"),
            AiError::Backend(m) => write!(f, "ai backend error: {m}"),
            AiError::AllBackendsFailed => write!(f, "all ai backends failed"),
        }
    }
}

impl std::error::Error for AiError {}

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
