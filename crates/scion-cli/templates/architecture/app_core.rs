//! What `__SCION_APP_NAME__` does, step by step, and the traits (ports) it needs for that. It says
//! what it needs of a store; which store that is, `app-shell` decides.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod counters;
pub mod ports;

pub use counters::{CounterError, Counters};
pub use ports::{CounterStore, StoreError};
