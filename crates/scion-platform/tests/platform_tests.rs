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
