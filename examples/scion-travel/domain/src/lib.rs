//! The rules of travelling: plain functions over the plain values of [`data`].
//!
//! Nothing here knows there is a screen, a signal or a disk, so every rule can be called — and
//! tested — with values written out by hand. A screen asks one of these and draws the answer.
//!
//! It is a crate of its own so that this is not a matter of care: its `Cargo.toml` says it is the
//! domain, and `scion check` rejects a dependency that a domain may not have (SCION026).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod alerts;
pub mod data;
pub mod discovery;
pub mod hours;
pub mod saved;
pub mod sights;
pub mod traveller;
pub mod trip;
