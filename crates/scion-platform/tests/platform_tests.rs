use scion_core::{Bloc, Effect, Runtime};
use scion_platform::{
    BiometricKind, Biometrics, CameraCapture, CapturedPhoto, Coordinates, DeepLinks, Location,
    MockBiometrics, MockCameraCapture, MockDeepLinks, MockLocation, MockPushToken, MockWebAuth,
    PermissionStatus, PlatformError, PushToken, WebAuth,
};

#[derive(Default, Clone, Debug, PartialEq, Eq)]
struct PlatformInboxState {
    push_tokens: Vec<String>,
    opened_urls: Vec<String>,
}

enum PlatformInboxEvent {
    TokenReceived(String),
    DeepLinkOpened(String),
}

struct PlatformInboxBloc;

impl Bloc for PlatformInboxBloc {
    type State = PlatformInboxState;
    type Event = PlatformInboxEvent;

    fn reduce(state: &mut Self::State, event: Self::Event) -> Effect<Self::Event> {
        match event {
            PlatformInboxEvent::TokenReceived(t) => state.push_tokens.push(t),
            PlatformInboxEvent::DeepLinkOpened(u) => state.opened_urls.push(u),
        }
        Effect::none()
    }
}

#[test]
fn tier_a_mock_web_auth_location_camera_and_biometrics() {
    let mut auth = MockWebAuth::returning_url("lippie://auth?code=abc123");
    let callback = auth
        .authenticate("https://auth.example.com/authorize", "lippie")
        .expect("auth succeeds");
    assert_eq!(callback, "lippie://auth?code=abc123");
    assert_eq!(
        auth.last_request(),
        Some(("https://auth.example.com/authorize", "lippie"))
    );

    let mut cancelled_auth = MockWebAuth::failing(PlatformError::Cancelled);
    assert_eq!(
        cancelled_auth.authenticate("https://auth.example.com", "lippie"),
        Err(PlatformError::Cancelled)
    );

    let sample_coords = Coordinates {
        latitude: 37.7749,
        longitude: -122.4194,
        accuracy_meters: 5.0,
        timestamp_ms: 1_700_000_000_000,
    };
    let mut loc = MockLocation::fixed(sample_coords);
    assert_eq!(loc.permission_status(), PermissionStatus::Granted);
    assert_eq!(loc.request_current_location(), Ok(sample_coords));

    let mut denied_loc = MockLocation::fixed(sample_coords).with_status(PermissionStatus::Denied);
    assert!(matches!(
        denied_loc.request_current_location(),
        Err(PlatformError::PermissionDenied(_))
    ));

    let photo = CapturedPhoto {
        bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
        width: 1920,
        height: 1080,
        timestamp_ms: 42,
    };
    let mut cam = MockCameraCapture::returning(photo.clone());
    assert_eq!(cam.capture_photo(), Ok(photo));

    let mut bio = MockBiometrics::succeeding(BiometricKind::FaceId);
    assert_eq!(bio.available_kind(), BiometricKind::FaceId);
    assert_eq!(bio.authenticate("Unlock Scion Vault"), Ok(true));
    assert_eq!(bio.last_reason(), Some("Unlock Scion Vault"));

    let mut no_bio = MockBiometrics::succeeding(BiometricKind::None);
    assert!(matches!(
        no_bio.authenticate("Unlock"),
        Err(PlatformError::Unavailable(_))
    ));
}

#[test]
fn push_token_and_deep_links_feed_directly_into_effect_dispatcher() {
    let rt = Runtime::new();
    let store = rt.create_store::<PlatformInboxBloc>(PlatformInboxState::default());
    let dispatcher = rt.store_dispatcher(store);

    let mut push = MockPushToken::new();
    push.register_token_listener(dispatcher.clone(), PlatformInboxEvent::TokenReceived);

    let mut links = MockDeepLinks::new(Some("lippie://launch".into()));
    assert_eq!(links.initial_url(), Some("lippie://launch"));
    links.register_link_listener(dispatcher, PlatformInboxEvent::DeepLinkOpened);

    push.simulate_token("apns-device-token-001");
    links.simulate_open_url("lippie://profile/hades");

    assert_eq!(push.current_token(), Some("apns-device-token-001"));
    let state = rt.enter(|| store.state());
    assert_eq!(state.push_tokens, vec!["apns-device-token-001".to_string()]);
    assert_eq!(state.opened_urls, vec!["lippie://profile/hades".to_string()]);
}

// ---- feat/native-http-and-scion-go ----

use scion_platform::http::{Api as HttpApi, HttpMethod, HttpRequest, MockHttp};
use scion_platform::{
    MockPhotoPicker, MockQrScanner, MockShareSheet, PhotoPicker, QrScanner, ShareSheet,
};

#[test]
fn mock_http_records_requests_and_returns_scripted_responses() {
    let http = MockHttp::new()
        .with_response("https://api.test/v1/ping", 200, b"pong".to_vec())
        .with_failure("https://api.test/v1/fail", PlatformError::Cancelled);

    let ok = http
        .send(HttpRequest::get("https://api.test/v1/ping").header("x-k", "v"))
        .unwrap();
    assert_eq!(ok.status, 200);
    assert!(ok.is_success());
    assert_eq!(ok.body, b"pong");

    let err = http.send(HttpRequest::post("https://api.test/v1/fail", b"{}".to_vec()));
    assert_eq!(err, Err(PlatformError::Cancelled));

    // Unscripted URL -> default empty 200.
    let def = http.send(HttpRequest::get("https://api.test/other")).unwrap();
    assert_eq!(def.status, 200);
    assert!(def.body.is_empty());

    let recorded = http.recorded_requests();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0].method, HttpMethod::Get);
    assert_eq!(
        recorded[0].headers,
        vec![("x-k".to_string(), "v".to_string())]
    );
    assert_eq!(recorded[1].method, HttpMethod::Post);
    assert_eq!(recorded[1].body, b"{}");
}

#[test]
fn capability_mocks_roundtrip_qr_photo_and_share() {
    let mut qr = MockQrScanner::returning("lippie://pay/42");
    assert_eq!(qr.scan().unwrap(), "lippie://pay/42");
    let mut qr_fail = MockQrScanner::failing(PlatformError::Cancelled);
    assert_eq!(qr_fail.scan(), Err(PlatformError::Cancelled));

    let mut picker = MockPhotoPicker::returning(vec![1, 2, 3]);
    assert_eq!(picker.pick_image().unwrap(), vec![1, 2, 3]);

    let mut share = MockShareSheet::new();
    share
        .share("Check this out", Some("https://lippie.com"))
        .unwrap();
    assert_eq!(
        share.last_shared(),
        Some(("Check this out", Some("https://lippie.com")))
    );
}
