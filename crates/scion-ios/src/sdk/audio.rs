//! iOS audio via `AVAudioPlayer` / `AVAudioRecorder` (AVFoundation). Players and the active
//! recorder are retained Objective-C objects held as raw pointers behind a `Mutex` so the backend
//! stays `Send + Sync` (the registry requires it); every pointer is balanced with `release`.
//!
//! AVFoundation is linked only here (module compiled solely under `sdk-audio`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSError, NSNumber, NSString};
use scion_platform::sdk::audio::{AudioBackend, SdkError, SoundId};

// Force-link AVFoundation only when this module is compiled (sdk-audio).
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

/// `kAudioFormatMPEG4AAC` (`'aac '`).
const FORMAT_MPEG4_AAC: u32 = 0x6161_6320;

#[derive(Default)]
struct State {
    players: HashMap<u64, usize>,
    recorder: Option<usize>,
    recording_path: Option<PathBuf>,
}

fn state() -> &'static Mutex<State> {
    static S: std::sync::OnceLock<Mutex<State>> = std::sync::OnceLock::new();
    S.get_or_init(|| Mutex::new(State::default()))
}

fn file_url(path: &Path) -> Retained<AnyObject> {
    let s = NSString::from_str(&path.to_string_lossy());
    // SAFETY: `+[NSURL fileURLWithPath:]` returns a file URL for a valid path string.
    unsafe {
        let url: *mut AnyObject = msg_send![class!(NSURL), fileURLWithPath: &*s];
        Retained::retain(url).expect("fileURLWithPath returned nil")
    }
}

/// `AVMediaTypeAudio` == `"soun"`.
const MEDIA_TYPE_AUDIO: &str = "soun";

/// Microphone authorization status (for `permissions::status(Permission::Microphone)`).
pub fn permission_status() -> scion_platform::sdk::PermissionStatus {
    av_audio_auth()
}

/// Requests microphone access (async prompt) and returns the current status.
pub fn request_permission() -> scion_platform::sdk::PermissionStatus {
    use block2::RcBlock;
    let media = NSString::from_str(MEDIA_TYPE_AUDIO);
    let noop = RcBlock::new(|_granted: objc2::runtime::Bool| {});
    // SAFETY: async authorization request on the audio media type; the block is retained.
    unsafe {
        let _: () = msg_send![
            class!(AVCaptureDevice),
            requestAccessForMediaType: &*media,
            completionHandler: &*noop
        ];
    }
    std::mem::forget(noop);
    av_audio_auth()
}

fn av_audio_auth() -> scion_platform::sdk::PermissionStatus {
    use scion_platform::sdk::PermissionStatus;
    let media = NSString::from_str(MEDIA_TYPE_AUDIO);
    // SAFETY: class method returning AVAuthorizationStatus for the microphone.
    let status: isize = unsafe {
        msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: &*media]
    };
    match status {
        3 => PermissionStatus::Granted,
        2 => PermissionStatus::Denied,
        1 => PermissionStatus::Restricted,
        _ => PermissionStatus::NotDetermined,
    }
}

/// The iOS audio backend.
pub struct IosAudio;

impl AudioBackend for IosAudio {
    fn play(&self, id: SoundId, path: &Path, looping: bool, volume: f32) -> Result<(), SdkError> {
        let url = file_url(path);
        // SAFETY: standard AVAudioPlayer init + playback; the player is retained for its lifetime.
        unsafe {
            let alloc: *mut AnyObject = msg_send![class!(AVAudioPlayer), alloc];
            let mut err: *mut NSError = std::ptr::null_mut();
            let player: *mut AnyObject = msg_send![alloc, initWithContentsOfURL: &*url, error: &mut err];
            if player.is_null() {
                let message = if err.is_null() {
                    "AVAudioPlayer init failed".to_string()
                } else {
                    let desc: Retained<NSString> = msg_send![err, localizedDescription];
                    desc.to_string()
                };
                return Err(SdkError::Failed(message));
            }
            let _: () = msg_send![player, setVolume: volume];
            let loops: isize = if looping { -1 } else { 0 };
            let _: () = msg_send![player, setNumberOfLoops: loops];
            let started: bool = msg_send![player, play];
            if !started {
                let _: () = msg_send![player, release];
                return Err(SdkError::Failed("AVAudioPlayer failed to start".into()));
            }
            state().lock().unwrap_or_else(PoisonError::into_inner).players.insert(id.0, player as usize);
        }
        Ok(())
    }

    fn pause(&self, id: SoundId) {
        if let Some(&p) = state().lock().unwrap_or_else(PoisonError::into_inner).players.get(&id.0) {
            // SAFETY: `p` is a live AVAudioPlayer pointer we retained.
            unsafe { let _: () = msg_send![p as *mut AnyObject, pause]; }
        }
    }

