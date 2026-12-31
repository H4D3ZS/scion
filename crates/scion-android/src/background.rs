//! `scion_core::background` over `JobScheduler`, in builds with the `background` feature. The runner's
//! `ScionJobService` is started by the system, in a process that may never have an activity, so nothing
//! here touches a runtime. The app has to declare the service, which the `background-tasks` module does.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};
use scion_core::background::{self, Expiry, TaskKind};

use crate::logcat;

struct Service {
    vm: JavaVM,
    class: Global<JClass<'static>>,
}

/// `ScionJobService`, resolved while the library loads: a thread that Rust started cannot find the
/// classes of an app.
static SERVICE: OnceLock<Service> = OnceLock::new();

/// The tasks that run, by the number Java gave each run.
static RUNNING: Mutex<Option<HashMap<jlong, Expiry>>> = Mutex::new(None);

fn running<R>(f: impl FnOnce(&mut HashMap<jlong, Expiry>) -> R) -> R {
    f(RUNNING.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
}

/// Closes the registration, once the app's launch function has made it, and makes requests possible.
pub(crate) fn install(vm: &JavaVM) {
    background::seal();
    let class = vm.attach_current_thread(|env| -> jni::errors::Result<_> {
        let class = env.find_class(jni_str!("dev/scion/runner/ScionJobService"))?;
        env.new_global_ref(&class)
    });
    match class {
        Ok(class) => {
            let _ = SERVICE.set(Service { vm: vm.clone(), class });
            background::install_scheduler(schedule);
            // Android stops no thread of an app that was left, until it needs the memory. Nothing longer is promised.
            background::install_carrier(|work| {
                let started = std::thread::Builder::new().name("scion-carry-on".to_owned()).spawn(move || {
                    scion_core::crash::guard_mut("carry_on", || (), || work.run(|_| {}, drop, |_| {}));
                });
                started.map(drop).map_err(|e| e.to_string())
            });
        }
        Err(e) => logcat::error(&format!("no background tasks: this runner has no ScionJobService ({e})")),
    }
}

/// Hands a request to `JobScheduler`; an error is why it was refused.
fn schedule(identifier: &str, kind: TaskKind, after_secs: u32) -> Result<(), String> {
    let service = SERVICE.get().ok_or("the runner's service was not found")?;
    let refused = service.vm.attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
        let task = env.new_string(identifier)?;
        let refused = env
            .call_static_method(
                &service.class,
                jni_str!("schedule"),
                jni_sig!("(Ljava/lang/String;ZI)Ljava/lang/String;"),
                &[
                    JValue::Object(task.as_ref()),
                    JValue::Bool(kind == TaskKind::Processing),
                    JValue::Int(jint::try_from(after_secs).unwrap_or(jint::MAX)),
                ],
            )?
            .l()?;
        if refused.is_null() {
            return Ok(None);
        }
        env.cast_local::<JString>(refused)?.try_to_string(env).map(Some)
    });
    refused.map_err(|e| e.to_string())?.map_or(Ok(()), Err)
}

/// Runs a task to the end of its handler, on a thread that the service made for it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionJobService_nativeRun<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    app: JObject<'caller>,
    run: jlong,
    task: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeRun", || Ok(()), || {
            let task = task.try_to_string(env)?;
            crate::process::ready(env, &app)?;
            // A task may want to say something to the user.
            #[cfg(feature = "sdk-notifications")]
            crate::push::install();
            background::run(
                &task,
                |expiry| {
                    running(|runs| runs.insert(run, expiry));
                },
                move |succeeded| finished(run, succeeded),
            );
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// The system takes the time back: the handler is told, and the task counts as failed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionJobService_nativeExpire<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    run: jlong,
) {
    let outcome = unowned_env.with_env(|_| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeExpire", || Ok(()), || {
            // Out of the map first: expiring finishes the task, which looks in it.
            if let Some(expiry) = running(|runs| runs.remove(&run)) {
                expiry.expire();
            }
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Tells the service, from whichever thread finished the task.
fn finished(run: jlong, succeeded: bool) {
    running(|runs| runs.remove(&run));
    let Some(service) = SERVICE.get() else { return };
    let told = service.vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_static_method(
            &service.class,
            jni_str!("finished"),
            jni_sig!("(JZ)V"),
            &[JValue::Long(run), JValue::Bool(succeeded)],
        )?;
        Ok(())
    });
    if let Err(e) = told {
        logcat::error(&format!("the system was not told that a background task ended: {e}"));
    }
}
