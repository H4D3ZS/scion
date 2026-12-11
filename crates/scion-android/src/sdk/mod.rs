//! Native Android backends for the Wave 1 SDK, each behind its `sdk-*` Cargo feature. Each
//! provider calls a helper method on the runner's `ScionHost` over JNI (NotificationManager /
//! NotificationChannel, the system Vibrator, and runtime permission checks). Installed into the
//! `scion_platform::sdk` registries at boot by [`install_all`].

use std::sync::OnceLock;

use jni::objects::{Global, JObject};
#[cfg(any(feature = "sdk-haptics", feature = "sdk-push", feature = "sdk-filesystem", feature = "sdk-clipboard", feature = "sdk-share", feature = "sdk-system-ui", feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-document-picker", feature = "sdk-audio", feature = "sdk-media-library", feature = "sdk-photos", feature = "sdk-camera", feature = "sdk-video"))]
use jni::objects::JValue;
use jni::JavaVM;
use jni::jni_sig;
#[cfg(any(feature = "sdk-permissions", feature = "sdk-push", feature = "sdk-haptics"))]
use jni::jni_str;

#[cfg(feature = "sdk-haptics")]
use scion_platform::sdk::haptics::{HapticProvider, ImpactStyle, NotificationFeedback};
#[cfg(feature = "sdk-permissions")]
use scion_platform::sdk::permissions::{Permission, PermissionProvider};
#[cfg(any(feature = "sdk-permissions", feature = "sdk-push"))]
use scion_platform::sdk::PermissionStatus;
#[cfg(feature = "sdk-push")]
use scion_platform::PlatformError;
#[cfg(feature = "sdk-push")]
use scion_platform::sdk::push::{LocalNotification, PushProvider};

/// The JVM handle and `ScionHost` global reference the SDK providers call into.
struct SdkHost {
    vm: JavaVM,
    host: Global<JObject<'static>>,
}

static SDK_HOST: OnceLock<SdkHost> = OnceLock::new();

/// Records the JVM and `ScionHost` reference for the SDK providers (called from `nativeInit`).
pub fn set_host(vm: JavaVM, host: Global<JObject<'static>>) {
    let _ = SDK_HOST.set(SdkHost { vm, host });
}

/// Runs `f` with a JNI env attached to the current thread and the `ScionHost` object. A failure
/// (no host yet, attach error, Java exception) is swallowed so an SDK call never panics across FFI.
fn with_host<T>(
    f: impl for<'e> FnOnce(&mut jni::Env<'e>, &JObject<'e>) -> jni::errors::Result<T>,
) -> Option<T> {
    let state = SDK_HOST.get()?;
    state
        .vm
        .attach_current_thread(|env| -> jni::errors::Result<T> {
            let host = env.new_local_ref(state.host.as_obj())?;
            f(env, &host)
        })
        .ok()
}

/// Installs every enabled native SDK backend. Called once from `nativeInit`.
pub fn install_all() {
    #[cfg(feature = "sdk-haptics")]
    scion_platform::sdk::haptics::install(AndroidHaptics);
    #[cfg(feature = "sdk-permissions")]
    scion_platform::sdk::permissions::install(AndroidPermissions);
    #[cfg(feature = "sdk-push")]
    {
        scion_platform::sdk::push::install(AndroidPush);
        // Ensure the default notification channel exists up front (API 26+).
        let _ = with_host(|env, host| {
            env.call_method(host, jni_str!("scionEnsureNotificationChannel"), jni_sig!("()V"), &[])?;
            Ok(())
        });
    }
    #[cfg(feature = "sdk-filesystem")]
    scion_platform::sdk::filesystem::install(AndroidDirs);
    #[cfg(feature = "sdk-clipboard")]
    scion_platform::sdk::clipboard::install(AndroidClipboard);
    #[cfg(feature = "sdk-device")]
    scion_platform::sdk::device::install(AndroidDevice);
    #[cfg(feature = "sdk-network")]
    scion_platform::sdk::network::install(AndroidNetwork);
    #[cfg(feature = "sdk-share")]
    scion_platform::sdk::share::install(AndroidShare);
    #[cfg(feature = "sdk-system-ui")]
    scion_platform::sdk::system_ui::install(AndroidSystemUi);
    #[cfg(feature = "sdk-biometrics")]
    scion_platform::sdk::biometrics::install(AndroidBiometrics);
    #[cfg(feature = "sdk-location")]
    scion_platform::sdk::location::install(AndroidLocation);
    #[cfg(feature = "sdk-document-picker")]
    scion_platform::sdk::document_picker::install(AndroidDocumentPicker);
    #[cfg(feature = "sdk-audio")]
    scion_platform::sdk::audio::install(AndroidAudio);
    #[cfg(feature = "sdk-media-library")]
    scion_platform::sdk::media_library::install(AndroidMediaLibrary);
    #[cfg(feature = "sdk-photos")]
    scion_platform::sdk::photos::install(AndroidPhotoPicker);
    #[cfg(feature = "sdk-camera")]
    {
        // Camera + QR preview surfaces built by `ScionHost.scionCreateCameraPreview` (Camera2).
        register_media_platform_view(scion_platform::sdk::camera::CAMERA_PREVIEW_SLOT, "scionCreateCameraPreview");
        register_media_platform_view(scion_platform::sdk::camera::QR_SCANNER_SLOT, "scionCreateCameraPreview");
        scion_platform::sdk::camera::install(AndroidCamera);
    }
    #[cfg(feature = "sdk-video")]
    {
        register_media_platform_view(scion_platform::sdk::video::VIDEO_VIEW_SLOT, "scionCreateVideoView");
        scion_platform::sdk::video::install(AndroidVideo);
    }

    // Custom Tabs browser (`sdk-browser`) + `SpeechRecognizer` voice (`voice`) bridges.
    #[cfg(any(feature = "sdk-browser", feature = "voice"))]
    crate::platform_bridges::install_android_bridges();
}

