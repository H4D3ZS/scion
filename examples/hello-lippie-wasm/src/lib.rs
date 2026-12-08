//! Real `wasm32-unknown-unknown` guest module packaging `hello-lippie` for `scion-ota`
//! (interpreted via `wasmi`) and `scion web` (mounted in the browser Website View).

#![deny(unsafe_code)]

use hello_lippie::build_hello_lippie;
use scion_core::Runtime;

/// Builds the `hello-lippie` UI tree inside the Wasm guest runtime.
pub fn build_wasm_app(rt: &mut Runtime) {
    let _ = build_hello_lippie(rt);
}

scion_wasm_abi::export_guest_app!(build_wasm_app);
