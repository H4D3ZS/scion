//! `scion-ai` — Project Scion's zero-bridge native AI runtime.
//!
//! A single executor-agnostic [`LlmEngine`] trait drives streaming chat + embeddings, whether the
//! backend is Apple Foundation Models (iOS 26/27), direct `llama.cpp` / `candle` on-device
//! inference, or a remote/LAN OpenAI-compatible endpoint. [`AiEffect::stream_chat`] bridges a
//! background inference thread straight into a `scion_core::Store<B>` via `Effect::task` +
//! `MainThreadWaker` with zero polling and zero JS/Dart bridge serialization.
//!
//! All code is 100% Safe Rust except the quarantined raw C FFI under [`ffi`], which is only
//! compiled with a native-backend feature enabled.
#![cfg_attr(
    not(any(
        feature = "local-llama",
        all(feature = "apple-foundation-models", target_os = "ios")
    )),
    forbid(unsafe_code)
)]
#![warn(missing_docs)]

mod effect;
mod engine;
mod hybrid;
mod mock;
mod model_manager;
mod types;

pub mod ffi;

#[cfg(all(feature = "remote-openai", not(target_arch = "wasm32")))]
mod remote;

pub use crate::effect::AiEffect;
pub use crate::engine::{Accelerator, EngineCapabilities, LlmEngine};
pub use crate::hybrid::HybridRouterEngine;
pub use crate::mock::MockLlmEngine;
pub use crate::model_manager::{
    DeviceMemoryGuard, DeviceMemoryProfile, DownloadError, ModelManager, QuantTier,
    sha256_hex as model_sha256_hex,
};
pub use crate::types::{
    AiError, CancelToken, ChatMessage, ChatRequest, ChatRole, CompletionStats, StreamChunk,
    ToolSpec,
};

#[cfg(all(feature = "remote-openai", not(target_arch = "wasm32")))]
pub use crate::remote::RemoteOpenAiEngine;
