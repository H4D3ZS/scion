//! What an app's log says of its plugins when it starts. One process has one host, so this is a test of its own.

use std::sync::{Arc, Mutex};

use scion_platform::plugin_bridge::{Invocation, PluginHost, install};
use scion_plugin::Contract;

/// A host whose build has no adapter at all.
#[derive(Default)]
struct Empty(Mutex<Vec<String>>);

impl PluginHost for Empty {
    fn platform(&self) -> &str {
        "android"
    }
    fn describe(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn invoke(&self, _: &Invocation<'_>) -> Result<(), String> {
        Err("nobody is here".into())
    }
    fn cancel(&self, _: &str, _: u64) {}
    fn notify(&self, _: &str, _: &str, _: &str) {}
    fn register_view(&self, _: &str, _: &str) {}
    fn on_main_thread(&self) -> bool {
        false
    }
    fn note(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_string());
    }
}

const fn contract(plugin: &'static str) -> Contract {
    Contract { plugin, platforms: &["ios", "android"], methods: &[], permissions: &[], hooks: &[], views: &[] }
}

/// The hosts bring the Keychain and the Keystore themselves, and the log called the plugin "blocked (adapter_missing)" while it worked.
#[test]
fn secure_storage_is_not_reported_as_missing() {
    static STORAGE: Contract = contract("secure-storage");
    static LAMP: Contract = contract("lamp");
    let host = Arc::new(Empty::default());
    scion_plugin::declare(&STORAGE);
    install(host.clone());
    scion_plugin::declare(&STORAGE);
    scion_plugin::declare(&LAMP);
    let said = host.0.lock().unwrap();
    assert!(said.len() == 1 && said[0].contains("`lamp`: blocked (adapter_missing)"), "{said:?}");
}
