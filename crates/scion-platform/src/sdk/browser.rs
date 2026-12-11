//! `scion::sdk::browser` — a dismissible in-app browser, a typed facade over the canonical
//! [`crate::browser`] handler (iOS `SFSafariViewController`, Android Custom Tabs) the platform
//! hosts already register. This module only re-shapes the options; it does not duplicate the
//! native presentation.

use crate::PlatformError;
use crate::browser::{self, BrowserOptions as CoreOptions};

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

/// Opens `url` (http/https) in the dismissible in-app browser.
///
/// # Errors
/// When the URL is not http(s), no browser handler is installed, or presentation fails.
pub fn open(url: &str, options: BrowserOptions) -> Result<(), PlatformError> {
    browser::open_in_app(
        url,
        CoreOptions {
            prefers_reader: options.prefers_reader,
            accent_rgba: options.toolbar_color,
        },
    )
}

/// Dismisses the in-app browser if one is showing.
///
/// On iOS the sheet also dismisses via its own Done button; this is a best-effort programmatic
/// dismiss. A no-op when nothing is presented.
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
