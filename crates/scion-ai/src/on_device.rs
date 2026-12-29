//! The on-device engines. Neither can answer in this version of Scion, and both say so when they are
//! asked what they can do. A [`crate::HybridRouterEngine`] with one of them goes to the next engine.
//!
//! What each needs is in `docs/evidence/framework-09/intelligence/design.md`.

use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
use crate::types::{AiError, CancelToken, ChatRequest, CompletionStats};

fn unsupported(accelerator: Accelerator, why: &str) -> EngineCapabilities {
    EngineCapabilities {
        context_window: 0,
        accelerator,
        estimated_ram_bytes: 0,
        ready: Err(AiError::Unsupported(why.to_string())),
    }
}

macro_rules! unsupported_engine {
    ($engine:ident, $accelerator:expr, $why:literal) => {
        impl $engine {
            /// The engine. It needs nothing, because it can do nothing yet.
            #[must_use]
            pub const fn new() -> Self {
                Self
            }
        }

        impl LlmEngine for $engine {
            fn stream_chat(&self, _: ChatRequest, _: CancelToken, _: ChunkSink) -> Result<CompletionStats, AiError> {
                Err(AiError::Unsupported($why.to_string()))
            }

            fn embed(&self, _: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
                Err(AiError::Unsupported($why.to_string()))
            }

            fn capabilities(&self) -> EngineCapabilities {
                unsupported($accelerator, $why)
            }
        }
    };
}

/// Apple's on-device model. **Unsupported:** its API is Swift only, and Scion ships no adapter for it.
#[cfg(feature = "apple-foundation-models")]
#[derive(Clone, Copy, Debug, Default)]
pub struct AppleFoundationModelsEngine;

#[cfg(feature = "apple-foundation-models")]
unsupported_engine!(
    AppleFoundationModelsEngine,
    Accelerator::AppleFoundationModels,
    "this version of Scion has no adapter for Apple's on-device model"
);

/// A GGUF model through llama.cpp. **Unsupported:** Scion ships neither the library nor a binding to it.
#[cfg(feature = "local-llama")]
#[derive(Clone, Copy, Debug, Default)]
pub struct LlamaEngine;

#[cfg(feature = "local-llama")]
unsupported_engine!(LlamaEngine, Accelerator::CpuNeon, "this version of Scion has no binding to llama.cpp");
