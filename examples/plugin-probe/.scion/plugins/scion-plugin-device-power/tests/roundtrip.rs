//! The `scion-plugin-device-power` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_device_power::*;
use scion_plugin::Part;

#[test]
fn the_halves_have_the_same_table() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, _) = DevicePowerPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = DevicePowerPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn battery_state_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        battery_state_over(source);
    }
}

fn battery_state_over(source: &str) {
    let (plugin, native) = DevicePowerPlugin::scripted(ScriptedNative::new().answers("battery_state", json!({ "level": 0.5, "charging": true, "low_power": true, "thermal": "t" })).with_table_of(source));
    let answer = plugin.battery_state().wait().unwrap();
    assert_eq!(answer.level, Some(0.5));
    assert!(answer.charging);
    assert!(answer.low_power);
    assert_eq!(answer.thermal, "t".to_string());
    assert_eq!(native.calls(), [("battery_state".to_string(), json!({}))]);
}

#[test]
fn battery_state_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = DevicePowerPlugin::scripted(ScriptedNative::new().answers("battery_state", json!({ "level": 0.5, "charging": true, "low_power": true, "thermal": "t" })).with_table_of(source).without("battery_state"));
        assert_eq!(plugin.support().check(Part::Method, "battery_state").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.battery_state().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn battery_state_does_not_pass_unscripted() {
    let (plugin, _) = DevicePowerPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.battery_state().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn keep_awake_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        keep_awake_over(source);
    }
}

fn keep_awake_over(source: &str) {
    let (plugin, native) = DevicePowerPlugin::scripted(ScriptedNative::new().answers("keep_awake", Value::Null).with_table_of(source));
    assert_eq!(plugin.keep_awake(true).wait(), Ok(()));
    assert_eq!(native.calls(), [("keep_awake".to_string(), json!({ "on": true }))]);
}

#[test]
fn keep_awake_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = DevicePowerPlugin::scripted(ScriptedNative::new().answers("keep_awake", Value::Null).with_table_of(source).without("keep_awake"));
        assert_eq!(plugin.support().check(Part::Method, "keep_awake").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.keep_awake(true).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn keep_awake_does_not_pass_unscripted() {
    let (plugin, _) = DevicePowerPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.keep_awake(true).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn watch_power_state_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        watch_power_state_over(source);
    }
}

fn watch_power_state_over(source: &str) {
    let (plugin, native) = DevicePowerPlugin::scripted(ScriptedNative::new().stays_open("watch_power_state").with_table_of(source));
    let mut events = plugin.watch_power_state();
    assert!(native.emit("watch_power_state", json!({ "level": 0.5, "charging": true, "low_power": true, "thermal": "t" })));
    let answer = events.wait_next().unwrap().unwrap();
    assert_eq!(answer.level, Some(0.5));
    assert!(answer.charging);
    assert!(answer.low_power);
    assert_eq!(answer.thermal, "t".to_string());
    // The native half goes on, and the reader hears it.
    assert!(native.emit("watch_power_state", json!({ "level": 0.5, "charging": true, "low_power": true, "thermal": "t" })));
    assert!(events.wait_next().unwrap().is_ok());
    drop(events);
    assert_eq!(native.cancelled(), ["watch_power_state"]);
    assert_eq!(native.calls(), [("watch_power_state".to_string(), json!({}))]);
}

#[test]
fn watch_power_state_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = DevicePowerPlugin::scripted(ScriptedNative::new().stays_open("watch_power_state").with_table_of(source).without("watch_power_state"));
        assert_eq!(plugin.support().check(Part::Method, "watch_power_state").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.watch_power_state().wait_next().unwrap().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn watch_power_state_does_not_pass_unscripted() {
    let (plugin, _) = DevicePowerPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.watch_power_state().wait_next().unwrap().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
