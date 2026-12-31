//! The `chart` feature: its screens live in `screens/` so the UI lints (`scion check`) and
//! the layout audit (`scion verify`) cover them.

#![deny(unsafe_code)]

/// Screens of this feature.
pub mod screens {
    /// The Chart screen.
    pub mod chart;
}

pub use screens::chart::chart_screen;
