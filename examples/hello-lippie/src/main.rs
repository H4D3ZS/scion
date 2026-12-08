//! Desktop and iOS executable entry point for `hello-lippie`.

#![forbid(unsafe_code)]

use hello_lippie::build_hello_lippie;
use scion_ui::prelude::*;

fn main() {
    run_app(|rt| {
        let _ = build_hello_lippie(rt);
    });
}
