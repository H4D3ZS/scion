//! The rows as an app to touch: `scion dev --once --platform ios --dir <here>`, and the page as its first
//! argument.
use scion::prelude::*;

fn main() {
    run_app(native_rows::build_app);
}
