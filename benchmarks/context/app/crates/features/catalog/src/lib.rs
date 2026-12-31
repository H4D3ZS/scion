//! The `catalog` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Catalog screen.
    pub mod catalog;
}

pub use screens::catalog::catalog_screen;
