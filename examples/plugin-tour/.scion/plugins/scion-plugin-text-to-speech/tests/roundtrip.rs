//! The `scion-plugin-text-to-speech` client over the method tables of its own adapters.

#![forbid(unsafe_code)]

use scion_plugin_text_to_speech::*;
use scion_plugin::Part;

#[test]
fn the_halves_have_the_same_table() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, _) = TextToSpeechPlugin::scripted(ScriptedNative::new().with_table_of(source));
        let support = plugin.support();
        assert_eq!((support.gaps(), support.extra()), (&[][..], &[][..]));
    }
}

#[test]
fn a_build_without_the_native_half_is_blocked() {
    let failure = TextToSpeechPlugin::linked().err().map(|failure| failure.outcome);
    assert_eq!(failure, Some(Outcome::Blocked));
}

#[test]
fn speak_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        speak_over(source);
    }
}

fn speak_over(source: &str) {
    let (plugin, native) = TextToSpeechPlugin::scripted(ScriptedNative::new().answers("speak", json!({ "finished": true })).with_table_of(source));
    let answer = plugin.speak("t", Some("t"), Some(0.5), Some(0.5)).wait().unwrap();
    assert!(answer.finished);
    assert_eq!(native.calls(), [("speak".to_string(), json!({ "text": "t", "voice": "t", "rate": 0.5, "pitch": 0.5 }))]);
}

#[test]
fn speak_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = TextToSpeechPlugin::scripted(ScriptedNative::new().answers("speak", json!({ "finished": true })).with_table_of(source).without("speak"));
        assert_eq!(plugin.support().check(Part::Method, "speak").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.speak("t", Some("t"), Some(0.5), Some(0.5)).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn speak_does_not_pass_unscripted() {
    let (plugin, _) = TextToSpeechPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.speak("t", Some("t"), Some(0.5), Some(0.5)).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn stop_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        stop_over(source);
    }
}

fn stop_over(source: &str) {
    let (plugin, native) = TextToSpeechPlugin::scripted(ScriptedNative::new().answers("stop", Value::Null).with_table_of(source));
    assert_eq!(plugin.stop().wait(), Ok(()));
    assert_eq!(native.calls(), [("stop".to_string(), json!({}))]);
}

#[test]
fn stop_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = TextToSpeechPlugin::scripted(ScriptedNative::new().answers("stop", Value::Null).with_table_of(source).without("stop"));
        assert_eq!(plugin.support().check(Part::Method, "stop").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.stop().wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn stop_does_not_pass_unscripted() {
    let (plugin, _) = TextToSpeechPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.stop().wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn voices_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        voices_over(source);
    }
}

fn voices_over(source: &str) {
    let (plugin, native) = TextToSpeechPlugin::scripted(ScriptedNative::new().answers("voices", json!({ "voices": [{ "k": 1 }] })).with_table_of(source));
    let answer = plugin.voices(Some("t")).wait().unwrap();
    assert_eq!(answer.voices, vec![json!({ "k": 1 })]);
    assert_eq!(native.calls(), [("voices".to_string(), json!({ "language": "t" }))]);
}

#[test]
fn voices_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = TextToSpeechPlugin::scripted(ScriptedNative::new().answers("voices", json!({ "voices": [{ "k": 1 }] })).with_table_of(source).without("voices"));
        assert_eq!(plugin.support().check(Part::Method, "voices").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.voices(Some("t")).wait().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn voices_does_not_pass_unscripted() {
    let (plugin, _) = TextToSpeechPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.voices(Some("t")).wait().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}

#[test]
fn watch_speech_crosses_and_comes_back() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        watch_speech_over(source);
    }
}

fn watch_speech_over(source: &str) {
    let (plugin, native) = TextToSpeechPlugin::scripted(ScriptedNative::new().stays_open("watch_speech").with_table_of(source));
    let mut events = plugin.watch_speech();
    assert!(native.emit("watch_speech", json!({ "event": "t", "start": 7, "length": 7 })));
    let answer = events.wait_next().unwrap().unwrap();
    assert_eq!(answer.event, "t".to_string());
    assert_eq!(answer.start, Some(7));
    assert_eq!(answer.length, Some(7));
    // The native half goes on, and the reader hears it.
    assert!(native.emit("watch_speech", json!({ "event": "t", "start": 7, "length": 7 })));
    assert!(events.wait_next().unwrap().is_ok());
    drop(events);
    assert_eq!(native.cancelled(), ["watch_speech"]);
    assert_eq!(native.calls(), [("watch_speech".to_string(), json!({}))]);
}

#[test]
fn watch_speech_is_unsupported_when_the_native_table_loses_it() {
    for source in [IOS_ADAPTER_TEMPLATE, ANDROID_ADAPTER_TEMPLATE] {
        let (plugin, native) = TextToSpeechPlugin::scripted(ScriptedNative::new().stays_open("watch_speech").with_table_of(source).without("watch_speech"));
        assert_eq!(plugin.support().check(Part::Method, "watch_speech").unwrap_err().outcome, Outcome::Unsupported);
        let end: Result<(), NativeFailure> = plugin.watch_speech().wait_next().unwrap().map(|_| ());
        assert_eq!(end.unwrap_err().code, "method_missing");
        assert!(native.calls().is_empty(), "nothing crossed");
    }
}

#[test]
fn watch_speech_does_not_pass_unscripted() {
    let (plugin, _) = TextToSpeechPlugin::scripted(ScriptedNative::new());
    let end: Result<(), NativeFailure> = plugin.watch_speech().wait_next().unwrap().map(|_| ());
    assert_eq!(end.unwrap_err().outcome, Outcome::NotExecuted);
}
