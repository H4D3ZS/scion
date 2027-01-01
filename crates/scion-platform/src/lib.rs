//! Secure storage, the native SDK modules ([`sdk`]), and capability traits.
//!
//! [`SecureStorage`] has iOS and Android backends. The other traits in this file (`WebAuth`,
//! `Location`, `CameraCapture`, `Biometrics`, `PushToken`, `DeepLinks`, `QrScanner`, `PhotoPicker`,
//! `ShareSheet`, `Clipboard`, `Haptics`) and [`http::Api`] are interfaces only: bring your own
//! implementation, or use the [`sdk`] module each one names. The `Mock*` host implementations exist in debug builds only, so a release app can
//! never ship a fake keystore, biometric prompt or auth flow by accident.
//!
//! All user-facing platform abstractions are 100% Safe Rust (`#![forbid(unsafe_code)]`) and
//! integrate directly with `scion-core`'s [`EffectDispatcher`] for unidirectional BLoC flows.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod browser;
pub mod http;
pub mod plugin_bridge;
pub mod qr;
pub mod secure;
pub mod sdk;
pub mod speech;
pub use storage::owed::may_hold_former_data;
pub use storage::person::signed_out;
pub mod storage;

#[cfg(debug_assertions)]
use std::collections::HashMap;
use std::fmt;

use scion_core::EffectDispatcher;
pub use scion_core::LifecycleEvent;

/// Haptic feedback intensity levels supported by iOS `UIImpactFeedbackGenerator` and
/// Android `HapticFeedbackConstants`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HapticStyle {
    /// Subtle tap confirmation.
    Light,
    /// Standard action feedback.
    Medium,
    /// Strong confirmation or destructive action feedback.
    Heavy,
    /// Selection tick feedback.
    Selection,
}

/// Lets either `HapticStyle` in `scion_ui::prelude` feed `NodeBuilder::haptic`.
impl From<HapticStyle> for scion_core::HapticStyle {
    fn from(style: HapticStyle) -> Self {
        match style {
            HapticStyle::Light => Self::Light,
            HapticStyle::Medium => Self::Medium,
            HapticStyle::Heavy => Self::Heavy,
            HapticStyle::Selection => Self::Selection,
        }
    }
}

/// Cross-platform runtime permission state returned by OS capability APIs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PermissionStatus {
    /// The user granted permission.
    Granted,
    /// The user explicitly denied permission.
    Denied,
    /// Restricted by parental controls or enterprise MDM policy.
    Restricted,
    /// Permission has not been requested yet.
    NotDetermined,
}

