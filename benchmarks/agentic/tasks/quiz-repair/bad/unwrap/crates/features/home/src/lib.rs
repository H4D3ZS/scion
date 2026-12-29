//! The `home` feature: a short quiz.

#![deny(unsafe_code)]

/// Questions, answers and results.
pub mod quiz;

/// Screens of this feature.
pub mod screens {
    /// The Home tab: the current question or the result.
    pub mod home;
}

pub use screens::home::home_screen;
