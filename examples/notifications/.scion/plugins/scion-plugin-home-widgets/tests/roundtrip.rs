//! The `scion-plugin-home-widgets` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_home_widgets::*;
use scion_plugin::Part;

/// The native halves that this crate comes with.
const ADAPTERS: [&str; 1] = [IOS_ADAPTER_TEMPLATE];

#[test]
fn the_halves_have_the_same_table() {
    for source in ADAPTERS {
        let (plugin, _) = HomeWidgetsPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = HomeWidgetsPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn reload_crosses_and_comes_back() {
    for source in ADAPTERS {
        reload_over(source);
    }
}

fn reload_over(source: &str) {
    let (plugin, native) = HomeWidgetsPlugin::scripted(ScriptedNative::new().answers("reload", Value::Null).with_table_of(source));
    assert_eq!(plugin.reload(Some("t")).wait(), Ok(()));
    assert_eq!(native.calls(), [("reload".to_string(), json!({ "name": "t" }))]);
}

#[test]
fn reload_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = HomeWidgetsPlugin::scripted(ScriptedNative::new().answers("reload", Value::Null).with_table_of(source).without("reload"));
        assert_eq!(plugin.support().check(Part::Method, "reload").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.reload(Some("t")).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn reload_does_not_pass_unscripted() {
    let (plugin, _) = HomeWidgetsPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.reload(Some("t")).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn installed_crosses_and_comes_back() {
    for source in ADAPTERS {
        installed_over(source);
    }
}

fn installed_over(source: &str) {
    let (plugin, native) = HomeWidgetsPlugin::scripted(ScriptedNative::new().answers("installed", json!({ "names": ["t"] })).with_table_of(source));
    let answer = plugin.installed().wait().unwrap();
    assert_eq!(answer.names, vec!["t".to_string()]);
    assert_eq!(native.calls(), [("installed".to_string(), json!({}))]);
}

#[test]
fn installed_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = HomeWidgetsPlugin::scripted(ScriptedNative::new().answers("installed", json!({ "names": ["t"] })).with_table_of(source).without("installed"));
        assert_eq!(plugin.support().check(Part::Method, "installed").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.installed().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn installed_does_not_pass_unscripted() {
    let (plugin, _) = HomeWidgetsPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.installed().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
