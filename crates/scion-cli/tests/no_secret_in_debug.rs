//! A type that holds a credential does not print it. Nothing printed these when this was written; it keeps a
//! `{:?}` in an error message or a log line from being the first that does.

use std::fmt::Debug;
use std::path::PathBuf;

use scion_cli::go::{QrPreviewManifest, QrServeState};
use scion_cli::hot_dev::{Device, HotDevOptions};
use scion_cli::ios_deploy::parse_deploy_args;
use scion_cli::ship::{IosSigningConfig, ShipOptions, ShipPlatform};
use scion_core::Redacted;
use scion_net::SseEvent;
use scion_net::ws::{Message, SocketEvent};

const SECRET: &str = "hunter2-correct-horse";

/// Both forms of `Debug`. The field is there and says that it is hidden; its value is in neither.
#[track_caller]
fn shown(value: &impl Debug) -> String {
    let text = format!("{value:?}\n{value:#?}");
    assert!(!text.contains("hunter2"), "{text}");
    assert!(text.contains("[REDACTED]"), "{text}");
    text
}

#[test]
fn what_ships_an_app_prints_no_password() {
    let mut opts = ShipOptions::new(ShipPlatform::Ios, "demo", PathBuf::from("/tmp/demo"));
    opts.p12_password = Some(Redacted::new(SECRET.to_string()));
    opts.keystore_pass = Some(Redacted::new(SECRET.to_string()));
    opts.key_pass = Some(Redacted::new(SECRET.to_string()));
    let text = shown(&opts);
    assert_eq!(text.matches("[REDACTED]").count(), 6, "three passwords, in both forms: {text}");
    // What is no secret is still there to read.
    assert!(text.contains("\"demo\"") && text.contains("/tmp/demo"), "{text}");

    let signing = IosSigningConfig::P12 { path: PathBuf::from("id.p12"), password: SECRET.to_string(), bundle_id: "com.example.demo".into() };
    let text = shown(&signing);
    assert!(text.contains("id.p12") && text.contains("com.example.demo"), "{text}");

    let mut deploy = parse_deploy_args(&[]).unwrap();
    deploy.p12_password = Some(Redacted::new(SECRET.to_string()));
    shown(&deploy);
}

#[test]
fn what_pairs_with_a_device_prints_no_token() {
    let dev = HotDevOptions {
        package: "demo".into(),
        project_root: PathBuf::from("/tmp/demo"),
        device: Device::Host("192.168.1.20".into(), 9229),
        port: 9229,
        token: Some(SECRET.to_string()),
        no_watch: false,
        no_install: false,
        guest: None,
        entry: "demo::app".into(),
        keys: None,
    };
    let text = shown(&dev);
    assert!(text.contains("192.168.1.20") && text.contains("demo::app"), "{text}");

    // The token is also the first part of both addresses in the manifest.
    let manifest = QrPreviewManifest {
        schema_version: 1,
        package: "demo".into(),
        sha256: "ab".repeat(32),
        wasm_bytes: 3,
        abi_version: 2,
        revision: 7,
        wasm_url: format!("http://192.168.1.20:8080/{SECRET}/app.wasm"),
        events_url: format!("http://192.168.1.20:8080/{SECRET}/events"),
    };
    let state = QrServeState { manifest, wasm: vec![0, 1, 2], token: SECRET.to_string() };
    let text = shown(&state);
    assert!(text.contains("wasm_bytes: 3") && text.contains("revision: 7"), "{text}");
}

/// A stream of tokens is the common case, and an app that logs its events logs the answer. These say how much
/// arrived, as `Request` and `Response` do.
#[test]
fn what_a_stream_carries_is_not_in_a_log() {
    let event = SseEvent { event: "token".into(), data: SECRET.into(), id: Some(SECRET.into()) };
    let text = Message::Text(SECRET.into());
    let binary = Message::Binary(SECRET.as_bytes().to_vec());
    let arrived = SocketEvent::Message(text.clone());
    let shown = format!("{event:?} {event:#?} {text:?} {binary:?} {binary:#?} {arrived:?}");
    // `Debug` prints bytes as numbers.
    assert!(!shown.contains("hunter2") && !shown.contains("104, 117") && !shown.contains("104,\n"), "{shown}");
    assert!(shown.contains("token") && shown.contains(&SECRET.len().to_string()), "{shown}");
}
