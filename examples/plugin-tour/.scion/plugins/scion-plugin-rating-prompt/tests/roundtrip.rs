//! The `scion-plugin-rating-prompt` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_rating_prompt::*;
use scion_plugin::Part;

#[test]
fn the_halves_have_the_same_table() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, _) = RatingPromptPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = RatingPromptPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn request_review_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        request_review_over(source);
    }
}

fn request_review_over(source: &str) {
    let (plugin, native) = RatingPromptPlugin::scripted(ScriptedNative::new().answers("request_review", Value::Null).with_table_of(source));
    assert_eq!(plugin.request_review().wait(), Ok(()));
    assert_eq!(native.calls(), [("request_review".to_string(), json!({}))]);
}

#[test]
fn request_review_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = RatingPromptPlugin::scripted(ScriptedNative::new().answers("request_review", Value::Null).with_table_of(source).without("request_review"));
        assert_eq!(plugin.support().check(Part::Method, "request_review").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.request_review().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn request_review_does_not_pass_unscripted() {
    let (plugin, _) = RatingPromptPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.request_review().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn open_store_page_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        open_store_page_over(source);
    }
}

fn open_store_page_over(source: &str) {
    let (plugin, native) = RatingPromptPlugin::scripted(ScriptedNative::new().answers("open_store_page", Value::Null).with_table_of(source));
    assert_eq!(plugin.open_store_page("t").wait(), Ok(()));
    assert_eq!(native.calls(), [("open_store_page".to_string(), json!({ "app_id": "t" }))]);
}

#[test]
fn open_store_page_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = RatingPromptPlugin::scripted(ScriptedNative::new().answers("open_store_page", Value::Null).with_table_of(source).without("open_store_page"));
        assert_eq!(plugin.support().check(Part::Method, "open_store_page").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.open_store_page("t").wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn open_store_page_does_not_pass_unscripted() {
    let (plugin, _) = RatingPromptPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.open_store_page("t").wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
