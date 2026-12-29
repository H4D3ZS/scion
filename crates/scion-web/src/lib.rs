//! Browser "Website View" DOM mounter, responsive mobile device preview shell (`375x812`,
//! `393x852`, `834x1194`, light/dark toggle), and `scion mcp`-compatible browser AI agent bridge.
//!
//! Consumes the exact same `Vec<MutationOp>` stream emitted by `scion-core` + `scion-layout`
//! and mounts authentic HTML DOM elements (`div`, `span`, `button`, `input`, `img`, scrollable
//! containers) at absolute DPI-snapped coordinates—with zero Node.js, npm, or webpack required.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod bridge;
#[cfg(target_arch = "wasm32")]
#[deprecated(note = "it binds no events, so nothing it mounts can be tapped; serve the loader of `generate_web_loader_js`")]
pub mod dom;
pub mod shell;

pub use bridge::{WebBridge, WebDevicePreset};
pub use shell::{generate_web_loader_js, generate_web_shell_html};