/// Registers a platform-view slot whose `android.view.View` is built by a `ScionHost` factory
/// method `method(String params) -> View`. Falls back to a plain `View` when the host is absent.
#[cfg(any(feature = "sdk-camera", feature = "sdk-video"))]
fn register_media_platform_view(slot: &'static str, method: &'static str) {
    crate::jni_bridge::register_platform_view_with(
        slot,
        crate::jni_bridge::PlatformViewHandlers {
            create: Box::new(move |env, activity, params| media_factory_view(env, activity, method, params)),
            update: None,
            unmount: None,
        },
    );
}

#[cfg(any(feature = "sdk-camera", feature = "sdk-video"))]
fn media_factory_view<'local>(
    env: &mut jni::Env<'local>,
    activity: &JObject<'local>,
    method: &str,
    params: &str,
) -> jni::errors::Result<JObject<'local>> {
    if let Some(state) = SDK_HOST.get() {
        let host = env.new_local_ref(state.host.as_obj())?;
        let p = env.new_string(params)?;
        let view = env
            .call_method(
                &host,
                JNIString::new(method),
                jni_sig!("(Ljava/lang/String;)Landroid/view/View;"),
                &[JValue::Object(p.as_ref())],
            )?
            .l()?;
        if !view.is_null() {
            return Ok(view);
        }
    }
    // Fallback: a plain View so the mount never fails.
    let view_class = env.find_class(jni::jni_str!("android/view/View"))?;
    env.new_object(view_class, jni_sig!("(Landroid/content/Context;)V"), &[JValue::Object(activity)])
}

#[cfg(any(feature = "sdk-permissions", feature = "sdk-push"))]
fn notification_permission() -> PermissionStatus {
    match with_host(|env, host| {
        env.call_method(host, jni_str!("scionNotificationPermission"), jni_sig!("()I"), &[])?
            .i()
    }) {
        Some(1) => PermissionStatus::Granted,
        Some(2) => PermissionStatus::Denied,
        _ => PermissionStatus::NotDetermined,
    }
}

#[cfg(any(feature = "sdk-permissions", feature = "sdk-push"))]
fn request_notification_permission() -> PermissionStatus {
    let _ = with_host(|env, host| {
        env.call_method(host, jni_str!("scionRequestNotificationPermission"), jni_sig!("()V"), &[])?;
        Ok(())
    });
    notification_permission()
}

/// Android haptics via the system Vibrator (`VibratorManager` / `VibrationEffect`).
#[cfg(feature = "sdk-haptics")]
pub struct AndroidHaptics;

#[cfg(feature = "sdk-haptics")]
impl HapticProvider for AndroidHaptics {
    fn impact(&self, style: ImpactStyle) {
        // 0..4 map to the five impact styles; 10..12 to notification feedback; 20 to selection.
        let kind = match style {
            ImpactStyle::Light => 0,
            ImpactStyle::Medium => 1,
            ImpactStyle::Heavy => 2,
            ImpactStyle::Rigid => 3,
            ImpactStyle::Soft => 4,
        };
        vibrate(kind);
    }

    fn notification(&self, feedback: NotificationFeedback) {
        let kind = match feedback {
            NotificationFeedback::Success => 10,
            NotificationFeedback::Warning => 11,
            NotificationFeedback::Error => 12,
        };
        vibrate(kind);
    }

    fn selection(&self) {
        vibrate(20);
    }
}

#[cfg(feature = "sdk-haptics")]
fn vibrate(kind: i32) {
    let _ = with_host(|env, host| {
        env.call_method(host, jni_str!("scionVibrate"), jni_sig!("(I)V"), &[JValue::Int(kind)])?;
        Ok(())
    });
}

/// Android permission backend. `Notifications` is wired for real; the others resolve to
/// `NotDetermined` until their modules land.
#[cfg(feature = "sdk-permissions")]
pub struct AndroidPermissions;

#[cfg(feature = "sdk-permissions")]
impl PermissionProvider for AndroidPermissions {
    fn status(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Notifications => notification_permission(),
            _ => PermissionStatus::NotDetermined,
        }
    }

    fn request(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Notifications => request_notification_permission(),
            _ => PermissionStatus::NotDetermined,
        }
    }
}

/// Android push backend over `NotificationManager` + `NotificationChannel`.
#[cfg(feature = "sdk-push")]
pub struct AndroidPush;

#[cfg(feature = "sdk-push")]
impl PushProvider for AndroidPush {
    fn request_permission(&self) -> PermissionStatus {
        request_notification_permission()
    }

    fn permission_status(&self) -> PermissionStatus {
        notification_permission()
    }

    fn register(&self) -> Result<(), PlatformError> {
        // No bundled remote transport: a Wave 2 FCM `RemotePushProvider` delivers the token.
        // Local notifications work without registration.
        match scion_platform::sdk::push::remote_transport() {
            Some(_) => Ok(()),
            None => Ok(()),
        }
    }

    fn schedule_local(&self, notification: &LocalNotification) -> Result<(), PlatformError> {
        let ok = with_host(|env, host| {
            let title = env.new_string(&notification.title)?;
            let body = env.new_string(&notification.body)?;
            env.call_method(
                host,
                jni_str!("scionNotify"),
                jni_sig!("(ILjava/lang/String;Ljava/lang/String;II)V"),
                &[
                    JValue::Int(notification.id as i32),
                    JValue::Object(&title),
                    JValue::Object(&body),
                    JValue::Int(notification.delay_secs as i32),
                    JValue::Int(notification.badge.unwrap_or(0) as i32),
                ],
            )?;
            Ok(())
        });
        ok.ok_or_else(|| PlatformError::Unavailable("notification host unavailable".to_string()))
    }

    fn cancel_local(&self, id: u32) {
        let _ = with_host(|env, host| {
            env.call_method(host, jni_str!("scionCancelNotification"), jni_sig!("(I)V"), &[JValue::Int(id as i32)])?;
            Ok(())
        });
    }

