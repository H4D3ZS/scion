//! Refresh-rate negotiation for iOS: ProMotion / any-Hz panels, LTPO idle drop, Low Power Mode.
//!
//! - The panel's ceiling is `UIScreen.maximumFramesPerSecond` of the window's screen, re-read on
//!   mount, trait and screen changes; Low Power Mode comes from `NSProcessInfo` and its
//!   `NSProcessInfoPowerStateDidChangeNotification`. Both are published to
//!   [`scion_core::display`].
//! - Display links request [`scion_core::display::frame_rate_range`] for their current demand and
//!   are paused when idle, so LTPO panels can fall to their lowest rate.
//! - Every Core Animation animation Scion adds asks for the interactive range, so springs, hero
//!   flights and press feedback render at the panel maximum (`CADisableMinimumFrameDurationOnPhone`
//!   in the generated `Info.plist` lifts the 60Hz cap iPhones otherwise apply).

use objc2::MainThreadMarker;
use objc2_foundation::NSProcessInfo;
use objc2_quartz_core::{CAAnimation, CADisplayLink, CAFrameRateRange};
use objc2_ui_kit::{UIScreen, UIWindow};
use scion_core::display::{self, Demand, DisplayCaps, FrameRateRange};

/// Whether iOS Low Power Mode is on.
#[must_use]
pub fn low_power_enabled() -> bool {
    NSProcessInfo::processInfo().isLowPowerModeEnabled()
}

/// The panel's highest refresh rate for `window` (its scene's screen, else the main screen).
#[must_use]
pub fn max_hz(window: &UIWindow, mtm: MainThreadMarker) -> f32 {
    let fps = window.windowScene().map_or_else(
        || {
            #[allow(deprecated)]
            UIScreen::mainScreen(mtm).maximumFramesPerSecond()
        },
        |scene| scene.screen().maximumFramesPerSecond(),
    );
    if fps > 0 { fps as f32 } else { 60.0 }
}

/// Reads and publishes the display capabilities.
pub fn refresh_caps(window: &UIWindow, mtm: MainThreadMarker) -> DisplayCaps {
    let max = max_hz(window, mtm);
    let caps = DisplayCaps { max_hz: max, low_power: low_power_enabled(), adaptive: max > 60.0 };
    display::set_caps(caps);
    caps
}

/// `CAFrameRateRange` for a Scion range.
#[must_use]
pub const fn ca_range(r: FrameRateRange) -> CAFrameRateRange {
    CAFrameRateRange { minimum: r.min, maximum: r.max, preferred: r.preferred }
}

/// Points `link` at `demand`'s range, pausing it when idle. Returns whether it is running.
pub fn apply(link: &CADisplayLink, demand: Demand) -> bool {
    match display::frame_rate_range(display::caps(), demand) {
        Some(range) => {
            let want = ca_range(range);
            let have = link.preferredFrameRateRange();
            if (have.minimum, have.maximum, have.preferred) != (want.minimum, want.maximum, want.preferred) {
                link.setPreferredFrameRateRange(want);
            }
            if link.isPaused() {
                link.setPaused(false);
            }
            true
        }
        None => {
            if !link.isPaused() {
                link.setPaused(true);
            }
            false
        }
    }
}

/// Asks Core Animation to run `animation` (a spring, flight or feedback) at the panel maximum.
pub fn pace_animation(animation: &CAAnimation) {
    pace_for(animation, Demand::Interactive);
}

/// Paces a decorative, endlessly repeating `animation` (shimmer, pulse): the panel maximum,
/// capped in Low Power Mode.
pub fn pace_ambient_animation(animation: &CAAnimation) {
    pace_for(animation, Demand::Ambient);
}

fn pace_for(animation: &CAAnimation, demand: Demand) {
    if let Some(range) = display::frame_rate_range(display::caps(), demand) {
        animation.setPreferredFrameRateRange(ca_range(range));
    }
}
