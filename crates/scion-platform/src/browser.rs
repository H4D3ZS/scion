//! Opens links in a dismissible in-app browser sheet on iOS (`SFSafariViewController`), so tapping
//! links in agent replies preserves the user's scroll position. Android opens the default browser.

use std::sync::{Mutex, OnceLock, PoisonError};

use crate::PlatformError;

/// How to present the in-app browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presentation {
    /// A modal sheet / card over the app (the default).
    #[default]
    Sheet,
    /// Full screen.
    FullScreen,
}

/// The dismiss button style (iOS `SFSafariViewController.dismissButtonStyle`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DismissButtonStyle {
    /// "Done" (default).
    #[default]
    Done,
    /// "Close".
    Close,
    /// "Cancel".
    Cancel,
}

/// Presentation options for an in-app browser sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrowserOptions {
    /// Prefer reader mode when available (`SFSafariViewControllerConfiguration.entersReaderIfAvailable`).
    pub prefers_reader: bool,
    /// Optional toolbar tint color (`0xRRGGBBAA`).
    pub accent_rgba: Option<u32>,
    /// What the button that closes the browser says.
    pub dismiss_button_style: DismissButtonStyle,
    /// Whether it covers the whole screen.
    pub presentation: Presentation,
}

/// Platform handler presenting a dismissible in-app browser sheet.
pub trait InAppBrowser: Send + Sync {
    /// Opens `url` (already validated as `http://` or `https://`).
    fn open(&self, url: &str, options: BrowserOptions) -> Result<(), PlatformError>;

    /// Dismisses the presented in-app browser, if the platform supports a programmatic dismiss.
    /// The default is a no-op, and Android keeps it: the page is in another app there.
    fn dismiss(&self) {}
}

static BROWSER_HANDLER: OnceLock<Mutex<Option<Box<dyn InAppBrowser>>>> = OnceLock::new();
#[cfg(debug_assertions)]
static DEBUG_OPENED_URLS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn handler() -> &'static Mutex<Option<Box<dyn InAppBrowser>>> {
    BROWSER_HANDLER.get_or_init(|| Mutex::new(None))
}

/// Installs the platform in-app browser backend (`scion-ios` installs `SFSafariViewController`,
/// `scion-android` opens the default browser).
pub fn install(browser: impl InAppBrowser + 'static) {
    *handler().lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(browser));
}

/// Validates and opens `url`: in a dismissible sheet on iOS, in the default browser on Android.
///
/// Only `http://` and `https://` URLs are permitted so untrusted Markdown links cannot trigger
/// arbitrary OS URI schemes.
pub fn open_in_app(url: &str, options: BrowserOptions) -> Result<(), PlatformError> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(PlatformError::System(format!(
            "in-app browser only accepts http:// or https:// URLs (got '{trimmed}')"
        )));
    }
    if let Some(h) = handler().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        return h.open(trimmed, options);
    }
    #[cfg(debug_assertions)]
    {
        DEBUG_OPENED_URLS
            .get_or_init(|| Mutex::new(Vec::new()))
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(trimmed.to_string());
        Ok(())
    }
    #[cfg(not(debug_assertions))]
    {
        Err(PlatformError::Unavailable(
            "no in-app browser backend installed by platform host".into(),
        ))
    }
}

/// Dismisses the presented in-app browser (best-effort; a no-op where unsupported or when
/// nothing is showing).
pub fn dismiss_in_app() {
    if let Some(h) = handler().lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        h.dismiss();
    }
}

/// Returns URLs opened via the debug host fallback (for deterministic unit/UI tests).
#[cfg(debug_assertions)]
#[must_use]
pub fn debug_opened_urls() -> Vec<String> {
    DEBUG_OPENED_URLS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_http_schemes_and_records_valid_links() {
        assert!(open_in_app("javascript:alert(1)", BrowserOptions::default()).is_err());
        assert!(open_in_app("file:///etc/passwd", BrowserOptions::default()).is_err());
        open_in_app("https://h4d3zs.github.io/scion/", BrowserOptions::default()).unwrap();
        assert!(debug_opened_urls().iter().any(|u| u == "https://h4d3zs.github.io/scion/"));
    }
}
