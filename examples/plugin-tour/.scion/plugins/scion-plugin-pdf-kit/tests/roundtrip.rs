//! The `scion-plugin-pdf-kit` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_pdf_kit::*;
use scion_plugin::Part;

#[test]
fn the_halves_have_the_same_table() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, _) = PdfKitPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = PdfKitPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn page_count_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        page_count_over(source);
    }
}

fn page_count_over(source: &str) {
    let (plugin, native) = PdfKitPlugin::scripted(ScriptedNative::new().answers("page_count", json!({ "pages": 7 })).with_table_of(source));
    let answer = plugin.page_count("t").wait().unwrap();
    assert_eq!(answer.pages, 7);
    assert_eq!(native.calls(), [("page_count".to_string(), json!({ "path": "t" }))]);
}

#[test]
fn page_count_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = PdfKitPlugin::scripted(ScriptedNative::new().answers("page_count", json!({ "pages": 7 })).with_table_of(source).without("page_count"));
        assert_eq!(plugin.support().check(Part::Method, "page_count").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.page_count("t").wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn page_count_does_not_pass_unscripted() {
    let (plugin, _) = PdfKitPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.page_count("t").wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn page_text_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        page_text_over(source);
    }
}

fn page_text_over(source: &str) {
    let (plugin, native) = PdfKitPlugin::scripted(ScriptedNative::new().answers("page_text", json!({ "text": "t" })).with_table_of(source));
    let answer = plugin.page_text("t", 7).wait().unwrap();
    assert_eq!(answer.text, "t".to_string());
    assert_eq!(native.calls(), [("page_text".to_string(), json!({ "path": "t", "page": 7 }))]);
}

#[test]
fn page_text_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = PdfKitPlugin::scripted(ScriptedNative::new().answers("page_text", json!({ "text": "t" })).with_table_of(source).without("page_text"));
        assert_eq!(plugin.support().check(Part::Method, "page_text").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.page_text("t", 7).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn page_text_does_not_pass_unscripted() {
    let (plugin, _) = PdfKitPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.page_text("t", 7).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn render_page_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        render_page_over(source);
    }
}

fn render_page_over(source: &str) {
    let (plugin, native) = PdfKitPlugin::scripted(ScriptedNative::new().answers("render_page", json!({ "png": "AQI=", "width": 7, "height": 7 })).with_table_of(source));
    let answer = plugin.render_page("t", 7, 7).wait().unwrap();
    assert_eq!(answer.png, vec![1, 2]);
    assert_eq!(answer.width, 7);
    assert_eq!(answer.height, 7);
    assert_eq!(native.calls(), [("render_page".to_string(), json!({ "path": "t", "page": 7, "width": 7 }))]);
}

#[test]
fn render_page_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = PdfKitPlugin::scripted(ScriptedNative::new().answers("render_page", json!({ "png": "AQI=", "width": 7, "height": 7 })).with_table_of(source).without("render_page"));
        assert_eq!(plugin.support().check(Part::Method, "render_page").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.render_page("t", 7, 7).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn render_page_does_not_pass_unscripted() {
    let (plugin, _) = PdfKitPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.render_page("t", 7, 7).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn watch_document_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        watch_document_over(source);
    }
}

fn watch_document_over(source: &str) {
    let (plugin, native) = PdfKitPlugin::scripted(ScriptedNative::new().stays_open("watch_document").with_table_of(source));
    let mut events = plugin.watch_document();
    assert!(native.emit("watch_document", json!({ "page": 7, "pages": 7 })));
    let answer = events.wait_next().unwrap().unwrap();
    assert_eq!(answer.page, 7);
    assert_eq!(answer.pages, 7);
    // The native half goes on, and the reader hears it.
    assert!(native.emit("watch_document", json!({ "page": 7, "pages": 7 })));
    assert!(events.wait_next().unwrap().is_ok());
    drop(events);
    assert_eq!(native.cancelled(), ["watch_document"]);
    assert_eq!(native.calls(), [("watch_document".to_string(), json!({}))]);
}

#[test]
fn watch_document_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = PdfKitPlugin::scripted(ScriptedNative::new().stays_open("watch_document").with_table_of(source).without("watch_document"));
        assert_eq!(plugin.support().check(Part::Method, "watch_document").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.watch_document().wait_next().unwrap().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn watch_document_does_not_pass_unscripted() {
    let (plugin, _) = PdfKitPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.watch_document().wait_next().unwrap().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