    fn cancel_all(&self) {
        let _ = with_host(|env, host| {
            env.call_method(host, jni_str!("scionCancelAllNotifications"), jni_sig!("()V"), &[])?;
            Ok(())
        });
    }

    fn set_badge(&self, count: u32) {
        let _ = with_host(|env, host| {
            env.call_method(host, jni_str!("scionSetBadge"), jni_sig!("(I)V"), &[JValue::Int(count as i32)])?;
            Ok(())
        });
    }
}

// ---------------------------------------------------------------------------
// Increment 2: filesystem dirs, clipboard, device, network over ScionHost JNI helpers.
// ---------------------------------------------------------------------------

#[cfg(any(feature = "sdk-filesystem", feature = "sdk-clipboard", feature = "sdk-device", feature = "sdk-network", feature = "sdk-audio", feature = "sdk-media-library", feature = "sdk-photos", feature = "sdk-camera", feature = "sdk-video"))]
use jni::strings::JNIString;

/// Calls a no-arg `ScionHost` method returning a Java `String`, as an owned Rust `String`.
#[cfg(any(feature = "sdk-filesystem", feature = "sdk-clipboard", feature = "sdk-device", feature = "sdk-network"))]
fn call_string(method: &str) -> Option<String> {
    with_host(|env, host| {
        let value = env
            .call_method(host, JNIString::new(method), jni_sig!("()Ljava/lang/String;"), &[])?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(env.cast_local::<jni::objects::JString>(value)?.try_to_string(env).ok())
    })
    .flatten()
}

/// Calls a no-arg `ScionHost` method returning a Java `int`.
#[cfg(any(feature = "sdk-device", feature = "sdk-network"))]
fn call_int(method: &str) -> Option<i32> {
    with_host(|env, host| {
        env.call_method(host, JNIString::new(method), jni_sig!("()I"), &[])?.i()
    })
}

/// Calls a no-arg `ScionHost` method returning a Java `boolean`.
#[cfg(any(feature = "sdk-device", feature = "sdk-network"))]
fn call_bool(method: &str) -> Option<bool> {
    with_host(|env, host| {
        env.call_method(host, JNIString::new(method), jni_sig!("()Z"), &[])?.z()
    })
}

/// Calls a no-arg `ScionHost` method returning a Java `float`.
#[cfg(feature = "sdk-device")]
fn call_float(method: &str) -> Option<f32> {
    with_host(|env, host| {
        env.call_method(host, JNIString::new(method), jni_sig!("()F"), &[])?.f()
    })
}

/// Android filesystem directory provider over `Context` dirs.
#[cfg(feature = "sdk-filesystem")]
pub struct AndroidDirs;

#[cfg(feature = "sdk-filesystem")]
impl scion_platform::sdk::filesystem::DirProvider for AndroidDirs {
    fn documents(&self) -> std::path::PathBuf {
        dir_for(0)
    }
    fn cache(&self) -> std::path::PathBuf {
        dir_for(1)
    }
    fn temp(&self) -> std::path::PathBuf {
        dir_for(2)
    }
    fn app_support(&self) -> std::path::PathBuf {
        dir_for(3)
    }
}

#[cfg(feature = "sdk-filesystem")]
fn dir_for(kind: i32) -> std::path::PathBuf {
    with_host(|env, host| {
        let value = env
            .call_method(host, JNIString::new("scionFilesDir"), jni_sig!("(I)Ljava/lang/String;"), &[JValue::Int(kind)])?
            .l()?;
        Ok(env.cast_local::<jni::objects::JString>(value)?.try_to_string(env).unwrap_or_default())
    })
    .map(std::path::PathBuf::from)
    .unwrap_or_else(std::env::temp_dir)
}

/// Android clipboard over `ClipboardManager`.
#[cfg(feature = "sdk-clipboard")]
pub struct AndroidClipboard;

#[cfg(feature = "sdk-clipboard")]
impl scion_platform::sdk::clipboard::ClipboardProvider for AndroidClipboard {
    fn get_string(&self) -> Option<String> {
        call_string("scionClipboardGet").filter(|s| !s.is_empty())
    }
    fn set_string(&self, text: &str) {
        let _ = with_host(|env, host| {
            let value = env.new_string(text)?;
            env.call_method(host, JNIString::new("scionClipboardSet"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(value.as_ref())])?;
            Ok(())
        });
    }
    fn clear(&self) {
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionClipboardClear"), jni_sig!("()V"), &[])?;
            Ok(())
        });
    }
}

/// Android device telemetry over `Build` / `BatteryManager` / `PowerManager` / `Locale`.
#[cfg(feature = "sdk-device")]
pub struct AndroidDevice;

#[cfg(feature = "sdk-device")]
impl scion_platform::sdk::device::DeviceProvider for AndroidDevice {
    fn info(&self) -> scion_platform::sdk::device::DeviceInfo {
        scion_platform::sdk::device::DeviceInfo {
            brand: call_string("scionDeviceBrand").unwrap_or_default(),
            manufacturer: call_string("scionDeviceManufacturer").unwrap_or_default(),
            model: call_string("scionDeviceModel").unwrap_or_default(),
            os_name: "Android".to_string(),
            os_version: call_string("scionOsVersion").unwrap_or_default(),
            is_physical_device: call_bool("scionIsPhysicalDevice").unwrap_or(true),
            locale: call_string("scionLocale").unwrap_or_else(|| "en-US".to_string()),
            timezone: call_string("scionTimezone").unwrap_or_else(|| "UTC".to_string()),
            is_rtl: call_bool("scionIsRtl").unwrap_or(false),
        }
    }

