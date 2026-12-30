//! The `scion-plugin-calendar` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_calendar::*;
use scion_plugin::Part;

#[test]
fn the_halves_have_the_same_table() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, _) = CalendarPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = CalendarPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn list_events_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        list_events_over(source);
    }
}

fn list_events_over(source: &str) {
    let (plugin, native) = CalendarPlugin::scripted(ScriptedNative::new().answers("list_events", json!({ "events": [{ "k": 1 }] })).with_table_of(source));
    let answer = plugin.list_events(7, 7).wait().unwrap();
    assert_eq!(answer.events, vec![json!({ "k": 1 })]);
    assert_eq!(native.calls(), [("list_events".to_string(), json!({ "from_ms": 7, "to_ms": 7 }))]);
}

#[test]
fn list_events_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = CalendarPlugin::scripted(ScriptedNative::new().answers("list_events", json!({ "events": [{ "k": 1 }] })).with_table_of(source).without("list_events"));
        assert_eq!(plugin.support().check(Part::Method, "list_events").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.list_events(7, 7).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn list_events_does_not_pass_unscripted() {
    let (plugin, _) = CalendarPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.list_events(7, 7).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn create_event_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        create_event_over(source);
    }
}

fn create_event_over(source: &str) {
    let (plugin, native) = CalendarPlugin::scripted(ScriptedNative::new().answers("create_event", json!({ "id": "t" })).with_table_of(source));
    let answer = plugin.create_event("t", 7, 7, Some("t"), Some("t")).wait().unwrap();
    assert_eq!(answer.id, "t".to_string());
    assert_eq!(native.calls(), [("create_event".to_string(), json!({ "title": "t", "starts_ms": 7, "ends_ms": 7, "place": "t", "notes": "t" }))]);
}

#[test]
fn create_event_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = CalendarPlugin::scripted(ScriptedNative::new().answers("create_event", json!({ "id": "t" })).with_table_of(source).without("create_event"));
        assert_eq!(plugin.support().check(Part::Method, "create_event").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.create_event("t", 7, 7, Some("t"), Some("t")).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn create_event_does_not_pass_unscripted() {
    let (plugin, _) = CalendarPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.create_event("t", 7, 7, Some("t"), Some("t")).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn delete_event_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        delete_event_over(source);
    }
}

fn delete_event_over(source: &str) {
    let (plugin, native) = CalendarPlugin::scripted(ScriptedNative::new().answers("delete_event", Value::Null).with_table_of(source));
    assert_eq!(plugin.delete_event("t").wait(), Ok(()));
    assert_eq!(native.calls(), [("delete_event".to_string(), json!({ "id": "t" }))]);
}

#[test]
fn delete_event_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = CalendarPlugin::scripted(ScriptedNative::new().answers("delete_event", Value::Null).with_table_of(source).without("delete_event"));
        assert_eq!(plugin.support().check(Part::Method, "delete_event").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.delete_event("t").wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn delete_event_does_not_pass_unscripted() {
    let (plugin, _) = CalendarPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.delete_event("t").wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
