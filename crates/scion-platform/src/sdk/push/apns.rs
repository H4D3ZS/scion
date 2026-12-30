//! Which of Apple's push services an app belongs to, and what it means when it is refused. Nobody
//! writes the service down: it is read from the provisioning profile the app was signed with.

use scion_core::Failure;

/// Which of Apple's two push services issued a token. A server has to send to the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApnsEnvironment {
    /// `api.sandbox.push.apple.com`: builds signed for development, and the Simulator.
    Development,
    /// `api.push.apple.com`: the App Store, TestFlight and ad hoc distribution.
    Production,
}

impl ApnsEnvironment {
    /// The word Apple and a server's device table have for it.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::Production => "production",
        }
    }

    /// Host only: reads it from `embedded.mobileprovision`. An app from the store has none, because
    /// Apple takes it out, and belongs to production.
    ///
    /// # Errors
    /// [`Failure::Blocked`] when the profile does not allow push at all.
    #[doc(hidden)]
    pub fn of_profile(profile: Option<&[u8]>) -> Result<Self, Failure> {
        let Some(profile) = profile else { return Ok(Self::Production) };
        // The profile is a signed envelope around a plain property list.
        let text = String::from_utf8_lossy(profile);
        let value = text
            .split_once("<key>aps-environment</key>")
            .and_then(|(_, rest)| rest.split_once("<string>"))
            .and_then(|(gap, rest)| gap.trim().is_empty().then_some(rest))
            .and_then(|rest| rest.split_once("</string>"));
        match value.map(|(value, _)| value.trim()) {
            Some("development") => Ok(Self::Development),
            Some("production") => Ok(Self::Production),
            _ => Err(not_signed_for_push()),
        }
    }
}

fn not_signed_for_push() -> Failure {
    Failure::Blocked(
        "the app is not signed for push: its provisioning profile needs Push Notifications, and `[sdk] enabled` in \
         scion.toml needs \"push\". Local notifications work without"
            .to_owned(),
    )
}

/// Host only: whether a token would get here. iOS gives it to the app's delegate alone, and in an app that
/// embeds a Scion screen that is the `host`'s, which may or may not take it.
///
/// # Errors
/// [`Failure::Blocked`] with what the host app has to do.
#[doc(hidden)]
pub fn token_would_arrive(own_delegate: bool, host_takes_it: bool) -> Result<(), Failure> {
    if own_delegate || host_takes_it {
        return Ok(());
    }
    Err(Failure::Blocked(
        "the app that shows this screen gets the token and does not pass it on: it has to call \
         `scion_embed_forwards_tokens` once, and `scion_embed_device_token` and `scion_embed_registration_failed` from \
         its delegate"
            .to_owned(),
    ))
}

/// Host only: what iOS meant when it refused to register the app.
#[doc(hidden)]
#[must_use]
pub fn registration_failure(domain: &str, code: i64, text: &str) -> Failure {
    match (domain, code) {
        // "no valid aps-environment entitlement string found for application"
        ("NSCocoaErrorDomain", 3000) => not_signed_for_push(),
        ("NSCocoaErrorDomain", 3010) => Failure::Unsupported("this Simulator gets no token from Apple".to_owned()),
        _ => Failure::Failed(format!("Apple gave no token: {text} ({domain} {code})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_is_the_one_in_the_profile() {
        let profile = |entry: &str| {
            let mut bytes = vec![0x30, 0x82, 0xff, 0x00];
            bytes.extend(format!("<plist><dict><key>Entitlements</key><dict>{entry}</dict></dict></plist>").bytes());
            bytes.extend([0xfe, 0xff]);
            bytes
        };
        let of = |entry: &str| ApnsEnvironment::of_profile(Some(&profile(entry)));
        assert_eq!(of("<key>aps-environment</key>\n\t<string>development</string>"), Ok(ApnsEnvironment::Development));
        assert_eq!(of("<key>aps-environment</key><string>production</string>"), Ok(ApnsEnvironment::Production));
        assert!(matches!(of("<key>get-task-allow</key><true/>"), Err(Failure::Blocked(_))));
        assert!(matches!(of("<key>aps-environment</key><true/><key>x</key><string>production</string>"), Err(Failure::Blocked(_))));
        assert_eq!(ApnsEnvironment::of_profile(None), Ok(ApnsEnvironment::Production), "from the App Store");
    }

    /// P9: an embedded screen waited for a token that the host app kept.
    #[test]
    fn a_host_that_keeps_the_token_is_named() {
        assert!(token_would_arrive(true, false).is_ok() && token_would_arrive(false, true).is_ok());
        let kept = token_would_arrive(false, false).unwrap_err();
        assert!(matches!(&kept, Failure::Blocked(why) if why.contains("scion_embed_device_token")), "{kept:?}");
    }

    #[test]
    fn a_missing_entitlement_is_blocked_and_a_bad_line_is_a_failure() {
        assert!(matches!(registration_failure("NSCocoaErrorDomain", 3000, "no valid"), Failure::Blocked(_)));
        assert!(matches!(registration_failure("NSCocoaErrorDomain", 3010, "simulator"), Failure::Unsupported(_)));
        let failure = registration_failure("NSURLErrorDomain", -1009, "offline");
        assert!(failure.may_retry() && failure.message().contains("offline"), "{failure:?}");
    }
}
