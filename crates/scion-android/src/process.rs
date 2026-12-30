//! What a handler is promised in a process that the system started without an activity: storage and the network.

use jni::objects::JObject;

/// Installs both over the application `app`. With an activity they are there already, and this changes nothing.
pub(crate) fn ready(env: &mut jni::Env<'_>, app: &JObject<'_>) -> jni::errors::Result<()> {
    let context = env.new_global_ref(app)?;
    crate::secure_storage::KeystoreStorage::install(env, context)?;
    crate::net::install(env)?;
    #[cfg(feature = "sdk-filesystem")]
    crate::sdk::dirs::attach(env, app)?;
    Ok(())
}
