//! `scion-cli` — Project Scion developer toolchain (`scion new`, `scion doctor`,
//! `scion check`, `scion docs --llms`, `scion device`, `scion dev`, `scion mcp`,
//! `scion verify`, `scion ship`, `scion sdk`, `scion plugin`, `scion skills`, `scion cache`,
//! `scion clean`, and `scion gc`).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod ai;
pub mod backend;
pub mod build_cache;
pub mod cache;
pub mod check;
pub mod dev;
pub mod go;
pub mod device;
pub mod docs;
pub mod identity;
pub mod links;
pub mod doctor;
pub mod mcp;
pub mod paths;
pub mod plugin;
pub mod project_docs;
pub mod scaffold;
pub mod sdk;
pub mod skills;
pub mod ship;
pub mod store_audit;
pub mod supply_chain;
pub mod verify;
pub mod web;
pub mod ota;
