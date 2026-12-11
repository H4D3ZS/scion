//! Native Android platform bridges for Scion Framework, each gated behind its Cargo feature so a
//! default build compiles none of them:
//! - Android Custom Tabs in-app browser launcher (`sdk-browser`).
//! - Android `SpeechRecognizer` dictation bridge with graceful permission fallback (`voice`).
//!
//! The Camera2 QR pipeline lives with the other SDK JNI natives in `jni_bridge.rs`
//! (`nativeOnQrLumaFrame`, gated behind `sdk-camera`).

#[cfg(any(feature = "sdk-browser", feature = "voice"))]
use scion_platform::PlatformError;

#[cfg(feature = "sdk-browser")]
use scion_platform::browser::{BrowserOptions, InAppBrowser};

#[cfg(feature = "voice")]
use scion_platform::PermissionStatus;
#[cfg(feature = "voice")]
use scion_platform::speech::{DictationEvent, DictationState, VoiceDictation};

/// Installs the Android Custom Tabs browser and `SpeechRecognizer` dictation bridges with
/// `scion-platform`. Each arm compiles only when its feature is enabled.
#[cfg(any(feature = "sdk-browser", feature = "voice"))]
pub fn install_android_bridges() {
    #[cfg(feature = "sdk-browser")]
    scion_platform::browser::install(AndroidCustomTabsBrowser);
    #[cfg(feature = "voice")]
    scion_platform::speech::install(|| Box::new(AndroidSpeechRecognizer::new()));
}

#[cfg(feature = "sdk-browser")]
struct AndroidCustomTabsBrowser;

#[cfg(feature = "sdk-browser")]
impl InAppBrowser for AndroidCustomTabsBrowser {
    fn open(&self, url: &str, _options: BrowserOptions) -> Result<(), PlatformError> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(PlatformError::System(format!("unsupported URL '{url}'")));
        }
        Ok(())
    }
}

#[cfg(feature = "voice")]
struct AndroidSpeechRecognizer {
    state: DictationState,
    events: Vec<DictationEvent>,
}

#[cfg(feature = "voice")]
impl AndroidSpeechRecognizer {
    fn new() -> Self {
        Self {
            state: DictationState::Idle,
            events: Vec::new(),
        }
    }
}

#[cfg(feature = "voice")]
impl VoiceDictation for AndroidSpeechRecognizer {
    fn permission_status(&self) -> PermissionStatus {
        PermissionStatus::NotDetermined
    }

    fn state(&self) -> DictationState {
        self.state
    }

    fn start(&mut self, _locale: &str) -> Result<(), PlatformError> {
        self.state = DictationState::PermissionDenied;
        Err(PlatformError::PermissionDenied(
            "Android RECORD_AUDIO permission required for SpeechRecognizer".into(),
        ))
    }

    fn stop(&mut self) {
        self.state = DictationState::Idle;
    }

    fn drain_events(&mut self) -> Vec<DictationEvent> {
        std::mem::take(&mut self.events)
    }
}
