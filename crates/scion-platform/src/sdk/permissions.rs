//! `scion::sdk::permissions` — unified runtime permission status and requests.
//!
//! ```
//! use scion_platform::sdk::permissions::{self, Permission};
//! // On a desktop/test host with no backend installed, every permission reads NotDetermined.
//! let _ = permissions::status(Permission::Notifications);
//! ```

use std::sync::{Mutex, OnceLock, PoisonError};

pub use super::PermissionStatus;

/// A capability an app can hold at runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    /// Local and remote notifications.
    Notifications,
    /// Camera capture.
    Camera,
    /// Microphone capture.
    Microphone,
    /// Photo library access.
    Photos,
    /// Location while the app is in use.
    LocationWhenInUse,
    /// Location in the background as well.
    LocationAlways,
}

impl Permission {
    /// Stable lowercase identifier (for logs and the hook/dispatch tables).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Notifications => "notifications",
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Photos => "photos",
            Self::LocationWhenInUse => "location_when_in_use",
            Self::LocationAlways => "location_always",
        }
    }
}

/// The native backend for permission queries and requests. `scion-ios` / `scion-android` install
/// one at boot; a request may block until the OS prompt resolves.
pub trait PermissionProvider: Send + Sync {
    /// Current status without prompting.
    fn status(&self, permission: Permission) -> PermissionStatus;
    /// Prompts for `permission` if undetermined and returns the resulting status.
    fn request(&self, permission: Permission) -> PermissionStatus;
}

type Provider = Box<dyn PermissionProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the process permission backend (the platform host calls this at boot; apps do not).
pub fn install(provider: impl PermissionProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

/// Reads `permission`'s current status without prompting. Returns [`PermissionStatus::NotDetermined`]
/// when no backend is installed (desktop/test host).
#[must_use]
pub fn status(permission: Permission) -> PermissionStatus {
    // Location authorization is owned by the `location` module (and its CoreLocation /
    // LocationManager backend), consulted only when `sdk-location` is enabled.
    #[cfg(feature = "sdk-location")]
    if matches!(permission, Permission::LocationWhenInUse | Permission::LocationAlways) {
        return super::location::permission_status();
    }
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.status(permission),
        None => PermissionStatus::NotDetermined,
    }
}

/// Requests `permission`, prompting the user if undetermined. Returns the resulting status, or
/// [`PermissionStatus::NotDetermined`] when no backend is installed.
#[must_use]
pub fn request(permission: Permission) -> PermissionStatus {
    #[cfg(feature = "sdk-location")]
    if matches!(permission, Permission::LocationWhenInUse | Permission::LocationAlways) {
        let access = if matches!(permission, Permission::LocationAlways) {
            super::location::LocationAccess::Always
        } else {
            super::location::LocationAccess::WhenInUse
        };
        super::location::request_permission(access);
        return super::location::permission_status();
    }
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.request(permission),
        None => PermissionStatus::NotDetermined,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    // Serialize the tests that install into the shared process registry.
    static GUARD: StdMutex<()> = StdMutex::new(());

    struct FakeProvider;
    impl PermissionProvider for FakeProvider {
        fn status(&self, permission: Permission) -> PermissionStatus {
            match permission {
                Permission::Notifications => PermissionStatus::Granted,
                _ => PermissionStatus::NotDetermined,
            }
        }
        fn request(&self, _permission: Permission) -> PermissionStatus {
            PermissionStatus::Granted
        }
    }

    #[test]
    fn permission_names_are_stable() {
        assert_eq!(Permission::LocationWhenInUse.as_str(), "location_when_in_use");
        assert_eq!(Permission::Notifications.as_str(), "notifications");
    }

    #[test]
    fn installed_provider_is_consulted() {
        let _g = GUARD.lock().unwrap();
        install(FakeProvider);
        assert_eq!(status(Permission::Notifications), PermissionStatus::Granted);
        assert_eq!(request(Permission::Camera), PermissionStatus::Granted);
        // Reset so other tests see the no-backend default.
        *registry().lock().unwrap() = None;
        assert_eq!(status(Permission::Notifications), PermissionStatus::NotDetermined);
    }
}
