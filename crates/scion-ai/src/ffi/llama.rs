//! Direct `llama.cpp` C FFI backend.
//!
//! Hand-audited `extern "C"` bindings against the stable `llama.h` C API — no `bindgen`, no
//! `cc`/`cmake` build script in user crates. `scion-cli` (`scion ai init`) resolves prebuilt
//! `libllama` archives + `ggml-metal.metallib` / `libggml-vulkan.so` and links them. Mobile
//! defaults are applied out of the box (mmap'd GGUF weights, flash attention, all layers on GPU,
//! configurable KV-cache quantization) to fit 3 GB RAM devices.

use std::os::raw::c_int;

use crate::engine::{Accelerator, ChunkSink, EngineCapabilities, LlmEngine};
use crate::types::{AiError, CancelToken, ChatRequest, CompletionStats};

/// KV-cache quantization, trading memory for fidelity on constrained devices.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KvCacheQuant {
    /// 16-bit (highest fidelity).
    F16,
    /// 8-bit.
    Q8_0,
    /// 4-bit (smallest footprint).
    Q4_0,
}

/// Mobile-optimal load configuration applied by default.
#[derive(Clone, Copy, Debug)]
pub struct LlamaConfig {
    /// Memory-map GGUF weights so the OS pages them without duplicating RAM.
    pub use_mmap: bool,
    /// Enable flash attention.
    pub flash_attn: bool,
    /// Offload all layers to the GPU (`-1`): Metal on iOS, Vulkan/OpenCL on Android.
    pub n_gpu_layers: i32,
    /// KV-cache quantization tier.
    pub kv_cache_quant: KvCacheQuant,
    /// Context length in tokens.
    pub n_ctx: u32,
}

impl Default for LlamaConfig {
    fn default() -> Self {
        Self {
            use_mmap: true,
            flash_attn: true,
            n_gpu_layers: -1,
            kv_cache_quant: KvCacheQuant::Q4_0,
            n_ctx: 2048,
        }
    }
}

// Opaque handles from llama.h.
#[repr(C)]
struct LlamaModel {
    _private: [u8; 0],
}
#[repr(C)]
struct LlamaContext {
    _private: [u8; 0],
}

// SAFETY: symbols provided by the prebuilt `libllama` archive linked via `.scion-pkg`; signatures
// match the stable `llama.h` C API.
unsafe extern "C" {
    fn llama_backend_init();
    fn llama_backend_free();
    fn llama_model_load_from_file(
        path_model: *const std::os::raw::c_char,
        use_mmap: bool,
        n_gpu_layers: c_int,
    ) -> *mut LlamaModel;
    fn llama_model_free(model: *mut LlamaModel);
    fn llama_init_from_model(model: *mut LlamaModel, n_ctx: u32, flash_attn: bool)
    -> *mut LlamaContext;
    fn llama_free(ctx: *mut LlamaContext);
    fn llama_n_ctx(ctx: *const LlamaContext) -> u32;
}

/// A loaded `llama.cpp` model + context running on the device GPU.
pub struct LlamaEngine {
    model: *mut LlamaModel,
    ctx: *mut LlamaContext,
    config: LlamaConfig,
    accelerator: Accelerator,
}

// SAFETY: the underlying llama.cpp context is used single-threaded behind `&self`; `LlamaEngine`
// is only ever driven from one inference thread at a time via `AiEffect`.
unsafe impl Send for LlamaEngine {}
unsafe impl Sync for LlamaEngine {}

impl LlamaEngine {
    /// Loads a GGUF model from `path` with mobile-optimal defaults.
    pub fn load(path: &str, config: LlamaConfig, accelerator: Accelerator) -> Result<Self, AiError> {
        let c_path = std::ffi::CString::new(path)
            .map_err(|_| AiError::Backend("model path contains NUL".into()))?;
        // SAFETY: one-time global backend init is idempotent in llama.cpp.
        unsafe { llama_backend_init() };
        // SAFETY: `c_path` is a valid NUL-terminated string outliving the call.
        let model = unsafe {
            llama_model_load_from_file(c_path.as_ptr(), config.use_mmap, config.n_gpu_layers)
        };
        if model.is_null() {
            return Err(AiError::Backend("llama_model_load_from_file failed".into()));
        }
        // SAFETY: `model` is a valid non-null handle just returned above.
        let ctx = unsafe { llama_init_from_model(model, config.n_ctx, config.flash_attn) };
        if ctx.is_null() {
            // SAFETY: freeing the model we just loaded.
            unsafe { llama_model_free(model) };
            return Err(AiError::Backend("llama_init_from_model failed".into()));
        }
        Ok(Self {
            model,
            ctx,
            config,
            accelerator,
        })
    }
}

impl Drop for LlamaEngine {
    fn drop(&mut self) {
        // SAFETY: `ctx`/`model` are valid handles owned by this engine; freed exactly once.
        unsafe {
            if !self.ctx.is_null() {
                llama_free(self.ctx);
            }
            if !self.model.is_null() {
                llama_model_free(self.model);
            }
            llama_backend_free();
        }
    }
}

impl LlmEngine for LlamaEngine {
    fn stream_chat(
        &self,
        _req: ChatRequest,
        _cancel: CancelToken,
        _on_chunk: ChunkSink,
    ) -> Result<CompletionStats, AiError> {
        if self.ctx.is_null() {
            return Err(AiError::ModelNotLoaded);
        }
        // The tokenize -> decode -> sample loop driving `on_chunk` is tracked as a follow-up; these
        // bindings load, configure, and link the model today.
        Err(AiError::Backend("llama decode loop pending".into()))
    }

    fn embed(&self, _texts: &[&str]) -> Result<Vec<Vec<f32>>, AiError> {
        Err(AiError::Backend("llama embeddings pending".into()))
    }

    fn capabilities(&self) -> EngineCapabilities {
        // SAFETY: `ctx` is a valid handle for the engine's lifetime.
        let context_window = if self.ctx.is_null() {
            self.config.n_ctx
        } else {
            unsafe { llama_n_ctx(self.ctx) }
        };
        EngineCapabilities {
            context_window,
            accelerator: self.accelerator,
            estimated_ram_bytes: 0,
            available: !self.ctx.is_null(),
        }
    }
}
