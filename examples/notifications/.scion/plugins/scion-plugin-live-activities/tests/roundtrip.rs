//! The `scion-plugin-live-activities` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_live_activities::*;
use scion_plugin::Part;

/// The native halves that this crate comes with.
const ADAPTERS: [&str; 1] = [IOS_ADAPTER_TEMPLATE];

#[test]
fn the_halves_have_the_same_table() {
    for source in ADAPTERS {
        let (plugin, _) = LiveActivitiesPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = LiveActivitiesPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn start_crosses_and_comes_back() {
    for source in ADAPTERS {
        start_over(source);
    }
}

fn start_over(source: &str) {
    let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().answers("start", json!({ "id": "t" })).with_table_of(source));
    let answer = plugin.start("t", &json!({ "k": 1 }), Some(0.5), true).wait().unwrap();
    assert_eq!(answer.id, "t".to_string());
    assert_eq!(native.calls(), [("start".to_string(), json!({ "kind": "t", "state": { "k": 1 }, "stale": 0.5, "from_server": true }))]);
}

#[test]
fn start_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().answers("start", json!({ "id": "t" })).with_table_of(source).without("start"));
        assert_eq!(plugin.support().check(Part::Method, "start").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.start("t", &json!({ "k": 1 }), Some(0.5), true).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn start_does_not_pass_unscripted() {
    let (plugin, _) = LiveActivitiesPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.start("t", &json!({ "k": 1 }), Some(0.5), true).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn update_crosses_and_comes_back() {
    for source in ADAPTERS {
        update_over(source);
    }
}

fn update_over(source: &str) {
    let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().answers("update", Value::Null).with_table_of(source));
    assert_eq!(plugin.update("t", &json!({ "k": 1 }), Some(0.5)).wait(), Ok(()));
    assert_eq!(native.calls(), [("update".to_string(), json!({ "id": "t", "state": { "k": 1 }, "stale": 0.5 }))]);
}

#[test]
fn update_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().answers("update", Value::Null).with_table_of(source).without("update"));
        assert_eq!(plugin.support().check(Part::Method, "update").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.update("t", &json!({ "k": 1 }), Some(0.5)).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn update_does_not_pass_unscripted() {
    let (plugin, _) = LiveActivitiesPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.update("t", &json!({ "k": 1 }), Some(0.5)).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn end_crosses_and_comes_back() {
    for source in ADAPTERS {
        end_over(source);
    }
}

fn end_over(source: &str) {
    let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().answers("end", Value::Null).with_table_of(source));
    assert_eq!(plugin.end("t", Some(&json!({ "k": 1 })), Some(0.5)).wait(), Ok(()));
    assert_eq!(native.calls(), [("end".to_string(), json!({ "id": "t", "state": { "k": 1 }, "dismiss": 0.5 }))]);
}

#[test]
fn end_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().answers("end", Value::Null).with_table_of(source).without("end"));
        assert_eq!(plugin.support().check(Part::Method, "end").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.end("t", Some(&json!({ "k": 1 })), Some(0.5)).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn end_does_not_pass_unscripted() {
    let (plugin, _) = LiveActivitiesPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.end("t", Some(&json!({ "k": 1 })), Some(0.5)).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn running_crosses_and_comes_back() {
    for source in ADAPTERS {
        running_over(source);
    }
}

fn running_over(source: &str) {
    let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().answers("running", json!({ "allowed": true, "ids": ["t"] })).with_table_of(source));
    let answer = plugin.running().wait().unwrap();
    assert!(answer.allowed);
    assert_eq!(answer.ids, vec!["t".to_string()]);
    assert_eq!(native.calls(), [("running".to_string(), json!({}))]);
}

#[test]
fn running_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().answers("running", json!({ "allowed": true, "ids": ["t"] })).with_table_of(source).without("running"));
        assert_eq!(plugin.support().check(Part::Method, "running").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.running().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn running_does_not_pass_unscripted() {
    let (plugin, _) = LiveActivitiesPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.running().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn tokens_crosses_and_comes_back() {
    for source in ADAPTERS {
        tokens_over(source);
    }
}

fn tokens_over(source: &str) {
    let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().stays_open("tokens").with_table_of(source));
    let mut events = plugin.tokens("t");
    assert!(native.emit("tokens", json!({ "token": "t" })));
    let answer = events.wait_next().unwrap().unwrap();
    assert_eq!(answer.token, "t".to_string());
    // The native half goes on, and the reader hears it.
    assert!(native.emit("tokens", json!({ "token": "t" })));
    assert!(events.wait_next().unwrap().is_ok());
    drop(events);
    assert_eq!(native.cancelled(), ["tokens"]);
    assert_eq!(native.calls(), [("tokens".to_string(), json!({ "id": "t" }))]);
}

#[test]
fn tokens_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = LiveActivitiesPlugin::scripted(ScriptedNative::new().stays_open("tokens").with_table_of(source).without("tokens"));
        assert_eq!(plugin.support().check(Part::Method, "tokens").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.tokens("t").wait_next().unwrap().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn tokens_does_not_pass_unscripted() {
    let (plugin, _) = LiveActivitiesPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.tokens("t").wait_next().unwrap().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
