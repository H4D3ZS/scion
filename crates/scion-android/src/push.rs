//! `scion_platform::sdk::push` over the runner's `ScionNotifications`, which keeps what waits and shows it, and its
//! `ScionNotificationReceiver`, through which come the button of a notification, a push and a token. The system may
//! have started the process for one of those with no activity in it, so nothing here needs a host but the
//! question for the permission, which only an activity can ask.

use std::sync::{Mutex, OnceLock, PoisonError};

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::strings::JNIStr;
use jni::sys::jlong;
use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};
use scion_core::{Failure, LaunchReason};
use scion_platform::PlatformError;
use scion_platform::sdk::push::{
    self, Action, Ask, Authorization, Category, Channel, Done, Level, LocalNotification, Notification, PermissionStatus,
    Present, PushMessage, PushProvider, Response, Service, Settings,
};

use crate::logcat;
use crate::process::failure;
use crate::shown::Shown;

struct Runner {
    vm: JavaVM,
    notifications: Global<JClass<'static>>,
    receiver: Global<JClass<'static>>,
}

/// Both classes, resolved while the library loads: a thread that Rust started cannot find the classes of an app.
static RUNNER: OnceLock<Runner> = OnceLock::new();

/// The number of the request for the permission, as in `ScionHost.java`.
pub(crate) const ASK_NOTIFICATIONS: i32 = 9701;

/// Who waits for the user's answer to the permission question.
static ASKED: Mutex<Vec<Done<Authorization>>> = Mutex::new(Vec::new());

/// Finds the runner's classes. Called from `JNI_OnLoad`.
pub(crate) fn find(vm: &JavaVM) {
    let classes = vm.attach_current_thread(|env| -> jni::errors::Result<_> {
        let notifications = env.find_class(jni_str!("dev/scion/runner/ScionNotifications"))?;
        let receiver = env.find_class(jni_str!("dev/scion/runner/ScionNotificationReceiver"))?;
        Ok((env.new_global_ref(&notifications)?, env.new_global_ref(&receiver)?))
    });
    match classes {
        Ok((notifications, receiver)) => {
            let _ = RUNNER.set(Runner { vm: vm.clone(), notifications, receiver });
        }
        Err(e) => logcat::error(&format!("no notifications: this runner has no ScionNotifications ({e})")),
    }
}

/// Installs the backend and gives it what the app's launch function declared. Called once the application is
/// known: with a screen, and in a process that was started without one.
pub(crate) fn install() {
    push::install(AndroidPush);
}

/// The Android push backend.
pub struct AndroidPush;

/// Runs `f` with an environment and the runner's classes.
fn with_runner<T>(
    f: impl for<'e> FnOnce(&mut jni::Env<'e>, &Runner) -> jni::errors::Result<T>,
) -> Result<T, Failure> {
    let runner = RUNNER.get().ok_or_else(|| Failure::Blocked("the runner's notification class was not found".to_owned()))?;
    runner
        .vm
        .attach_current_thread(|env| f(env, runner))
        .map_err(|error| Failure::NotExecuted(crate::plugins::reason(error)))
}

/// `ScionNotifications.<name>(String)`, which answers why it did not work, or `null`.
fn tell(name: &'static JNIStr, text: &str) -> Result<(), Failure> {
    let refused = with_runner(|env, runner| {
        let text = env.new_string(text)?;
        let sig = jni_sig!("(Ljava/lang/String;)Ljava/lang/String;");
        let refused = env.call_static_method(&runner.notifications, name, sig, &[JValue::Object(text.as_ref())])?.l()?;
        if refused.is_null() {
            return Ok(None);
        }
        env.cast_local::<JString>(refused)?.try_to_string(env).map(Some)
    })?;
    refused.map_or(Ok(()), |why| Err(failure(&why)))
}

/// `tell` for a call that has no way to say that it did not work.
fn tell_or_log(name: &'static JNIStr, text: &str) {
    if let Err(failure) = tell(name, text) {
        logcat::error(&format!("notifications: {}", failure.message()));
    }
}

/// What the user allows: the codes of `ScionNotifications.permission`.
fn allowed() -> Result<Authorization, Failure> {
    let code = with_runner(|env, runner| {
        env.call_static_method(&runner.notifications, jni_str!("allowed"), jni_sig!("()I"), &[])?.i()
    })?;
    match code {
        0 => Ok(Authorization::NotAsked),
        1 => Ok(Authorization::Authorized),
        2 => Ok(Authorization::Denied),
        _ => Err(Failure::Blocked(
            "the manifest does not declare android.permission.POST_NOTIFICATIONS, which `push` under [sdk] enabled does".to_owned(),
        )),
    }
}

/// The user has answered, the activity that asked is gone, or Android asked nobody because another question was open.
/// It leaves everything as it was for one who swiped the question away, and then nobody has answered.
pub(crate) fn permission_answered() {
    let waiting = std::mem::take(&mut *ASKED.lock().unwrap_or_else(PoisonError::into_inner));
    for done in waiting {
        done.finish(allowed());
    }
}