    fn battery(&self) -> scion_platform::sdk::device::BatteryInfo {
        use scion_platform::sdk::device::BatteryState;
        let state = match call_int("scionBatteryState").unwrap_or(0) {
            1 => BatteryState::Charging,
            2 => BatteryState::Full,
            3 => BatteryState::Unplugged,
            _ => BatteryState::Unknown,
        };
        scion_platform::sdk::device::BatteryInfo {
            level: call_float("scionBatteryLevel").unwrap_or(-1.0),
            state,
            low_power_mode: call_bool("scionLowPowerMode").unwrap_or(false),
        }
    }

    fn thermal(&self) -> scion_platform::sdk::device::ThermalState {
        use scion_platform::sdk::device::ThermalState;
        match call_int("scionThermalState").unwrap_or(0) {
            1 => ThermalState::Nominal,
            2 => ThermalState::Fair,
            3 => ThermalState::Serious,
            4 => ThermalState::Critical,
            _ => ThermalState::Unknown,
        }
    }
}

/// Android reachability over `ConnectivityManager` + `registerDefaultNetworkCallback`.
#[cfg(feature = "sdk-network")]
pub struct AndroidNetwork;

#[cfg(feature = "sdk-network")]
type NetCallback = std::sync::Arc<dyn Fn(scion_platform::sdk::network::NetworkStatus) + Send + Sync>;

#[cfg(feature = "sdk-network")]
fn net_subscribers() -> &'static std::sync::Mutex<Vec<(u64, NetCallback)>> {
    static SUBS: OnceLock<std::sync::Mutex<Vec<(u64, NetCallback)>>> = OnceLock::new();
    SUBS.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

#[cfg(feature = "sdk-network")]
fn read_network_status() -> scion_platform::sdk::network::NetworkStatus {
    use scion_platform::sdk::network::{ConnectionKind, NetworkStatus};
    let kind = match call_int("scionNetworkKind").unwrap_or(0) {
        1 => ConnectionKind::Wifi,
        2 => ConnectionKind::Cellular,
        3 => ConnectionKind::Ethernet,
        4 => ConnectionKind::Other,
        _ => ConnectionKind::None,
    };
    NetworkStatus {
        is_connected: call_bool("scionNetworkConnected").unwrap_or(false),
        kind,
        is_expensive: call_bool("scionNetworkExpensive").unwrap_or(false),
        is_constrained: call_bool("scionNetworkConstrained").unwrap_or(false),
    }
}

/// Fired by `ScionHost`'s `ConnectivityManager` callback (via `nativeOnNetworkChange`): re-reads
/// the status and notifies every subscriber.
#[cfg(feature = "sdk-network")]
pub fn dispatch_network_change() {
    let status = read_network_status();
    let subs: Vec<NetCallback> = net_subscribers()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|(_, cb)| std::sync::Arc::clone(cb))
        .collect();
    for cb in subs {
        cb(status);
    }
}

#[cfg(feature = "sdk-network")]
impl scion_platform::sdk::network::NetworkProvider for AndroidNetwork {
    fn status(&self) -> scion_platform::sdk::network::NetworkStatus {
        read_network_status()
    }

    fn start(&self, callback: Box<dyn Fn(scion_platform::sdk::network::NetworkStatus) + Send + Sync>) -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let token = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cb: NetCallback = std::sync::Arc::from(callback);
        let current = read_network_status();
        {
            let mut subs = net_subscribers().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if subs.is_empty() {
                let _ = with_host(|env, host| {
                    env.call_method(host, JNIString::new("scionNetworkStartMonitoring"), jni_sig!("()V"), &[])?;
                    Ok(())
                });
            }
            subs.push((token, std::sync::Arc::clone(&cb)));
        }
        cb(current);
        token
    }

    fn stop(&self, token: u64) {
        let mut subs = net_subscribers().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        subs.retain(|(t, _)| *t != token);
        if subs.is_empty() {
            let _ = with_host(|env, host| {
                env.call_method(host, JNIString::new("scionNetworkStopMonitoring"), jni_sig!("()V"), &[])?;
                Ok(())
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Increment 3: biometrics, location, share, system_ui, document_picker.
// ---------------------------------------------------------------------------

#[cfg(feature = "sdk-share")]
fn call_string_arg(method: &str, arg: &str, arg2: &str, arg3: &str) -> bool {
    with_host(|env, host| {
        let a = env.new_string(arg)?;
        let b = env.new_string(arg2)?;
        let c = env.new_string(arg3)?;
        env.call_method(
            host,
            JNIString::new(method),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(a.as_ref()), JValue::Object(b.as_ref()), JValue::Object(c.as_ref())],
        )?;
        Ok(())
    })
    .is_some()
}

#[cfg(feature = "sdk-share")]
/// Android share backend (`Intent.ACTION_SEND` chooser).
pub struct AndroidShare;

#[cfg(feature = "sdk-share")]
impl scion_platform::sdk::share::ShareProvider for AndroidShare {
    fn share_text(&self, text: &str, title: &str) -> Result<(), scion_platform::PlatformError> {
        share_ok(call_string_arg("scionShareText", text, "text/plain", title))
    }
    fn share_url(&self, url: &str, title: &str) -> Result<(), scion_platform::PlatformError> {
        share_ok(call_string_arg("scionShareText", url, "text/plain", title))
    }
    fn share_file(&self, path: &str, mime_type: &str, title: &str) -> Result<(), scion_platform::PlatformError> {
        share_ok(call_string_arg("scionShareFile", path, mime_type, title))
    }
}

#[cfg(feature = "sdk-share")]
fn share_ok(sent: bool) -> Result<(), scion_platform::PlatformError> {
    if sent {
        Ok(())
    } else {
        Err(scion_platform::PlatformError::Unavailable("share host unavailable".to_string()))
    }
}

#[cfg(feature = "sdk-system-ui")]
/// Android system-UI backend (window flags, brightness, orientation).
pub struct AndroidSystemUi;

#[cfg(feature = "sdk-system-ui")]
impl scion_platform::sdk::system_ui::SystemUiProvider for AndroidSystemUi {
    fn set_status_bar(&self, style: scion_platform::sdk::system_ui::StatusBarStyle) {
        use scion_platform::sdk::system_ui::StatusBarContent;
        let content = match style.content {
            StatusBarContent::LightContent => 1,
            StatusBarContent::DarkContent => 2,
            StatusBarContent::Default => 0,
        };
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionSetStatusBar"), jni_sig!("(IZ)V"), &[JValue::Int(content), JValue::Bool(style.hidden)])?;
            Ok(())
        });
    }
    fn set_orientation(&self, lock: scion_platform::sdk::system_ui::OrientationLock) {
        use scion_platform::sdk::system_ui::OrientationLock;
        let code = match lock {
            OrientationLock::Portrait => 1,
            OrientationLock::Landscape => 2,
            OrientationLock::All => 0,
        };
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionSetOrientation"), jni_sig!("(I)V"), &[JValue::Int(code)])?;
            Ok(())
        });
    }
    fn set_keep_awake(&self, keep_awake: bool) {
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionSetKeepAwake"), jni_sig!("(Z)V"), &[JValue::Bool(keep_awake)])?;
            Ok(())
        });
    }
    fn get_brightness(&self) -> f32 {
        call_float("scionGetBrightness").unwrap_or(-1.0)
    }
    fn set_brightness(&self, brightness: Option<f32>) {
        let (value, reset) = match brightness {
            Some(v) => (v, false),
            None => (-1.0, true),
        };
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionSetBrightness"), jni_sig!("(FZ)V"), &[JValue::Float(value), JValue::Bool(reset)])?;
            Ok(())
        });
    }
}

