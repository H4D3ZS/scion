//! The `scion-plugin-apple-mapkit` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_apple_mapkit::*;
use scion_plugin::Part;

/// The native halves that this crate comes with.
const ADAPTERS: [&str; 1] = [IOS_ADAPTER_TEMPLATE];

#[test]
fn the_halves_have_the_same_table() {
    for source in ADAPTERS {
        let (plugin, _) = AppleMapkitPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = AppleMapkitPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn search_crosses_and_comes_back() {
    for source in ADAPTERS {
        search_over(source);
    }
}

fn search_over(source: &str) {
    let (plugin, native) = AppleMapkitPlugin::scripted(ScriptedNative::new().answers("search", json!({ "places": [{ "k": 1 }] })).with_table_of(source));
    let answer = plugin.search("t", Some(0.5), Some(0.5)).wait().unwrap();
    assert_eq!(answer.places, vec![json!({ "k": 1 })]);
    assert_eq!(native.calls(), [("search".to_string(), json!({ "query": "t", "latitude": 0.5, "longitude": 0.5 }))]);
}

#[test]
fn search_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = AppleMapkitPlugin::scripted(ScriptedNative::new().answers("search", json!({ "places": [{ "k": 1 }] })).with_table_of(source).without("search"));
        assert_eq!(plugin.support().check(Part::Method, "search").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.search("t", Some(0.5), Some(0.5)).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn search_does_not_pass_unscripted() {
    let (plugin, _) = AppleMapkitPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.search("t", Some(0.5), Some(0.5)).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn directions_crosses_and_comes_back() {
    for source in ADAPTERS {
        directions_over(source);
    }
}

fn directions_over(source: &str) {
    let (plugin, native) = AppleMapkitPlugin::scripted(ScriptedNative::new().answers("directions", json!({ "meters": 0.5, "seconds": 0.5, "points": [{ "k": 1 }] })).with_table_of(source));
    let answer = plugin.directions(0.5, 0.5, 0.5, 0.5, true).wait().unwrap();
    assert_eq!(answer.meters, 0.5);
    assert_eq!(answer.seconds, 0.5);
    assert_eq!(answer.points, vec![json!({ "k": 1 })]);
    assert_eq!(native.calls(), [("directions".to_string(), json!({ "from_latitude": 0.5, "from_longitude": 0.5, "to_latitude": 0.5, "to_longitude": 0.5, "walking": true }))]);
}

#[test]
fn directions_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = AppleMapkitPlugin::scripted(ScriptedNative::new().answers("directions", json!({ "meters": 0.5, "seconds": 0.5, "points": [{ "k": 1 }] })).with_table_of(source).without("directions"));
        assert_eq!(plugin.support().check(Part::Method, "directions").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.directions(0.5, 0.5, 0.5, 0.5, true).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn directions_does_not_pass_unscripted() {
    let (plugin, _) = AppleMapkitPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.directions(0.5, 0.5, 0.5, 0.5, true).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn watch_map_crosses_and_comes_back() {
    for source in ADAPTERS {
        watch_map_over(source);
    }
}

fn watch_map_over(source: &str) {
    let (plugin, native) = AppleMapkitPlugin::scripted(ScriptedNative::new().stays_open("watch_map").with_table_of(source));
    let mut events = plugin.watch_map();
    assert!(native.emit("watch_map", json!({ "map": "t", "event": "t", "marker": "t", "latitude": 0.5, "longitude": 0.5, "span_meters": 0.5 })));
    let answer = events.wait_next().unwrap().unwrap();
    assert_eq!(answer.map, "t".to_string());
    assert_eq!(answer.event, "t".to_string());
    assert_eq!(answer.marker, Some("t".to_string()));
    assert_eq!(answer.latitude, 0.5);
    assert_eq!(answer.longitude, 0.5);
    assert_eq!(answer.span_meters, 0.5);
    // The native half goes on, and the reader hears it.
    assert!(native.emit("watch_map", json!({ "map": "t", "event": "t", "marker": "t", "latitude": 0.5, "longitude": 0.5, "span_meters": 0.5 })));
    assert!(events.wait_next().unwrap().is_ok());
    drop(events);
    assert_eq!(native.cancelled(), ["watch_map"]);
    assert_eq!(native.calls(), [("watch_map".to_string(), json!({}))]);
}

#[test]
fn watch_map_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = AppleMapkitPlugin::scripted(ScriptedNative::new().stays_open("watch_map").with_table_of(source).without("watch_map"));
        assert_eq!(plugin.support().check(Part::Method, "watch_map").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.watch_map().wait_next().unwrap().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn watch_map_does_not_pass_unscripted() {
    let (plugin, _) = AppleMapkitPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.watch_map().wait_next().unwrap().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
