//! Shared `wasm32-unknown-unknown` linear-memory ABI for Project Scion OTA patches (`scion-ota`)
//! and Browser Website View (`scion-web`).
//!
//! # Sandboxing Invariants
//! - Host imports are strictly limited to `host_measure_text`, `host_emit_effect`, `host_log`, and
//!   `host_net` (the app's own OS network transport, via `scion_net::bridge`).
//! - NO raw `objc2`, NO `JNIEnv`, and NO `.with_native_view` escape hatch is exposed across the
//!   Wasm boundary.
//! - Binary encoding/decoding (`codec`) and `native_abi_fingerprint()` are 100% Safe Rust.
//! - Raw Wasm linear-memory `extern "C"` exports/imports are quarantined strictly inside
//!   [`guest`] under `#[cfg(all(target_arch = "wasm32", feature = "guest-exports"))]`.

#![warn(missing_docs)]
#![cfg_attr(not(all(target_arch = "wasm32", feature = "guest-exports")), forbid(unsafe_code))]

pub mod codec;
pub mod fingerprint;
pub mod guest;

pub use codec::{
    AbiError, CHANNEL_AI, GuestEvent, HostEffectKind, HostEffectRequest, decode_event_payload,
    decode_guest_event, decode_host_effect, decode_mutation_ops, decode_mutation_ops_capped,
    decode_viewport, encode_event_payload, encode_guest_event, encode_host_effect,
    encode_mutation_ops, encode_viewport,
};
pub use fingerprint::native_abi_fingerprint;
pub use guest::GuestRuntime;

/// Current binary wire protocol version shared between host and `wasm32-unknown-unknown` guests.
pub const ABI_VERSION: u32 = 2;

/// WebAssembly import module name providing strictly sandboxed Scion host functions.
pub const HOST_MODULE: &str = "scion_host";

/// Exported guest function returning [`ABI_VERSION`].
pub const EXPORT_ABI_VERSION: &str = "scion_abi_version";
/// Exported guest linear-memory allocator (`(len: u32) -> u32`).
pub const EXPORT_ALLOC: &str = "scion_alloc";
/// Exported guest linear-memory deallocator (`(ptr: u32, len: u32)`).
pub const EXPORT_FREE: &str = "scion_free";
/// Exported guest initializer (`(vp_ptr: u32, vp_len: u32) -> u64`).
pub const EXPORT_INIT: &str = "scion_init";
/// Exported guest event dispatcher (`(ptr: u32, len: u32) -> u64`).
pub const EXPORT_DISPATCH_EVENT: &str = "scion_dispatch_event";
/// Exported guest deterministic clock advancement (`(ms: u64) -> u64`).
pub const EXPORT_ADVANCE_CLOCK: &str = "scion_advance_clock";
/// Exported guest viewport update handler (`(ptr: u32, vp_len: u32) -> u64`).
pub const EXPORT_ON_VIEWPORT: &str = "scion_on_viewport";
/// Optional exported guest lifecycle handler (`(code: u32) -> u64`, see
/// [`scion_core::LifecycleEvent::code`]).
pub const EXPORT_ON_LIFECYCLE: &str = "scion_on_lifecycle";

/// Optional exported guest network delivery (`(ptr: u32, len: u32) -> u64`): routes a
/// `scion_net::bridge::Delivery` batch to the guest's pending requests, flushes, and returns the
/// encoded diff.
pub const EXPORT_NET_DELIVER: &str = "scion_net_deliver";

/// Optional debug-only export: the running guest's hot-reload snapshot (`() -> u64` packed bytes).
pub const EXPORT_HOT_SNAPSHOT: &str = "scion_hot_snapshot";
/// Optional debug-only export: hands a snapshot to a fresh guest before `scion_init`
/// (`(ptr: u32, len: u32) -> u32`).
pub const EXPORT_HOT_PREPARE: &str = "scion_hot_prepare";
/// Optional debug-only export: the last `scion_init`'s rehydrate report (`() -> u64`).
pub const EXPORT_HOT_REPORT: &str = "scion_hot_report";
/// Optional debug-only export: patches design tokens and rebuilds in place
/// (`(ptr: u32, len: u32) -> u64` encoded diff).
pub const EXPORT_HOT_TOKENS: &str = "scion_hot_tokens";

/// Sandboxed host import measuring native text bounds (`(ptr, len, font_size, weight, max_width) -> u64`).
pub const IMPORT_MEASURE_TEXT: &str = "host_measure_text";
/// Sandboxed host import emitting a [`HostEffectRequest`] (`(ptr, len) -> i32`).
pub const IMPORT_EMIT_EFFECT: &str = "host_emit_effect";
/// Sandboxed host import emitting a structured diagnostic log (`(level, ptr, len)`).
pub const IMPORT_LOG: &str = "host_log";
/// Sandboxed host import running a `scion_net::bridge::Command` on the host app's network
/// transport (`(ptr, len) -> i32`: 0 accepted, -3 malformed, -4 network disabled for this guest).
pub const IMPORT_NET: &str = "host_net";

/// Packs a `(ptr, len)` pair into a single `u64` Wasm return value (`ptr << 32 | len`).
#[inline]
pub const fn pack_ptr_len(ptr: u32, len: u32) -> u64 {
    ((ptr as u64) << 32) | (len as u64)
}

/// Unpacks a `u64` Wasm return value into `(ptr, len)`.
#[inline]
pub const fn unpack_ptr_len(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, packed as u32)
}

/// Packs two `f32` layout dimensions `(width, height)` into a single `u64` Wasm return value.
#[inline]
pub const fn pack_size_f32(width: f32, height: f32) -> u64 {
    ((width.to_bits() as u64) << 32) | (height.to_bits() as u64)
}

/// Unpacks a `u64` Wasm return value into `(width, height)` `f32` dimensions.
#[inline]
pub const fn unpack_size_f32(packed: u64) -> (f32, f32) {
    (
        f32::from_bits((packed >> 32) as u32),
        f32::from_bits(packed as u32),
    )
}
