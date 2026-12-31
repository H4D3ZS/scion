//! The `photo` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Photo screen.
    pub mod photo;
}

pub use screens::photo::{Picked, photo_screen, picked};
