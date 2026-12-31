//! `scion-ios` — Pure-Rust UIKit view mounter, `UIApplicationMain` bootstrap,
//! `UILabel::sizeThatFits` text measurement, and live OS observers via `objc2` / `objc2-ui-kit`.
//!
//! All `unsafe` Objective-C FFI calls are strictly quarantined inside this crate behind
//! generational [`scion_core::NodeId`] and [`scion_core::HandlerId`] handles.
//! On non-iOS hosts, platform-independent color, font-weight, Dynamic Type, frame-resolution,
//! and event-queue helpers compile cleanly for cross-platform unit testing.

#![warn(missing_docs)]

// App Store guideline 2.5.2: the interpreted hotfix engine (`wasmi`, behind `ota` and
// `hot-reload`) is for debug builds only (`scion dev`, Scion Go, the Simulator). A release build
// that enables it is refused here, so a shipped app is pure ahead-of-time native Rust.
#[cfg(all(feature = "ota", not(debug_assertions)))]
compile_error!(
    "the `ota` / `hot-reload` features (the wasmi interpreter) are debug-only: release builds ship pure AOT native Rust (App Store guideline 2.5.2). Drop the feature for `--release`."
);

pub mod choices;
pub mod common;
pub mod edges;
pub mod glass;
pub mod hook_bus;
pub mod image_requests;
pub mod picture_cache;
pub mod native;
pub mod navigation;
pub mod paging;
pub mod spoken;
#[cfg(all(
    target_os = "ios",
    any(
        feature = "sdk-permissions",
        feature = "sdk-notifications",
        feature = "sdk-app-group",
        feature = "sdk-transfers",
        feature = "sdk-haptics",
        feature = "sdk-filesystem",
        feature = "sdk-clipboard",
        feature = "sdk-device",
        feature = "sdk-network",
        feature = "sdk-biometrics",
        feature = "sdk-location",
        feature = "sdk-share",
        feature = "sdk-system-ui",
        feature = "sdk-document-picker",
        feature = "sdk-camera",
        feature = "sdk-photos",
        feature = "sdk-media-library",
        feature = "sdk-audio",
        feature = "sdk-video",
        feature = "sdk-browser",
        feature = "voice"
    )
))]
pub mod sdk;

#[cfg(target_os = "ios")]
pub mod app;
#[cfg(all(target_os = "ios", feature = "background"))]
pub(crate) mod background;
#[cfg(target_os = "ios")]
pub mod brownfield;
#[cfg(target_os = "ios")]
mod restoration;
#[cfg(target_os = "ios")]
mod region;
#[cfg(target_os = "ios")]
pub mod secure_storage;
#[cfg(target_os = "ios")]
pub mod embed;
#[cfg(target_os = "ios")]
pub mod fonts;
#[cfg(target_os = "ios")]
pub(crate) mod launch;
// `scion dev --device mac`: a debug build for Mac Catalyst, and never one for a phone.
#[cfg(scion_mac)]
pub(crate) mod mac;
#[cfg(scion_capture)]
pub use app::capture;
#[cfg(target_os = "ios")]
pub mod measure;
#[cfg(target_os = "ios")]
pub mod mounter;
#[cfg(target_os = "ios")]
pub mod net;
#[cfg(target_os = "ios")]
pub mod observers;
#[cfg(all(target_os = "ios", any(feature = "sdk-browser", feature = "voice")))]
pub mod platform_bridges;
#[cfg(target_os = "ios")]
pub(crate) mod rich;
#[cfg(target_os = "ios")]
pub(crate) mod text_layout;
#[cfg(target_os = "ios")]
pub(crate) mod images;
#[cfg(target_os = "ios")]
pub mod pacing;
#[cfg(all(target_os = "ios", any(debug_assertions, feature = "devtools")))]
pub(crate) mod devtools;
#[cfg(all(target_os = "ios", any(debug_assertions, feature = "devtools", feature = "motion-acceptance")))]
pub(crate) mod footprint;
#[cfg(any(debug_assertions, feature = "devtools"))]
pub(crate) mod frame_probe;

#[cfg(target_os = "ios")]
pub use crate::app::run_ios_app;
pub use crate::common::{
    EventQueue, FrameResolver, IosA11yContainer, IosA11yNode, PendingEvent, RgbaColor,
    content_size_category_to_font_scale, css_weight_to_uikit_weight, flush_frame_cycle,
    normalize_viewport, rgba_u32_to_components,
};
#[cfg(target_os = "ios")]
pub use crate::embed::{
    PlatformViewCreate, PlatformViewHandlers, PlatformViewUnmount, PlatformViewUpdate, register_platform_view,
    register_platform_view_with,
};
#[cfg(target_os = "ios")]
pub use crate::fonts::FontRegistry;
#[cfg(target_os = "ios")]
pub use crate::measure::{CoreTextMeasurer, IosTextMeasurer};
#[cfg(target_os = "ios")]
pub use crate::mounter::{IosMounter, ScionActionTarget, ScionMetalView};
#[cfg(target_os = "ios")]
pub use crate::observers::ScionNotificationObserver;
