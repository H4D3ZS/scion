//! What the Live Activity `delivery` shows. Scion makes the Swift type from this one, so it has only what Swift reads the
//! same way: text, numbers, bool, `Option`, `Vec`, and structs and plain enums of this file.

use serde::Serialize;

/// What it shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Delivery {
    /// The first line.
    pub title: String,
    /// The second line.
    pub detail: String,
    /// Where a tap leads: a deep link of the app.
    pub link: Option<String>,
}