// --- biometrics (async via nativeOnBiometricResult) ---

#[cfg(feature = "sdk-biometrics")]
type BiometricCb = scion_platform::sdk::biometrics::AuthCallback;
#[cfg(feature = "sdk-biometrics")]
fn biometric_slot() -> &'static std::sync::Mutex<Option<BiometricCb>> {
    static S: OnceLock<std::sync::Mutex<Option<BiometricCb>>> = OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(None))
}

/// Fired by `ScionHost`'s BiometricPrompt callback (via `nativeOnBiometricResult`).
/// `code`: 0 success, 1 success-with-passcode, 2 cancelled, otherwise failed.
#[cfg(feature = "sdk-biometrics")]
pub fn dispatch_biometric_result(code: i32) {
    use scion_platform::sdk::biometrics::{BiometricOutcome, SdkError};
    let cb = biometric_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    if let Some(cb) = cb {
        cb(match code {
            0 => Ok(BiometricOutcome::Authenticated),
            1 => Ok(BiometricOutcome::AuthenticatedWithFallback),
            2 => Err(SdkError::Cancelled),
            _ => Err(SdkError::Failed("biometric authentication failed".to_string())),
        });
    }
}

#[cfg(feature = "sdk-biometrics")]
/// Android biometric backend (`BiometricPrompt`).
pub struct AndroidBiometrics;

#[cfg(feature = "sdk-biometrics")]
impl scion_platform::sdk::biometrics::BiometricProvider for AndroidBiometrics {
    fn availability(&self) -> scion_platform::sdk::biometrics::BiometricAvailability {
        use scion_platform::sdk::biometrics::{BiometricAvailability, BiometricKind};
        let kind = match call_int("scionBiometricKind").unwrap_or(0) {
            1 => BiometricKind::Fingerprint,
            2 => BiometricKind::FaceId,
            3 => BiometricKind::Iris,
            _ => BiometricKind::None,
        };
        BiometricAvailability { kind, can_authenticate: call_bool("scionBiometricCanAuthenticate").unwrap_or(false) }
    }

    fn authenticate(
        &self,
        options: &scion_platform::sdk::biometrics::BiometricPromptOptions,
        callback: scion_platform::sdk::biometrics::AuthCallback,
    ) {
        *biometric_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(callback);
        let ok = with_host(|env, host| {
            let title = env.new_string(&options.title)?;
            let subtitle = env.new_string(&options.subtitle)?;
            let reason = env.new_string(&options.reason)?;
            env.call_method(
                host,
                JNIString::new("scionBiometricAuthenticate"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V"),
                &[
                    JValue::Object(title.as_ref()),
                    JValue::Object(subtitle.as_ref()),
                    JValue::Object(reason.as_ref()),
                    JValue::Bool(options.fallback_to_passcode),
                ],
            )?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_biometric_result(-1);
        }
    }
}

// --- location (async via nativeOnLocationUpdate / nativeOnLocationError) ---

#[cfg(feature = "sdk-location")]
type LocWatch = std::sync::Arc<dyn Fn(scion_platform::sdk::location::Location) + Send + Sync>;

#[cfg(feature = "sdk-location")]
struct LocState {
    one_shot: Option<scion_platform::sdk::location::PositionCallback>,
    watchers: Vec<(u64, LocWatch)>,
    next: u64,
}

#[cfg(feature = "sdk-location")]
fn loc_state() -> &'static std::sync::Mutex<LocState> {
    static S: OnceLock<std::sync::Mutex<LocState>> = OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(LocState { one_shot: None, watchers: Vec::new(), next: 1 }))
}

/// Fired by `ScionHost`'s LocationListener (via `nativeOnLocationUpdate`).
#[cfg(feature = "sdk-location")]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_location_update(
    lat: f64,
    lng: f64,
    accuracy: f64,
    altitude: f64,
    speed: f64,
    heading: f64,
    timestamp_ms: i64,
) {
    let location = scion_platform::sdk::location::Location {
        latitude: lat,
        longitude: lng,
        accuracy_m: accuracy,
        altitude_m: altitude,
        speed_mps: speed,
        heading_deg: heading,
        timestamp_ms,
    };
    let (one_shot, watchers) = {
        let mut st = loc_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (st.one_shot.take(), st.watchers.iter().map(|(_, c)| std::sync::Arc::clone(c)).collect::<Vec<_>>())
    };
    if let Some(cb) = one_shot {
        cb(Ok(location));
    }
    for cb in watchers {
        cb(location);
    }
}