/// Shows the system's question. `false` when there is nothing to ask.
fn ask_user() -> Result<bool, Failure> {
    crate::sdk::ask_host(|env, host| {
        env.call_method(host, jni_str!("scionRequestNotificationPermission"), jni_sig!("()Z"), &[])?.z()
    })
    .map_err(|why| Failure::Blocked(format!("only a screen can ask for the permission: {why}")))
}

impl PushProvider for AndroidPush {
    fn request_permission(&self) -> PermissionStatus {
        let before = self.permission_status();
        if let Err(failure) = ask_user() {
            logcat::error(&format!("push::request_permission: {}", failure.message()));
        }
        before
    }

    fn permission_status(&self) -> PermissionStatus {
        allowed().map_or(PermissionStatus::Denied, Into::into)
    }

    fn register(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable(
            "Android has no push service of its own: `scion plugin add fcm` adds Google's, and `push::install_remote` \
             takes another. Local notifications work without"
                .to_string(),
        ))
    }

    fn schedule_local(&self, notification: &LocalNotification) -> Result<(), PlatformError> {
        self.schedule_local_to(notification, None)
    }

    fn schedule_local_to(&self, notification: &LocalNotification, link: Option<&str>) -> Result<(), PlatformError> {
        let mut full = Notification::from(notification);
        full.link = link.map(str::to_owned);
        tell(jni_str!("schedule"), &full.to_wire(None)).map_err(|failure| match failure {
            Failure::Blocked(why) => PlatformError::PermissionDenied(why),
            other => PlatformError::System(other.message().to_owned()),
        })
    }

    fn cancel_local(&self, id: u32) {
        self.cancel(&id.to_string());
    }

    fn cancel_all(&self) -> Result<(), Failure> {
        tell(jni_str!("cancelAll"), "")
    }

    fn set_badge(&self, count: u32) {
        // Says once in the log that Android has no such number.
        let _ = crate::sdk::ask_host(|env, host| {
            let count = i32::try_from(count).unwrap_or(i32::MAX);
            env.call_method(host, jni_str!("scionSetBadge"), jni_sig!("(I)V"), &[JValue::Int(count)])?;
            Ok(())
        });
    }

    fn authorize(&self, _ask: Ask, done: Done<Authorization>) {
        match allowed() {
            Ok(Authorization::NotAsked) => {}
            known => return done.finish(known),
        }
        // Before the question: its answer can come before `ask_user` returns.
        ASKED.lock().unwrap_or_else(PoisonError::into_inner).push(done);
        match ask_user() {
            Ok(true) => {}
            Ok(false) => permission_answered(),
            Err(failure) => {
                for done in std::mem::take(&mut *ASKED.lock().unwrap_or_else(PoisonError::into_inner)) {
                    done.finish(Err(failure.clone()));
                }
            }
        }
    }

    fn settings(&self, done: Done<Settings>) {
        done.finish(allowed().map(|authorization| {
            let shows = authorization.shows();
            // Sound and the dot are the channels' to say, and the user's after that.
            Settings { authorization, alert: shows, sound: shows, badge: shows, time_sensitive: false, critical: false }
        }));
    }

    fn schedule(&self, notification: &Notification, category: Option<&Category>, done: Done<()>) {
        done.finish(tell(jni_str!("schedule"), &notification.to_wire(category)));
    }

    fn pending(&self, done: Done<Vec<String>>) {
        let ids = with_runner(|env, runner| {
            let sig = jni_sig!("()Ljava/lang/String;");
            let ids = env.call_static_method(&runner.notifications, jni_str!("pending"), sig, &[])?.l()?;
            env.cast_local::<JString>(ids)?.try_to_string(env)
        });
        done.finish(ids.and_then(|ids| serde_json::from_str(&ids).map_err(|e| Failure::Inconclusive(e.to_string()))));
    }

    fn cancel(&self, id: &str) {
        tell_or_log(jni_str!("cancel"), id);
    }

    fn set_channels(&self, channels: &[Channel]) {
        tell_or_log(jni_str!("channels"), &push::channels_to_wire(channels));
    }

    fn service(&self) -> Result<Service, Failure> {
        Err(Failure::Blocked("Android has no push service of its own".to_owned()))
    }

    fn is_main_thread(&self) -> bool {
        crate::plugins::is_ui_thread()
    }
}

/// Makes the process ready for a handler, and Rust's backend with it: there may never have been an activity.
fn ready(env: &mut jni::Env<'_>, app: &JObject<'_>) -> jni::errors::Result<()> {
    crate::process::ready(env, app)?;
    install();
    Ok(())
}

/// Says where the runner writes down what the user did (`ScionAnswers.folder`). `app` is any context of the app.
pub(crate) fn keep_answers(env: &mut jni::Env<'_>, app: &JObject<'_>) -> jni::errors::Result<()> {
    push::keep_in(crate::process::no_backup_folder(env, app, "scion_answers")?);
    Ok(())
}

