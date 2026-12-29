//! Native Android backends for the Wave 1 SDK, each behind its `sdk-*` Cargo feature. Each
//! provider calls a helper method on the runner's `ScionHost` over JNI (NotificationManager /
//! NotificationChannel, the system Vibrator, and runtime permission checks). Installed into the
//! `scion_platform::sdk` registries at boot by [`install_all`].

#[cfg(feature = "sdk-filesystem")]
pub(crate) mod dirs;

#[cfg(any(
    feature = "sdk-network",
    feature = "sdk-biometrics",
    feature = "sdk-location",
    feature = "sdk-document-picker",
    feature = "sdk-photos",
    feature = "sdk-camera"
))]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex, PoisonError};

use jni::objects::{Global, JObject};
#[cfg(any(
    feature = "sdk-permissions",
    feature = "sdk-haptics",
    feature = "sdk-push",
    feature = "sdk-clipboard",
    feature = "sdk-share",
    feature = "sdk-system-ui",
    feature = "sdk-biometrics",
    feature = "sdk-location",
    feature = "sdk-document-picker",
    feature = "sdk-audio",
    feature = "sdk-media-library",
    feature = "sdk-photos",
    feature = "sdk-camera",
    feature = "sdk-video"
))]
use jni::objects::JValue;
use jni::JavaVM;
#[cfg(any(
    feature = "sdk-permissions",
    feature = "sdk-push",
    feature = "sdk-haptics",
    feature = "sdk-clipboard",
    feature = "sdk-device",
    feature = "sdk-network",
    feature = "sdk-biometrics",
    feature = "sdk-location",
    feature = "sdk-share",
    feature = "sdk-system-ui",
    feature = "sdk-document-picker",
    feature = "sdk-audio",
    feature = "sdk-media-library",
    feature = "sdk-photos",
    feature = "sdk-camera",
    feature = "sdk-video"
))]
use jni::jni_sig;
#[cfg(any(feature = "sdk-permissions", feature = "sdk-push", feature = "sdk-haptics"))]
use jni::jni_str;

#[cfg(feature = "sdk-haptics")]
use scion_platform::sdk::haptics::{HapticProvider, ImpactStyle, NotificationFeedback};
#[cfg(feature = "sdk-permissions")]
use scion_platform::sdk::permissions::{Permission, PermissionProvider};
#[cfg(any(feature = "sdk-permissions", feature = "sdk-push"))]
use scion_platform::sdk::PermissionStatus;
#[cfg(any(feature = "sdk-push", feature = "sdk-haptics", feature = "sdk-network"))]
use scion_platform::PlatformError;
#[cfg(feature = "sdk-push")]
use scion_platform::sdk::push::{LocalNotification, PushProvider};
#[cfg(any(feature = "sdk-document-picker", feature = "sdk-photos"))]
use scion_platform::sdk::SdkError;

/// The JVM handle and `ScionHost` global reference the SDK providers call into.
struct SdkHost {
    vm: JavaVM,
    host: Global<JObject<'static>>,
}

/// The current host. An activity recreated in the same process brings a new `ScionHost`.
static SDK_HOST: Mutex<Option<Arc<SdkHost>>> = Mutex::new(None);

/// Records the JVM and `ScionHost` reference for the SDK providers (called from every
/// `nativeInit`, so calls never reach a destroyed activity).
pub fn set_host(vm: JavaVM, host: Global<JObject<'static>>) {
    let replaced = SDK_HOST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(Arc::new(SdkHost { vm, host }));
    if replaced.is_some() {
        host_replaced();
    }
}

/// Moves what the previous host was doing to the current one: requests it never answered end (they would
/// refuse every later request), and monitoring starts again.
fn host_replaced() {
    #[cfg(feature = "sdk-biometrics")]
    dispatch_biometric_result(None, 2);
    #[cfg(feature = "sdk-document-picker")]
    dispatch_documents_picked(Err(SdkError::Failed(RECREATED.to_owned())));
    #[cfg(feature = "sdk-photos")]
    dispatch_photos_picked(Err(SdkError::Failed(RECREATED.to_owned())));
    #[cfg(feature = "sdk-camera")]
    dispatch_camera_capture("");
    #[cfg(feature = "sdk-location")]
    {
        dispatch_location_error("the activity was recreated".to_string());
        let watching = {
            let st = loc_state().lock().unwrap_or_else(PoisonError::into_inner);
            if st.watchers.is_empty() {
                None
            } else {
                st.options
            }
        };
        if let Some(options) = watching {
            start_location_updates(options);
        }
    }
    #[cfg(feature = "sdk-network")]
    {
        let watching = !net_subscribers()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        if watching {
            start_network_monitoring();
        }
    }
}

