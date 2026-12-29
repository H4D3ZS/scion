//! Shared `wasm32-unknown-unknown` linear-memory ABI for Project Scion OTA patches (`scion-ota`)
//! and Browser Website View (`scion-web`).
//!
//! # Sandboxing Invariants
//! - Host imports are strictly limited to `host_measure_text`, `host_emit_effect`, `host_log`,
//!   `host_net` (the app's own OS network transport, via `scion_net::bridge`), and `host_storage`
//!   (files that the host keeps for this guest alone, via `scion_platform::storage::disk`).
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
pub mod measure;

pub use codec::{
    AbiError, CHANNEL_AI, GuestEvent, HostEffectKind, HostEffectRequest, decode_event_payload,
    decode_guest_event, decode_host_effect, decode_mutation_ops, decode_mutation_ops_capped,
    decode_viewport, encode_event_payload, encode_guest_event, encode_host_effect,
    encode_mutation_ops, encode_viewport,
};
pub use fingerprint::{NET_BRIDGE_TAGS, native_abi_fingerprint};
pub use guest::{GuestRuntime, HostAction, encode_host_actions};
pub use measure::{MEASURE_CONTROL, MEASURE_STYLED, control_measure, encode_measure, measure_for_guest};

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
/// Optional exported timer signal (`() -> u32`): `1` while the guest's clock has timers waiting, so
/// the host knows to call `scion_advance_clock` on its frames, and to stop once nothing waits.
pub const EXPORT_CLOCK_PENDING: &str = "scion_clock_pending";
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

/// Optional export: steps one displayed frame of motion and returns a packed `(ptr, len)`
/// `scion_core::motion_wire` batch, empty when nothing is animating (`(now_micros: u64) -> u64`).
///
/// Optional so a host can feature-detect it: a guest built before motion existed simply does not
/// export it and the host skips its frame loop, rather than the ABI version having to change.
pub const EXPORT_MOTION_FRAME: &str = "scion_motion_frame";
/// Optional export: consumes a `scion_core::motion_wire` gesture input batch
/// (`(ptr: u32, len: u32) -> u32`: 1 accepted, 0 malformed).
pub const EXPORT_MOTION_INPUT: &str = "scion_motion_input";
/// Optional export: the recognizers the host must attach, as a packed `(ptr, len)` bind list
/// (`() -> u64`).
pub const EXPORT_MOTION_BINDS: &str = "scion_motion_binds";
/// Optional export: mirrors the platform's reduced-motion preference (`(reduced: u32)`).
pub const EXPORT_SET_REDUCE_MOTION: &str = "scion_set_reduce_motion";
/// Optional export: plays the last flush's `scion_layout::motion` commands and returns what the
/// host has to do itself, as packed JSON (`() -> u64`, see [`guest::encode_host_actions`]).
pub const EXPORT_HOST_ACTIONS: &str = "scion_host_actions";
/// Optional export: a view the host was told to watch was pressed or let go
/// (`(node: u64, down: u32)`).
pub const EXPORT_PRESS: &str = "scion_press";
/// Optional export: answers a measurement the guest asked for
/// (`(node: u64, x: f32, y: f32, width: f32, height: f32) -> u64`, more packed actions).
pub const EXPORT_MEASURED: &str = "scion_measured";

/// Sandboxed host import measuring native text bounds (`(ptr, len, font_size, weight, max_width) -> u64`).
pub const IMPORT_MEASURE_TEXT: &str = "host_measure_text";
/// Sandboxed host import emitting a [`HostEffectRequest`] (`(ptr, len) -> i32`).
pub const IMPORT_EMIT_EFFECT: &str = "host_emit_effect";
/// Sandboxed host import emitting a structured diagnostic log (`(level, ptr, len)`).
pub const IMPORT_LOG: &str = "host_log";
/// Sandboxed host import running a `scion_net::bridge::Command` on the host app's network
/// transport (`(ptr, len) -> i32`: 0 accepted, -3 malformed, -4 network disabled for this guest).
pub const IMPORT_NET: &str = "host_net";
/// Sandboxed host import keeping the files of `scion::storage`, for a guest without a disk
/// (`(op, name_ptr, name_len, ptr, len) -> i32`): a `scion_platform::storage::disk::HostOp` on a name and one
/// buffer, which the host reads or fills in. It answers a length or one of the `HOST_*` numbers there, such as
/// -4 when it keeps nothing for this guest.
pub const IMPORT_STORAGE: &str = "host_storage";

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