/// Unified error returned by Tier-A cross-platform native capabilities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformError {
    /// The required OS permission was denied or restricted.
    PermissionDenied(String),
    /// The user cancelled the native modal prompt or auth sheet.
    Cancelled,
    /// The capability or hardware sensor is unavailable on this device.
    Unavailable(String),
    /// An underlying OS framework error occurred.
    System(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PermissionDenied(msg) => write!(f, "permission denied: {msg}"),
            Self::Cancelled => write!(f, "operation cancelled by user"),
            Self::Unavailable(msg) => write!(f, "capability unavailable: {msg}"),
            Self::System(msg) => write!(f, "platform error: {msg}"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// Cross-platform encrypted key-value store backed by the iOS Keychain (`Security.framework`)
/// and the Android Keystore (an AES-GCM key wrapping values in `SharedPreferences`). Open the
/// device backend with [`secure::open`]; `MockSecureStorage` exists in debug builds only.
///
/// What is stored with [`Self::set`] stays on this device. A backup does not take it to another, and on
/// Android it does not survive reinstalling the app either. [`secure::Vault`] can tell a value that was
/// lost that way from one that was never there.
pub trait SecureStorage {
    /// Error type returned by the platform keystore backend.
    type Error;

    /// Stores `value` encrypted under `key`.
    fn set(&mut self, key: &str, value: &[u8]) -> Result<(), Self::Error>;

    /// Reads the decrypted bytes stored under `key`, or `Ok(None)` when this installation has none.
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Removes `key` from secure storage.
    fn delete(&mut self, key: &str) -> Result<(), Self::Error>;

    /// Whether `key` holds something that an earlier installation stored and this one can never read. The
    /// default is for backends whose items disappear instead.
    fn left_behind(&self, _key: &str) -> Result<bool, Self::Error> {
        Ok(false)
    }

    /// [`Self::set`] for a value that may move to the user's next device in an encrypted backup. `None`, with
    /// nothing stored, where the platform has no such thing.
    fn set_moving(&mut self, _key: &str, _value: &[u8]) -> Option<Result<(), Self::Error>> {
        None
    }
}

/// Deterministic in-memory host mock for [`SecureStorage`].
#[derive(Clone, Default)]
#[cfg(debug_assertions)]
pub struct MockSecureStorage {
    items: HashMap<String, Vec<u8>>,
}

#[cfg(debug_assertions)]
impl MockSecureStorage {
    /// Creates an empty mock keystore.
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeds `key` with `value`, returning `self` for chaining.
    pub fn with_item(mut self, key: impl Into<String>, value: impl Into<Vec<u8>>) -> Self {
        self.items.insert(key.into(), value.into());
        self
    }
}

#[cfg(debug_assertions)]
impl SecureStorage for MockSecureStorage {
    type Error = PlatformError;

    fn set(&mut self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
        self.items.insert(key.to_string(), value.to_vec());
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
        Ok(self.items.get(key).cloned())
    }

    fn delete(&mut self, key: &str) -> Result<(), Self::Error> {
        self.items.remove(key);
        Ok(())
    }
}

/// System clipboard interface.
///
/// Interface only: Scion ships no implementation. Bring your own, or use [`sdk::clipboard`].
pub trait Clipboard {
    /// Copies UTF-8 text to the OS pasteboard.
    fn set_text(&mut self, text: &str);

    /// Reads UTF-8 text from the OS pasteboard, if available.
    fn get_text(&self) -> Option<String>;
}

/// Tactile haptic feedback interface.
///
/// Interface only: Scion ships no implementation. Bring your own, or use [`sdk::haptics`].
pub trait Haptics {
    /// Triggers a single platform haptic impulse.
    fn impact(&mut self, style: HapticStyle);
}

// ============================================================================
// Tier-A Native Platform APIs + Deterministic Host Mocks
// ============================================================================

/// OAuth / OIDC browser authentication session.
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own,
/// for example over `ASWebAuthenticationSession` and Chrome Custom Tabs, or use a web view with a
/// callback URL (`WebViewPolicy::with_callback`).
pub trait WebAuth {
    /// Launches an ephemeral system authentication sheet for `auth_url` expecting a redirect
    /// matching `callback_scheme`, returning the full redirect callback URL on success.
    fn authenticate(
        &mut self,
        auth_url: &str,
        callback_scheme: &str,
    ) -> Result<String, PlatformError>;
}

/// Deterministic host mock for [`WebAuth`] used in desktop tests and `scion verify`.
#[derive(Clone, Debug)]
#[cfg(debug_assertions)]
pub struct MockWebAuth {
    response: Result<String, PlatformError>,
    last_request: Option<(String, String)>,
}

#[cfg(debug_assertions)]
impl MockWebAuth {
    /// Creates a mock returning `Ok(callback_url)` on every authentication request.
    pub fn returning_url(callback_url: impl Into<String>) -> Self {
        Self {
            response: Ok(callback_url.into()),
            last_request: None,
        }
    }

    /// Creates a mock returning `Err(error)` on every authentication request.
    pub fn failing(error: PlatformError) -> Self {
        Self {
            response: Err(error),
            last_request: None,
        }
    }

    /// Returns the most recent `(auth_url, callback_scheme)` passed to [`WebAuth::authenticate`].
    pub fn last_request(&self) -> Option<(&str, &str)> {
        self.last_request
            .as_ref()
            .map(|(url, scheme)| (url.as_str(), scheme.as_str()))
    }
}

#[cfg(debug_assertions)]
impl WebAuth for MockWebAuth {
    fn authenticate(
        &mut self,
        auth_url: &str,
        callback_scheme: &str,
    ) -> Result<String, PlatformError> {
        self.last_request = Some((auth_url.to_string(), callback_scheme.to_string()));
        self.response.clone()
    }
}

/// Geographic coordinate sample returned by [`Location`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coordinates {
    /// Latitude in WGS-84 decimal degrees.
    pub latitude: f64,
    /// Longitude in WGS-84 decimal degrees.
    pub longitude: f64,
    /// Horizontal accuracy radius in meters.
    pub accuracy_meters: f32,
    /// Sample timestamp in milliseconds.
    pub timestamp_ms: u64,
}

/// Location services interface.
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own,
/// or use [`sdk::location`].
pub trait Location {
    /// Returns the current OS location permission status.
    fn permission_status(&self) -> PermissionStatus;

    /// Requests a one-shot current device location fix.
    fn request_current_location(&mut self) -> Result<Coordinates, PlatformError>;
}

/// Deterministic host mock for [`Location`].
#[derive(Clone, Debug)]
#[cfg(debug_assertions)]
pub struct MockLocation {
    status: PermissionStatus,
    coords: Coordinates,
}

#[cfg(debug_assertions)]
impl MockLocation {
    /// Creates a mock with granted permission and fixed coordinates.
    pub fn fixed(coords: Coordinates) -> Self {
        Self {
            status: PermissionStatus::Granted,
            coords,
        }
    }

    /// Overrides the simulated OS permission status.
    pub fn with_status(mut self, status: PermissionStatus) -> Self {
        self.status = status;
        self
    }
}

#[cfg(debug_assertions)]
impl Location for MockLocation {
    fn permission_status(&self) -> PermissionStatus {
        self.status
    }

    fn request_current_location(&mut self) -> Result<Coordinates, PlatformError> {
        match self.status {
            PermissionStatus::Granted => Ok(self.coords),
            PermissionStatus::Denied | PermissionStatus::Restricted => Err(
                PlatformError::PermissionDenied("location permission not granted".into()),
            ),
            PermissionStatus::NotDetermined => Err(PlatformError::PermissionDenied(
                "location permission not determined".into(),
            )),
        }
    }
}

/// Still photograph captured via [`CameraCapture`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedPhoto {
    /// Encoded image payload (JPEG or PNG bytes).
    pub bytes: Vec<u8>,
    /// Pixel width of the captured image.
    pub width: u32,
    /// Pixel height of the captured image.
    pub height: u32,
    /// Capture timestamp in milliseconds.
    pub timestamp_ms: u64,
}

