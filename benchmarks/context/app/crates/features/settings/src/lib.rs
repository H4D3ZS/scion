//! The `settings` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Settings screen.
    pub mod settings;
}

pub use screens::settings::{Settings, settings_screen};
