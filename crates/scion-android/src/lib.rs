//! `scion-android` — Batched 3-buffer packed-array JNI bridge and native Android view mounter.
//!
//! All `unsafe` JNI FFI calls are strictly quarantined inside `jni_bridge`, `background`, `logcat`, `measure`, `net`, `plugins` and `push` behind
//! `#[cfg(target_os = "android")]`. The packed-array wire protocol (`pack`), parent-relative
//! `FrameResolver`, and `flush_frame_batch` are 100% safe Rust and compile on all host targets
//! for deterministic unit testing.

#![warn(missing_docs)]

// App Store guideline 2.5.2: the interpreted hotfix engine (`wasmi`, behind `ota` and
// `hot-reload`) is for debug builds only (`scion dev`, Scion Go, the Simulator). A release build
// that enables it is refused here, so a shipped app is pure ahead-of-time native Rust.
#[cfg(all(feature = "ota", not(debug_assertions)))]
compile_error!(
    "the `ota` / `hot-reload` features (the wasmi interpreter) are debug-only: release builds ship pure AOT native Rust (App Store guideline 2.5.2). Drop the feature for `--release`."
);

pub mod cpu;
pub mod entry;
pub mod native;
pub mod pack;
pub mod picks;
pub mod wire;
/// The shared binary motion protocol. Android and the browser encode the identical buffer; see
/// [`scion_core::motion_wire`].
pub use scion_core::motion_wire;
pub mod hook_bus;
#[cfg(all(
    target_os = "android",
    any(
        feature = "sdk-permissions",
        feature = "sdk-notifications",
        feature = "sdk-haptics",
        feature = "sdk-filesystem",
        feature = "sdk-clipboard",
        feature = "sdk-device",
        feature = "sdk-network",
        feature = "sdk-biometrics",
        feature = "sdk-location",
        feature = "sdk-share",
        feature = "sdk-browser",
        feature = "sdk-system-ui",
        feature = "sdk-document-picker",
        feature = "sdk-audio",
        feature = "sdk-media-library",
        feature = "sdk-photos",
        feature = "sdk-camera",
        feature = "sdk-video"
    )
))]
pub mod sdk;

#[cfg(all(target_os = "android", feature = "background"))]
mod background;
#[cfg(target_os = "android")]
mod process;
#[cfg(target_os = "android")]
mod region;
#[cfg(any(target_os = "android", test))]
mod attached;
#[cfg(all(target_os = "android", feature = "sdk-app-group"))]
mod shared;
#[cfg(all(target_os = "android", feature = "sdk-transfers"))]
mod transfers;
#[cfg(all(target_os = "android", feature = "sdk-notifications"))]
mod push;
#[cfg(any(all(target_os = "android", feature = "sdk-notifications"), test))]
mod shown;
#[cfg(target_os = "android")]
pub mod jni_bridge;
#[cfg(target_os = "android")]
mod logcat;
#[cfg(target_os = "android")]
pub mod secure_storage;
#[cfg(target_os = "android")]
pub mod measure;
#[cfg(target_os = "android")]
pub mod plugins;
#[cfg(target_os = "android")]
pub mod net;
#[cfg(all(target_os = "android", feature = "sdk-browser"))]
pub mod platform_bridges;

#[cfg(target_os = "android")]
pub use crate::jni_bridge::{
    LoadingVm, PlatformViewCreate, PlatformViewHandlers, PlatformViewUnmount, PlatformViewUpdate, on_load_register_app,
    register_android_app, register_platform_view, register_platform_view_with, register_screen,
};
#[cfg(target_os = "android")]
pub use crate::measure::AndroidTextMeasurer;
pub use crate::pack::{
    AndroidFramePacker, EventQueue, FrameResolver, HOST_TAGS, OP_ATTACH_CHILD, OP_BIND_EVENT, OP_CREATE_VIEW,
    OP_DESTROY_VIEW, OP_DETACH_CHILD, OP_SET_BACKGROUND, OP_SET_CONTENT_SIZE, OP_SET_FRAME,
    OP_SET_TAG, OP_SET_TEXT, OP_SET_TEXT_STYLE, OP_SET_VISIBILITY, PAN_BEGAN, PAN_CHANGED, PAN_ENDED,
    PackError, PackedBatch, PendingEvent, SWIPE_DOWN, SWIPE_LEFT, SWIPE_RIGHT, SWIPE_UP,
    StringInterner, WebPolicies, android_argb_to_rgba, code_to_event_kind, code_to_widget_kind,
    event_haptic, event_kind_to_code, flush_frame_batch, handler_id_from_i32_pair, handler_id_to_i32_pair,
    navigation_event_from_wire, normalize_viewport, pack_raw, pan_event_from_wire,
    rgba_to_android_argb, swipe_direction_from_code, swipe_direction_to_code,
    unpack_batch, unpack_entries, unpack_requests, unpack_tags, widget_kind_to_code,
};