/// Camera capture interface.
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own,
/// or use [`sdk::camera`].
pub trait CameraCapture {
    /// Returns the current camera permission status.
    fn permission_status(&self) -> PermissionStatus;

    /// Captures a single still photo.
    fn capture_photo(&mut self) -> Result<CapturedPhoto, PlatformError>;
}

/// Deterministic host mock for [`CameraCapture`].
#[derive(Clone, Debug)]
#[cfg(debug_assertions)]
pub struct MockCameraCapture {
    status: PermissionStatus,
    photo: CapturedPhoto,
}

#[cfg(debug_assertions)]
impl MockCameraCapture {
    /// Creates a mock returning `photo` whenever camera permission is granted.
    pub fn returning(photo: CapturedPhoto) -> Self {
        Self {
            status: PermissionStatus::Granted,
            photo,
        }
    }

    /// Overrides the simulated camera permission status.
    pub fn with_status(mut self, status: PermissionStatus) -> Self {
        self.status = status;
        self
    }
}

#[cfg(debug_assertions)]
impl CameraCapture for MockCameraCapture {
    fn permission_status(&self) -> PermissionStatus {
        self.status
    }

    fn capture_photo(&mut self) -> Result<CapturedPhoto, PlatformError> {
        if self.status != PermissionStatus::Granted {
            return Err(PlatformError::PermissionDenied(
                "camera permission not granted".into(),
            ));
        }
        Ok(self.photo.clone())
    }
}

/// Native biometric authenticator hardware type reported by the OS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BiometricKind {
    /// Apple Face ID.
    FaceId,
    /// Apple Touch ID.
    TouchId,
    /// Android fingerprint sensor.
    Fingerprint,
    /// Android Class 3 strong biometric (face/iris/fingerprint).
    StrongBiometric,
    /// No biometric hardware enrolled or available.
    None,
}

/// Biometric authentication interface.
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own,
/// or use [`sdk::biometrics`].
pub trait Biometrics {
    /// Reports the strongest enrolled biometric modality available on the device.
    fn available_kind(&self) -> BiometricKind;

    /// Prompts the user to authenticate with biometrics displaying `reason`.
    fn authenticate(&mut self, reason: &str) -> Result<bool, PlatformError>;
}

/// Deterministic host mock for [`Biometrics`].
#[derive(Clone, Debug)]
#[cfg(debug_assertions)]
pub struct MockBiometrics {
    kind: BiometricKind,
    outcome: Result<bool, PlatformError>,
    last_reason: Option<String>,
}

#[cfg(debug_assertions)]
impl MockBiometrics {
    /// Creates a mock simulating an enrolled biometric authenticator that succeeds.
    pub fn succeeding(kind: BiometricKind) -> Self {
        Self {
            kind,
            outcome: Ok(true),
            last_reason: None,
        }
    }

