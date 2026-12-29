//! `scion::sdk::system_ui` — status bar, orientation, keep-awake and screen brightness.

use std::sync::{Mutex, OnceLock, PoisonError};

/// Status bar appearance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatusBarStyle {
    /// Content tint.
    pub content: StatusBarContent,
    /// Hide the status bar entirely.
    pub hidden: bool,
}

/// Status bar content tint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusBarContent {
    /// Legible on the app: light on a dark one, dark on a light one, whatever the system is.
    #[default]
    Default,
    /// Light (white) icons, for dark backgrounds.
    LightContent,
    /// Dark (black) icons, for light backgrounds.
    DarkContent,
}

/// Allowed screen orientations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OrientationLock {
    /// Portrait only.
    Portrait,
    /// Landscape only.
    Landscape,
    /// Any supported orientation.
    #[default]
    All,
}

/// The native system-UI backend.
pub trait SystemUiProvider: Send + Sync {
    /// Sets status bar style / visibility.
    fn set_status_bar(&self, style: StatusBarStyle);
    /// Locks the allowed orientation.
    fn set_orientation(&self, lock: OrientationLock);
    /// Keeps the screen awake (disables the idle timer) when `true`.
    fn set_keep_awake(&self, keep_awake: bool);
    /// Current screen brightness in `0.0..=1.0` (negative when unknown).
    fn get_brightness(&self) -> f32;
    /// Sets screen brightness in `0.0..=1.0`; `None` resets to the system default.
    fn set_brightness(&self, brightness: Option<f32>);
}

type Provider = Box<dyn SystemUiProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the native system-UI backend (host only).
pub fn install(provider: impl SystemUiProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

fn with_provider(f: impl FnOnce(&dyn SystemUiProvider)) {
    if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_deref() {
        f(p);
    }
}

/// Sets the status bar style / visibility (no-op without a backend).
pub fn set_status_bar(style: StatusBarStyle) {
    with_provider(|p| p.set_status_bar(style));
}

/// Locks the allowed orientation (no-op without a backend).
pub fn set_orientation(lock: OrientationLock) {
    with_provider(|p| p.set_orientation(lock));
}

/// Keeps the screen awake while `true` (no-op without a backend).
pub fn set_keep_awake(keep_awake: bool) {
    with_provider(|p| p.set_keep_awake(keep_awake));
}

/// Reads screen brightness `0.0..=1.0`, or `-1.0` without a backend.
#[must_use]
pub fn get_brightness() -> f32 {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_deref() {
        Some(p) => p.get_brightness(),
        None => -1.0,
    }
}

/// Sets screen brightness `0.0..=1.0`; `None` resets to system default (it does nothing on iOS, or
/// without a backend).
pub fn set_brightness(brightness: Option<f32>) {
    let clamped = brightness.map(|b| b.clamp(0.0, 1.0));
    with_provider(|p| p.set_brightness(clamped));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_backend_is_safe() {
        set_status_bar(StatusBarStyle { content: StatusBarContent::LightContent, hidden: false });
        set_orientation(OrientationLock::Portrait);
        set_keep_awake(true);
        set_brightness(Some(2.0)); // clamped, no panic
        assert_eq!(get_brightness(), -1.0);
    }
}
