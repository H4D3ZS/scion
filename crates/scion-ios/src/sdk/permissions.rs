//! Native iOS permissions. `Notifications` is wired for real through `UserNotifications`; the
//! camera/microphone/photos/location permissions resolve to `NotDetermined` until their SDK
//! modules land in later waves (they require AVFoundation / Photos / CoreLocation, which the
//! strict feature gating keeps unlinked until then).

use scion_platform::sdk::permissions::{Permission, PermissionProvider, PermissionStatus};

/// The process permission backend on iOS.
pub struct IosPermissions;

impl PermissionProvider for IosPermissions {
    fn status(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Notifications => crate::sdk::notif::status(),
            _ => PermissionStatus::NotDetermined,
        }
    }

    fn request(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Notifications => crate::sdk::notif::request(),
            _ => PermissionStatus::NotDetermined,
        }
    }
}
