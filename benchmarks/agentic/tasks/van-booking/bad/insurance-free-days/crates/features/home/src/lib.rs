//! The `home` feature: booking a van in three steps.

#![deny(unsafe_code)]

/// The data of a booking and its rules.
pub mod booking;

/// Screens of this feature.
pub mod screens {
    /// The Home tab: the three steps and the confirmation.
    pub mod home;
}

pub use screens::home::home_screen;
