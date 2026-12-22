//! `scion-cli` — Project Scion developer toolchain (`scion new`, `scion doctor`,
//! `scion check`, `scion docs --llms`, `scion device`, `scion dev`, `scion mcp`,
//! `scion verify`, `scion ship`, `scion open`, `scion sdk`, `scion plugin`, `scion skills`, `scion cache`,
//! `scion clean`, and `scion gc`).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod ai;
pub mod android_version;
pub mod backend;
pub mod bench;
pub mod build_cache;
pub mod cache;
pub mod check;
pub mod dev;
pub mod go;
pub mod device;
pub mod devtools;
pub mod hot_dev;
pub mod docs;
pub mod eject;
pub mod identity;
pub mod ios_deploy;
pub mod links;
pub mod doctor;
pub mod fingerprint;
pub mod gradle;
pub mod mcp;
pub mod paths;
pub mod phonycode_cli;
pub mod plugin;
pub mod project_docs;
pub mod reference_app;
pub mod release;
pub mod release_audit;
pub mod scaffold;
pub mod templates;
pub mod scion_toml;
pub mod sdk;
pub mod sdk_modules;
pub mod shell_cache;
pub mod skills;
pub mod ship;
pub mod storage;
pub mod store_audit;
pub mod supply_chain;
pub mod symbols;
pub mod verify;
pub mod web;
pub mod workspace;
pub mod xcode;
pub mod ota;
