//! In-app browser bridge (`sdk-browser`): opens a link through the runner's `ScionHost`.
//!
//! Voice dictation has no Android backend: `scion_platform::speech` reports it unavailable.

use scion_platform::PlatformError;
use scion_platform::browser::{BrowserOptions, InAppBrowser};

/// Installs the browser bridge with `scion-platform`.
pub fn install_android_bridges() {
    scion_platform::browser::install(AndroidBrowser);
}

/// Opens links in the device's browser (`Intent.ACTION_VIEW`).
struct AndroidBrowser;

impl InAppBrowser for AndroidBrowser {
    fn open(&self, url: &str, _options: BrowserOptions) -> Result<(), PlatformError> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(PlatformError::System(format!("unsupported URL '{url}'")));
        }
        let opened = crate::sdk::with_host(|env, host| {
            let url = env.new_string(url)?;
            env.call_method(
                host,
                jni::jni_str!("scionOpenUrl"),
                jni::jni_sig!("(Ljava/lang/String;)Z"),
                &[jni::objects::JValue::Object(url.as_ref())],
            )?
            .z()
        });
        if opened == Some(true) {
            Ok(())
        } else {
            Err(PlatformError::Unavailable(format!(
                "no app could open '{url}'"
            )))
        }
    }
}
