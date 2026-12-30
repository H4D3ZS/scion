//! The `scion-plugin-apple-fm` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_apple_fm::*;
use scion_plugin::Part;

/// The native halves that this crate comes with.
const ADAPTERS: [&str; 1] = [IOS_ADAPTER_TEMPLATE];

#[test]
fn the_halves_have_the_same_table() {
    for source in ADAPTERS {
        let (plugin, _) = AppleFmPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = AppleFmPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn availability_crosses_and_comes_back() {
    for source in ADAPTERS {
        availability_over(source);
    }
}

fn availability_over(source: &str) {
    let (plugin, native) = AppleFmPlugin::scripted(ScriptedNative::new().answers("availability", json!({ "available": true, "reason": "t" })).with_table_of(source));
    let answer = plugin.availability().wait().unwrap();
    assert!(answer.available);
    assert_eq!(answer.reason, Some("t".to_string()));
    assert_eq!(native.calls(), [("availability".to_string(), json!({}))]);
}

#[test]
fn availability_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = AppleFmPlugin::scripted(ScriptedNative::new().answers("availability", json!({ "available": true, "reason": "t" })).with_table_of(source).without("availability"));
        assert_eq!(plugin.support().check(Part::Method, "availability").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.availability().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn availability_does_not_pass_unscripted() {
    let (plugin, _) = AppleFmPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.availability().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn respond_crosses_and_comes_back() {
    for source in ADAPTERS {
        respond_over(source);
    }
}

fn respond_over(source: &str) {
    let (plugin, native) = AppleFmPlugin::scripted(ScriptedNative::new().answers("respond", json!({ "text": "t" })).with_table_of(source));
    let answer = plugin.respond("t", Some("t")).wait().unwrap();
    assert_eq!(answer.text, "t".to_string());
    assert_eq!(native.calls(), [("respond".to_string(), json!({ "prompt": "t", "instructions": "t" }))]);
}

#[test]
fn respond_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = AppleFmPlugin::scripted(ScriptedNative::new().answers("respond", json!({ "text": "t" })).with_table_of(source).without("respond"));
        assert_eq!(plugin.support().check(Part::Method, "respond").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.respond("t", Some("t")).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn respond_does_not_pass_unscripted() {
    let (plugin, _) = AppleFmPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.respond("t", Some("t")).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn stream_response_crosses_and_comes_back() {
    for source in ADAPTERS {
        stream_response_over(source);
    }
}

fn stream_response_over(source: &str) {
    let (plugin, native) = AppleFmPlugin::scripted(ScriptedNative::new().stays_open("stream_response").with_table_of(source));
    let mut events = plugin.stream_response("t", Some("t"));
    assert!(native.emit("stream_response", json!({ "text": "t" })));
    let answer = events.wait_next().unwrap().unwrap();
    assert_eq!(answer.text, "t".to_string());
    // The native half goes on, and the reader hears it.
    assert!(native.emit("stream_response", json!({ "text": "t" })));
    assert!(events.wait_next().unwrap().is_ok());
    drop(events);
    assert_eq!(native.cancelled(), ["stream_response"]);
    assert_eq!(native.calls(), [("stream_response".to_string(), json!({ "prompt": "t", "instructions": "t" }))]);
}

#[test]
fn stream_response_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = AppleFmPlugin::scripted(ScriptedNative::new().stays_open("stream_response").with_table_of(source).without("stream_response"));
        assert_eq!(plugin.support().check(Part::Method, "stream_response").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.stream_response("t", Some("t")).wait_next().unwrap().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn stream_response_does_not_pass_unscripted() {
    let (plugin, _) = AppleFmPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.stream_response("t", Some("t")).wait_next().unwrap().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
