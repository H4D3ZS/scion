//! `MockPlugin` round trips for every `scion-plugin-secure-storage` operation.

#![forbid(unsafe_code)]

use scion_plugin_secure_storage::*;

#[test]
fn set_round_trips() {
    let (plugin, native) = MockPlugin::new()
        .with_response("set", json!({ "value": 1 }))
        .build();
    assert_eq!(plugin.set(&json!({ "a": 1 })), Ok(json!({ "value": 1 })));
    assert_eq!(native.recorded_calls(), [("set".to_string(), json!({ "a": 1 }))]);

    let denied = PluginError::Native { code: "denied".into(), message: "no".into() };
    let (plugin, _) = MockPlugin::new().with_failure("set", denied.clone()).build();
    assert_eq!(plugin.set(&json!({})), Err(denied));
}

#[test]
fn get_round_trips() {
    let (plugin, native) = MockPlugin::new()
        .with_response("get", json!({ "value": 1 }))
        .build();
    assert_eq!(plugin.get(&json!({ "a": 1 })), Ok(json!({ "value": 1 })));
    assert_eq!(native.recorded_calls(), [("get".to_string(), json!({ "a": 1 }))]);

    let denied = PluginError::Native { code: "denied".into(), message: "no".into() };
    let (plugin, _) = MockPlugin::new().with_failure("get", denied.clone()).build();
    assert_eq!(plugin.get(&json!({})), Err(denied));
}

#[test]
fn delete_round_trips() {
    let (plugin, native) = MockPlugin::new()
        .with_response("delete", json!({ "value": 1 }))
        .build();
    assert_eq!(plugin.delete(&json!({ "a": 1 })), Ok(json!({ "value": 1 })));
    assert_eq!(native.recorded_calls(), [("delete".to_string(), json!({ "a": 1 }))]);

    let denied = PluginError::Native { code: "denied".into(), message: "no".into() };
    let (plugin, _) = MockPlugin::new().with_failure("delete", denied.clone()).build();
    assert_eq!(plugin.delete(&json!({})), Err(denied));
}

#[test]
fn linked_is_built_in() {
    assert!(SecureStoragePlugin::linked().is_ok());
}