/// The current host, without keeping [`SDK_HOST`] locked during the JNI call.
fn current_host() -> Option<Arc<SdkHost>> {
    SDK_HOST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// What a pick that was open when the activity was made anew ends with. The user may have chosen something.
#[cfg(any(feature = "sdk-document-picker", feature = "sdk-photos"))]
const RECREATED: &str = "inconclusive: the activity was made anew before the picker answered";

/// Why a call of the runner has no answer.
pub(crate) enum NoAnswer {
    /// Nobody to ask: *blocked*.
    NoActivity,
    /// It threw on the way, so nothing was handed over: *not executed*, as `plugin_bridge` has it.
    NotSent(String),
}

impl std::fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoActivity => f.write_str("blocked: there is no activity"),
            Self::NotSent(why) => write!(f, "not executed: {why}"),
        }
    }
}

/// Runs `f` with a JNI env attached to the current thread and the `ScionHost` object.
pub(crate) fn ask_host<T>(
    f: impl for<'e> FnOnce(&mut jni::Env<'e>, &JObject<'e>) -> jni::errors::Result<T>,
) -> Result<T, NoAnswer> {
    let state = current_host().ok_or(NoAnswer::NoActivity)?;
    state
        .vm
        .attach_current_thread(|env| -> jni::errors::Result<T> {
            let host = env.new_local_ref(state.host.as_obj())?;
            f(env, &host)
        })
        .map_err(|error| NoAnswer::NotSent(crate::plugins::reason(error)))
}

/// [`ask_host`] for a caller that has a value of its own for "no answer".
#[allow(dead_code, reason = "some features ask in no other way than `ask_host`")]
pub(crate) fn with_host<T>(
    f: impl for<'e> FnOnce(&mut jni::Env<'e>, &JObject<'e>) -> jni::errors::Result<T>,
) -> Option<T> {
    ask_host(f).ok()
}

/// [`ask_host`] for `call`, whose signature has no way to say that it failed: logcat has the reason.
#[cfg(any(
    feature = "sdk-permissions",
    feature = "sdk-push",
    feature = "sdk-clipboard",
    feature = "sdk-network",
    feature = "sdk-location",
    feature = "sdk-system-ui",
    feature = "sdk-audio",
    feature = "sdk-camera",
    feature = "sdk-video"
))]
fn tell_host(call: &str, f: impl for<'e> FnOnce(&mut jni::Env<'e>, &JObject<'e>) -> jni::errors::Result<()>) {
    if let Err(why) = ask_host(f) {
        say_once(&format!("{call}: {why}"));
    }
}

/// What a picker's callback is told when the picker was not shown.
#[cfg(any(feature = "sdk-document-picker", feature = "sdk-photos"))]
fn not_shown(why: NoAnswer) -> SdkError {
    match why {
        NoAnswer::NoActivity => SdkError::Unavailable(why.to_string()),
        NoAnswer::NotSent(_) => SdkError::Failed(why.to_string()),
    }
}

/// The answer that the runner gives for a picker, or that it cannot be read.
#[cfg(any(feature = "sdk-document-picker", feature = "sdk-photos"))]
pub(crate) fn answer(env: &mut jni::Env<'_>, records: &jni::objects::JString<'_>) -> Result<String, SdkError> {
    records.try_to_string(env).map_err(|error| {
        SdkError::Failed(format!("inconclusive: the picker's answer cannot be read: {}", crate::plugins::reason(error)))
    })
}

/// Reads such an answer. An empty list is a cancel and nothing else; what is lost of several goes to logcat,
/// because the callback has a place for the items or for an error.
#[cfg(any(feature = "sdk-document-picker", feature = "sdk-photos"))]
fn picked<T>(
    picker: &str,
    records: Result<String, SdkError>,
    fields: usize,
    item: impl Fn(&[&str]) -> T,
) -> Result<Vec<T>, SdkError> {
    let records = records?;
    let picked = crate::picks::read(&records, fields).map_err(SdkError::Failed)?;
    for why in &picked.lost {
        crate::logcat::error(&format!("{picker}: one of the items chosen is missing: {why}"));
    }
    Ok(picked.items.iter().map(|fields| item(fields)).collect())
}

