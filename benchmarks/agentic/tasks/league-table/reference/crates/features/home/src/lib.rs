//! The `home` feature: match results and the league table.

#![deny(unsafe_code)]

/// Matches, scores and the order of the table.
pub mod league;

/// Screens of this feature.
pub mod screens {
    /// The Results tab.
    pub mod home;
    /// The Table tab.
    pub mod table;
}

pub use screens::home::home_screen;
pub use screens::table::table_screen;
