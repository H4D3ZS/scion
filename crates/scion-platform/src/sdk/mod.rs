//! `scion::sdk::*` — the cross-platform surface of the native SDK suite.
//!
//! Each capability is a small, object-safe provider trait plus a process-wide registry (the same
//! install/open shape as [`crate::secure`]): the platform host (`scion-ios` / `scion-android`)
//! installs a real native backend at boot, and a debug desktop host gets a safe no-op/record
//! fallback so tests and `scion verify` never touch real hardware. Nothing here links an OS
//! framework — the native work lives in `scion-ios` / `scion-android` behind the matching
//! `sdk-*` Cargo feature, so a default build (features off) pulls in no optional framework.

#[cfg(feature = "sdk-haptics")]
pub mod haptics;
#[cfg(feature = "sdk-permissions")]
pub mod permissions;
#[cfg(feature = "sdk-notifications")]
pub mod push;
#[cfg(feature = "sdk-notifications")]
pub mod notifications;
#[cfg(feature = "sdk-background-push")]
pub mod background_push;
#[cfg(feature = "sdk-secure-store")]
pub mod secure_store;
#[cfg(feature = "sdk-filesystem")]
pub mod filesystem;
#[cfg(all(feature = "sdk-sqlite", not(target_arch = "wasm32")))]
pub mod sqlite;
#[cfg(feature = "sdk-clipboard")]
pub mod clipboard;
#[cfg(feature = "sdk-device")]
pub mod device;
#[cfg(feature = "sdk-network")]
pub mod network;
#[cfg(feature = "sdk-biometrics")]
pub mod biometrics;
#[cfg(feature = "sdk-location")]
pub mod location;
#[cfg(feature = "sdk-share")]
pub mod share;
#[cfg(feature = "sdk-browser")]
pub mod browser;
#[cfg(feature = "sdk-system-ui")]
pub mod system_ui;
#[cfg(feature = "sdk-document-picker")]
pub mod document_picker;
pub mod taken;
#[cfg(any(feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-document-picker"))]
mod asked;
#[cfg(feature = "sdk-camera")]
pub mod camera;
#[cfg(feature = "sdk-photos")]
pub mod photos;
#[cfg(feature = "sdk-media-library")]
pub mod media_library;
#[cfg(feature = "sdk-audio")]
pub mod audio;
#[cfg(feature = "sdk-video")]
pub mod video;
#[cfg(feature = "sdk-background-tasks")]
pub mod background_tasks;
#[cfg(feature = "sdk-app-group")]
pub mod app_group;
#[cfg(feature = "sdk-transfers")]
pub mod transfers;

/// The error type the asynchronous SDK operations (biometrics, location, document picking, camera,
/// photo picking, media-library saves, audio) return.
#[cfg(any(
    feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-document-picker",
    feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-media-library",
    feature = "sdk-audio", feature = "sdk-video"
))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SdkError {
    /// The capability or hardware is unavailable / not enrolled on this device.
    Unavailable(String),
    /// The user (or policy) denied the request.
    Denied(String),
    /// The user cancelled the native prompt.
    Cancelled,
    /// The operation failed for another reason.
    Failed(String),
}

#[cfg(any(
    feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-document-picker",
    feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-media-library",
    feature = "sdk-audio", feature = "sdk-video"
))]
impl std::fmt::Display for SdkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(m) => write!(f, "unavailable: {m}"),
            Self::Denied(m) => write!(f, "denied: {m}"),
            Self::Cancelled => write!(f, "cancelled"),
            Self::Failed(m) => write!(f, "failed: {m}"),
        }
    }
}

#[cfg(any(
    feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-document-picker",
    feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-media-library",
    feature = "sdk-audio", feature = "sdk-video"
))]
impl std::error::Error for SdkError {}

/// A coarse permission state shared by `permissions`, `push` and `location`.
#[cfg(any(feature = "sdk-permissions", feature = "sdk-notifications", feature = "sdk-location"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionStatus {
    /// The user granted the capability.
    Granted,
    /// The user explicitly denied the capability.
    Denied,
    /// The capability is unavailable to the user (parental controls, MDM, missing hardware).
    Restricted,
    /// The user has not been asked yet.
    NotDetermined,
}
