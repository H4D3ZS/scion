//! `scion-android` — Batched 3-buffer packed-array JNI bridge and native Android view mounter.
//!
//! All `unsafe` JNI FFI calls are strictly quarantined inside `jni_bridge` and `measure` behind
//! `#[cfg(target_os = "android")]`. The packed-array wire protocol (`pack`), parent-relative
//! `FrameResolver`, and `flush_frame_batch` are 100% safe Rust and compile on all host targets
//! for deterministic unit testing.

#![warn(missing_docs)]

pub mod pack;

#[cfg(target_os = "android")]
pub mod jni_bridge;
#[cfg(target_os = "android")]
pub mod measure;

#[cfg(target_os = "android")]
pub use crate::jni_bridge::{on_load_register_app, register_android_app};
#[cfg(target_os = "android")]
pub use crate::measure::AndroidTextMeasurer;
pub use crate::pack::{
    AndroidFramePacker, EventQueue, FrameResolver, OP_ATTACH_CHILD, OP_BIND_EVENT, OP_CREATE_VIEW,
    OP_DESTROY_VIEW, OP_DETACH_CHILD, OP_SET_BACKGROUND, OP_SET_CONTENT_SIZE, OP_SET_FRAME,
    OP_SET_TEXT, OP_SET_TEXT_STYLE, OP_SET_VISIBILITY, PackError, PackedBatch, PendingEvent,
    android_argb_to_rgba, code_to_event_kind, code_to_widget_kind, event_kind_to_code,
    flush_frame_batch, handler_id_from_i32_pair, handler_id_to_i32_pair, normalize_viewport,
    pack_raw, rgba_to_android_argb, unpack_batch, widget_kind_to_code,
};
