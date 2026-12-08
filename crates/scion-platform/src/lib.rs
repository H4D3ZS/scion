//! Unified cross-platform entry, secure storage, clipboard, haptics, and lifecycle traits.
//!
//! All user-facing platform abstractions are 100% Safe Rust (`#![forbid(unsafe_code)]`).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use scion_core::Viewport;

/// Haptic feedback intensity levels supported by iOS `UIImpactFeedbackGenerator` and
/// Android `HapticFeedbackConstants`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HapticStyle {
    /// Subtle tap confirmation.
    Light,
    /// Standard action feedback.
    Medium,
    /// Strong confirmation or destructive action feedback.
    Heavy,
    /// Selection tick feedback.
    Selection,
}

/// Application lifecycle events delivered by iOS `UISceneDelegate` or Android `ScionActivity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LifecycleEvent {
    /// App entered the foreground and became interactive.
    Foreground,
    /// App moved to the background.
    Background,
    /// OS viewport, safe-area insets, dark mode, font scale, or IME keyboard changed.
    ViewportChanged(Viewport),
    /// System requested releasing non-essential caches.
    MemoryWarning,
}

/// Cross-platform encrypted key-value store backed by iOS Keychain (`Security.framework`)
/// and Android KeyStore / `EncryptedSharedPreferences`.
pub trait SecureStorage {
    /// Error type returned by the platform keystore backend.
    type Error;

    /// Stores `value` encrypted under `key`.
    fn set(&mut self, key: &str, value: &[u8]) -> Result<(), Self::Error>;

    /// Reads the decrypted bytes stored under `key`, or `Ok(None)` if absent.
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Removes `key` from secure storage.
    fn delete(&mut self, key: &str) -> Result<(), Self::Error>;
}

/// Cross-platform system clipboard interface.
pub trait Clipboard {
    /// Copies UTF-8 text to the OS pasteboard.
    fn set_text(&mut self, text: &str);

    /// Reads UTF-8 text from the OS pasteboard, if available.
    fn get_text(&self) -> Option<String>;
}

/// Cross-platform tactile haptic feedback interface.
pub trait Haptics {
    /// Triggers a single platform haptic impulse.
    fn impact(&mut self, style: HapticStyle);
}
