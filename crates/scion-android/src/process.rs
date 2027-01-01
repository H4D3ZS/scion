//! What has to be there before the first handler of the app runs, whatever the system started the process for.

use std::sync::{Mutex, PoisonError};

use jni::objects::JObject;
#[cfg(any(feature = "sdk-notifications", feature = "sdk-transfers", feature = "sdk-app-group"))]
use jni::objects::JString;
use jni::{jni_sig, jni_str};
#[cfg(any(feature = "sdk-notifications", feature = "sdk-transfers"))]
use scion_core::Failure;

/// Whether [`ready`] has done it in this process.
static READY: Mutex<bool> = Mutex::new(false);

/// Installs over the application `app` what a handler may use, once in a process and **before the first handler can run**:
/// storage, the network, and every module that the system can start the app for. Push is the last, because it gives again
/// at once what an earlier process has not finished. `true` when this was the call that did it.
pub(crate) fn ready(env: &mut jni::Env<'_>, app: &JObject<'_>) -> jni::errors::Result<bool> {
    // Held to the end: a second one that is woken meanwhile waits until everything is there.
    let mut is_ready = READY.lock().unwrap_or_else(PoisonError::into_inner);
    if *is_ready {
        return Ok(false);
    }
    // The first screen may be gone long before the process is.
    let app = &env.call_method(app, jni_str!("getApplicationContext"), jni_sig!("()Landroid/content/Context;"), &[])?.l()?;
    let context = env.new_global_ref(app)?;
    crate::secure_storage::KeystoreStorage::install(env, context)?;
    crate::net::install(env)?;
    #[cfg(feature = "sdk-filesystem")]
    crate::sdk::dirs::attach(env, app)?;
    // A sign-out makes what Android keeps of the screens worthless.
    scion_platform::storage::person::Person::of_this_app().install();
    #[cfg(feature = "sdk-app-group")]
    crate::shared::install(env, app)?;
    #[cfg(feature = "sdk-transfers")]
    crate::transfers::install(env, app)?;
    #[cfg(feature = "sdk-notifications")]
    {
        crate::push::keep_answers(env, app)?;
        crate::push::install();
    }
    *is_ready = true;
    Ok(true)
}

/// What the runner answers: `blocked:`, `unsupported:` or `failed:`, and the words.
#[cfg(any(feature = "sdk-notifications", feature = "sdk-transfers"))]
pub(crate) fn failure(why: &str) -> Failure {
    match why.split_once(':') {
        Some(("blocked", why)) => Failure::Blocked(why.to_owned()),
        Some(("unsupported", why)) => Failure::Unsupported(why.to_owned()),
        Some(("failed", why)) => Failure::Failed(why.to_owned()),
        _ => Failure::Failed(why.to_owned()),
    }
}

/// The folder `name` of the app's own that no backup has. `app` is any context of the app.
#[cfg(any(feature = "sdk-notifications", feature = "sdk-transfers", feature = "sdk-app-group"))]
pub(crate) fn no_backup_folder(
    env: &mut jni::Env<'_>,
    app: &JObject<'_>,
    name: &str,
) -> jni::errors::Result<std::path::PathBuf> {
    let folder = env.call_method(app, jni_str!("getNoBackupFilesDir"), jni_sig!("()Ljava/io/File;"), &[])?.l()?;
    let path = env.call_method(&folder, jni_str!("getAbsolutePath"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
    let path = env.cast_local::<JString>(path)?.try_to_string(env)?;
    Ok(std::path::Path::new(&path).join(name))
}