/// Stores `callback` in a one-shot `slot`, or gives it back while an earlier request is running.
#[cfg(any(
    feature = "sdk-biometrics",
    feature = "sdk-document-picker",
    feature = "sdk-photos",
    feature = "sdk-camera"
))]
fn claim<T>(slot: &Mutex<Option<T>>, callback: T) -> Result<(), T> {
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if slot.is_some() {
        return Err(callback);
    }
    *slot = Some(callback);
    Ok(())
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
        tell_host("push, the notification channel", |env, host| {
            env.call_method(host, jni_str!("scionEnsureNotificationChannel"), jni_sig!("()V"), &[])?;
            Ok(())
        });
    }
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
    #[cfg(feature = "sdk-browser")]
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
    if let Some(state) = current_host() {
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
    tell_host("permissions::request", |env, host| {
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

    fn check(&self) -> Result<(), PlatformError> {
        let problem = with_host(|env, host| {
            let problem = env.call_method(host, jni_str!("scionHapticsProblem"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
            java_string(env, problem)
        });
        problem.ok_or_else(|| PlatformError::System("the activity did not answer".to_owned()))?.map_or(Ok(()), |why| Err(refusal(&why)))
    }
}

#[cfg(feature = "sdk-haptics")]
fn vibrate(kind: i32) {
    let problem = ask_host(|env, host| {
        let problem = env.call_method(host, jni_str!("scionVibrate"), jni_sig!("(I)Ljava/lang/String;"), &[JValue::Int(kind)])?.l()?;
        java_string(env, problem)
    });
    // The caller gets no answer. A device without a motor is no mistake; the rest is.
    let why = match problem {
        Ok(None) => return,
        Ok(Some(why)) => match refusal(&why) {
            PlatformError::Unavailable(_) => return,
            why => why.to_string(),
        },
        Err(why) => why.to_string(),
    };
    say_once(&format!("no haptic was played: {why}"));
}

/// Why `ScionHost` did not do something: `permission:`, `hardware:` or `system:`, and the words.
#[cfg(feature = "sdk-haptics")]
fn refusal(why: &str) -> PlatformError {
    match why.split_once(':') {
        Some(("permission", why)) => PlatformError::PermissionDenied(why.to_owned()),
        Some(("hardware", why)) => PlatformError::Unavailable(why.to_owned()),
        Some(("system", why)) => PlatformError::System(why.to_owned()),
        _ => PlatformError::System(why.to_owned()),
    }
}

/// The text of a Java string, or `None` for `null`.
#[cfg(feature = "sdk-haptics")]
fn java_string(env: &mut jni::Env<'_>, value: JObject<'_>) -> jni::errors::Result<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }
    env.cast_local::<jni::objects::JString>(value)?.try_to_string(env).map(Some)
}

/// A line in logcat, the first time it is said: a haptic can be asked for many times a second.
#[cfg(any(
    feature = "sdk-haptics",
    feature = "sdk-permissions",
    feature = "sdk-push",
    feature = "sdk-clipboard",
    feature = "sdk-network",
    feature = "sdk-location",
    feature = "sdk-system-ui",
    feature = "sdk-audio",
    feature = "sdk-camera",
    feature = "sdk-video"
))]
fn say_once(line: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    if !said.iter().any(|known| known == line) {
        crate::logcat::error(line);
        said.push(line.to_owned());
    }
}

/// Android permission backend: `checkSelfPermission` / `requestPermissions` through `ScionHost`.
/// A request shows the system dialog and returns the status before the user answers.
#[cfg(feature = "sdk-permissions")]
pub struct AndroidPermissions;

#[cfg(feature = "sdk-permissions")]
impl PermissionProvider for AndroidPermissions {
    fn status(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Notifications => notification_permission(),
            other => runtime_permission(other),
        }
    }

    fn request(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::Notifications => request_notification_permission(),
            other => {
                let kind = permission_kind(other);
                tell_host("permissions::request", |env, host| {
                    env.call_method(
                        host,
                        jni_str!("scionRequestPermission"),
                        jni_sig!("(I)V"),
                        &[JValue::Int(kind)],
                    )?;
                    Ok(())
                });
                runtime_permission(other)
            }
        }
    }
}

/// `ScionHost.permissionsOf` codes.
#[cfg(feature = "sdk-permissions")]
fn permission_kind(permission: Permission) -> i32 {
    match permission {
        Permission::Notifications => 0,
        Permission::Camera => 1,
        Permission::Microphone => 2,
        Permission::Photos => 3,
        Permission::LocationWhenInUse | Permission::LocationAlways => 4,
    }
}

