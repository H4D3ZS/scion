# Models on the device, and OTA (Scion AI Patterns reference)

**Scion cannot run a model on the device yet.** `AppleFoundationModelsEngine` and `LlamaEngine` report
`Unsupported`. This page says what exists for that day, so that nobody builds on more than that.

## Choosing a size: `DeviceMemoryGuard`
It reads nothing itself. Give it the device's memory in bytes:

```rust
let guard = DeviceMemoryGuard::new(DeviceMemoryProfile::new(total_bytes, available_bytes));
let (quant, context) = (guard.recommend_quant(), guard.recommend_n_ctx());
```

| Available memory | `recommend_quant()` | `recommend_n_ctx()` |
|---|---|---|
| under 1.5 GiB | `Q3_K_M` | 1024 |
| under 3 GiB | `IQ4_XS` | 2048 |
| under 6 GiB | `Q4_K_M` | 4096 |
| more | `Q4_K_M` | 8192 |

These are rules of thumb. They were not measured with a model on a phone. `kv_ctx_after_memory_warning(n)`
halves a context, to 512 at the least; the app has to call it, nothing in Scion listens for the warning.

## Keeping a model file: `ModelManager`
`ModelManager::new(dir).install_bytes(name, &bytes, sha256)` checks the SHA-256 and only then renames the file
into place. It does not download: the app fetches the bytes, holds them in memory, and shows the progress.
`partial_len(name)` tells how much of a `.part` file is there.

## OTA trust boundary
This applies to debug builds and development hosts. Release builds hold no `wasmi`
(SCION016 refuses it on iOS and Android), so a store app changes only through a store update.

A `scion-ota` `.wasm` patch is UNTRUSTED code in the `wasmi` interpreter. It may change prompts, tool schemas
(`ToolSpec`) and the assistant's screens. It may NOT ship model weights, call `objc2`, `JNIEnv` or
`.with_native_view`, or add native capabilities or permissions.

`HostEffectKind::AiChatStream` and `AiEmbed` are the wire format in which a guest asks its host for an answer.
No host in Scion answers them yet: an app that sends one has to handle it.

`OtaLimits` (`fuel_per_dispatch`, `memory_pages`, `max_ops_per_frame`) caps the interpreter; on exhaustion the
host falls back to native AOT. A patch is accepted only if it is signed for this app, channel, native version
and ABI, has not expired, and is newer than the native app and every patch seen.