/// Fired on a location error (via `nativeOnLocationError`).
#[cfg(feature = "sdk-location")]
pub fn dispatch_location_error(message: String) {
    let cb = loc_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner).one_shot.take();
    if let Some(cb) = cb {
        cb(Err(scion_platform::sdk::location::SdkError::Failed(message)));
    }
}

#[cfg(feature = "sdk-location")]
/// Android location backend (`LocationManager`).
pub struct AndroidLocation;

#[cfg(feature = "sdk-location")]
impl scion_platform::sdk::location::LocationProvider for AndroidLocation {
    fn request_permission(&self, access: scion_platform::sdk::location::LocationAccess) {
        let always = matches!(access, scion_platform::sdk::location::LocationAccess::Always);
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionLocationRequestPermission"), jni_sig!("(Z)V"), &[JValue::Bool(always)])?;
            Ok(())
        });
    }
    fn permission_status(&self) -> scion_platform::sdk::PermissionStatus {
        match call_int("scionLocationPermission").unwrap_or(0) {
            1 => scion_platform::sdk::PermissionStatus::Granted,
            2 => scion_platform::sdk::PermissionStatus::Denied,
            _ => scion_platform::sdk::PermissionStatus::NotDetermined,
        }
    }
    fn current_position(&self, options: scion_platform::sdk::location::LocationOptions, callback: scion_platform::sdk::location::PositionCallback) {
        loc_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner).one_shot = Some(callback);
        let ok = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionLocationCurrent"), jni_sig!("(Z)V"), &[JValue::Bool(options.high_accuracy)])?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_location_error("location host unavailable".to_string());
        }
    }
    fn watch_position(&self, options: scion_platform::sdk::location::LocationOptions, callback: scion_platform::sdk::location::WatchCallback) -> u64 {
        let mut st = loc_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let token = st.next;
        st.next += 1;
        let first = st.watchers.is_empty();
        st.watchers.push((token, callback));
        if first {
            let _ = with_host(|env, host| {
                env.call_method(host, JNIString::new("scionLocationStartUpdates"), jni_sig!("(ZI)V"), &[JValue::Bool(options.high_accuracy), JValue::Int(options.distance_filter_m as i32)])?;
                Ok(())
            });
        }
        token
    }
    fn stop(&self, token: u64) {
        let mut st = loc_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        st.watchers.retain(|(t, _)| *t != token);
        if st.watchers.is_empty() {
            let _ = with_host(|env, host| {
                env.call_method(host, JNIString::new("scionLocationStopUpdates"), jni_sig!("()V"), &[])?;
                Ok(())
            });
        }
    }
}

// --- document picker (async via nativeOnDocumentPicked) ---

#[cfg(feature = "sdk-document-picker")]
fn picker_slot() -> &'static std::sync::Mutex<Option<scion_platform::sdk::document_picker::PickCallback>> {
    static S: OnceLock<std::sync::Mutex<Option<scion_platform::sdk::document_picker::PickCallback>>> = OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(None))
}

/// Fired by `ScionHost` after `onActivityResult` (via `nativeOnDocumentPicked`), one record per
/// picked document as tab-separated `name\turi\tlocalPath\tmime\tsize` lines (empty = cancelled).
#[cfg(feature = "sdk-document-picker")]
pub fn dispatch_documents_picked(records: &str) {
    use scion_platform::sdk::document_picker::PickedDocument;
    let cb = picker_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let Some(cb) = cb else { return };
    let mut docs = Vec::new();
    for line in records.lines().filter(|l| !l.is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() >= 5 {
            docs.push(PickedDocument {
                name: f[0].to_string(),
                uri: f[1].to_string(),
                local_path: (!f[2].is_empty()).then(|| std::path::PathBuf::from(f[2])),
                mime_type: f[3].to_string(),
                size_bytes: f[4].parse().unwrap_or(0),
            });
        }
    }
    cb(Ok(docs));
}

#[cfg(feature = "sdk-document-picker")]
/// Android document-picker backend (`ACTION_OPEN_DOCUMENT`).
pub struct AndroidDocumentPicker;