#[cfg(feature = "sdk-permissions")]
fn runtime_permission(permission: Permission) -> PermissionStatus {
    let kind = permission_kind(permission);
    match with_host(|env, host| {
        env.call_method(
            host,
            jni_str!("scionPermissionStatus"),
            jni_sig!("(I)I"),
            &[JValue::Int(kind)],
        )?
        .i()
    }) {
        Some(1) => PermissionStatus::Granted,
        Some(2) => PermissionStatus::Denied,
        _ => PermissionStatus::NotDetermined,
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
        // Nothing here starts a remote transport, so no token, message or tap would ever arrive.
        // `push::register` holds its registry lock during this call: do not ask it for one.
        Err(PlatformError::Unavailable(
            "no remote push transport on Android; local notifications work without register()"
                .to_string(),
        ))
    }

    fn schedule_local(&self, notification: &LocalNotification) -> Result<(), PlatformError> {
        self.schedule_local_to(notification, None)
    }

    fn schedule_local_to(&self, notification: &LocalNotification, link: Option<&str>) -> Result<(), PlatformError> {
        let posted = with_host(|env, host| {
            let title = env.new_string(&notification.title)?;
            let body = env.new_string(&notification.body)?;
            let link = env.new_string(link.unwrap_or_default())?;
            env.call_method(
                host,
                jni_str!("scionNotify"),
                jni_sig!("(ILjava/lang/String;Ljava/lang/String;IILjava/lang/String;)Z"),
                &[
                    JValue::Int(notification.id as i32),
                    JValue::Object(&title),
                    JValue::Object(&body),
                    JValue::Int(notification.delay_secs as i32),
                    JValue::Int(notification.badge.unwrap_or(0) as i32),
                    JValue::Object(&link),
                ],
            )?
            .z()
        });
        match posted {
            Some(true) => Ok(()),
            Some(false) => Err(PlatformError::PermissionDenied(
                "notifications are not allowed: call `push::request_permission` first".to_string(),
            )),
            None => Err(PlatformError::Unavailable("notification host unavailable".to_string())),
        }
    }

    fn cancel_local(&self, id: u32) {
        tell_host("push::cancel_local", |env, host| {
            env.call_method(host, jni_str!("scionCancelNotification"), jni_sig!("(I)V"), &[JValue::Int(id as i32)])?;
            Ok(())
        });
    }

    fn cancel_all(&self) {
        tell_host("push::cancel_all", |env, host| {
            env.call_method(host, jni_str!("scionCancelAllNotifications"), jni_sig!("()V"), &[])?;
            Ok(())
        });
    }

    fn set_badge(&self, count: u32) {
        tell_host("push::set_badge", |env, host| {
            env.call_method(host, jni_str!("scionSetBadge"), jni_sig!("(I)V"), &[JValue::Int(count as i32)])?;
            Ok(())
        });
    }
}

// ---------------------------------------------------------------------------
// Increment 2: clipboard, device, network over ScionHost JNI helpers.
// ---------------------------------------------------------------------------

#[cfg(any(
    feature = "sdk-clipboard",
    feature = "sdk-device",
    feature = "sdk-network",
    feature = "sdk-biometrics",
    feature = "sdk-location",
    feature = "sdk-share",
    feature = "sdk-system-ui",
    feature = "sdk-document-picker",
    feature = "sdk-audio",
    feature = "sdk-media-library",
    feature = "sdk-photos",
    feature = "sdk-camera",
    feature = "sdk-video"
))]
use jni::strings::JNIString;

/// Calls a no-arg `ScionHost` method returning a Java `String`, as an owned Rust `String`.
#[cfg(any(feature = "sdk-clipboard", feature = "sdk-device"))]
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
#[cfg(any(
    feature = "sdk-device",
    feature = "sdk-network",
    feature = "sdk-biometrics",
    feature = "sdk-location"
))]
fn call_int(method: &str) -> Option<i32> {
    with_host(|env, host| {
        env.call_method(host, JNIString::new(method), jni_sig!("()I"), &[])?.i()
    })
}

/// Calls a no-arg `ScionHost` method returning a Java `boolean`.
#[cfg(any(feature = "sdk-device", feature = "sdk-biometrics"))]
fn call_bool(method: &str) -> Option<bool> {
    with_host(|env, host| {
        env.call_method(host, JNIString::new(method), jni_sig!("()Z"), &[])?.z()
    })
}

