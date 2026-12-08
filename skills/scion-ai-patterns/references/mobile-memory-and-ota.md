# Mobile Memory & OTA (Scion AI Patterns reference)

How to size on-device models so they don't get killed, and what an OTA patch may
and may not change.

## DeviceMemoryGuard
Probe before loading a model; never hardcode a quant or context length.

```rust
let guard = DeviceMemoryGuard::probe();
let plan = guard.recommend(); // QuantTier + safe n_ctx for this device
```

- **3 GB devices (iPhone XR, older Android):** prefer `QuantTier::Q3_K_M` or
  `IQ4_XS`, a conservative `n_ctx` (e.g. 2048), `use_mmap = true` so weights are
  paged from storage instead of all resident, and request the
  `com.apple.developer.kernel.increased-memory-limit` entitlement.
- **8 GB+ devices:** `QuantTier::Q4_K_M`, larger `n_ctx`, bigger KV cache.
- **On an OS memory warning,** `DeviceMemoryGuard` shrinks the KV cache first;
  that recovers memory before iOS Jetsam or Android LMK terminates the app.

## ModelManager (safe weight delivery)
`ModelManager` downloads GGUF weights atomically (`.part` + resume) and performs a
MANDATORY SHA-256 verify before load — a corrupt or truncated payload is rejected,
never loaded. Weights are large; download on Wi-Fi, show progress, allow cancel.

## Backends (Cargo features)
- `apple-foundation-models` — iOS 26/27 on-device FM via an `.xcframework` shim.
- `local-llama` — direct llama.cpp FFI (mmap + flash_attn + `n_gpu_layers=-1` +
  KV-cache quant). Heavy C++ build: opt-in only, NOT in `default`.
- `local-candle` — pure-Rust tensors. Opt-in.
- `remote-openai` — OpenAI-compatible SSE fallback.

Keep heavy backends behind features so a default build stays small and fast;
request native inference explicitly (`scion ai test --features local-llama`).

## OTA trust boundary
Native AOT Rust (`scion-ios`/`scion-android`) + model weights are fully trusted.
A `scion-ota` `.wasm` hotfix is UNTRUSTED code running only inside the `wasmi`
pure interpreter (zero JIT) behind three sandboxed host imports
(`host_measure_text`, `host_emit_effect`, `host_log`).

An OTA patch MAY hot-update:
- system prompts and few-shot content,
- tool schemas (`ToolSpec`) and `thinking_budget`,
- the assistant UI and routing, via `HostEffectKind::AiChatStream` / `AiEmbed`
  through `host_emit_effect`.

An OTA patch may NOT:
- ship new native model weights,
- call raw `objc2` / `JNIEnv` / `.with_native_view`,
- add native capabilities, permissions, or ABI changes (those go through store
  review).

`OtaLimits` (fuel_per_dispatch, memory_pages, max_ops_per_frame) caps the
interpreter; on exhaustion the host falls back to native AOT — never a freeze or
OOM. Every patch is accepted only after Ed25519 + SHA-256 + ABI-fingerprint
verification AND the monotonic anti-downgrade check.
