//! The rules, with nothing in them but the rules.
//!
//! Every function here takes plain values from [`data`] and gives plain values back. None of it knows
//! that there is a screen, a signal or a disk, so each rule is tested by calling it. Screens ask; they
//! do not work it out.
//!
//! It is a crate of its own so that this is not a matter of care: its `Cargo.toml` says it is the
//! domain, and `scion check` rejects a dependency that a domain may not have (SCION026).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod alerts;
pub mod balance;
pub mod budget;
pub mod data;
pub mod export;
pub mod money;
pub mod passcode;
pub mod recurrence;
pub mod report;
pub mod search;
