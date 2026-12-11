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
#[cfg(feature = "sdk-push")]
pub mod push;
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

/// A coarse permission state shared by `permissions` and `push` (notification authorization).
#[cfg(any(feature = "sdk-permissions", feature = "sdk-push"))]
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