fn finished(run: jlong) {
    let told = with_runner(|env, runner| {
        env.call_static_method(&runner.receiver, jni_str!("finished"), jni_sig!("(J)V"), &[JValue::Long(run)])?;
        Ok(())
    });
    if let Err(failure) = told {
        logcat::error(&format!("the system was not told that a notification is dealt with: {}", failure.message()));
    }
}

/// A button that opens nothing, or a notification that was swiped away, on a thread of the receiver's.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionNotificationReceiver_nativeResponse<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    app: JObject<'caller>,
    run: jlong,
    key: JString<'caller>,
    id: JString<'caller>,
    button: JString<'caller>,
    typed: JString<'caller>,
    link: JString<'caller>,
    payload: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeResponse", || Ok(()), || {
            let key = key.try_to_string(env)?;
            // Before the backend is there, which gives again what an earlier process left.
            push::expect(&key);
            ready(env, &app)?;
            let text = if typed.is_null() { None } else { Some(typed.try_to_string(env)?) };
            let (id, button, link) = (id.try_to_string(env)?, button.try_to_string(env)?, link.try_to_string(env)?);
            let response = Response {
                key,
                id,
                action: if button.is_empty() { Action::Dismiss } else { Action::Button(button) },
                text,
                link: (!link.is_empty()).then_some(link),
                payload_json: payload.try_to_string(env)?,
                given_before: false,
            };
            push::run_response(response, move || finished(run));
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// The system looks whether an answer still waits that a process before this one was given.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionNotificationReceiver_nativeAgain<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    app: JObject<'caller>,
    run: jlong,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeAgain", || Ok(()), || {
            // The backend begins with them as soon as it is there, and this waits for the same end.
            ready(env, &app)?;
            push::run_again(move || finished(run));
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// A push from a service such as Firebase, on a thread of the receiver's. One with a title or a text comes here only
/// while the app is on the screen: Google's own code shows it otherwise.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionNotificationReceiver_nativeMessage<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    app: JObject<'caller>,
    run: jlong,
    payload: JString<'caller>,
    shown: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeMessage", || Ok(()), || {
            ready(env, &app)?;
            let payload_json = payload.try_to_string(env)?;
            if shown.is_null() {
                push::run_background(payload_json, move |_| finished(run));
                return Ok(());
            }
            let shown = shown.try_to_string(env)?;
            show(&Shown::read(&shown), payload_json);
            finished(run);
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Whether what opened the app is for somebody else than who is signed in. The runner has written it down by then, and
/// this may be the first that the process does: `host` says where who is signed in is kept.
pub(crate) fn drops_launch(
    env: &mut jni::Env<'_>,
    host: &JObject<'_>,
    payload: &str,
    key: &str,
) -> jni::errors::Result<bool> {
    keep_answers(env, host)?;
    let is_dropped = push::drop_misdirected(payload);
    if is_dropped {
        push::settle(key);
    }
    Ok(is_dropped)
}

/// What `push::on_response` hears of `reason`, if a notification opened the app. `key` is the runner's name for it, and
/// `typed` what the user wrote into the button.
pub(crate) fn tap_of(reason: &LaunchReason, key: String, typed: Option<String>) -> Option<Response> {
    let LaunchReason::Notification { id, action, link, payload_json } = reason else { return None };
    Some(Response {
        key,
        id: id.clone(),
        action: action.clone().map_or(Action::Open, Action::Button),
        text: typed,
        link: link.clone(),
        payload_json: payload_json.clone(),
        given_before: false,
    })
}

/// Shows a push that came while the app is on the screen, the way `push::on_present` says, and tells the app.
fn show(shown: &Shown, payload_json: String) {
    let some = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    let mut notification = shown.notification(&payload_json);
    let message = PushMessage { title: some(&shown.title), body: some(&shown.body), payload_json };
    let present = push::present(&message);
    push::dispatch_message(message);
    match present {
        Present::Silent => return,
        Present::List => notification.level = Level::Passive,
        _ => {}
    }
    let mut wire: serde_json::Value = serde_json::from_str(&notification.to_wire(None)).unwrap_or_default();
    if !shown.tag.is_empty() {
        // The number that Google's code gives to its own, so that one takes the place of the other.
        wire["number"] = 0.into();
    }
    tell_or_log(jni_str!("show"), &wire.to_string());
}

/// What a push service said about this phone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionNotificationReceiver_nativeToken<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    app: JObject<'caller>,
    token: JString<'caller>,
    why: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeToken", || Ok(()), || {
            ready(env, &app)?;
            if token.is_null() {
                let why = if why.is_null() { "failed:no reason was given".to_owned() } else { why.try_to_string(env)? };
                push::dispatch_registration_failed(&failure(&why));
            } else {
                push::dispatch_token(push::PushToken { platform: "android", token: token.try_to_string(env)? });
            }
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}