    fn resume(&self, id: SoundId) {
        if let Some(&p) = state().lock().unwrap_or_else(PoisonError::into_inner).players.get(&id.0) {
            // SAFETY: `p` is a live AVAudioPlayer pointer we retained.
            unsafe { let _: bool = msg_send![p as *mut AnyObject, play]; }
        }
    }

    fn stop(&self, id: SoundId) {
        if let Some(p) = state().lock().unwrap_or_else(PoisonError::into_inner).players.remove(&id.0) {
            // SAFETY: stop then balance the retain from alloc/init.
            unsafe {
                let p = p as *mut AnyObject;
                let _: () = msg_send![p, stop];
                let _: () = msg_send![p, release];
            }
        }
    }

    fn stop_all(&self) -> Result<(), SdkError> {
        let players = std::mem::take(&mut state().lock().unwrap_or_else(PoisonError::into_inner).players);
        for player in players.into_values() {
            // SAFETY: as in `stop`: out of the map, so nobody else has the pointer that `play` retained.
            unsafe {
                let player = player as *mut AnyObject;
                let _: () = msg_send![player, stop];
                let _: () = msg_send![player, release];
            }
        }
        Ok(())
    }

    fn set_volume(&self, id: SoundId, volume: f32) {
        if let Some(&p) = state().lock().unwrap_or_else(PoisonError::into_inner).players.get(&id.0) {
            // SAFETY: `p` is a live AVAudioPlayer pointer we retained.
            unsafe { let _: () = msg_send![p as *mut AnyObject, setVolume: volume]; }
        }
    }

    fn start_recording(&self, path: &Path) -> Result<(), SdkError> {
        {
            let st = state().lock().unwrap_or_else(PoisonError::into_inner);
            if st.recorder.is_some() {
                return Err(SdkError::Failed("already recording".into()));
            }
        }
        let url = file_url(path);
        // SAFETY: configure the shared audio session for recording, then build an AVAudioRecorder
        // with a minimal AAC settings dictionary and start it.
        unsafe {
            let session: *mut AnyObject = msg_send![class!(AVAudioSession), sharedInstance];
            let category = NSString::from_str("AVAudioSessionCategoryPlayAndRecord");
            let mut serr: *mut NSError = std::ptr::null_mut();
            let _: bool = msg_send![session, setCategory: &*category, error: &mut serr];
            let _: bool = msg_send![session, setActive: true, error: &mut serr];

            let settings: *mut AnyObject = msg_send![class!(NSMutableDictionary), dictionary];
            let fmt = NSNumber::new_u32(FORMAT_MPEG4_AAC);
            let rate = NSNumber::new_f64(44_100.0);
            let channels = NSNumber::new_u32(1);
            let fmt_key = NSString::from_str("AVFormatIDKey");
            let rate_key = NSString::from_str("AVSampleRateKey");
            let chan_key = NSString::from_str("AVNumberOfChannelsKey");
            let _: () = msg_send![settings, setObject: &*fmt, forKey: &*fmt_key];
            let _: () = msg_send![settings, setObject: &*rate, forKey: &*rate_key];
            let _: () = msg_send![settings, setObject: &*channels, forKey: &*chan_key];

            let alloc: *mut AnyObject = msg_send![class!(AVAudioRecorder), alloc];
            let mut err: *mut NSError = std::ptr::null_mut();
            let recorder: *mut AnyObject =
                msg_send![alloc, initWithURL: &*url, settings: settings, error: &mut err];
            if recorder.is_null() {
                let message = if err.is_null() {
                    "AVAudioRecorder init failed".to_string()
                } else {
                    let desc: Retained<NSString> = msg_send![err, localizedDescription];
                    desc.to_string()
                };
                return Err(SdkError::Failed(message));
            }
            let started: bool = msg_send![recorder, record];
            if !started {
                let _: () = msg_send![recorder, release];
                return Err(SdkError::Failed("AVAudioRecorder failed to start".into()));
            }
            let mut st = state().lock().unwrap_or_else(PoisonError::into_inner);
            st.recorder = Some(recorder as usize);
            st.recording_path = Some(path.to_path_buf());
        }
        Ok(())
    }

    fn stop_recording(&self) -> Result<PathBuf, SdkError> {
        let (recorder, path) = {
            let mut st = state().lock().unwrap_or_else(PoisonError::into_inner);
            (st.recorder.take(), st.recording_path.take())
        };
        let Some(recorder) = recorder else {
            return Err(SdkError::Failed("no recording in progress".into()));
        };
        // SAFETY: stop and release the recorder we retained.
        unsafe {
            let p = recorder as *mut AnyObject;
            let _: () = msg_send![p, stop];
            let _: () = msg_send![p, release];
        }
        path.ok_or_else(|| SdkError::Failed("recording path lost".into()))
    }

    fn is_recording(&self) -> bool {
        state().lock().unwrap_or_else(PoisonError::into_inner).recorder.is_some()
    }
}
