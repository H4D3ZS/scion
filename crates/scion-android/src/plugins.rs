//! The Android end of [`scion_platform::plugin_bridge`]: the runner's `ScionPlugins`, which finds a
//! plugin's adapter as a class by its name. An app and a plugin need no `unsafe` and register nothing.
//!
//! A Java exception on the way is never dropped: before the call was handed over it says that nothing was
//! sent, and in the adapter `ScionPlugin` turns it into the end of the call.

use std::sync::{Arc, OnceLock};

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::sys::{jboolean, jlong};
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use scion_platform::plugin_bridge::{self, Invocation, PluginHost, view_slot};

use crate::attached::{Attached, counts_as_main};
use crate::jni_bridge::{PlatformViewHandlers, register_platform_view_with};
use crate::logcat;

type JniResult<T> = Result<T, jni::errors::Error>;

struct Runner {
    vm: jni::JavaVM,
    /// `ScionPlugins`, resolved in a call from Java: a thread attached from Rust sees no app classes.
    class: Global<JClass<'static>>,
}

static RUNNER: OnceLock<Runner> = OnceLock::new();

static ATTACHED: Attached = Attached::nobody();

/// Connects the bridge to `host`, the `ScionHost` of the activity that is up now. `nativeInit` calls it
/// on the UI thread, before the app is built. A runner without `ScionPlugins` leaves the app without a
/// bridge, and every plugin answers that it is blocked.
pub(crate) fn install(env: &mut Env<'_>, host: &JObject<'_>) {
    let attached = ATTACHED.screen(|| attach(env, host));
    installed(env, attached);
}

/// The same with the application, for a process that the system started without a screen: on whichever thread that is, and
/// without effect once an activity has been there. A plugin that needs an activity answers then that it is blocked.
pub(crate) fn install_without_a_screen(env: &mut Env<'_>, app: &JObject<'_>) {
    let attached = ATTACHED.no_screen(|| attach(env, app));
    installed(env, attached);
}

fn installed(env: &mut Env<'_>, attached: JniResult<()>) {
    if let Err(error) = attached {
        env.exception_clear();
        logcat::error(&format!("plugins are off: {error}"));
        return;
    }
    plugin_bridge::install(Arc::new(AndroidPlugins));
}

fn attach(env: &mut Env<'_>, host: &JObject<'_>) -> JniResult<()> {
    if RUNNER.get().is_none() {
        let class = env.find_class(jni_str!("dev/scion/runner/ScionPlugins"))?;
        let runner = Runner {
            vm: env.get_java_vm()?,
            class: env.new_global_ref(&class)?,
        };
        let _ = RUNNER.set(runner);
    }
    if let Some(runner) = RUNNER.get() {
        let args = [JValue::Object(host)];
        env.call_static_method(&runner.class, jni_str!("attach"), jni_sig!("(Landroid/content/Context;)V"), &args)?;
    }
    Ok(())
}

/// Runs `body` with `ScionPlugins` on this thread. An error has the Java exception's class and message.
fn with_runner<T>(body: impl FnOnce(&mut Env<'_>, &Global<JClass<'static>>) -> JniResult<T>) -> Result<T, String> {
    let runner = RUNNER.get().ok_or("the runner has no ScionPlugins")?;
    runner.vm.attach_current_thread(|env| body(env, &runner.class)).map_err(reason)
}

/// Why a call into Java came to nothing: the exception, or what JNI says.
pub(crate) fn reason(error: jni::errors::Error) -> String {
    match error {
        jni::errors::Error::CaughtJavaException { name, msg, .. } => format!("{name}: {msg}"),
        error => error.to_string(),
    }
}

struct AndroidPlugins;

impl PluginHost for AndroidPlugins {
    fn platform(&self) -> &str {
        "android"
    }

