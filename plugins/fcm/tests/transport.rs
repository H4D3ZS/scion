//! Firebase as the transport of `sdk::push`, over a native half that this test writes.

use scion_core::Failure;
use scion_platform::sdk::push::{self, PushToken, Service};
use scion_plugin_fcm::{ADAPTER, Fcm, LIBRARY, NativeFailure, Outcome, ScriptedNative, install_over};
use serde_json::Value;

#[test]
fn a_registration_ends_with_the_id_or_with_the_reason() {
    let refusal = NativeFailure::new(Outcome::Blocked, "no_project", "the app has no Firebase project");
    let (fcm, _) = Fcm::scripted(ScriptedNative::new().with_table_of(ADAPTER).refuses("register", refusal));
    assert!(fcm.support().gaps().is_empty(), "both halves have one table");
    install_over(fcm);
    assert!(matches!(push::device_token().wait(), Err(Failure::Blocked(why)) if why.contains("no Firebase project")));

    let (fcm, _) = Fcm::scripted(ScriptedNative::new().answers("register", Value::Null));
    install_over(fcm);
    let answer = push::device_token();
    // Google tells the service, some time after it has taken the request.
    push::dispatch_token(PushToken { platform: "android", token: "fid-1".into() });
    let token = answer.wait().unwrap();
    assert_eq!((token.token.expose().as_str(), token.service), ("fid-1", Service::Transport("fcm")));

    let (fcm, native) = Fcm::scripted(ScriptedNative::new().answers("unregister", Value::Null));
    install_over(fcm);
    assert_eq!(push::unregister().wait(), Ok(()));
    assert_eq!(native.calls().len(), 1, "Google was told");
    let offline = NativeFailure::new(Outcome::Failed, "offline", "Google's services did not answer");
    let (fcm, _) = Fcm::scripted(ScriptedNative::new().refuses("unregister", offline));
    install_over(fcm);
    assert!(matches!(push::unregister().wait(), Err(Failure::Failed(why)) if why.contains("did not answer")));
}

#[test]
fn the_manifest_names_the_library_and_what_the_system_starts() {
    let manifest = include_str!("../scion-plugin.toml");
    let service = include_str!("../native/android/ScionMessagingService.java");
    assert!(manifest.contains(LIBRARY) && manifest.contains("datastore-preferences:1.2.1"));
    assert!(service.contains("package dev.scion.plugin.fcm;") && manifest.contains("dev.scion.plugin.fcm.ScionMessagingService"));
    assert!(manifest.contains("firebase_messaging_auto_init_enabled\" android:value=\"false\""));
}
