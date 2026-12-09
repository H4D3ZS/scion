//! Executable entry point for iOS and the desktop headless preview.

#![forbid(unsafe_code)]

use scion_gallery::build_app;
use scion_ui::prelude::*;

fn main() {
    run_app(build_app);
}
