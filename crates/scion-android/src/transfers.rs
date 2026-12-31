//! `scion_platform::sdk::transfers` over the runner's `ScionTransfers`, whose jobs move the files. The system may start the
//! process for one of them, with no activity in it.

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::strings::JNIStr;
use jni::sys::{jint, jlong};
use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};
use scion_core::Failure;
use scion_platform::sdk::transfers::{self, Label, State, Transfer, TransferProvider, What};
use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;

use crate::logcat;

struct Runner {
    vm: JavaVM,
    class: Global<JClass<'static>>,
}

static RUNNER: OnceLock<Runner> = OnceLock::new();

/// Finds the runner's class. Called from `JNI_OnLoad`: a thread that Rust started cannot find it.
pub(crate) fn find(vm: &JavaVM) {
    let class = vm.attach_current_thread(|env| -> jni::errors::Result<_> {
        let class = env.find_class(jni_str!("dev/scion/runner/ScionTransfers"))?;
        env.new_global_ref(&class)
    });
    match class {
        Ok(class) => {
            let _ = RUNNER.set(Runner { vm: vm.clone(), class });
        }
        Err(e) => logcat::error(&format!("no transfers: this runner has no ScionTransfers ({e})")),
    }
}

/// Installs the backend. `app` is any context of the app.
pub(crate) fn install(env: &mut jni::Env<'_>, app: &JObject<'_>) -> jni::errors::Result<()> {
    transfers::install(crate::process::no_backup_folder(env, app, "scion_transfers_book")?, AndroidTransfers);
    Ok(())
}

struct AndroidTransfers;

/// `ScionTransfers.<name>(String)`, which answers a text or `null`.
fn ask(name: &'static JNIStr, text: Option<&str>) -> Result<Option<String>, Failure> {
    let runner = RUNNER.get().ok_or_else(|| Failure::Blocked("the runner's class for transfers was not found".to_owned()))?;
    let said = runner.vm.attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
        let said = match text {
            Some(text) => {
                let text = env.new_string(text)?;
                let sig = jni_sig!("(Ljava/lang/String;)Ljava/lang/String;");
                env.call_static_method(&runner.class, name, sig, &[JValue::Object(text.as_ref())])?.l()?
            }
            None => env.call_static_method(&runner.class, name, jni_sig!("()Ljava/lang/String;"), &[])?.l()?,
        };
        if said.is_null() { Ok(None) } else { env.cast_local::<JString>(said)?.try_to_string(env).map(Some) }
    });
    said.map_err(|error| Failure::NotExecuted(crate::plugins::reason(error)))
}

/// The name of the runner's file for a transfer.
fn name(label: &Label) -> String {
    label.made.to_string()
}

/// Drops every transfer that `which` names, and returns those. With why, if one of them goes on.
fn drop_all(which: impl Fn(&Label) -> bool) -> (Vec<Label>, Result<(), Failure>) {
    let labels = match ask(jni_str!("labels"), None) {
        Ok(labels) => labels.unwrap_or_default(),
        Err(why) => return (Vec::new(), Err(why)),
    };
    let labels: Vec<String> = serde_json::from_str(&labels).unwrap_or_default();
    let mut end = Ok(());
    let mut dropped: Vec<Label> = labels.iter().filter_map(|label| Label::read(label)).filter(|label| which(label)).collect();
    dropped.retain(|label| match ask(jni_str!("drop"), Some(&name(label))) {
        Ok(None) => true,
        Ok(Some(why)) => {
            end = Err(crate::process::failure(&why));
            false
        }
        Err(why) => {
            end = Err(why);
            false
        }
    });
    if let Err(why) = &end {
        logcat::error(&format!("a transfer goes on: {}", why.message()));
    }
    (dropped, end)
}

impl TransferProvider for AndroidTransfers {
    fn start(&self, transfer: &Transfer, label: &Label) -> Result<(), Failure> {
        let mut asked = json!({
            "name": name(label),
            "label": label.write(),
            "url": transfer.url,
            "headers": transfer.headers,
            "wifi": transfer.wifi_only,
        });
        if let What::Upload { from, method } = &transfer.what {
            asked["from"] = from.to_string_lossy().into();
            asked["method"] = (*method).into();
        }
        ask(jni_str!("start"), Some(&asked.to_string()))?.map_or(Ok(()), |why| Err(crate::process::failure(&why)))
    }

    fn cancel(&self, id: &str) {
        for label in drop_all(|label| label.id == id).0 {
            transfers::dispatch(&label, State::Ended(Failure::NotExecuted("it was cancelled".to_owned())));
        }
    }

    fn stop_strays(&self) -> Result<(), Failure> {
        drop_all(|label| !transfers::is_current(label)).1
    }
}

/// How a transfer is, on the thread that moves it. The codes are those of `ScionTransfers.java`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionTransfers_nativeEvent<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    app: JObject<'caller>,
    label: JString<'caller>,
    how: jint,
    a: jlong,
    b: jlong,
    text: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeEvent", || Ok(()), || {
            crate::process::ready(env, &app)?;
            // With an activity it is there, and what this process has begun is in it.
            if !transfers::has_provider() {
                install(env, &app)?;
            }
            let Some(label) = Label::read(&label.try_to_string(env)?) else { return Ok(()) };
            if !transfers::is_current(&label) {
                return Ok(());
            }
            let text = if text.is_null() { None } else { Some(text.try_to_string(env)?) };
            let state = match how {
                0 => State::Moving { done: a.unsigned_abs(), total: u64::try_from(b).ok() },
                1 => {
                    let status = u16::try_from(a).unwrap_or_default();
                    match text.map(|part| label.place(Path::new(&part), &scion_platform::storage::app_data_path(""))) {
                        None => State::Done { status, file: None },
                        Some(Ok(file)) => State::Done { status, file: Some(file) },
                        Some(Err(why)) => State::Ended(why),
                    }
                }
                3 => State::Ended(Failure::Inconclusive(text.unwrap_or_default())),
                _ => State::Ended(Failure::Failed(text.unwrap_or_default())),
            };
            transfers::dispatch(&label, state);
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}
