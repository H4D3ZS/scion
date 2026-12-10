//! Curated 150-entry plugin catalog, the deterministic generator that turns a catalog entry into a
//! `scion-plugin-<slug>` crate, and the small runtime those generated crates link against.
//!
//! - **Tier A** plugins are pure Rust: a [`rest::RestClient`] over `scion_platform::http::Api`.
//! - **Tier B** plugins drive an operating-system framework through the [`PluginClient`] seam.
//! - **Tier C** plugins wrap a third-party native artifact behind the same [`PluginClient`] seam.
//!
//! Everything here is 100% Safe Rust. Native adapters live in the platform hosts, which register a
//! [`PluginClient`] with [`link`].

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod catalog;
mod client;
mod error;
pub mod generator;
#[cfg(feature = "sqlite")]
mod queue;
pub mod rest;

pub use catalog::{Category, PluginCatalog, PluginEntry, PluginTier};
pub use client::{MockPluginClient, PluginClient, SecureStorageClient, StreamControl, base64, link, link_secure_storage, linked};
pub use error::PluginError;
#[cfg(feature = "sqlite")]
pub use queue::{Delivery, FlushReport, OfflineQueue, QueuedRequest};
