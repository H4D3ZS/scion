//! What a handler is promised in a process that the system started without an activity: storage and the network.

use jni::objects::JObject;
#[cfg(any(feature = "sdk-notifications", feature = "sdk-transfers", feature = "sdk-app-group"))]
use jni::{jni_sig, jni_str, objects::JString};
#[cfg(any(feature = "sdk-notifications", feature = "sdk-transfers"))]
use scion_core::Failure;

#[cfg(any(feature = "background", feature = "sdk-notifications", feature = "sdk-transfers"))]
/// Installs both over the application `app`. With an activity they are there already, and this changes nothing.
pub(crate) fn ready(env: &mut jni::Env<'_>, app: &JObject<'_>) -> jni::errors::Result<()> {
    let context = env.new_global_ref(app)?;
    crate::secure_storage::KeystoreStorage::install(env, context)?;
    crate::net::install(env)?;
    // A sign-out makes what Android keeps of the screens worthless, also where no screen was ever built.
    scion_platform::storage::person::Person::of_this_app().install();
    // With the button that started the process, and before the backend gives again what was left.
    #[cfg(feature = "sdk-notifications")]
    crate::push::keep_answers(env, app)?;
    #[cfg(feature = "sdk-filesystem")]
    crate::sdk::dirs::attach(env, app)?;
    Ok(())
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
