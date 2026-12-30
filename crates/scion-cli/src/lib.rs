//! `scion-cli` — Project Scion developer toolchain (`scion new`, `scion doctor`,
//! `scion check`, `scion api`, `scion docs --llms`, `scion device`, `scion dev`, `scion mcp`,
//! `scion verify`, `scion ship`, `scion open`, `scion sdk`, `scion plugin`, `scion skills`, `scion cache`,
//! `scion clean`, `scion diagnose`, `scion knowledge`, `scion build-lock`, and `scion gc`).

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod aab;
pub mod ai;
mod android_adapters;
pub mod android_package;
pub mod android_version;
pub mod api;
pub mod api_index;
pub mod app_assets;
pub(crate) mod app_icon;
pub mod app_identity;
pub mod backend;
pub mod bench;
pub mod build_cache;
pub mod build_lock;
pub mod bundletool;
pub mod cache;
pub mod check;
mod commerce;
pub mod compact;
pub mod compose;
pub mod context_index;
pub mod context_layers;
pub mod context_native;
pub mod context_scope;
pub mod semantic;
pub mod dev;
pub mod go;
pub mod device;
pub mod devtools;
pub mod hot_dev;
pub mod diagnose;
pub mod docs;
pub mod eject;
pub mod identity;
pub mod incidents;
pub mod intelligence;
pub mod ios_deploy;
pub mod knowledge;
pub mod links;
mod lockfile;
pub mod doctor;
pub mod fingerprint;
mod google_services;
pub mod gradle;
pub mod grow;
pub mod handoff;
pub mod help;
pub mod mac_host;
pub mod mcp;
pub mod motion_cost;
pub mod paths;
pub mod phonycode_cli;
pub mod plugin;
pub mod png;
pub mod project_docs;
pub mod proposal;
pub mod receipts;
pub mod redact;
pub mod reference_app;
pub mod release;
pub mod release_audit;
pub mod scaffold;
pub mod templates;
pub mod scion_toml;
pub mod sdk;
pub mod sdk_modules;
pub mod shell_cache;
pub mod signing;
pub mod skills;
pub mod ship;
pub mod storage;
pub mod store_audit;
pub mod supply_chain;
pub mod symbols;
pub mod task_context;
pub mod toolchain;
pub mod verify;
pub mod web;
pub mod workspace;
pub mod xcode;
pub mod ota;