#[cfg(feature = "sdk-document-picker")]
impl scion_platform::sdk::document_picker::DocumentPickerProvider for AndroidDocumentPicker {
    fn pick(&self, options: &scion_platform::sdk::document_picker::DocumentPickerOptions, callback: scion_platform::sdk::document_picker::PickCallback) {
        *picker_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(callback);
        let mimes = if options.allowed_mime_types.is_empty() {
            "*/*".to_string()
        } else {
            options.allowed_mime_types.join(",")
        };
        let ok = with_host(|env, host| {
            let m = env.new_string(&mimes)?;
            env.call_method(
                host,
                JNIString::new("scionPickDocuments"),
                jni_sig!("(Ljava/lang/String;ZZ)V"),
                &[JValue::Object(m.as_ref()), JValue::Bool(options.allow_multiple), JValue::Bool(options.copy_to_cache)],
            )?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_documents_picked("");
        }
    }
}

// ============================================================================================
// Wave 1 media modules (camera, photos, media-library, audio, video) — Increment 4
// ============================================================================================

/// Calls a `ScionHost` method with a single `String` argument, returning a `String` (or `None`).
#[cfg(any(feature = "sdk-media-library", feature = "sdk-video"))]
fn call_string_1s(method: &str, arg: &str) -> Option<String> {
    with_host(|env, host| {
        let a = env.new_string(arg)?;
        let value = env
            .call_method(
                host,
                JNIString::new(method),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(a.as_ref())],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(env.cast_local::<jni::objects::JString>(value)?.try_to_string(env).ok())
    })
    .flatten()
}

// --- audio (MediaPlayer / MediaRecorder) ---

#[cfg(feature = "sdk-audio")]
/// Android audio backend (`MediaPlayer` playback, `MediaRecorder` capture).
pub struct AndroidAudio;

#[cfg(feature = "sdk-audio")]
impl scion_platform::sdk::audio::AudioBackend for AndroidAudio {
    fn play(&self, id: scion_platform::sdk::audio::SoundId, path: &std::path::Path, looping: bool, volume: f32) -> Result<(), scion_platform::sdk::audio::SdkError> {
        let ok = with_host(|env, host| {
            let p = env.new_string(path.to_string_lossy())?;
            env.call_method(
                host,
                JNIString::new("scionAudioPlay"),
                jni_sig!("(ILjava/lang/String;ZF)Z"),
                &[JValue::Int(id.0 as i32), JValue::Object(p.as_ref()), JValue::Bool(looping), JValue::Float(volume)],
            )?
            .z()
        })
        .unwrap_or(false);
        if ok { Ok(()) } else { Err(scion_platform::sdk::audio::SdkError::Failed("Android MediaPlayer could not start".into())) }
    }
    fn pause(&self, id: scion_platform::sdk::audio::SoundId) {
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionAudioPause"), jni_sig!("(I)V"), &[JValue::Int(id.0 as i32)])?;
            Ok(())
        });
    }
    fn resume(&self, id: scion_platform::sdk::audio::SoundId) {
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionAudioResume"), jni_sig!("(I)V"), &[JValue::Int(id.0 as i32)])?;
            Ok(())
        });
    }
    fn stop(&self, id: scion_platform::sdk::audio::SoundId) {
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionAudioStop"), jni_sig!("(I)V"), &[JValue::Int(id.0 as i32)])?;
            Ok(())
        });
    }
    fn set_volume(&self, id: scion_platform::sdk::audio::SoundId, volume: f32) {
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionAudioSetVolume"), jni_sig!("(IF)V"), &[JValue::Int(id.0 as i32), JValue::Float(volume)])?;
            Ok(())
        });
    }
    fn start_recording(&self, path: &std::path::Path) -> Result<(), scion_platform::sdk::audio::SdkError> {
        let ok = with_host(|env, host| {
            let p = env.new_string(path.to_string_lossy())?;
            env.call_method(host, JNIString::new("scionAudioStartRecording"), jni_sig!("(Ljava/lang/String;)Z"), &[JValue::Object(p.as_ref())])?.z()
        })
        .unwrap_or(false);
        if ok { Ok(()) } else { Err(scion_platform::sdk::audio::SdkError::Failed("Android MediaRecorder could not start".into())) }
    }
    fn stop_recording(&self) -> Result<std::path::PathBuf, scion_platform::sdk::audio::SdkError> {
        let path = with_host(|env, host| {
            let value = env.call_method(host, JNIString::new("scionAudioStopRecording"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
            if value.is_null() {
                return Ok(None);
            }
            Ok(env.cast_local::<jni::objects::JString>(value)?.try_to_string(env).ok())
        })
        .flatten();
        match path {
            Some(p) if !p.is_empty() => Ok(std::path::PathBuf::from(p)),
            _ => Err(scion_platform::sdk::audio::SdkError::Failed("no recording in progress".into())),
        }
    }
    fn is_recording(&self) -> bool {
        with_host(|env, host| {
            env.call_method(host, JNIString::new("scionAudioIsRecording"), jni_sig!("()Z"), &[])?.z()
        })
        .unwrap_or(false)
    }
}

// --- media library (MediaStore) ---

#[cfg(feature = "sdk-media-library")]
/// Android media-library backend (`MediaStore` inserts).
pub struct AndroidMediaLibrary;

#[cfg(feature = "sdk-media-library")]
impl scion_platform::sdk::media_library::MediaLibrary for AndroidMediaLibrary {
    fn save_image(&self, path: &std::path::Path, callback: scion_platform::sdk::media_library::SaveCallback) {
        match call_string_1s("scionSaveImage", &path.to_string_lossy()) {
            Some(uri) if !uri.is_empty() => callback(Ok(uri)),
            _ => callback(Err(scion_platform::sdk::media_library::SdkError::Failed("MediaStore image insert failed".into()))),
        }
    }
    fn save_video(&self, path: &std::path::Path, callback: scion_platform::sdk::media_library::SaveCallback) {
        match call_string_1s("scionSaveVideo", &path.to_string_lossy()) {
            Some(uri) if !uri.is_empty() => callback(Ok(uri)),
            _ => callback(Err(scion_platform::sdk::media_library::SdkError::Failed("MediaStore video insert failed".into()))),
        }
    }
}

// --- photos (ACTION_PICK_IMAGES / GET_CONTENT, async via nativeOnPhotosPicked) ---

#[cfg(feature = "sdk-photos")]
fn photos_slot() -> &'static std::sync::Mutex<Option<scion_platform::sdk::photos::PhotosPickCallback>> {
    static S: OnceLock<std::sync::Mutex<Option<scion_platform::sdk::photos::PhotosPickCallback>>> = OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(None))
}

/// Fired by `ScionHost` after the photo picker returns, one `path\tmime\tisVideo` record per line
/// (empty = cancelled).
#[cfg(feature = "sdk-photos")]
pub fn dispatch_photos_picked(records: &str) {
    use scion_platform::sdk::photos::PickedMedia;
    let cb = photos_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let Some(cb) = cb else { return };
    let mut items = Vec::new();
    for line in records.lines().filter(|l| !l.is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() >= 3 {
            items.push(PickedMedia {
                path: std::path::PathBuf::from(f[0]),
                mime_type: f[1].to_string(),
                is_video: f[2] == "1",
            });
        }
    }
    cb(Ok(items));
}

