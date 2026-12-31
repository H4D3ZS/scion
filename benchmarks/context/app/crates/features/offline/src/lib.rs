//! The `offline` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Offline screen.
    pub mod offline;
}

pub use screens::offline::{fetch_orders, offline_screen};
