//! The `scion-plugin-passkeys` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_passkeys::*;
use scion_plugin::Part;

#[test]
fn the_halves_have_the_same_table() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, _) = PasskeysPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = PasskeysPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn register_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        register_over(source);
    }
}

fn register_over(source: &str) {
    let (plugin, native) = PasskeysPlugin::scripted(ScriptedNative::new().answers("register", json!({ "credential": { "k": 1 } })).with_table_of(source));
    let answer = plugin.register(&json!({ "k": 1 })).wait().unwrap();
    assert_eq!(answer.credential, json!({ "k": 1 }));
    assert_eq!(native.calls(), [("register".to_string(), json!({ "options": { "k": 1 } }))]);
}

#[test]
fn register_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = PasskeysPlugin::scripted(ScriptedNative::new().answers("register", json!({ "credential": { "k": 1 } })).with_table_of(source).without("register"));
        assert_eq!(plugin.support().check(Part::Method, "register").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.register(&json!({ "k": 1 })).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn register_does_not_pass_unscripted() {
    let (plugin, _) = PasskeysPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.register(&json!({ "k": 1 })).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn authenticate_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        authenticate_over(source);
    }
}

fn authenticate_over(source: &str) {
    let (plugin, native) = PasskeysPlugin::scripted(ScriptedNative::new().answers("authenticate", json!({ "credential": { "k": 1 } })).with_table_of(source));
    let answer = plugin.authenticate(&json!({ "k": 1 })).wait().unwrap();
    assert_eq!(answer.credential, json!({ "k": 1 }));
    assert_eq!(native.calls(), [("authenticate".to_string(), json!({ "options": { "k": 1 } }))]);
}

#[test]
fn authenticate_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = PasskeysPlugin::scripted(ScriptedNative::new().answers("authenticate", json!({ "credential": { "k": 1 } })).with_table_of(source).without("authenticate"));
        assert_eq!(plugin.support().check(Part::Method, "authenticate").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.authenticate(&json!({ "k": 1 })).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn authenticate_does_not_pass_unscripted() {
    let (plugin, _) = PasskeysPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.authenticate(&json!({ "k": 1 })).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
