//! `scion::sdk::share` — the system share sheet (iOS `UIActivityViewController`, Android
//! `Intent.ACTION_SEND` via a chooser).

use std::sync::{Mutex, OnceLock, PoisonError};

use crate::PlatformError;

/// The native share backend.
pub trait ShareProvider: Send + Sync {
    /// Shares plain text.
    fn share_text(&self, text: &str, title: &str) -> Result<(), PlatformError>;
    /// Shares a URL.
    fn share_url(&self, url: &str, title: &str) -> Result<(), PlatformError>;
    /// Shares a file at `path` with the given MIME type.
    fn share_file(&self, path: &str, mime_type: &str, title: &str) -> Result<(), PlatformError>;
}

type Provider = Box<dyn ShareProvider>;

fn registry() -> &'static Mutex<Option<Provider>> {
    static PROVIDER: OnceLock<Mutex<Option<Provider>>> = OnceLock::new();
    PROVIDER.get_or_init(|| Mutex::new(None))
}

/// Installs the native share backend (host only).
pub fn install(provider: impl ShareProvider + 'static) {
    *registry().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(provider));
}

fn unavailable() -> PlatformError {
    PlatformError::Unavailable("no share backend installed".to_string())
}

/// Presents the share sheet for plain text.
///
/// # Errors
/// When no backend is installed or presentation fails.
pub fn share_text(text: &str, title: &str) -> Result<(), PlatformError> {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.share_text(text, title),
        None => Err(unavailable()),
    }
}

/// Presents the share sheet for a URL.
///
/// # Errors
/// When no backend is installed or presentation fails.
pub fn share_url(url: &str, title: &str) -> Result<(), PlatformError> {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.share_url(url, title),
        None => Err(unavailable()),
    }
}

/// Presents the share sheet for a file of the app. On Android the app that the user chooses may read it for a week, so it has
/// to stay where it is.
///
/// # Errors
/// When there is no such file, when no backend is installed, or when presentation fails.
pub fn share_file(path: &str, mime_type: &str, title: &str) -> Result<(), PlatformError> {
    match registry().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some(p) => p.share_file(path, mime_type, title),
        None => Err(unavailable()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_backend_is_unavailable() {
        assert!(matches!(share_text("hi", "t"), Err(PlatformError::Unavailable(_))));
        assert!(matches!(share_url("https://x", "t"), Err(PlatformError::Unavailable(_))));
    }
}
