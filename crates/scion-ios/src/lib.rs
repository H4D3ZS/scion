//! `scion-ios` — Pure-Rust UIKit view mounter, `UIApplicationMain` bootstrap,
//! `UILabel::sizeThatFits` text measurement, and live OS observers via `objc2` / `objc2-ui-kit`.
//!
//! All `unsafe` Objective-C FFI calls are strictly quarantined inside this crate behind
//! generational [`scion_core::NodeId`] and [`scion_core::HandlerId`] handles.
//! On non-iOS hosts, platform-independent color, font-weight, Dynamic Type, frame-resolution,
//! and event-queue helpers compile cleanly for cross-platform unit testing.

#![warn(missing_docs)]

pub mod common;

#[cfg(target_os = "ios")]
pub mod app;
#[cfg(target_os = "ios")]
pub mod embed;
#[cfg(target_os = "ios")]
pub mod fonts;
#[cfg(target_os = "ios")]
pub mod measure;
#[cfg(target_os = "ios")]
pub mod mounter;
#[cfg(target_os = "ios")]
pub mod net;
#[cfg(target_os = "ios")]
pub mod observers;
#[cfg(target_os = "ios")]
pub(crate) mod rich;
#[cfg(target_os = "ios")]
pub(crate) mod images;
#[cfg(target_os = "ios")]
pub mod pacing;
#[cfg(all(target_os = "ios", any(debug_assertions, feature = "devtools")))]
pub(crate) mod devtools;
#[cfg(any(debug_assertions, feature = "devtools"))]
pub(crate) mod frame_probe;

#[cfg(target_os = "ios")]
pub use crate::app::run_ios_app;
pub use crate::common::{
    EventQueue, FrameResolver, PendingEvent, RgbaColor, content_size_category_to_font_scale,
    css_weight_to_uikit_weight, flush_frame_cycle, normalize_viewport, rgba_u32_to_components,
};
#[cfg(target_os = "ios")]
pub use crate::embed::register_platform_view;
#[cfg(target_os = "ios")]
pub use crate::fonts::FontRegistry;
#[cfg(target_os = "ios")]
pub use crate::measure::{CoreTextMeasurer, IosTextMeasurer};
#[cfg(target_os = "ios")]
pub use crate::mounter::{IosMounter, ScionActionTarget, ScionMetalView};
#[cfg(target_os = "ios")]
pub use crate::observers::ScionNotificationObserver;
