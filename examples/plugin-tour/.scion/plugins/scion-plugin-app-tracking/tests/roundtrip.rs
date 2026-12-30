//! The `scion-plugin-app-tracking` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_app_tracking::*;
use scion_plugin::Part;

/// The native halves that this crate comes with.
const ADAPTERS: [&str; 1] = [IOS_ADAPTER_TEMPLATE];

#[test]
fn the_halves_have_the_same_table() {
    for source in ADAPTERS {
        let (plugin, _) = AppTrackingPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = AppTrackingPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn advertising_id_crosses_and_comes_back() {
    for source in ADAPTERS {
        advertising_id_over(source);
    }
}

fn advertising_id_over(source: &str) {
    let (plugin, native) = AppTrackingPlugin::scripted(ScriptedNative::new().answers("advertising_id", json!({ "id": "t" })).with_table_of(source));
    let answer = plugin.advertising_id().wait().unwrap();
    assert_eq!(answer.id, Some("t".to_string()));
    assert_eq!(native.calls(), [("advertising_id".to_string(), json!({}))]);
}

#[test]
fn advertising_id_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = AppTrackingPlugin::scripted(ScriptedNative::new().answers("advertising_id", json!({ "id": "t" })).with_table_of(source).without("advertising_id"));
        assert_eq!(plugin.support().check(Part::Method, "advertising_id").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.advertising_id().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn advertising_id_does_not_pass_unscripted() {
    let (plugin, _) = AppTrackingPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.advertising_id().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
