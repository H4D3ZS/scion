//! `scion::sdk::browser` — a dismissible in-app browser on iOS (`SFSafariViewController`), the
//! default browser on Android. A typed facade over the canonical [`crate::browser`] handler the
//! platform hosts already register. This module only re-shapes the options; it does not duplicate the
//! native presentation.

use crate::PlatformError;
use crate::browser::{self, BrowserOptions as CoreOptions};
pub use crate::browser::{DismissButtonStyle, Presentation};

/// Options for [`open`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrowserOptions {
    /// Toolbar tint color (`0xRRGGBBAA`).
    pub toolbar_color: Option<u32>,
    /// Dismiss button style (iOS).
    pub dismiss_button_style: DismissButtonStyle,
    /// Presentation style.
    pub presentation: Presentation,
    /// Prefer reader mode when available (iOS).
    pub prefers_reader: bool,
}

/// Opens `url` (http/https) in the dismissible in-app browser on iOS, or in the default browser on
/// Android, where the options have no effect.
///
/// # Errors
/// When the URL is not http(s), no browser handler is installed, or presentation fails.
pub fn open(url: &str, options: BrowserOptions) -> Result<(), PlatformError> {
    browser::open_in_app(
        url,
        CoreOptions {
            prefers_reader: options.prefers_reader,
            accent_rgba: options.toolbar_color,
            dismiss_button_style: options.dismiss_button_style,
            presentation: options.presentation,
        },
    )
}

/// Dismisses the in-app browser if one is showing.
///
/// On Android the page is in another app, so there is nothing to dismiss.
pub fn dismiss() {
    browser::dismiss_in_app();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_http_urls() {
        // No handler installed on host, but scheme validation happens first.
        assert!(open("ftp://example.com", BrowserOptions::default()).is_err());
    }
}
