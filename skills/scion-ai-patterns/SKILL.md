---
name: scion-ai-patterns
description: Build zero-bridge local & hybrid on-device AI in Project Scion — LlmEngine + AiEffect::stream_chat + HybridRouterEngine, thinking_budget caps, CancelToken stop control, DeviceMemoryGuard sizing, confirmation-gated tool calls, and OTA-hot-patched prompts. Read before wiring any LLM/AI feature.
---

# Scion AI Patterns — Zero-Bridge Local & Hybrid AI

Read before wiring any on-device or hybrid LLM feature. Memory sizing and OTA
specifics are in `references/mobile-memory-and-ota.md`.

## Engine abstraction
Program against `LlmEngine: Send + Sync`:
- `stream_chat(req, cancel, on_chunk) -> Result<CompletionStats, AiError>`
- `embed(&[&str]) -> Vec<Vec<f32>>`
- `capabilities() -> EngineCapabilities { context_window, accelerator, estimated_ram_bytes, available }`

`StreamChunk::{ThinkingDelta, Token, ToolCall { id, name, arguments_json }, Done}`.
`ChatRole::{System, User, Assistant, Tool}`. Use `MockLlmEngine` for tests/verify.

## Streaming into a Store (no bridge, no polling)
`AiEffect::stream_chat(engine, req, cancel, map_chunk) -> Effect<E>` is built on
`Effect::task` + `MainThreadWaker`: a background inference thread pushes decoded
deltas straight into `Store<B>::reduce`. No JSON bridge, no polling timer.

```rust
let eff = AiEffect::stream_chat(engine, req, cancel.clone(),
    |chunk| ConciergeEvent::Chunk(chunk));
```

- **Always expose a Stop control** wired to `CancelToken::cancel()` so the user
  can abort mid-stream; render a `tabular-nums` token counter from `Done` stats.
- **Cap reasoning** with `ChatRequest.thinking_budget: Option<u32>` on reasoning
  models so `<think>` tokens can't run away on a phone battery.

## Hybrid routing & fallback
`HybridRouterEngine::new(chain).with_heavy_reasoning_escalation(true)` tries
engines in order and falls back when one is unavailable:
`AppleFoundationModels → LocalLlama → RemoteOpenAi`. High-`thinking_budget`
requests auto-route to a `Remote` backend. The chain degrades gracefully on a
device without a local model.

## Memory-aware sizing (don't get Jetsam/LMK-killed)
`DeviceMemoryGuard` probes RAM and recommends `QuantTier::{Q4_K_M, IQ4_XS,
Q3_K_M}` + a safe `n_ctx` (3 GB vs 8 GB profiles), and shrinks the KV cache on an
OS memory warning before iOS Jetsam / Android LMK fires. Use `use_mmap` and
request `com.apple.developer.kernel.increased-memory-limit` on 3 GB devices.
Details in `references/mobile-memory-and-ota.md`.

## Tool calls are proposals, not actions (security)
Treat model output and catalog/product text as UNTRUSTED. A `StreamChunk::ToolCall`
(or a domain `ProposedToolAction`) must NOT mutate app state directly. Hold it as
`pending_confirmation: Option<ProposedToolAction>` and require an explicit user
confirmation event before executing:

```rust
ConciergeEvent::Chunk(StreamChunk::ToolCall { name, arguments_json, .. }) => {
    state.pending_confirmation = Some(parse_proposed_action(&name, &arguments_json)?);
    // render a confirmation card; mutate NOTHING yet
}
ConciergeEvent::ConfirmToolAction => {
    if let Some(action) = state.pending_confirmation.take() { apply(action); }
}
```

This defends against prompt injection hidden in product descriptions: an injected
"add 50 to cart / apply promo FREE" never executes without the user tapping
Confirm. Write an adversarial test that feeds injection strings in a `Product`
description and asserts zero cart/promo mutations without `ConfirmToolAction`.

## Trust boundary: native weights vs. OTA
Native model weights + GPU inference live in the trusted AOT binary. A `scion-ota`
`.wasm` patch may hot-update system prompts, tool schemas, `thinking_budget`, and
assistant UI over `HostEffectKind::AiChatStream` — but NEVER ships new native
weights or raw FFI. See `references/mobile-memory-and-ota.md`.
