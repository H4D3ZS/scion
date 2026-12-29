//! The steps of counting: each loads, applies a rule and saves.

use std::fmt;
use std::rc::Rc;

use domain::{Counter, RuleError};

use crate::ports::{CounterStore, StoreError};

/// Why a step did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CounterError {
    /// A rule is against it.
    Refused(RuleError),
    /// The store failed.
    Store(StoreError),
}

impl fmt::Display for CounterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(why) => why.fmt(f),
            Self::Store(why) => why.fmt(f),
        }
    }
}

impl std::error::Error for CounterError {}

impl From<RuleError> for CounterError {
    fn from(why: RuleError) -> Self {
        Self::Refused(why)
    }
}

impl From<StoreError> for CounterError {
    fn from(why: StoreError) -> Self {
        Self::Store(why)
    }
}

/// The counter of this device: each step loads it, applies a rule and saves it.
#[derive(Clone)]
pub struct Counters {
    store: Rc<dyn CounterStore>,
}

impl Counters {
    /// Counts in `store`.
    #[must_use]
    pub fn new(store: impl CounterStore + 'static) -> Self {
        Self {
            store: Rc::new(store),
        }
    }

    /// The counter as it is.
    ///
    /// # Errors
    /// When the store fails.
    pub fn current(&self) -> Result<Counter, CounterError> {
        Ok(self.store.load()?)
    }

    /// Counts one tap.
    ///
    /// # Errors
    /// When the counter is full or the store fails. What was saved stays as it is.
    pub fn increment(&self) -> Result<Counter, CounterError> {
        let next = self.store.load()?.increment()?;
        self.store.save(next)?;
        Ok(next)
    }

    /// Starts again at zero.
    ///
    /// # Errors
    /// When the store fails.
    pub fn reset(&self) -> Result<Counter, CounterError> {
        let start = Counter::default();
        self.store.save(start)?;
        Ok(start)
    }
}
