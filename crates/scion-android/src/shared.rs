//! What other apps share with this one: the runner's `ScionShared` writes it down, and `scion_platform::sdk::app_group` reads
//! it.

use jni::EnvUnowned;
use jni::objects::{JClass, JObject};
use scion_platform::sdk::app_group;

/// Says where the runner leaves it. `app` is any context of the app.
pub(crate) fn install(env: &mut jni::Env<'_>, app: &JObject<'_>) -> jni::errors::Result<()> {
    app_group::receive_in(crate::process::no_backup_folder(env, app, "scion_shared")?);
    Ok(())
}

/// There is something new, and it is whole. Called on the thread that wrote it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionShared_nativeReceived<'caller>(
    _env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    scion_core::crash::guard_mut("nativeReceived", || (), app_group::came);
}
