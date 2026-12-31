//! What UIKit is told when somebody presses a tab or a segment, and where it ends the lines of a text, in the real host on a Mac.
//!
//! The program starts itself again out of a bundle, because UIKit opens a window for an app and for nothing else.
//! There it presses UIKit's own controls, and looks at what they show afterwards and at what the app was told. A second copy
//! moves views in every way there is and looks where they came to rest.
//!
//! A tab bar with a search tab belongs to iPhones, so `SCION_MAC_BARS=phone` has the host take this Mac for one there.
//!
//! It has no test harness and runs when it is asked for:
//! `cargo test -p scion-ios --target aarch64-apple-ios-macabi --test mac_answers`.

#[cfg(target_env = "macabi")]
#[path = "mac_answers/lines.rs"]
mod lines;
#[cfg(target_env = "macabi")]
#[path = "mac_answers/pressed.rs"]
mod pressed;
#[cfg(target_env = "macabi")]
#[path = "mac_answers/poses.rs"]
mod poses;

#[cfg(target_env = "macabi")]
fn main() {
    match std::env::var(pressed::INSIDE).as_deref() {
        Ok(poses::NAME) => poses::run(),
        Ok(_) => pressed::run(),
        Err(_) => {}
    }
    pressed::start("controls");
    pressed::start(poses::NAME);
}

#[cfg(not(target_env = "macabi"))]
fn main() {}
