//! The `home` feature: ordering at a cafe counter.

#![deny(unsafe_code)]

/// What is on sale and what an order costs.
pub mod order;

/// Screens of this feature.
pub mod screens {
    /// The basket: lines, sums and placing the order.
    pub mod basket;
    /// The Home tab: the menu, or the basket on top of it.
    pub mod home;
}

pub use screens::home::home_screen;
