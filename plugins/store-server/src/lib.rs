//! The server's half of purchases, for a server in Rust.
//!
//! The App Store and Play are the truth, the [`book`] is this server's copy of it, and the phone is a messenger. What
//! the phone sends is believed only as far as the store signed it, or says the same when it is asked.
//!
//! ```text
//! phone ── POST /store/account ────┐
//! Apple ── POST /store/apple ──────┼─► checked ─► book ─► what the account has
//! Google ─ POST /store/play ───────┘
//! ```
//!
//! - [`apple::Verifier`] checks what Apple signed, against a root certificate that is part of this crate.
//! - [`apple::api`] and [`play`] build the requests to the two stores and read their answers. **They send nothing**: use
//!   the HTTP client that the server has.
//! - [`book::Book`] writes each purchase down once, whichever of the three ways it arrives.
//! - [`stripe`] is for what is used outside the app, which the stores do not sell.
//! - [`route`] answers the three routes. It knows nothing of sockets, so it fits any web framework.
//!
//! **This crate never belongs in an app.** The key for Apple's API and the account for Google's open everything a shop
//! has, and what is in an app can be read by anybody who has it.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod apple;
pub mod book;
mod der;
pub mod play;
pub mod route;
pub mod stripe;

/// Why something that was signed, or said to be, is not believed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// It is wrong, and stays wrong: [`Wrong`] says how. Store nothing and count it.
    Failed(Wrong),
    /// Nobody could tell now. Grant nothing on it, and look again.
    Inconclusive(String),
}

/// What is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// It is not even in the right form.
    Form(&'static str),
    /// It names another algorithm than the one that is allowed. The message never chooses.
    Algorithm,
    /// Its certificates do not lead to the root of this server, or were not good at that time.
    Chain(String),
    /// The certificates are Apple's, and not the ones it signs purchases with.
    Purpose,
    /// A certificate was taken back.
    Revoked,
    /// The signature does not fit the message.
    Signature,
    /// It is about another app.
    App(String),
    /// It is from a world that this server does not serve.
    Environment(scion_store_contract::Environment),
}

impl From<Wrong> for Doubt {
    fn from(wrong: Wrong) -> Self {
        Self::Failed(wrong)
    }
}
