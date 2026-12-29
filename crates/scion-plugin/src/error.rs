//! Typed error shared by every catalog plugin.

use scion_platform::PlatformError;
use scion_platform::plugin_bridge::{NativeFailure, Outcome};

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
    /// The bridge to the native half says how the call ended: unsupported, blocked, never sent, or sent
    /// and never answered.
    NotPassed(NativeFailure),
}

impl PluginError {
    /// Whether the offline queue keeps an event for a later attempt (network loss, throttling, 5xx).
    ///
    /// The queue delivers at least once, and what it holds are events that may arrive twice. This is
    /// not a rule for a caller: after a 504 the service may have done what was asked, and the same
    /// request again does it a second time. A caller asks [`Self::outcome`].
    #[cfg(any(feature = "sqlite", test))]
    pub(crate) fn is_transient(&self) -> bool {
        match self {
            Self::Platform(PlatformError::Unavailable(_) | PlatformError::System(_)) => true,
            Self::Http { status, .. } => matches!(status, 408 | 429 | 500..=599),
            _ => false,
        }
    }

    /// Which of the ways not to pass this is. An error type that wraps "anything printable" loses it,
    /// so ask before converting: what is [`Outcome::Inconclusive`] may have taken effect.
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::NotPassed(failure) => failure.outcome,
            Self::Platform(PlatformError::PermissionDenied(_)) => Outcome::Blocked,
            Self::Platform(PlatformError::Cancelled) => Outcome::NotExecuted,
            // The transports use it for a lost connection and the sensors for missing hardware, and only
            // one of the two may have reached somebody.
            Self::Platform(PlatformError::Unavailable(_)) => Outcome::Inconclusive,
            Self::Platform(PlatformError::System(_)) | Self::Storage(_) | Self::Native { .. } => Outcome::Failed,
            Self::MissingCredential(_) | Self::NotLinked(_) => Outcome::Blocked,
            Self::Configuration(_) => Outcome::NotExecuted,
            // The service took the request and what it made of it was lost on the way.
            Self::Http { status: 408 | 502 | 504, .. } | Self::Decode(_) => Outcome::Inconclusive,
            Self::Http { .. } => Outcome::Failed,
        }
    }
}

impl PluginError {
    /// What happened, for a log or a message.
    ///
    /// `PluginError` is not `Display`, as [`NativeFailure`] is not, and for the same reason: an error type
    /// that takes "anything printable" would take this one with `?` and keep the text alone. A payment
    /// whose answer was lost would arrive as one that failed, and one that failed may be sent again.
    /// `?` into [`scion_core::Failure`] keeps the state.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::Platform(e) => e.to_string(),
            Self::MissingCredential(key) => format!("secret '{key}' is not in secure storage"),
            Self::Configuration(msg) => format!("plugin configuration error: {msg}"),
            Self::Http { status, body } => format!("service returned HTTP {status}: {body}"),
            Self::Decode(msg) => format!("invalid response body: {msg}"),
            Self::Storage(msg) => format!("plugin storage error: {msg}"),
            Self::NotLinked(slug) => format!("plugin '{slug}' has no native adapter linked on this platform"),
            Self::Native { code, message } => format!("native plugin error {code}: {message}"),
            Self::NotPassed(failure) => failure.text(),
        }
    }
}

/// With the state it has: what was inconclusive stays so, and [`scion_core::Failure::may_retry`] is false
/// for it.
impl From<PluginError> for scion_core::Failure {
    fn from(error: PluginError) -> Self {
        let text = error.text();
        match error.outcome() {
            Outcome::Failed => Self::Failed(text),
            Outcome::Unsupported => Self::Unsupported(text),
            Outcome::NotExecuted => Self::NotExecuted(text),
            Outcome::Blocked => Self::Blocked(text),
            Outcome::Inconclusive => Self::Inconclusive(text),
        }
    }
}

impl From<NativeFailure> for PluginError {
    fn from(failure: NativeFailure) -> Self {
        Self::NotPassed(failure)
    }
}

impl From<PlatformError> for PluginError {
    fn from(error: PlatformError) -> Self {
        Self::Platform(error)
    }
}

#[cfg(test)]
mod tests {
    use scion_core::Failure;

    use super::*;

    fn through(error: PluginError) -> Result<(), Failure> {
        let answer: Result<(), PluginError> = Err(error);
        Ok(answer?)
    }

    /// A payment over HTTP whose answer was lost on the way is not one the service refused.
    #[test]
    fn an_error_keeps_its_state_through_a_question_mark() {
        let http = |status| PluginError::Http { status, body: String::new() };
        for lost in [http(504), http(502), http(408), PluginError::Decode("cut off".into())] {
            let failure = through(lost.clone()).unwrap_err();
            assert!(matches!(failure, Failure::Inconclusive(_)) && !failure.may_retry(), "{lost:?}: {failure:?}");
        }
        assert!(through(http(402)).unwrap_err().may_retry(), "a clear no");
        assert!(matches!(through(PluginError::NotLinked("pay".into())), Err(Failure::Blocked(_))));
        assert!(matches!(through(PluginError::MissingCredential("KEY".into())), Err(Failure::Blocked(_))));
        assert!(matches!(through(PluginError::Configuration("no url".into())), Err(Failure::NotExecuted(_))));
        let unsupported = NativeFailure::new(Outcome::Unsupported, "method_missing", "the adapter has no `pay`");
        let failure = through(unsupported.into()).unwrap_err();
        assert_eq!(failure, Failure::Unsupported("unsupported (method_missing): the adapter has no `pay`".into()));
    }

    /// The queue may try an event again after a 504. A caller is told that nobody knows what happened.
    #[test]
    fn what_the_queue_sends_again_is_not_what_a_caller_may_send_again() {
        let lost = PluginError::Http { status: 504, body: String::new() };
        assert!(lost.is_transient());
        assert_eq!(lost.outcome(), Outcome::Inconclusive);
        assert!(!Failure::from(lost).may_retry());
    }
}
