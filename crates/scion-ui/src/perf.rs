//! `ScionPerfOverlay`: the in-app performance HUD, plus frame statistics for app code.
//!
//! The HUD is a native floating pill (outside `taffy` layout) showing live FPS, a 60-frame
//! sparkline (green / amber / red), dropped frames, `Rust + Taffy` microseconds, native mount
//! milliseconds and RAM. Toggle it with a shake, a three-finger tap, `scion devtools`, or
//! `scion.toml` `[dev] perf_overlay = true`.
//!
//! Everything here is a no-op in release builds unless the `devtools` feature is on, so calls
//! can stay in app code.
//!
//! ```
//! use scion_ui::prelude::*;
//! # let mut rt = Runtime::new();
//! ScionPerfOverlay::show();
//! # ScionPerfOverlay::hide();
//! ```

/// The in-app performance HUD.
#[derive(Clone, Copy, Debug)]
pub struct ScionPerfOverlay;

impl ScionPerfOverlay {
    /// Shows the HUD.
    pub fn show() {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        scion_core::devtools::set_overlay_visible(true);
    }

    /// Hides the HUD.
    pub fn hide() {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        scion_core::devtools::set_overlay_visible(false);
    }

    /// Flips the HUD.
    pub fn toggle() {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        scion_core::devtools::toggle_overlay();
    }

    /// Whether the HUD is showing (always `false` in plain release builds).
    #[must_use]
    pub fn is_visible() -> bool {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        return scion_core::devtools::overlay_visible();
        #[cfg(not(any(debug_assertions, feature = "devtools")))]
        false
    }

    /// Names the current route in telemetry and the `DevTools` timeline.
    pub fn set_route(name: &str) {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        scion_core::devtools::set_route(name);
        #[cfg(not(any(debug_assertions, feature = "devtools")))]
        let _ = name;
    }
}
