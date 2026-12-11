//! `scion::sdk::clipboard` — system clipboard text access (iOS `UIPasteboard`, Android
//! `ClipboardManager`). The host installs a native provider at boot; a debug host gets a shared
//! in-memory clipboard so tests and `scion verify` behave like a device.

use std::sync::{Mutex, OnceLock, PoisonError};

/// The native clipboard backend.
pub trait ClipboardProvider: Send + Sync {
    /// Current clipboard text, if any.
    fn get_string(&self) -> Option<String>;
    /// Replaces the clipboard text.
    fn set_string(&self, text: &str);
    /// Clears the clipboard.
    fn clear(&self);
}

type Provider = Box<dyn ClipboardProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the native clipboard backend (host only).
pub fn install(provider: impl ClipboardProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

#[cfg(debug_assertions)]
fn debug_clipboard() -> &'static Mutex<Option<String>> {
    static CLIP: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    CLIP.get_or_init(|| Mutex::new(None))
}

/// Reads clipboard text.
#[must_use]
pub fn get_string() -> Option<String> {
    if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        return p.get_string();
    }
    #[cfg(debug_assertions)]
    {
        return debug_clipboard().lock().unwrap_or_else(PoisonError::into_inner).clone();
    }
    #[cfg(not(debug_assertions))]
    None
}

/// Writes clipboard text.
pub fn set_string(text: &str) {
    if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        p.set_string(text);
        return;
    }
    #[cfg(debug_assertions)]
    {
        *debug_clipboard().lock().unwrap_or_else(PoisonError::into_inner) = Some(text.to_string());
    }
}

/// Whether the clipboard holds text.
#[must_use]
pub fn has_string() -> bool {
    get_string().is_some_and(|s| !s.is_empty())
}

/// Clears the clipboard.
pub fn clear() {
    if let Some(p) = registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        p.clear();
        return;
    }
    #[cfg(debug_assertions)]
    {
        *debug_clipboard().lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    #[test]
    fn debug_clipboard_round_trips() {
        clear();
        assert!(!has_string());
        set_string("copied text");
        assert_eq!(get_string().as_deref(), Some("copied text"));
        assert!(has_string());
        clear();
        assert_eq!(get_string(), None);
    }
}
