//! The `scion-plugin-vision-ocr` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_vision_ocr::*;
use scion_plugin::Part;

/// The native halves that this crate comes with.
const ADAPTERS: [&str; 1] = [IOS_ADAPTER_TEMPLATE];

#[test]
fn the_halves_have_the_same_table() {
    for source in ADAPTERS {
        let (plugin, _) = VisionOcrPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = VisionOcrPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn recognize_text_crosses_and_comes_back() {
    for source in ADAPTERS {
        recognize_text_over(source);
    }
}

fn recognize_text_over(source: &str) {
    let (plugin, native) = VisionOcrPlugin::scripted(ScriptedNative::new().answers("recognize_text", json!({ "text": "t", "lines": [{ "k": 1 }] })).with_table_of(source));
    let answer = plugin.recognize_text("t", &["t"]).wait().unwrap();
    assert_eq!(answer.text, "t".to_string());
    assert_eq!(answer.lines, vec![json!({ "k": 1 })]);
    assert_eq!(native.calls(), [("recognize_text".to_string(), json!({ "path": "t", "languages": ["t"] }))]);
}

#[test]
fn recognize_text_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = VisionOcrPlugin::scripted(ScriptedNative::new().answers("recognize_text", json!({ "text": "t", "lines": [{ "k": 1 }] })).with_table_of(source).without("recognize_text"));
        assert_eq!(plugin.support().check(Part::Method, "recognize_text").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.recognize_text("t", &["t"]).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn recognize_text_does_not_pass_unscripted() {
    let (plugin, _) = VisionOcrPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.recognize_text("t", &["t"]).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn supported_languages_crosses_and_comes_back() {
    for source in ADAPTERS {
        supported_languages_over(source);
    }
}

fn supported_languages_over(source: &str) {
    let (plugin, native) = VisionOcrPlugin::scripted(ScriptedNative::new().answers("supported_languages", json!({ "languages": ["t"] })).with_table_of(source));
    let answer = plugin.supported_languages().wait().unwrap();
    assert_eq!(answer.languages, vec!["t".to_string()]);
    assert_eq!(native.calls(), [("supported_languages".to_string(), json!({}))]);
}

#[test]
fn supported_languages_is_unsupported_when_the_native_table_loses_it() {
    for source in ADAPTERS {
        let (plugin, native) = VisionOcrPlugin::scripted(ScriptedNative::new().answers("supported_languages", json!({ "languages": ["t"] })).with_table_of(source).without("supported_languages"));
        assert_eq!(plugin.support().check(Part::Method, "supported_languages").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.supported_languages().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn supported_languages_does_not_pass_unscripted() {
    let (plugin, _) = VisionOcrPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.supported_languages().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
