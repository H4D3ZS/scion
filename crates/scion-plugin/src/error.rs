//! Typed error shared by every catalog plugin.

use std::fmt;

use scion_platform::PlatformError;

/// Error returned by every generated plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    /// The operating system or HTTP transport failed.
    Platform(PlatformError),
    /// A required secret is absent from `SecureStorage`.
    MissingCredential(String),
    /// The caller supplied an unusable base URL, header or argument.
    Configuration(String),
    /// The service answered with a non-2xx status.
    Http {
        /// HTTP status code.
        status: u16,
        /// Response body, truncated to a loggable length.
        body: String,
    },
    /// The response body was not valid JSON.
    Decode(String),
    /// Secure storage or the offline queue failed.
    Storage(String),
    /// No native [`crate::PluginClient`] is registered for the plugin on this platform.
    NotLinked(String),
    /// The native adapter reported a failure.
    Native {
        /// Machine-readable adapter error code.
        code: String,
        /// Human-readable description.
        message: String,
    },
}

impl PluginError {
    /// `true` when retrying the same request later may succeed (network loss, throttling, 5xx).
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Platform(PlatformError::Unavailable(_) | PlatformError::System(_)) => true,
            Self::Http { status, .. } => matches!(status, 408 | 429 | 500..=599),
            _ => false,
        }
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Platform(e) => write!(f, "{e}"),
            Self::MissingCredential(key) => write!(f, "secret '{key}' is not in secure storage"),
            Self::Configuration(msg) => write!(f, "plugin configuration error: {msg}"),
            Self::Http { status, body } => write!(f, "service returned HTTP {status}: {body}"),
            Self::Decode(msg) => write!(f, "invalid response body: {msg}"),
            Self::Storage(msg) => write!(f, "plugin storage error: {msg}"),
            Self::NotLinked(slug) => {
                write!(f, "plugin '{slug}' has no native adapter linked on this platform")
            }
            Self::Native { code, message } => write!(f, "native plugin error {code}: {message}"),
        }
    }
}

impl std::error::Error for PluginError {}

impl From<PlatformError> for PluginError {
    fn from(error: PlatformError) -> Self {
        Self::Platform(error)
    }
}
