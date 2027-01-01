//! What has to be there before the first handler of the app runs, whatever the system started the process for.

use std::sync::{Mutex, PoisonError};

use jni::objects::{JObject, JValue};
#[cfg(any(
    feature = "sdk-notifications", feature = "sdk-transfers", feature = "sdk-app-group",
    feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-document-picker"
))]
use jni::objects::JString;
use jni::{jni_sig, jni_str};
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
    // And the pictures that were loaded for the last person.
    forget_pictures(env, app);
    // And the photos, videos and documents that they gave the app.
    #[cfg(any(feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-document-picker"))]
    forget_taken(env, app);
    // The handler of a push or a task may call a plugin. It returns no error, like the one above.
    crate::plugins::install_without_a_screen(env, app);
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

/// Has a sign-out delete the pictures that the mounter loaded, also in a process that never had one.
///
/// It returns no error: that would stop everything that [`ready`] installs after it, and the pushes that an earlier process
/// has not finished with it. A sign-out says then that the pictures are still there.
fn forget_pictures(env: &mut jni::Env<'_>, app: &JObject<'_>) {
    const PICTURES: &str = "the pictures that were loaded";
    let parts = (|| -> jni::errors::Result<_> {
        let class = env.find_class(jni_str!("dev/scion/runner/ScionViewMounter"))?;
        Ok((env.get_java_vm()?, env.new_global_ref(&class)?, env.new_global_ref(app)?))
    })();
    let (vm, class, app) = match parts {
        Ok(parts) => parts,
        Err(error) => {
            let why = crate::plugins::reason(error);
            return scion_core::forgets(PICTURES, move || Err(Failure::NotExecuted(why.clone())));
        }
    };
    scion_core::forgets(PICTURES, move || {
        let gone = vm.attach_current_thread(|env| -> jni::errors::Result<bool> {
            let sig = jni_sig!("(Landroid/content/Context;)Z");
            env.call_static_method(&class, jni_str!("forgetPictures"), sig, &[JValue::Object(app.as_ref())])?.z()
        });
        match gone {
            Ok(true) => Ok(()),
            Ok(false) => Err(Failure::Failed("a file could not be deleted".to_owned())),
            Err(error) => Err(Failure::NotExecuted(crate::plugins::reason(error))),
        }
    });
}

/// Has a sign-out delete what the camera and the pickers gave the app, and end a video that is still recorded. It returns
/// no error, like [`forget_pictures`].
#[cfg(any(feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-document-picker"))]
fn forget_taken(env: &mut jni::Env<'_>, app: &JObject<'_>) {
    let cache = (|| -> jni::errors::Result<_> {
        let folder = env.call_method(app, jni_str!("getCacheDir"), jni_sig!("()Ljava/io/File;"), &[])?.l()?;
        let path = env.call_method(&folder, jni_str!("getAbsolutePath"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        env.cast_local::<JString>(path)?.try_to_string(env)
    })();
    match cache {
        Ok(cache) => scion_platform::sdk::taken::install(cache.into()),
        Err(error) => {
            let why = crate::plugins::reason(error);
            scion_core::forgets(scion_platform::sdk::taken::PART, move || Err(Failure::NotExecuted(why.clone())));
        }
    }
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
