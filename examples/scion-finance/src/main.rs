//! The program for iOS. On a computer it lays the first screen out once, without a window.

#![forbid(unsafe_code)]

use scion_finance::build_app;
use scion::prelude::*;

fn main() {
    run_app(build_app);
}
