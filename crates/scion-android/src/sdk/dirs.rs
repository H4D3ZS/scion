//! `sdk::filesystem` over a `Context`: the activity's host, or the application in a process that the job
//! service started. The platform answers both with the same directories, so a background task opens the
//! files of the app. A directory that cannot be told fails with the reason; no other place stands in for it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use jni::objects::{Global, JObject, JString};
use jni::{Env, JavaVM, jni_sig, jni_str};
use scion_platform::sdk::filesystem::{self, DirProvider};

struct Source {
    vm: JavaVM,
    context: Global<JObject<'static>>,
}

static SOURCE: Mutex<Option<Arc<Source>>> = Mutex::new(None);

/// Makes this the provider. `JNI_OnLoad` does it before the app's launch function, which runs before there
/// is a `Context`: what it asks for then fails, and is not a desktop's directory.
pub(crate) fn install() {
    filesystem::install(AndroidDirs);
}

/// Takes the `Context` to ask from now on.
pub(crate) fn attach(env: &mut Env<'_>, context: &JObject<'_>) -> jni::errors::Result<()> {
    let source = Source { vm: env.get_java_vm()?, context: env.new_global_ref(context)? };
    *SOURCE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(source));
    install();
    Ok(())
}

struct AndroidDirs;

impl DirProvider for AndroidDirs {
    fn documents(&self) -> PathBuf {
        dir(|env, context| env.call_method(context, jni_str!("getFilesDir"), jni_sig!("()Ljava/io/File;"), &[])?.l())
    }
    fn cache(&self) -> PathBuf {
        dir(|env, context| env.call_method(context, jni_str!("getCacheDir"), jni_sig!("()Ljava/io/File;"), &[])?.l())
    }
    fn temp(&self) -> PathBuf {
        dir(|env, context| env.call_method(context, jni_str!("getCacheDir"), jni_sig!("()Ljava/io/File;"), &[])?.l())
    }
    fn app_support(&self) -> PathBuf {
        dir(|env, context| env.call_method(context, jni_str!("getNoBackupFilesDir"), jni_sig!("()Ljava/io/File;"), &[])?.l())
    }
}

/// The path of the `File` that `ask` gets from the `Context`.
fn dir(ask: impl for<'e> FnOnce(&mut Env<'e>, &JObject<'e>) -> jni::errors::Result<JObject<'e>>) -> PathBuf {
    let source = SOURCE.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let Some(source) = source else {
        return filesystem::unusable("the app has not started yet");
    };
    let path = source.vm.attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
        let context = env.new_local_ref(source.context.as_obj())?;
        let file = ask(env, &context)?;
        if file.is_null() {
            return Ok(None);
        }
        let path = env.call_method(&file, jni_str!("getAbsolutePath"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        env.cast_local::<JString>(path)?.try_to_string(env).map(Some)
    });
    match path {
        Ok(Some(path)) => PathBuf::from(path),
        Ok(None) => filesystem::unusable("Android has no such directory for this app now"),
        Err(error) => filesystem::unusable(&crate::plugins::reason(error)),
    }
}