    /// Creates a mock that returns a specific result (`Ok(false)` or `Err(...)`).
    pub fn with_outcome(kind: BiometricKind, outcome: Result<bool, PlatformError>) -> Self {
        Self {
            kind,
            outcome,
            last_reason: None,
        }
    }

    /// Returns the most recent localized reason passed to [`Biometrics::authenticate`].
    pub fn last_reason(&self) -> Option<&str> {
        self.last_reason.as_deref()
    }
}

#[cfg(debug_assertions)]
impl Biometrics for MockBiometrics {
    fn available_kind(&self) -> BiometricKind {
        self.kind
    }

    fn authenticate(&mut self, reason: &str) -> Result<bool, PlatformError> {
        self.last_reason = Some(reason.to_string());
        if self.kind == BiometricKind::None {
            return Err(PlatformError::Unavailable(
                "no biometric hardware enrolled".into(),
            ));
        }
        self.outcome.clone()
    }
}

/// Push notification device token registration.
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own,
/// or use [`sdk::push`] (remote tokens on iOS; Android needs a transport you supply).
///
/// Feeds token updates directly into a BLoC [`scion_core::Store`] via [`EffectDispatcher`].
pub trait PushToken<E: 'static> {
    /// Registers an [`EffectDispatcher`] + event mapper invoked whenever the OS issues or rotates
    /// the device's push notification token.
    fn register_token_listener(
        &mut self,
        dispatcher: EffectDispatcher<E>,
        map_event: impl Fn(String) -> E + 'static,
    );

    /// Returns the most recently received device push token, if any.
    fn current_token(&self) -> Option<&str>;
}

/// Boxed string-callback listeners (aliased to satisfy `clippy::type_complexity`).
#[cfg(debug_assertions)]
type StrListeners = Vec<Box<dyn Fn(&str)>>;

/// Deterministic host mock for [`PushToken`] delivering simulated APNs/FCM tokens directly
/// into `scion_core::EffectDispatcher`.
#[cfg(debug_assertions)]
pub struct MockPushToken<E: 'static> {
    token: Option<String>,
    listeners: StrListeners,
    _marker: std::marker::PhantomData<E>,
}

#[cfg(debug_assertions)]
impl<E: 'static> Default for MockPushToken<E> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(debug_assertions)]
impl<E: 'static> MockPushToken<E> {
    /// Creates an empty mock push token hub.
    pub fn new() -> Self {
        Self {
            token: None,
            listeners: Vec::new(),
            _marker: std::marker::PhantomData,
        }
    }

    /// Simulates the OS delivering a fresh APNs/FCM device token, immediately dispatching mapped
    /// events into every registered [`EffectDispatcher`].
    pub fn simulate_token(&mut self, token: impl Into<String>) {
        let token = token.into();
        for listener in &self.listeners {
            listener(&token);
        }
        self.token = Some(token);
    }
}

#[cfg(debug_assertions)]
impl<E: 'static> PushToken<E> for MockPushToken<E> {
    fn register_token_listener(
        &mut self,
        dispatcher: EffectDispatcher<E>,
        map_event: impl Fn(String) -> E + 'static,
    ) {
        self.listeners.push(Box::new(move |token: &str| {
            dispatcher.dispatch(map_event(token.to_string()));
        }));
    }

    fn current_token(&self) -> Option<&str> {
        self.token.as_deref()
    }
}

/// Incoming Universal Link / Android App Link listener feeding URLs directly into
/// a BLoC [`scion_core::Store`] via [`EffectDispatcher`].
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own;
/// `scion-router`'s `Router::handle_deep_link` routes a URL you pass to it.
pub trait DeepLinks<E: 'static> {
    /// Registers an [`EffectDispatcher`] + event mapper invoked whenever the OS opens the app via
    /// a custom URL scheme, Universal Link, or Android App Link.
    fn register_link_listener(
        &mut self,
        dispatcher: EffectDispatcher<E>,
        map_event: impl Fn(String) -> E + 'static,
    );

    /// Returns the initial launch URL if the app was cold-started from a deep link.
    fn initial_url(&self) -> Option<&str>;
}

/// Deterministic host mock for [`DeepLinks`] feeding simulated incoming URLs directly into
/// [`EffectDispatcher`].
#[cfg(debug_assertions)]
pub struct MockDeepLinks<E: 'static> {
    initial_url: Option<String>,
    listeners: StrListeners,
    _marker: std::marker::PhantomData<E>,
}

#[cfg(debug_assertions)]
impl<E: 'static> Default for MockDeepLinks<E> {
    fn default() -> Self {
        Self::new(None)
    }
}

