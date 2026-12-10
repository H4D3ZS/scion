//! The `home` feature of `__SCION_APP_NAME__`: its screens live in `screens/` so the UI lints
//! (`scion check`) and the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Home tab.
    pub mod home;
}

pub use screens::home::home_screen;
