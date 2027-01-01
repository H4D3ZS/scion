//! Quickstart for `scion-plugin-secure-storage`.

#![forbid(unsafe_code)]
#![allow(dead_code)]

use scion_plugin_secure_storage::{PluginError, SecureStoragePlugin, json};

pub fn quickstart() -> Result<(), PluginError> {
    let plugin = SecureStoragePlugin::linked()?;
    let value = scion_plugin::base64::encode(b"opaque");
    plugin.set(&json!({ "key": "session", "value_base64": value }))?;
    Ok(())
}

fn main() {}
