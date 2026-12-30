//! The `scion-plugin-image-editor` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_image_editor::*;
use scion_plugin::Part;

#[test]
fn the_halves_have_the_same_table() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, _) = ImageEditorPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = ImageEditorPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn crop_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        crop_over(source);
    }
}

fn crop_over(source: &str) {
    let (plugin, native) = ImageEditorPlugin::scripted(ScriptedNative::new().answers("crop", json!({ "path": "t", "width": 7, "height": 7 })).with_table_of(source));
    let answer = plugin.crop("t", 7, 7, 7, 7).wait().unwrap();
    assert_eq!(answer.path, "t".to_string());
    assert_eq!(answer.width, 7);
    assert_eq!(answer.height, 7);
    assert_eq!(native.calls(), [("crop".to_string(), json!({ "path": "t", "x": 7, "y": 7, "width": 7, "height": 7 }))]);
}

#[test]
fn crop_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ImageEditorPlugin::scripted(ScriptedNative::new().answers("crop", json!({ "path": "t", "width": 7, "height": 7 })).with_table_of(source).without("crop"));
        assert_eq!(plugin.support().check(Part::Method, "crop").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.crop("t", 7, 7, 7, 7).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn crop_does_not_pass_unscripted() {
    let (plugin, _) = ImageEditorPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.crop("t", 7, 7, 7, 7).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn resize_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        resize_over(source);
    }
}

fn resize_over(source: &str) {
    let (plugin, native) = ImageEditorPlugin::scripted(ScriptedNative::new().answers("resize", json!({ "path": "t", "width": 7, "height": 7 })).with_table_of(source));
    let answer = plugin.resize("t", 7, 7).wait().unwrap();
    assert_eq!(answer.path, "t".to_string());
    assert_eq!(answer.width, 7);
    assert_eq!(answer.height, 7);
    assert_eq!(native.calls(), [("resize".to_string(), json!({ "path": "t", "width": 7, "height": 7 }))]);
}

#[test]
fn resize_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ImageEditorPlugin::scripted(ScriptedNative::new().answers("resize", json!({ "path": "t", "width": 7, "height": 7 })).with_table_of(source).without("resize"));
        assert_eq!(plugin.support().check(Part::Method, "resize").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.resize("t", 7, 7).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn resize_does_not_pass_unscripted() {
    let (plugin, _) = ImageEditorPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.resize("t", 7, 7).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn rotate_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        rotate_over(source);
    }
}

fn rotate_over(source: &str) {
    let (plugin, native) = ImageEditorPlugin::scripted(ScriptedNative::new().answers("rotate", json!({ "path": "t", "width": 7, "height": 7 })).with_table_of(source));
    let answer = plugin.rotate("t", 7).wait().unwrap();
    assert_eq!(answer.path, "t".to_string());
    assert_eq!(answer.width, 7);
    assert_eq!(answer.height, 7);
    assert_eq!(native.calls(), [("rotate".to_string(), json!({ "path": "t", "quarter_turns": 7 }))]);
}

#[test]
fn rotate_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ImageEditorPlugin::scripted(ScriptedNative::new().answers("rotate", json!({ "path": "t", "width": 7, "height": 7 })).with_table_of(source).without("rotate"));
        assert_eq!(plugin.support().check(Part::Method, "rotate").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.rotate("t", 7).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn rotate_does_not_pass_unscripted() {
    let (plugin, _) = ImageEditorPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.rotate("t", 7).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn apply_filter_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        apply_filter_over(source);
    }
}

fn apply_filter_over(source: &str) {
    let (plugin, native) = ImageEditorPlugin::scripted(ScriptedNative::new().answers("apply_filter", json!({ "path": "t", "width": 7, "height": 7 })).with_table_of(source));
    let answer = plugin.apply_filter("t", "t", 0.5).wait().unwrap();
    assert_eq!(answer.path, "t".to_string());
    assert_eq!(answer.width, 7);
    assert_eq!(answer.height, 7);
    assert_eq!(native.calls(), [("apply_filter".to_string(), json!({ "path": "t", "filter": "t", "amount": 0.5 }))]);
}

#[test]
fn apply_filter_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = ImageEditorPlugin::scripted(ScriptedNative::new().answers("apply_filter", json!({ "path": "t", "width": 7, "height": 7 })).with_table_of(source).without("apply_filter"));
        assert_eq!(plugin.support().check(Part::Method, "apply_filter").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.apply_filter("t", "t", 0.5).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn apply_filter_does_not_pass_unscripted() {
    let (plugin, _) = ImageEditorPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.apply_filter("t", "t", 0.5).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
