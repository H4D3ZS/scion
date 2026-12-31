//! The `wishlist` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Wishlist screen.
    pub mod wishlist;
}

pub use screens::wishlist::wishlist_screen;
