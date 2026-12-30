//! What an app and its server agree on about purchases: products and prices, one purchase, what it opens, and
//! the words they say to each other about it.
//!
//! Nothing here asks a store, a clock or a disk. [`access`] is the rule that says whether somebody has
//! something, [`apple`] and [`play`] read what the two stores write, and [`claim`] is the one request an app
//! sends its server.
//!
//! - **A price is text to show and a decimal string to compute with, never a float.** See [`Price`].
//! - **What is counted is given once.** [`tally::Tally`] is the same on the phone and on the server.
//! - **A purchase is not access.** [`access::Facts`] says what follows from every purchase that is known.
//! - **An empty answer of a store takes nothing away.** There is no way to tell [`access::Facts`] about it.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod access;
pub mod apple;
pub mod catalog;
pub mod claim;
mod money;
pub mod play;
mod product;
mod purchase;
pub mod tally;

pub use money::{Period, Price, Unit};
pub use product::{Offer, OfferKind, Payment, Phase, Product, ProductId, ProductKind, Terms};
pub use purchase::{
    Checked, Environment, Item, Loss, Ownership, Proof, Purchase, PurchaseId, Share, Shop, Stage, Taken,
};
