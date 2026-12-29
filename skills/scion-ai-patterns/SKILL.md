---
name: scion-ai-patterns
description: Build AI features in Project Scion on a hosted or local-network model — LlmEngine + AiEffect::stream_chat + HybridRouterEngine, showing every way a request can end, CancelToken stop control, and confirmation-gated tool calls. States plainly that Scion has no on-device model yet. Read before wiring any LLM/AI feature.
---

# Scion AI Patterns

Read before wiring any LLM feature.

## What works today
| Engine | State |
|---|---|
| `RemoteOpenAiEngine` | Answers, from any server with the OpenAI chat protocol: `llama-server` on the LAN, or a cloud service |
| `AppleFoundationModelsEngine`, `LlamaEngine` | **Unsupported.** `capabilities().ready` is `Err(AiError::Unsupported(..))`, at once |

**Scion has no on-device model yet.** If the task asks for one, say so and offer a server; do not promise
that it works offline. What is there for later is in `references/mobile-memory-and-ota.md`.

A key in an app is a public key: anyone can take it out. Put a cloud service behind your own server, and give
the app a token of the signed-in user (`SecureStorage`).

## Engine abstraction
Program against `LlmEngine: Send + Sync`:
- `stream_chat(req, cancel, on_chunk) -> Result<CompletionStats, AiError>`
- `embed(&[&str]) -> Result<Vec<Vec<f32>>, AiError>`
- `capabilities() -> EngineCapabilities { context_window, accelerator, estimated_ram_bytes, ready }`

Use `MockLlmEngine` for tests/verify, and `.failing_with(why)` to see each failure on screen.

## Streaming into a Store
`AiEffect::stream_chat(engine, req, cancel, map_chunk) -> Effect<E>` runs the engine on a background thread
and feeds `StreamChunk::{ThinkingDelta, Token, ToolCall, Done, Failed}` into `Store<B>::reduce`.

```rust
ConciergeEvent::Ask(text) => {
    state.cancel.cancel();                       // the previous answer, if one is still coming
    state.cancel = CancelToken::new();
    state.turn += 1;
    let turn = state.turn;                       // a late chunk of an old turn is ignored below
    AiEffect::stream_chat(engine, request(&text), state.cancel.clone(),
        move |chunk| ConciergeEvent::Chunk(turn, chunk))
}
ConciergeEvent::Chunk(turn, chunk) if turn == state.turn => { /* Token, Done, Failed, .. */ }
```

- **Always expose a Stop control** wired to `CancelToken::cancel()`.
- Cap a long answer with `max_tokens`. `thinking_budget` steers the router; the remote protocol has no field for it.

## Every request ends: show how
The last chunk is `Done(stats)` or `Failed(why)`, never neither. A model that is silent for `silence_limit`
(60 s; `req.with_silence_limit(..)`) ends as `Inconclusive`.

| `AiError` | Means | Show |
|---|---|---|
| `Unsupported` | This device or this Scion cannot | Hide the feature |
| `Blocked` | No connection, or the key was refused | What to do about it |
| `Failed` | The model said no | "Try again" |
| `NotExecuted` | Cancelled before it was sent | Nothing |
| `Inconclusive` | No answer, or a cut-off one. It may have been charged | What came so far, and "Ask again". Never send it again by yourself |

## Several engines
`HybridRouterEngine::new(chain)` asks in order. It goes on to the next engine when one is not ready, or says no
before its first chunk. After a chunk, or after `Inconclusive`, it stops: the user decides.
`.with_heavy_reasoning_escalation(true)` starts requests with a high `thinking_budget` at the `Remote` engine.

## Tool calls are proposals, not actions (security)
The remote engine refuses a request with `tools` as `Unsupported`; ask for JSON in the answer until it can send
them. Either way, treat model output and catalog/product text as UNTRUSTED. A `StreamChunk::ToolCall` (or a
domain `ProposedToolAction`) must NOT mutate app state directly. Hold it as
`pending_confirmation: Option<ProposedToolAction>` and require an explicit user confirmation event:

```rust
StreamChunk::ToolCall { name, arguments_json, .. } => {
    state.pending_confirmation = parse_proposed_action(&name, &arguments_json);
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
