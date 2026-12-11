//! Native Android platform bridges for Scion Framework:
//! - Zero-bloat Camera2 luma frame -> pure-Rust `rqrr` QR decoding (zero MLKit / Play Services)
//! - Android Custom Tabs in-app browser launcher registration
//! - Android `SpeechRecognizer` dictation bridge with graceful permission fallback.

use jni::EnvUnowned;
use jni::objects::{JByteArray, JClass};
use jni::sys::{jint, jlong, jstring};
use scion_platform::browser::{BrowserOptions, InAppBrowser};
use scion_platform::qr::decode_and_deliver_luma;
use scion_platform::speech::{DictationEvent, DictationState, VoiceDictation};
use scion_platform::{PermissionStatus, PlatformError};

/// Installs the Android Custom Tabs and `SpeechRecognizer` bridge stubs with `scion-platform`.
pub fn install_android_bridges() {
    scion_platform::browser::install(AndroidCustomTabsBrowser);
    scion_platform::speech::install(|| Box::new(AndroidSpeechRecognizer::new()));
}

/// JNI entrypoint called by Android `Camera2` `ImageReader` with the grayscale `Y`-plane bytes.
/// Decodes QR codes in pure Rust via `rqrr` (zero MLKit / Play Services) and delivers payloads to
/// [`scion_platform::qr::deliver_scanned_qr`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_ScionActivity_nativeOnQrLumaFrame<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    width: jint,
    height: jint,
    luma_bytes: JByteArray<'caller>,
    timestamp_ms: jlong,
) -> jstring {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<jstring> {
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

struct AndroidCustomTabsBrowser;

impl InAppBrowser for AndroidCustomTabsBrowser {
    fn open(&self, url: &str, _options: BrowserOptions) -> Result<(), PlatformError> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(PlatformError::System(format!("unsupported URL '{url}'")));
        }
        Ok(())
    }
}

struct AndroidSpeechRecognizer {
    state: DictationState,
    events: Vec<DictationEvent>,
}

impl AndroidSpeechRecognizer {
    fn new() -> Self {
        Self {
            state: DictationState::Idle,
            events: Vec::new(),
        }
    }
}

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
