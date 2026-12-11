//! Native Android backends for the Wave 1 SDK, each behind its `sdk-*` Cargo feature. Each
//! provider calls a helper method on the runner's `ScionHost` over JNI (NotificationManager /
//! NotificationChannel, the system Vibrator, and runtime permission checks). Installed into the
//! `scion_platform::sdk` registries at boot by [`install_all`].

use std::sync::OnceLock;

use jni::objects::{Global, JObject};
#[cfg(any(feature = "sdk-haptics", feature = "sdk-push", feature = "sdk-filesystem", feature = "sdk-clipboard"))]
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

#[cfg(any(feature = "sdk-filesystem", feature = "sdk-clipboard", feature = "sdk-device", feature = "sdk-network"))]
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
