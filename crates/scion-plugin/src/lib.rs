//! Curated 150-entry plugin catalog, the deterministic generator that turns a catalog entry into a
//! `scion-plugin-<slug>` crate, and the small runtime those generated crates link against.
//!
//! - **Tier A** plugins are pure Rust: a [`rest::RestClient`] over `scion_platform::http::Api`.
//! - **Tier B** plugins drive an operating-system framework through the [`PluginClient`] seam.
//! - **Tier C** plugins wrap a third-party native artifact behind the same [`PluginClient`] seam.
//!
//! Everything here is 100% Safe Rust. The native half of a plugin is reached through
//! [`scion_platform::plugin_bridge`], which compares its method table with the plugin's [`Contract`]
//! before anything is called. A plugin whose catalog operations have types gets a client that is
//! awaited and ends in one of six ways; the others keep the blocking, untyped [`PluginClient`] over the
//! same bridge.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod catalog;
mod client;
mod error;
pub mod generator;
#[cfg(feature = "sqlite")]
mod queue;
pub mod rest;
mod scripted;
pub mod wire;

pub use catalog::{Caveats, Category, Defect, PluginCatalog, Phone, Place, PluginEntry, PluginTier, Run, Standing};
pub use client::{MockPluginClient, PluginClient, SecureStorageClient, StreamControl, base64, link, link_secure_storage, linked, linked_to};
pub use error::PluginError;
#[cfg(feature = "sqlite")]
pub use queue::{Delivery, FlushReport, OfflineQueue, QueuedRequest};
pub use scion_core::NativeViewSlot;
pub use scion_platform::plugin_bridge::{
    Access, Call, Contract, Events, Flow, Gap, Method, NativeFailure, Outcome, Part, Plugin, Reply, Stopper, Support, declare,
};
pub use scripted::ScriptedNative;
