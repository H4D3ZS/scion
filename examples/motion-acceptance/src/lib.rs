//! **Motion acceptance** runs the 18 MotionLab scenarios on iOS, Android and Web without a human
//! and prints one line of JSON for each (see `docs/MOTION_ACCEPTANCE.md`).
//!
//! The scenarios are the same Rust on every platform. Each platform host only does two things: it
//! reads back what its native views show once per displayed frame, and it queues the gestures a
//! scenario asks for at the point where the OS recognizers queue theirs. A scenario passes on what
//! the views showed, with the engine's own values used as a second opinion.
//!
//! Everything is behind the `acceptance` feature, which works in `--release` too.

#![deny(unsafe_code)]

#[cfg(feature = "acceptance")]
mod report;
#[cfg(feature = "acceptance")]
mod run;
#[cfg(feature = "acceptance")]
mod scenarios;
#[cfg(feature = "acceptance")]
mod stage;
#[cfg(all(test, feature = "acceptance", not(target_arch = "wasm32")))]
mod tests;

use scion_core::Runtime;

/// The prefix of every line the app prints, so a collector can find them in a device log.
pub const LINE_PREFIX: &str = "SCION-ACCEPT ";

/// Builds the app: the stage the scenarios act on, and the driver that runs them.
#[cfg(feature = "acceptance")]
pub fn build(rt: &mut Runtime) {
    stage::build(rt);
    if !scion_core::motion_probe::installed() {
        run::install();
    }
}

/// Without the `acceptance` feature there is nothing to run.
#[cfg(not(feature = "acceptance"))]
pub fn build(rt: &mut Runtime) {
    rt.build(|cx| {
        cx.screen(|cx| {
            cx.text("Built without the `acceptance` feature.");
        });
    });
}

scion_ui::android_entry!(build);
scion_wasm_abi::export_guest_app!(build);