/// Calls a no-arg `ScionHost` method returning a Java `float`.
#[cfg(any(feature = "sdk-device", feature = "sdk-system-ui"))]
fn call_float(method: &str) -> Option<f32> {
    with_host(|env, host| {
        env.call_method(host, JNIString::new(method), jni_sig!("()F"), &[])?.f()
    })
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
        tell_host("clipboard::set_string", |env, host| {
            let value = env.new_string(text)?;
            env.call_method(host, JNIString::new("scionClipboardSet"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(value.as_ref())])?;
            Ok(())
        });
    }
    fn clear(&self) {
        tell_host("clipboard::clear", |env, host| {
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

/// Reads the bits of `ScionHost.scionNetworkState`.
#[cfg(feature = "sdk-network")]
fn try_network_status() -> Result<scion_platform::sdk::network::NetworkStatus, PlatformError> {
    use scion_platform::sdk::network::{ConnectionKind, NetworkStatus};
    let bits = call_int("scionNetworkState")
        .ok_or_else(|| PlatformError::System("the activity did not answer".to_owned()))?;
    if bits < 0 {
        return Err(PlatformError::PermissionDenied(
            "android.permission.ACCESS_NETWORK_STATE is not in the manifest".to_owned(),
        ));
    }
    Ok(NetworkStatus {
        is_connected: bits & 1 != 0,
        is_expensive: bits & 2 != 0,
        is_constrained: bits & 4 != 0,
        kind: match bits >> 3 {
            0 => ConnectionKind::None,
            1 => ConnectionKind::Wifi,
            2 => ConnectionKind::Cellular,
            3 => ConnectionKind::Ethernet,
            _ => ConnectionKind::Other,
        },
    })
}

#[cfg(feature = "sdk-network")]
fn read_network_status() -> scion_platform::sdk::network::NetworkStatus {
    try_network_status().unwrap_or_else(|why| {
        say_once(&format!("the network's state is assumed and not known: {why}"));
        scion_platform::sdk::network::NetworkStatus::UNREPORTED
    })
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
fn start_network_monitoring() {
    tell_host("network::on_change", |env, host| {
        env.call_method(
            host,
            JNIString::new("scionNetworkStartMonitoring"),
            jni_sig!("()V"),
            &[],
        )?;
        Ok(())
    });
}

#[cfg(feature = "sdk-network")]
impl scion_platform::sdk::network::NetworkProvider for AndroidNetwork {
    fn status(&self) -> scion_platform::sdk::network::NetworkStatus {
        read_network_status()
    }

    fn try_status(&self) -> Result<scion_platform::sdk::network::NetworkStatus, PlatformError> {
        try_network_status()
    }

    fn start(&self, callback: Box<dyn Fn(scion_platform::sdk::network::NetworkStatus) + Send + Sync>) -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let token = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cb: NetCallback = std::sync::Arc::from(callback);
        let current = read_network_status();
        {
            let mut subs = net_subscribers().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if subs.is_empty() {
                start_network_monitoring();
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
            tell_host("network, the end of on_change", |env, host| {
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
    fn share_file(
        &self,
        _path: &str,
        _mime_type: &str,
        _title: &str,
    ) -> Result<(), scion_platform::PlatformError> {
        // Android refuses a `file://` URI in another app's intent, and the app manifest declares no
        // content provider that could hand out a `content://` one.
        Err(scion_platform::PlatformError::Unavailable(
            "sharing a file is not supported on Android; share text or a URL".to_string(),
        ))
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
        tell_host("system_ui::set_status_bar", |env, host| {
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
        tell_host("system_ui::set_orientation", |env, host| {
            env.call_method(host, JNIString::new("scionSetOrientation"), jni_sig!("(I)V"), &[JValue::Int(code)])?;
            Ok(())
        });
    }
    fn set_keep_awake(&self, keep_awake: bool) {
        tell_host("system_ui::set_keep_awake", |env, host| {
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
        tell_host("system_ui::set_brightness", |env, host| {
            env.call_method(host, JNIString::new("scionSetBrightness"), jni_sig!("(FZ)V"), &[JValue::Float(value), JValue::Bool(reset)])?;
            Ok(())
        });
    }
}

// --- biometrics (async via nativeOnBiometricResult) ---

#[cfg(feature = "sdk-biometrics")]
type BiometricCb = scion_platform::sdk::biometrics::AuthCallback;
#[cfg(feature = "sdk-biometrics")]
fn biometric_slot() -> &'static std::sync::Mutex<Option<(i64, BiometricCb)>> {
    static S: OnceLock<std::sync::Mutex<Option<(i64, BiometricCb)>>> = OnceLock::new();
    S.get_or_init(|| std::sync::Mutex::new(None))
}

/// Fired by `ScionHost`'s BiometricPrompt callback (via `nativeOnBiometricResult`).
/// `code`: 0 success, 1 success-with-passcode, 2 cancelled, otherwise failed. A prompt of a
/// destroyed activity may answer late, so only the request it was shown for is settled; `None`
/// settles whichever is waiting.
#[cfg(feature = "sdk-biometrics")]
pub fn dispatch_biometric_result(request: Option<i64>, code: i32) {
    use scion_platform::sdk::biometrics::{BiometricOutcome, SdkError};
    let cb = biometric_slot()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take_if(|(id, _)| request.is_none_or(|request| request == *id));
    if let Some((_, cb)) = cb {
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
        static NEXT_REQUEST: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
        let request = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Err((_, callback)) = claim(biometric_slot(), (request, callback)) {
            callback(Err(scion_platform::sdk::biometrics::SdkError::Failed(
                "an authentication is already in progress".to_string(),
            )));
            return;
        }
        let ok = with_host(|env, host| {
            let title = env.new_string(&options.title)?;
            let subtitle = env.new_string(&options.subtitle)?;
            let reason = env.new_string(&options.reason)?;
            env.call_method(
                host,
                JNIString::new("scionBiometricAuthenticate"),
                jni_sig!("(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V"),
                &[
                    JValue::Long(request),
                    JValue::Object(title.as_ref()),
                    JValue::Object(subtitle.as_ref()),
                    JValue::Object(reason.as_ref()),
                    JValue::Bool(options.fallback_to_passcode),
                ],
            )?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_biometric_result(Some(request), -1);
        }
    }
}

// --- location (async via nativeOnLocationUpdate / nativeOnLocationError) ---

#[cfg(feature = "sdk-location")]
type LocWatch = std::sync::Arc<dyn Fn(scion_platform::sdk::location::Location) + Send + Sync>;

#[cfg(feature = "sdk-location")]
struct LocState {
    /// Every waiting `current_position` request; one fix or error answers them all.
    one_shots: Vec<scion_platform::sdk::location::PositionCallback>,
    watchers: Vec<(u64, LocWatch)>,
    next: u64,
    /// What the running updates were started with.
    options: Option<scion_platform::sdk::location::LocationOptions>,
}

#[cfg(feature = "sdk-location")]
fn loc_state() -> &'static std::sync::Mutex<LocState> {
    static S: OnceLock<std::sync::Mutex<LocState>> = OnceLock::new();
    S.get_or_init(|| {
        std::sync::Mutex::new(LocState {
            one_shots: Vec::new(),
            watchers: Vec::new(),
            next: 1,
            options: None,
        })
    })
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
    let (one_shots, watchers) = {
        let mut st = loc_state()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            std::mem::take(&mut st.one_shots),
            st.watchers
                .iter()
                .map(|(_, c)| std::sync::Arc::clone(c))
                .collect::<Vec<_>>(),
        )
    };
    for cb in one_shots {
        cb(Ok(location));
    }
    for cb in watchers {
        cb(location);
    }
}

/// Fired on a location error (via `nativeOnLocationError`).
#[cfg(feature = "sdk-location")]
pub fn dispatch_location_error(message: String) {
    let one_shots = std::mem::take(
        &mut loc_state()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .one_shots,
    );
    for cb in one_shots {
        cb(Err(scion_platform::sdk::location::SdkError::Failed(
            message.clone(),
        )));
    }
}

/// Never called with [`loc_state`] locked: without a permission or a provider Java reports the
/// error before the call returns.
#[cfg(feature = "sdk-location")]
fn start_location_updates(options: scion_platform::sdk::location::LocationOptions) {
    tell_host("location::watch_position", |env, host| {
        env.call_method(
            host,
            JNIString::new("scionLocationStartUpdates"),
            jni_sig!("(ZI)V"),
            &[
                JValue::Bool(options.high_accuracy),
                JValue::Int(options.distance_filter_m as i32),
            ],
        )?;
        Ok(())
    });
}

#[cfg(feature = "sdk-location")]
/// Android location backend (`LocationManager`).
pub struct AndroidLocation;

#[cfg(feature = "sdk-location")]
impl scion_platform::sdk::location::LocationProvider for AndroidLocation {
    fn request_permission(&self, access: scion_platform::sdk::location::LocationAccess) {
        let always = matches!(access, scion_platform::sdk::location::LocationAccess::Always);
        tell_host("location::request_permission", |env, host| {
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
    fn current_position(
        &self,
        options: scion_platform::sdk::location::LocationOptions,
        callback: scion_platform::sdk::location::PositionCallback,
    ) {
        loc_state()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .one_shots
            .push(callback);
        let ok = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionLocationCurrent"), jni_sig!("(Z)V"), &[JValue::Bool(options.high_accuracy)])?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_location_error("location host unavailable".to_string());
        }
    }
    fn watch_position(
        &self,
        options: scion_platform::sdk::location::LocationOptions,
        callback: scion_platform::sdk::location::WatchCallback,
    ) -> u64 {
        let (token, first) = {
            let mut st = loc_state()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let token = st.next;
            st.next += 1;
            let first = st.watchers.is_empty();
            st.watchers.push((token, callback));
            if first {
                st.options = Some(options);
            }
            (token, first)
        };
        if first {
            start_location_updates(options);
        }
        token
    }
    fn stop(&self, token: u64) {
        let idle = {
            let mut st = loc_state()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.watchers.retain(|(t, _)| *t != token);
            st.watchers.is_empty()
        };
        if idle {
            tell_host("location, the end of watch_position", |env, host| {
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

/// Fired by `ScionHost` after `onActivityResult` (via `nativeOnDocumentPicked`). The records are those of
/// [`crate::picks`], with the fields `name`, `uri`, `localPath`, `mime` and `size`.
#[cfg(feature = "sdk-document-picker")]
pub fn dispatch_documents_picked(records: Result<String, SdkError>) {
    use scion_platform::sdk::document_picker::PickedDocument;
    let cb = picker_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let Some(cb) = cb else { return };
    cb(picked("document_picker", records, 5, |f| PickedDocument {
        name: f[0].to_string(),
        uri: f[1].to_string(),
        local_path: (!f[2].is_empty()).then(|| std::path::PathBuf::from(f[2])),
        mime_type: f[3].to_string(),
        size_bytes: f[4].parse().unwrap_or(0),
    }));
}

#[cfg(feature = "sdk-document-picker")]
/// Android document-picker backend (`ACTION_OPEN_DOCUMENT`).
pub struct AndroidDocumentPicker;

#[cfg(feature = "sdk-document-picker")]
impl scion_platform::sdk::document_picker::DocumentPickerProvider for AndroidDocumentPicker {
    fn pick(
        &self,
        options: &scion_platform::sdk::document_picker::DocumentPickerOptions,
        callback: scion_platform::sdk::document_picker::PickCallback,
    ) {
        if let Err(callback) = claim(picker_slot(), callback) {
            callback(Err(scion_platform::sdk::document_picker::SdkError::Failed(
                "a document pick is already in progress".to_string(),
            )));
            return;
        }
        let mimes = if options.allowed_mime_types.is_empty() {
            "*/*".to_string()
        } else {
            options.allowed_mime_types.join(",")
        };
        let shown = ask_host(|env, host| {
            let m = env.new_string(&mimes)?;
            env.call_method(
                host,
                JNIString::new("scionPickDocuments"),
                jni_sig!("(Ljava/lang/String;ZZ)Z"),
                &[JValue::Object(m.as_ref()), JValue::Bool(options.allow_multiple), JValue::Bool(options.copy_to_cache)],
            )?
            .z()
        });
        if let Err(why) = shown.and_then(|shown| shown.then_some(()).ok_or(NoAnswer::NoActivity)) {
            dispatch_documents_picked(Err(not_shown(why)));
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
        tell_host("audio::pause", |env, host| {
            env.call_method(host, JNIString::new("scionAudioPause"), jni_sig!("(I)V"), &[JValue::Int(id.0 as i32)])?;
            Ok(())
        });
    }
    fn resume(&self, id: scion_platform::sdk::audio::SoundId) {
        tell_host("audio::resume", |env, host| {
            env.call_method(host, JNIString::new("scionAudioResume"), jni_sig!("(I)V"), &[JValue::Int(id.0 as i32)])?;
            Ok(())
        });
    }
    fn stop(&self, id: scion_platform::sdk::audio::SoundId) {
        tell_host("audio::stop", |env, host| {
            env.call_method(host, JNIString::new("scionAudioStop"), jni_sig!("(I)V"), &[JValue::Int(id.0 as i32)])?;
            Ok(())
        });
    }
    fn set_volume(&self, id: scion_platform::sdk::audio::SoundId, volume: f32) {
        tell_host("audio::set_volume", |env, host| {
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

/// Fired by `ScionHost` after the photo picker returns. The records are those of [`crate::picks`], with the
/// fields `path`, `mime` and `isVideo`.
#[cfg(feature = "sdk-photos")]
pub fn dispatch_photos_picked(records: Result<String, SdkError>) {
    use scion_platform::sdk::photos::PickedMedia;
    let cb = photos_slot().lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let Some(cb) = cb else { return };
    cb(picked("photos", records, 3, |f| PickedMedia {
        path: std::path::PathBuf::from(f[0]),
        mime_type: f[1].to_string(),
        is_video: f[2] == "1",
    }));
}

#[cfg(feature = "sdk-photos")]
/// Android photo-picker backend.
pub struct AndroidPhotoPicker;

#[cfg(feature = "sdk-photos")]
impl scion_platform::sdk::photos::PhotoPicker for AndroidPhotoPicker {
    fn pick(&self, options: &scion_platform::sdk::photos::PhotoPickerOptions, callback: scion_platform::sdk::photos::PhotosPickCallback) {
        use scion_platform::sdk::photos::MediaFilter;
        if let Err(callback) = claim(photos_slot(), callback) {
            callback(Err(scion_platform::sdk::photos::SdkError::Failed(
                "a photo pick is already in progress".to_string(),
            )));
            return;
        }
        let filter = match options.filter {
            MediaFilter::Images => 0,
            MediaFilter::Videos => 1,
            MediaFilter::All => 2,
        };
        let shown = ask_host(|env, host| {
            env.call_method(
                host,
                JNIString::new("scionPickPhotos"),
                jni_sig!("(IZI)Z"),
                &[JValue::Int(filter), JValue::Bool(options.allow_multiple), JValue::Int(options.max as i32)],
            )?
            .z()
        });
        if let Err(why) = shown.and_then(|shown| shown.then_some(()).ok_or(NoAnswer::NoActivity)) {
            dispatch_photos_picked(Err(not_shown(why)));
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
        if let Err(callback) = claim(camera_capture_slot(), callback) {
            callback(Err(scion_platform::sdk::camera::SdkError::Failed(
                "a capture is already in progress".to_string(),
            )));
            return;
        }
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
        if let Err(callback) = claim(camera_capture_slot(), callback) {
            callback(Err(scion_platform::sdk::camera::SdkError::Failed(
                "a capture is already in progress".to_string(),
            )));
            return;
        }
        let ok = with_host(|env, host| {
            env.call_method(host, JNIString::new("scionCameraStopRecording"), jni_sig!("()V"), &[])?;
            Ok(())
        });
        if ok.is_none() {
            dispatch_camera_capture("");
        }
    }
    fn toggle_torch(&self, on: bool) {
        tell_host("camera::toggle_torch", |env, host| {
            env.call_method(host, JNIString::new("scionCameraTorch"), jni_sig!("(Z)V"), &[JValue::Bool(on)])?;
            Ok(())
        });
    }
    fn switch_camera(&self, facing: scion_platform::sdk::camera::CameraFacing) {
        let front = matches!(facing, scion_platform::sdk::camera::CameraFacing::Front);
        tell_host("camera::switch_camera", |env, host| {
            env.call_method(host, JNIString::new("scionCameraSwitch"), jni_sig!("(Z)V"), &[JValue::Bool(front)])?;
            Ok(())
        });
    }
    fn set_zoom(&self, factor: f32) {
        tell_host("camera::set_zoom", |env, host| {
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
        tell_host("video::play", |env, host| { env.call_method(host, JNIString::new("scionVideoPlay"), jni_sig!("()V"), &[])?; Ok(()) });
    }
    fn pause(&self) {
        tell_host("video::pause", |env, host| { env.call_method(host, JNIString::new("scionVideoPause"), jni_sig!("()V"), &[])?; Ok(()) });
    }
    fn seek(&self, position_ms: u64) {
        tell_host("video::seek", |env, host| { env.call_method(host, JNIString::new("scionVideoSeek"), jni_sig!("(I)V"), &[JValue::Int(position_ms as i32)])?; Ok(()) });
    }
    fn set_muted(&self, muted: bool) {
        tell_host("video::set_muted", |env, host| { env.call_method(host, JNIString::new("scionVideoSetMuted"), jni_sig!("(Z)V"), &[JValue::Bool(muted)])?; Ok(()) });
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
