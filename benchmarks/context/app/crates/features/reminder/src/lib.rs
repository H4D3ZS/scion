//! The `reminder` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Reminder screen.
    pub mod reminder;
}

pub use screens::reminder::{remind, reminder_screen};
