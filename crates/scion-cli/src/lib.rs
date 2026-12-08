//! `scion-cli` — Project Scion developer toolchain (`scion new`, `scion doctor`,
//! `scion check`, `scion docs --llms`, `scion device`, `scion dev`, `scion mcp`,
//! `scion verify`, `scion ship`, `scion sdk`, and `scion gc`).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod backend;
pub mod check;
pub mod dev;
pub mod device;
pub mod docs;
pub mod doctor;
pub mod mcp;
pub mod paths;
pub mod plugin;
pub mod scaffold;
pub mod sdk;
pub mod ship;
pub mod verify;
pub mod web;
pub mod ota;
