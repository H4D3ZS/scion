//! Apple Foundation Models (iOS 26/27 Apple Intelligence) backend.
//!
//! Binds a tiny precompiled `@_cdecl` C ABI shim shipped as a `.xcframework` via `.scion-pkg`
//! (0 MB model-weight overhead in the `.ipa`). On older iOS/chips (e.g. iPhone XR / A12)
//! [`scion_afm_is_available`] returns `false` so [`crate::HybridRouterEngine`] falls through to
//! the next engine automatically. This module exists only on iOS.

use std::os::raw::{c_char, c_int};

use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
use crate::types::{AiError, CancelToken, ChatRequest, CompletionStats};

// SAFETY: these symbols are provided by the precompiled `ScionAppleFM.xcframework` linked via
// `.scion-pkg`; the signatures match the shim's `@_cdecl` exports exactly.
unsafe extern "C" {
    /// Returns non-zero when on-device Apple Intelligence is available on this OS/chip.
    fn scion_afm_is_available() -> bool;
    /// Starts a streaming chat for the UTF-8 `prompt`; returns a session handle (`>= 0`) or `-1`.
    fn scion_afm_stream_chat(prompt: *const c_char, prompt_len: usize) -> c_int;
    /// Cancels an in-flight session started by [`scion_afm_stream_chat`].
    fn scion_afm_cancel(session: c_int);
}

/// On-device Apple Intelligence engine.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppleFoundationModelsEngine;

impl AppleFoundationModelsEngine {
    /// Creates the engine handle (no weights to load — the model is OS-resident).
    pub fn new() -> Self {
        Self
    }

    /// Reports whether Apple Intelligence is usable on this device.
    pub fn is_available() -> bool {
        // SAFETY: a pure availability probe with no arguments.
        unsafe { scion_afm_is_available() }
    }
}

impl LlmEngine for AppleFoundationModelsEngine {
    fn stream_chat(
        &self,
        req: ChatRequest,
        cancel: CancelToken,
        _on_chunk: ChunkSink,
    ) -> Result<CompletionStats, AiError> {
        if !Self::is_available() {
            return Err(AiError::Unavailable(
                "Apple Foundation Models not available on this device".into(),
            ));
        }
        let prompt = req
            .messages
            .iter()
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        // SAFETY: `prompt` outlives the call; the shim copies it before returning.
        let session = unsafe { scion_afm_stream_chat(prompt.as_ptr() as *const c_char, prompt.len()) };
        if session < 0 {
            return Err(AiError::Backend("apple-fm failed to start session".into()));
        }
        if cancel.is_cancelled() {
            // SAFETY: `session` is a valid handle just returned by the shim.
            unsafe { scion_afm_cancel(session) };
            return Err(AiError::Cancelled);
        }
        // The shim delivers tokens through a registered C callback; bridging that callback into
        // `on_chunk` is tracked as a follow-up. This binding compiles and links the shim today.
        Err(AiError::Backend(
            "apple-fm token callback bridge pending".into(),
        ))
    }

    fn embed(&self, _texts: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
        Err(AiError::Backend("apple-fm does not expose embeddings".into()))
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            context_window: 8192,
            accelerator: Accelerator::AppleFoundationModels,
            estimated_ram_bytes: 0,
            available: Self::is_available(),
        }
    }
}
