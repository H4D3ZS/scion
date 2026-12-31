//! The `paywall` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Paywall screen.
    pub mod paywall;
}

pub use screens::paywall::paywall_screen;
