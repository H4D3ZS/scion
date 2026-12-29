//! **Native input** is the app `benchmarks/native-input` drives from outside with real touches (see
//! `docs/MOTION_ACCEPTANCE.md`).
//!
//! It has one page for each kind of question, and twice a second it prints what the platform says
//! about its own views: where they are, how far they are scrolled, how large their text is. It never
//! acts on itself, so what a page did is what the touches made it do.

#![deny(unsafe_code)]

mod native_view;
mod pages;
#[cfg(feature = "acceptance")]
mod report;
#[cfg(all(test, feature = "acceptance", not(target_arch = "wasm32")))]
mod tests;

use scion_core::Runtime;

/// The prefix of every line the app prints, so a driver can find them in a device log.
pub const LINE_PREFIX: &str = "SCION-ACCEPT ";

/// Builds the app, and starts the report when it was compiled in.
pub fn build(rt: &mut Runtime) {
    native_view::register();
    pages::build(rt);
    #[cfg(feature = "acceptance")]
    report::start();
}

scion_ui::android_entry!(build);
scion_wasm_abi::export_guest_app!(build);
