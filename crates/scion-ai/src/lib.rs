//! `scion-ai`: streaming chat and embeddings from a language model, behind one trait.
//!
//! [`LlmEngine`] is what an app writes against, and [`AiEffect::stream_chat`] brings an answer into a
//! `scion_core::Store<B>`, always with an end: [`StreamChunk::Done`] or [`StreamChunk::Failed`].
//!
//! | Engine | State |
//! |---|---|
//! | `RemoteOpenAiEngine` (`remote-openai`, on by default) | Answers, from any server with the OpenAI chat protocol, on this network or beyond it. Tested against a server in the test, never against a real one |
//! | `AppleFoundationModelsEngine` (`apple-foundation-models`) | **Unsupported.** It says so and never waits |
//! | `LlamaEngine` (`local-llama`) | **Unsupported.** It says so and never waits |
//! | [`HybridRouterEngine`] | Asks the engines it was given, in order |
//! | [`MockLlmEngine`] | For tests |
//!
//! So a Scion app has no on-device model today.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod effect;
mod engine;
mod hybrid;
mod mock;
mod model_manager;
#[cfg(any(feature = "apple-foundation-models", feature = "local-llama"))]
mod on_device;
mod types;

#[cfg(all(feature = "remote-openai", not(target_arch = "wasm32")))]
mod remote;

pub use crate::effect::AiEffect;
pub use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
pub use crate::hybrid::HybridRouterEngine;
pub use crate::mock::MockLlmEngine;
pub use crate::model_manager::{
    DeviceMemoryGuard, DeviceMemoryProfile, DownloadError, ModelManager, QuantTier,
    sha256_hex as model_sha256_hex,
};
#[cfg(feature = "apple-foundation-models")]
pub use crate::on_device::AppleFoundationModelsEngine;
#[cfg(feature = "local-llama")]
pub use crate::on_device::LlamaEngine;
pub use crate::types::{
    AiError, CancelToken, ChatMessage, ChatRequest, ChatRole, CompletionStats, SILENCE_LIMIT,
    StreamChunk, ToolSpec,
};

#[cfg(all(feature = "remote-openai", not(target_arch = "wasm32")))]
pub use crate::remote::RemoteOpenAiEngine;
