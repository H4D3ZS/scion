//! The `account` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Account screen.
    pub mod account;
}

pub use screens::account::{end_session, keep_session, sign_in_screen, signed_in};