#[cfg(feature = "sdk-photos")]
/// Android photo-picker backend.
pub struct AndroidPhotoPicker;

#[cfg(feature = "sdk-photos")]
impl scion_platform::sdk::photos::PhotoPicker for AndroidPhotoPicker {
    fn pick(&self, options: &scion_platform::sdk::photos::PhotoPickerOptions, callback: scion_platform::sdk::photos::PhotosPickCallback) {
        use scion_platform::sdk::photos::MediaFilter;
        *photos_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(callback);
        let filter = match options.filter {
            MediaFilter::Images => 0,
            MediaFilter::Videos => 1,
            MediaFilter::All => 2,
        };
        let ok = with_host(|env, host| {
            env.call_method(
                host,
                JNIString::new("scionPickPhotos"),
                jni_sig!("(IZI)V"),
                &[JValue::Int(filter), JValue::Bool(options.allow_multiple), JValue::Int(options.max as i32)],
            )?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_photos_picked("");
        }
    }
}

// --- camera (torch + photo/video via Camera2 session; QR preview reuses nativeOnQrLumaFrame) ---

#[cfg(feature = "sdk-camera")]
fn camera_capture_slot() -> &'static std::sync::Mutex<Option<scion_platform::sdk::camera::CaptureCallback>> {
    static S: OnceLock<std::sync::Mutex<Option<scion_platform::sdk::camera::CaptureCallback>>> = OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(None))
}

/// Fired by `ScionHost` when a still/clip capture finishes: `path` (empty = failure/cancel).
#[cfg(feature = "sdk-camera")]
pub fn dispatch_camera_capture(path: &str) {
    use scion_platform::sdk::camera::{CapturedMedia, SdkError};
    let cb = camera_capture_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let Some(cb) = cb else { return };
    if path.is_empty() {
        cb(Err(SdkError::Failed("Android capture failed".into())));
    } else {
        cb(Ok(CapturedMedia { path: std::path::PathBuf::from(path), width: 0, height: 0 }));
    }
}

#[cfg(feature = "sdk-camera")]
/// Android camera backend (`CameraManager` torch + `Camera2` capture session).
pub struct AndroidCamera;

#[cfg(feature = "sdk-camera")]
impl scion_platform::sdk::camera::CameraController for AndroidCamera {
    fn capture_photo(&self, callback: scion_platform::sdk::camera::CaptureCallback) {
        *camera_capture_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(callback);
        let ok = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionCameraCapturePhoto"), jni_sig!("()V"), &[])?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_camera_capture("");
        }
    }
    fn start_recording(&self) -> Result<(), scion_platform::sdk::camera::SdkError> {
        let ok = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionCameraStartRecording"), jni_sig!("()Z"), &[])?.z()
        })
        .unwrap_or(false);
        if ok { Ok(()) } else { Err(scion_platform::sdk::camera::SdkError::Unavailable("camera recording unavailable".into())) }
    }
    fn stop_recording(&self, callback: scion_platform::sdk::camera::CaptureCallback) {
        *camera_capture_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(callback);
        let ok = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionCameraStopRecording"), jni_sig!("()V"), &[])?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_camera_capture("");
        }
    }
    fn toggle_torch(&self, on: bool) {
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionCameraTorch"), jni_sig!("(Z)V"), &[JValue::Bool(on)])?;
            Ok(())
        });
    }
    fn switch_camera(&self, facing: scion_platform::sdk::camera::CameraFacing) {
        let front = matches!(facing, scion_platform::sdk::camera::CameraFacing::Front);
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionCameraSwitch"), jni_sig!("(Z)V"), &[JValue::Bool(front)])?;
            Ok(())
        });
    }
    fn set_zoom(&self, factor: f32) {
        let _ = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionCameraSetZoom"), jni_sig!("(F)V"), &[JValue::Float(factor)])?;
            Ok(())
        });
    }
}

// --- video (VideoView platform view + MediaPlayer transport) ---

#[cfg(feature = "sdk-video")]
/// Android video backend (`VideoView` driven via `ScionHost`).
pub struct AndroidVideo;

#[cfg(feature = "sdk-video")]
impl scion_platform::sdk::video::VideoController for AndroidVideo {
    fn load(&self, uri: &str) -> Result<(), scion_platform::sdk::video::SdkError> {
        match call_string_1s("scionVideoLoad", uri) {
            Some(r) if r == "ok" => Ok(()),
            _ => Err(scion_platform::sdk::video::SdkError::Unavailable("no video surface mounted".into())),
        }
    }
    fn play(&self) {
        let _ = with_host(|env, host| { env.call_method(host, JNIString::new("scionVideoPlay"), jni_sig!("()V"), &[])?; Ok(()) });
    }
    fn pause(&self) {
        let _ = with_host(|env, host| { env.call_method(host, JNIString::new("scionVideoPause"), jni_sig!("()V"), &[])?; Ok(()) });
    }
    fn seek(&self, position_ms: u64) {
        let _ = with_host(|env, host| { env.call_method(host, JNIString::new("scionVideoSeek"), jni_sig!("(I)V"), &[JValue::Int(position_ms as i32)])?; Ok(()) });
    }
    fn set_muted(&self, muted: bool) {
        let _ = with_host(|env, host| { env.call_method(host, JNIString::new("scionVideoSetMuted"), jni_sig!("(Z)V"), &[JValue::Bool(muted)])?; Ok(()) });
    }
    fn position_ms(&self) -> u64 {
        with_host(|env, host| env.call_method(host, JNIString::new("scionVideoPosition"), jni_sig!("()I"), &[])?.i())
            .map(|v| v.max(0) as u64)
            .unwrap_or(0)
    }
    fn duration_ms(&self) -> u64 {
        with_host(|env, host| env.call_method(host, JNIString::new("scionVideoDuration"), jni_sig!("()I"), &[])?.i())
            .map(|v| v.max(0) as u64)
            .unwrap_or(0)
    }
}
