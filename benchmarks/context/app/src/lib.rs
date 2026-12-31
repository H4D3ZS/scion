//! `shop` — Project Scion application (100% Safe Rust, zero transpilation).
//!
//! The entry point only re-exports the shell: screens live in `crates/features/*`, the theme in
//! `crates/design-tokens`, and `crates/app-shell` composes them.

#![deny(unsafe_code)]

/// What the widget shows.
pub mod next_delivery;

pub use app_shell::build_app;

scion::android_entry!(build_app);
