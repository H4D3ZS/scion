//! The `scion-plugin-contacts` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_contacts::*;
use scion_plugin::Part;

#[test]
fn the_halves_have_the_same_table() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, _) = ContactsPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = ContactsPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn list_contacts_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        list_contacts_over(source);
    }
}

fn list_contacts_over(source: &str) {
    let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("list_contacts", json!({ "contacts": [{ "k": 1 }] })).with_table_of(source));
    let answer = plugin.list_contacts(7).wait().unwrap();
    assert_eq!(answer.contacts, vec![json!({ "k": 1 })]);
    assert_eq!(native.calls(), [("list_contacts".to_string(), json!({ "limit": 7 }))]);
}

#[test]
fn list_contacts_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("list_contacts", json!({ "contacts": [{ "k": 1 }] })).with_table_of(source).without("list_contacts"));
        assert_eq!(plugin.support().check(Part::Method, "list_contacts").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.list_contacts(7).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn list_contacts_does_not_pass_unscripted() {
    let (plugin, _) = ContactsPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.list_contacts(7).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn search_contacts_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        search_contacts_over(source);
    }
}

fn search_contacts_over(source: &str) {
    let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("search_contacts", json!({ "contacts": [{ "k": 1 }] })).with_table_of(source));
    let answer = plugin.search_contacts("t").wait().unwrap();
    assert_eq!(answer.contacts, vec![json!({ "k": 1 })]);
    assert_eq!(native.calls(), [("search_contacts".to_string(), json!({ "name": "t" }))]);
}

#[test]
fn search_contacts_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("search_contacts", json!({ "contacts": [{ "k": 1 }] })).with_table_of(source).without("search_contacts"));
        assert_eq!(plugin.support().check(Part::Method, "search_contacts").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.search_contacts("t").wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn search_contacts_does_not_pass_unscripted() {
    let (plugin, _) = ContactsPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.search_contacts("t").wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn create_contact_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        create_contact_over(source);
    }
}

fn create_contact_over(source: &str) {
    let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("create_contact", json!({ "id": "t" })).with_table_of(source));
    let answer = plugin.create_contact("t", "t", Some("t"), Some("t")).wait().unwrap();
    assert_eq!(answer.id, "t".to_string());
    assert_eq!(native.calls(), [("create_contact".to_string(), json!({ "given": "t", "family": "t", "phone": "t", "email": "t" }))]);
}

#[test]
fn create_contact_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("create_contact", json!({ "id": "t" })).with_table_of(source).without("create_contact"));
        assert_eq!(plugin.support().check(Part::Method, "create_contact").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.create_contact("t", "t", Some("t"), Some("t")).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn create_contact_does_not_pass_unscripted() {
    let (plugin, _) = ContactsPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.create_contact("t", "t", Some("t"), Some("t")).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn delete_contact_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        delete_contact_over(source);
    }
}

fn delete_contact_over(source: &str) {
    let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("delete_contact", Value::Null).with_table_of(source));
    assert_eq!(plugin.delete_contact("t").wait(), Ok(()));
    assert_eq!(native.calls(), [("delete_contact".to_string(), json!({ "id": "t" }))]);
}

#[test]
fn delete_contact_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("delete_contact", Value::Null).with_table_of(source).without("delete_contact"));
        assert_eq!(plugin.support().check(Part::Method, "delete_contact").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.delete_contact("t").wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn delete_contact_does_not_pass_unscripted() {
    let (plugin, _) = ContactsPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.delete_contact("t").wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn pick_contact_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        pick_contact_over(source);
    }
}

fn pick_contact_over(source: &str) {
    let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("pick_contact", json!({ "contact": { "k": 1 } })).with_table_of(source));
    let answer = plugin.pick_contact().wait().unwrap();
    assert_eq!(answer.contact, json!({ "k": 1 }));
    assert_eq!(native.calls(), [("pick_contact".to_string(), json!({}))]);
}

#[test]
fn pick_contact_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ContactsPlugin::scripted(ScriptedNative::new().answers("pick_contact", json!({ "contact": { "k": 1 } })).with_table_of(source).without("pick_contact"));
        assert_eq!(plugin.support().check(Part::Method, "pick_contact").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.pick_contact().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn pick_contact_does_not_pass_unscripted() {
    let (plugin, _) = ContactsPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.pick_contact().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
