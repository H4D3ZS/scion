//! `wasm32-unknown-unknown` browser showcase wrapper for [`scion_gallery`].
//!
//! Exports the five-tab Scion Design System Gallery (Feed, Store, Chat, Money, Lab) over the
//! `scion-wasm-abi` v2 binary protocol so visitors can test real Safe Rust layout and reactive
//! state transitions directly inside the browser.

#![deny(unsafe_code)]

use scion_core::Runtime;
use scion_gallery::{build_gallery, gallery_state};

/// Builds the full `scion-gallery` UI tree inside the Wasm guest runtime, preserving the active
/// tab and preset across dark/light re-initializations.
pub fn build_wasm_app(rt: &mut Runtime) {
    let state = gallery_state();
    let handles = build_gallery(rt, state.preset);
    handles.tab.set(state.tab);
    handles.catalog.set(state.lab);
}

scion_wasm_abi::export_guest_app!(build_wasm_app);
