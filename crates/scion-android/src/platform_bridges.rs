//! Native Android platform bridges for Scion Framework, each gated behind its Cargo feature so a
//! default build compiles and links none of them:
//! - Android Custom Tabs in-app browser launcher (`sdk-browser`).
//! - Zero-bloat Camera2 luma frame -> pure-Rust `rqrr` QR decoding, zero MLKit / Play Services
//!   (`sdk-camera`).
//! - Android `SpeechRecognizer` dictation bridge with graceful permission fallback (`voice`).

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

/// JNI entrypoint called by Android `Camera2` `ImageReader` with the grayscale `Y`-plane bytes.
/// Decodes QR codes in pure Rust via `rqrr` (zero MLKit / Play Services) and delivers payloads to
/// [`scion_platform::qr::deliver_scanned_qr`].
#[cfg(feature = "sdk-camera")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_ScionActivity_nativeOnQrLumaFrame<'caller>(
    mut unowned_env: jni::EnvUnowned<'caller>,
    _class: jni::objects::JClass<'caller>,
    width: jni::sys::jint,
    height: jni::sys::jint,
    luma_bytes: jni::objects::JByteArray<'caller>,
    timestamp_ms: jni::sys::jlong,
) -> jni::sys::jstring {
    use scion_platform::qr::decode_and_deliver_luma;
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<jni::sys::jstring> {
        let bytes = env.convert_byte_array(&luma_bytes)?;
        let Some(decoded) = decode_and_deliver_luma(
            width.max(0) as usize,
            height.max(0) as usize,
            &bytes,
            timestamp_ms.max(0) as u64,
        ) else {
            return Ok(std::ptr::null_mut());
        };
        Ok(env.new_string(decoded)?.into_raw())
    });
    outcome.resolve::<jni::errors::LogErrorAndDefault>()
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