#[cfg(debug_assertions)]
impl<E: 'static> MockDeepLinks<E> {
    /// Creates a mock deep-link hub with an optional cold-start launch URL.
    pub fn new(initial_url: Option<String>) -> Self {
        Self {
            initial_url,
            listeners: Vec::new(),
            _marker: std::marker::PhantomData,
        }
    }

    /// Simulates the OS routing an incoming deep link URL to the app.
    pub fn simulate_open_url(&mut self, url: impl Into<String>) {
        let url = url.into();
        for listener in &self.listeners {
            listener(&url);
        }
        self.initial_url = Some(url);
    }
}

#[cfg(debug_assertions)]
impl<E: 'static> DeepLinks<E> for MockDeepLinks<E> {
    fn register_link_listener(
        &mut self,
        dispatcher: EffectDispatcher<E>,
        map_event: impl Fn(String) -> E + 'static,
    ) {
        self.listeners.push(Box::new(move |url: &str| {
            dispatcher.dispatch(map_event(url.to_string()));
        }));
    }

    fn initial_url(&self) -> Option<&str> {
        self.initial_url.as_deref()
    }
}

/// Camera QR / barcode scanner interface.
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own,
/// or use [`sdk::camera`], which scans QR codes.
pub trait QrScanner {
    /// Presents the native scanner and returns the first decoded payload string.
    fn scan(&mut self) -> Result<String, PlatformError>;
}

/// Deterministic host mock for [`QrScanner`].
#[derive(Clone, Debug)]
#[cfg(debug_assertions)]
pub struct MockQrScanner {
    response: Result<String, PlatformError>,
}

#[cfg(debug_assertions)]
impl MockQrScanner {
    /// Creates a mock returning `payload` on every scan.
    pub fn returning(payload: impl Into<String>) -> Self {
        Self {
            response: Ok(payload.into()),
        }
    }

    /// Creates a mock returning `error` on every scan.
    pub fn failing(error: PlatformError) -> Self {
        Self {
            response: Err(error),
        }
    }
}

#[cfg(debug_assertions)]
impl QrScanner for MockQrScanner {
    fn scan(&mut self) -> Result<String, PlatformError> {
        self.response.clone()
    }
}

/// System photo picker interface.
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own,
/// or use [`sdk::photos`].
pub trait PhotoPicker {
    /// Presents the native picker and returns the selected image's encoded bytes.
    fn pick_image(&mut self) -> Result<Vec<u8>, PlatformError>;
}

/// Deterministic host mock for [`PhotoPicker`].
#[derive(Clone, Debug)]
#[cfg(debug_assertions)]
pub struct MockPhotoPicker {
    response: Result<Vec<u8>, PlatformError>,
}

#[cfg(debug_assertions)]
impl MockPhotoPicker {
    /// Creates a mock returning `bytes` on every pick.
    pub fn returning(bytes: Vec<u8>) -> Self {
        Self {
            response: Ok(bytes),
        }
    }

    /// Creates a mock returning `error` on every pick (e.g. a cancelled picker).
    pub fn failing(error: PlatformError) -> Self {
        Self {
            response: Err(error),
        }
    }
}

#[cfg(debug_assertions)]
impl PhotoPicker for MockPhotoPicker {
    fn pick_image(&mut self) -> Result<Vec<u8>, PlatformError> {
        self.response.clone()
    }
}

/// Native share sheet interface.
///
/// Interface only: Scion ships a debug mock and no iOS or Android implementation. Bring your own,
/// or use [`sdk::share`].
pub trait ShareSheet {
    /// Presents the native share sheet for `text` and optional `url`.
    fn share(&mut self, text: &str, url: Option<&str>) -> Result<(), PlatformError>;
}

/// Deterministic host mock for [`ShareSheet`], recording the last shared payload.
#[derive(Clone, Debug, Default)]
#[cfg(debug_assertions)]
pub struct MockShareSheet {
    last_shared: Option<(String, Option<String>)>,
}

#[cfg(debug_assertions)]
impl MockShareSheet {
    /// Creates an empty mock.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the most recent `(text, url)` passed to [`ShareSheet::share`].
    pub fn last_shared(&self) -> Option<(&str, Option<&str>)> {
        self.last_shared
            .as_ref()
            .map(|(text, url)| (text.as_str(), url.as_deref()))
    }
}

#[cfg(debug_assertions)]
impl ShareSheet for MockShareSheet {
    fn share(&mut self, text: &str, url: Option<&str>) -> Result<(), PlatformError> {
        self.last_shared = Some((text.to_string(), url.map(str::to_string)));
        Ok(())
    }
}
