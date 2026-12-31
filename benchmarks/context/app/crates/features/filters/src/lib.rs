//! The `filters` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Filters screen.
    pub mod filters;
}

pub use screens::filters::filters_screen;
