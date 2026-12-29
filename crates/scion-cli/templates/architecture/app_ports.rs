//! What the steps need of the outside, as traits (ports). An `infra-*` crate implements them, `app-shell`
//! says which one the app uses, and `scion check` keeps the steps out of here (SCION027).

use std::fmt;

use domain::Counter;

/// Where the counter is kept.
pub trait CounterStore {
    /// The counter that was saved last, or a new one.
    ///
    /// # Errors
    /// When there is one that cannot be read.
    fn load(&self) -> Result<Counter, StoreError>;

    /// Keeps `counter`.
    ///
    /// # Errors
    /// When it could not be written.
    fn save(&self, counter: Counter) -> Result<(), StoreError>;
}

/// Why a store failed, with the reason it gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// What was saved cannot be read.
    Unreadable(String),
    /// It could not be written.
    Unwritable(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) => write!(f, "The counter could not be read: {why}"),
            Self::Unwritable(why) => write!(f, "The counter could not be saved: {why}"),
        }
    }
}

impl std::error::Error for StoreError {}
