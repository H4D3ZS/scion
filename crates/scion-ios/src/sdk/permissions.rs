//! Native iOS permissions. `Notifications` is wired through `UserNotifications`; `Camera`,
//! `Microphone` and `Photos` route to their SDK modules' `AVCaptureDevice` / `PHPhotoLibrary`
//! authorization when the matching feature (`sdk-camera` / `sdk-audio` / `sdk-media-library`) is
//! enabled, and otherwise resolve to `NotDetermined` (their frameworks stay unlinked). `Location`
//! is owned by the `location` module (consulted in the portable layer under `sdk-location`).

use scion_platform::sdk::permissions::{Permission, PermissionProvider, PermissionStatus};

/// The process permission backend on iOS.
pub struct IosPermissions;

impl PermissionProvider for IosPermissions {
    fn status(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Notifications => crate::sdk::notif::status(),
            #[cfg(feature = "sdk-camera")]
            Permission::Camera => crate::sdk::camera::permission_status(),
            #[cfg(feature = "sdk-audio")]
            Permission::Microphone => crate::sdk::audio::permission_status(),
            #[cfg(feature = "sdk-media-library")]
            Permission::Photos => crate::sdk::media_library::permission_status(),
            _ => PermissionStatus::NotDetermined,
        }
    }

    fn request(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Notifications => crate::sdk::notif::request(),
            #[cfg(feature = "sdk-camera")]
            Permission::Camera => crate::sdk::camera::request_permission(),
            #[cfg(feature = "sdk-audio")]
            Permission::Microphone => crate::sdk::audio::request_permission(),
            #[cfg(feature = "sdk-media-library")]
            Permission::Photos => crate::sdk::media_library::request_permission(),
            _ => PermissionStatus::NotDetermined,
        }
    }
}
