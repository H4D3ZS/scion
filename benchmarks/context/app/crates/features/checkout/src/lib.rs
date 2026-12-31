//! The `checkout` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Checkout screen.
    pub mod checkout;
}

pub use screens::checkout::{checkout_screen, total};
