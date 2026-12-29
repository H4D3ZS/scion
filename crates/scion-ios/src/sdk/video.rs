//! iOS video playback: a `PlatformView` whose backing layer is an `AVPlayerLayer`, driven by a
//! shared `AVPlayer`. Transport goes through the installed [`VideoController`], which controls the
//! most recently mounted surface's player.
//!
//! AVFoundation + CoreMedia are linked only here (module compiled solely under `sdk-video`).

use std::sync::{Mutex, PoisonError};

use objc2::encode::{Encode, Encoding};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send};
use objc2_foundation::NSString;
use objc2_ui_kit::UIView;
use scion_platform::sdk::video::{VideoController, SdkError, VIDEO_VIEW_SLOT};

use crate::embed::{PlatformViewHandlers, register_platform_view_with};

// Force-link AVFoundation + CoreMedia only when this module is compiled (sdk-video).
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {}

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

// SAFETY: matches the C layout of `CMTime` (CoreMedia): CMTimeValue(i64), CMTimeScale(i32),
// CMTimeFlags(u32), CMTimeEpoch(i64). The C struct is an anonymous typedef, so the runtime's
// signatures name it `?`.
unsafe impl Encode for CMTime {
    const ENCODING: Encoding = Encoding::Struct(
        "?",
        &[
            <i64 as Encode>::ENCODING,
            <i32 as Encode>::ENCODING,
            <u32 as Encode>::ENCODING,
            <i64 as Encode>::ENCODING,
        ],
    );
}

unsafe extern "C" {
    fn CMTimeMakeWithSeconds(seconds: f64, preferred_timescale: i32) -> CMTime;
    fn CMTimeGetSeconds(time: CMTime) -> f64;
}

/// The AVPlayer driving the most recently mounted surface (raw pointer behind a `Mutex` for
/// `Send + Sync`).
fn player_slot() -> &'static Mutex<Option<usize>> {
    static P: std::sync::OnceLock<Mutex<Option<usize>>> = std::sync::OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

fn current_player() -> Option<*mut AnyObject> {
    player_slot()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .map(|p| p as *mut AnyObject)
}

define_class!(
    // A UIView whose backing layer is an AVPlayerLayer, so the video follows the view's bounds.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionVideoView"]
    struct ScionVideoView;

    impl ScionVideoView {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            class!(AVPlayerLayer)
        }
    }
);

/// The iOS video backend.
pub struct IosVideo;

impl VideoController for IosVideo {
    fn load(&self, uri: &str) -> Result<(), SdkError> {
        let Some(player) = current_player() else {
            return Err(SdkError::Unavailable("no video surface mounted".into()));
        };
        let uri_ns = NSString::from_str(uri);
        // SAFETY: build an AVPlayerItem from a URL and swap it into the shared player.
        unsafe {
            let url: *mut AnyObject = if uri.starts_with("http://") || uri.starts_with("https://") {
                msg_send![class!(NSURL), URLWithString: &*uri_ns]
            } else {
                msg_send![class!(NSURL), fileURLWithPath: &*uri_ns]
            };
            if url.is_null() {
                return Err(SdkError::Failed(format!("invalid video URI '{uri}'")));
            }
            let item: *mut AnyObject = msg_send![class!(AVPlayerItem), playerItemWithURL: url];
            let _: () = msg_send![player, replaceCurrentItemWithPlayerItem: item];
        }
        Ok(())
    }

    fn play(&self) {
        if let Some(p) = current_player() {
            // SAFETY: `p` is a live AVPlayer pointer.
            unsafe { let _: () = msg_send![p, play]; }
        }
    }

    fn pause(&self) {
        if let Some(p) = current_player() {
            // SAFETY: `p` is a live AVPlayer pointer.
            unsafe { let _: () = msg_send![p, pause]; }
        }
    }

    fn seek(&self, position_ms: u64) {
        if let Some(p) = current_player() {
            // SAFETY: CMTime at a 1000-tick timescale; `seekToTime:` accepts it.
            unsafe {
                let t = CMTimeMakeWithSeconds(position_ms as f64 / 1000.0, 1000);
                let _: () = msg_send![p, seekToTime: t];
            }
        }
    }

    fn set_muted(&self, muted: bool) {
        if let Some(p) = current_player() {
            // SAFETY: `p` is a live AVPlayer pointer.
            unsafe { let _: () = msg_send![p, setMuted: muted]; }
        }
    }

    fn position_ms(&self) -> u64 {
        let Some(p) = current_player() else { return 0 };
        // SAFETY: `currentTime` returns a CMTime; convert to seconds.
        unsafe {
            let t: CMTime = msg_send![p, currentTime];
            let secs = CMTimeGetSeconds(t);
            if secs.is_finite() && secs > 0.0 { (secs * 1000.0) as u64 } else { 0 }
        }
    }

    fn duration_ms(&self) -> u64 {
        let Some(p) = current_player() else { return 0 };
        // SAFETY: read the current item's duration CMTime.
        unsafe {
            let item: *mut AnyObject = msg_send![p, currentItem];
            if item.is_null() {
                return 0;
            }
            let t: CMTime = msg_send![item, duration];
            let secs = CMTimeGetSeconds(t);
            if secs.is_finite() && secs > 0.0 { (secs * 1000.0) as u64 } else { 0 }
        }
    }
}

/// Registers the video `PlatformView` slot and installs the controller. Call at boot on the main
/// thread (via [`crate::sdk::install_all`]).
pub fn install() {
    if let Some(mtm) = MainThreadMarker::new() {
        register_platform_view_with(
            VIDEO_VIEW_SLOT,
            mtm,
            PlatformViewHandlers {
                create: Box::new(create_video_view),
                update: None,
                unmount: Some(Box::new(|_view, _mtm| {
                    if let Some(p) = current_player() {
                        // SAFETY: pause the player when the surface unmounts.
                        unsafe { let _: () = msg_send![p, pause]; }
                    }
                })),
            },
        );
    }
    scion_platform::sdk::video::install(IosVideo);
}

fn create_video_view(params: &str, mtm: MainThreadMarker) -> Retained<UIView> {
    // SAFETY: build the AVPlayerLayer-backed view, attach a fresh AVPlayer, and (optionally) load
    // an initial source passed as the raw params string (a URL or file path).
    unsafe {
        let view: Retained<ScionVideoView> = msg_send![mtm.alloc::<ScionVideoView>(), init];
        let player: *mut AnyObject = msg_send![class!(AVPlayer), new];
        let layer: *mut AnyObject = msg_send![&*view, layer];
        let _: () = msg_send![layer, setPlayer: player];
        *player_slot().lock().unwrap_or_else(PoisonError::into_inner) = Some(player as usize);
        let trimmed = params.trim();
        if !trimmed.is_empty() {
            let _ = IosVideo.load(trimmed);
        }
        view.into_super()
    }
}
