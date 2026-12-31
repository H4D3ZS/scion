//! The `orders` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Orders screen.
    pub mod orders;
}

pub use screens::orders::{Order, order_row, order_screen, orders_screen, price};