    fn describe(&self, plugin: &str) -> Result<Option<String>, String> {
        with_runner(|env, class| {
            let slug = env.new_string(plugin)?;
            let args = [JValue::Object(slug.as_ref())];
            let text = env
                .call_static_method(class, jni_str!("describe"), jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"), &args)?
                .l()?;
            if text.is_null() {
                return Ok(None);
            }
            env.cast_local::<JString>(text)?.try_to_string(env).map(Some)
        })
    }

    fn invoke(&self, call: &Invocation<'_>) -> Result<(), String> {
        with_runner(|env, class| {
            let (slug, method) = (env.new_string(call.plugin)?, env.new_string(call.method)?);
            let args = env.new_string(call.args)?;
            env.call_static_method(
                class,
                jni_str!("invoke"),
                jni_sig!("(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)V"),
                &[
                    JValue::Long(call.id.cast_signed()),
                    JValue::Object(slug.as_ref()),
                    JValue::Object(method.as_ref()),
                    JValue::Object(args.as_ref()),
                    JValue::Bool(call.main),
                ],
            )?;
            Ok(())
        })
    }

    fn cancel(&self, plugin: &str, id: u64) {
        let asked = with_runner(|env, class| {
            env.call_static_method(class, jni_str!("cancel"), jni_sig!("(J)V"), &[JValue::Long(id.cast_signed())])?;
            Ok(())
        });
        report(plugin, "cancel", asked);
    }

    fn notify(&self, plugin: &str, hook: &str, payload: &str) {
        let told = with_runner(|env, class| {
            let (slug, hook, payload) = (env.new_string(plugin)?, env.new_string(hook)?, env.new_string(payload)?);
            env.call_static_method(
                class,
                jni_str!("hear"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                &[JValue::Object(slug.as_ref()), JValue::Object(hook.as_ref()), JValue::Object(payload.as_ref())],
            )?;
            Ok(())
        });
        report(plugin, hook, told);
    }

    fn register_view(&self, plugin: &str, view: &str) {
        register_platform_view_with(view_slot(plugin, view), view_handlers(plugin.to_owned(), view.to_owned()));
    }

    fn on_main_thread(&self) -> bool {
        is_ui_thread()
    }

    fn note(&self, line: &str) {
        logcat::error(line);
    }
}

/// Whether this is the main thread of the process, which draws the screen when there is one. Android is asked each time: the first
/// thread that came here may have been a push service's. Without an answer of Android's, see [`counts_as_main`].
pub(crate) fn is_ui_thread() -> bool {
    counts_as_main(jni::JavaVM::singleton().and_then(|vm| vm.attach_current_thread(|env| -> JniResult<bool> {
        let main = env
            .call_static_method(jni_str!("android/os/Looper"), jni_str!("getMainLooper"), jni_sig!("()Landroid/os/Looper;"), &[])?
            .l()?;
        env.call_method(&main, jni_str!("isCurrentThread"), jni_sig!("()Z"), &[])?.z()
    })))
}

/// For what has no answer to give its error to.
fn report(plugin: &str, what: &str, done: Result<(), String>) {
    if let Err(why) = done {
        logcat::error(&format!("plugin `{plugin}`, {what}: {why}"));
    }
}

fn view_handlers(plugin: String, view: String) -> PlatformViewHandlers {
    let runner = || RUNNER.get().ok_or(jni::errors::Error::NullPtr("ScionPlugins"));
    let names = Arc::new((plugin, view));
    let (of_update, of_unmount) = (Arc::clone(&names), Arc::clone(&names));
    PlatformViewHandlers {
        create: Box::new(move |env, activity, params| {
            let (slug, view, params) = (env.new_string(&names.0)?, env.new_string(&names.1)?, env.new_string(params)?);
            env.call_static_method(
                &runner()?.class,
                jni_str!("makeView"),
                jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Landroid/view/View;"),
                &[
                    JValue::Object(activity),
                    JValue::Object(slug.as_ref()),
                    JValue::Object(view.as_ref()),
                    JValue::Object(params.as_ref()),
                ],
            )?
            .l()
        }),
        update: Some(Box::new(move |env, mounted, params| {
            let (slug, view) = (env.new_string(&of_update.0)?, env.new_string(&of_update.1)?);
            let params = env.new_string(params)?;
            env.call_static_method(
                &runner()?.class,
                jni_str!("updateView"),
                jni_sig!("(Landroid/view/View;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                &[
                    JValue::Object(mounted),
                    JValue::Object(slug.as_ref()),
                    JValue::Object(view.as_ref()),
                    JValue::Object(params.as_ref()),
                ],
            )?;
            Ok(())
        })),
        unmount: Some(Box::new(move |env, mounted| {
            let (slug, view) = (env.new_string(&of_unmount.0)?, env.new_string(&of_unmount.1)?);
            env.call_static_method(
                &runner()?.class,
                jni_str!("removeView"),
                jni_sig!("(Landroid/view/View;Ljava/lang/String;Ljava/lang/String;)V"),
                &[JValue::Object(mounted), JValue::Object(slug.as_ref()), JValue::Object(view.as_ref())],
            )?;
            Ok(())
        })),
    }
}

/// A message of an adapter, from any thread. Returns whether its call is still open.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionPlugins_nativeOnPluginMessage<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: jlong,
    message: JString<'caller>,
) -> jboolean {
    let outcome = unowned_env.with_env(|env| -> JniResult<jboolean> {
        let message = message.try_to_string(env)?;
        let deliver = || plugin_bridge::deliver(id.cast_unsigned(), &message);
        Ok(scion_core::crash::guard_mut("nativeOnPluginMessage", || false, deliver))
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>()
}
