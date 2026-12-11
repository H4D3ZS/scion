//! Native Android backends for the Wave 1 SDK, each behind its `sdk-*` Cargo feature. Each
//! provider calls a helper method on the runner's `ScionHost` over JNI (NotificationManager /
//! NotificationChannel, the system Vibrator, and runtime permission checks). Installed into the
//! `scion_platform::sdk` registries at boot by [`install_all`].

use std::sync::OnceLock;

use jni::objects::{Global, JObject, JValue};
use jni::{JavaVM, jni_sig, jni_str};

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
