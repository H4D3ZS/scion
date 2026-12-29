//! `SecureStorage` on the Android Keystore: the runner's `ScionSecureStorage` encrypts each
//! value with an AES-256-GCM key held in the Keystore and keeps the records in a private
//! `SharedPreferences` file. The key never leaves the phone, so nothing here moves to another one.
//! Installed as the process backend by `nativeInit`, so
//! `scion_platform::secure::open()` returns it; usable from any thread.

use std::sync::Arc;

use jni::objects::{Global, JByteArray, JClass, JObject, JString, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};
use scion_platform::{PlatformError, SecureStorage};

type JniResult<T> = Result<T, jni::errors::Error>;

/// Keystore-backed [`SecureStorage`]; `context` is the host (a `ContextWrapper`).
///
/// `class` is resolved once, on the thread that installs this: a thread that Rust started, as an effect's is,
/// cannot find the classes of an app.
pub struct KeystoreStorage {
    vm: JavaVM,
    class: Global<JClass<'static>>,
    context: Global<JObject<'static>>,
}

impl KeystoreStorage {
    /// Installs the Keystore as the process's `SecureStorage` backend.
    pub(crate) fn install(env: &mut Env<'_>, context: Global<JObject<'static>>) -> JniResult<()> {
        let class = env.find_class(jni_str!("dev/scion/runner/ScionSecureStorage"))?;
        let shared = Arc::new(Self { vm: env.get_java_vm()?, class: env.new_global_ref(&class)?, context });
        scion_platform::secure::install(move || Box::new(Handle(Arc::clone(&shared))));
        Ok(())
    }

    /// Runs `body` on an attached JNI environment, mapping JNI failures to [`PlatformError`].
    fn with_env<T>(&self, body: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> JniResult<Result<T, PlatformError>>) -> Result<T, PlatformError> {
        self.vm
            .attach_current_thread(|env| -> JniResult<Result<T, PlatformError>> {
                let context = env.new_local_ref(self.context.as_obj())?;
                body(env, &context)
            })
            .map_err(|e| PlatformError::System(format!("Keystore JNI: {e}")))?
    }
}

/// A cheap handle every `open()` returns; the backend itself is shared.
struct Handle(Arc<KeystoreStorage>);

impl SecureStorage for Handle {
    type Error = PlatformError;

    fn set(&mut self, key: &str, value: &[u8]) -> Result<(), Self::Error> {
        self.0.with_env(|env, context| {
            let key = env.new_string(key)?;
            let bytes = env.byte_array_from_slice(value)?;
            let result = env
                .call_static_method(
                    &self.0.class,
                    jni_str!("set"),
                    jni_sig!("(Landroid/content/Context;Ljava/lang/String;[B)Ljava/lang/String;"),
                    &[JValue::Object(context), JValue::Object(key.as_ref()), JValue::Object(bytes.as_ref())],
                )?
                .l()?;
            if result.is_null() {
                return Ok(Ok(()));
            }
            let message = env.cast_local::<JString>(result)?.try_to_string(env)?;
            Ok(Err(PlatformError::System(message)))
        })
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, Self::Error> {
        self.0.with_env(|env, context| {
            let key = env.new_string(key)?;
            let result = env
                .call_static_method(
                    &self.0.class,
                    jni_str!("get"),
                    jni_sig!("(Landroid/content/Context;Ljava/lang/String;)[B"),
                    &[JValue::Object(context), JValue::Object(key.as_ref())],
                )?
                .l()?;
            if result.is_null() {
                return Ok(Ok(None));
            }
            let array = env.cast_local::<JByteArray>(result)?;
            Ok(Ok(Some(env.convert_byte_array(&array)?)))
        })
    }

    fn delete(&mut self, key: &str) -> Result<(), Self::Error> {
        self.0.with_env(|env, context| {
            let key = env.new_string(key)?;
            let result = env
                .call_static_method(
                    &self.0.class,
                    jni_str!("delete"),
                    jni_sig!("(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;"),
                    &[JValue::Object(context), JValue::Object(key.as_ref())],
                )?
                .l()?;
            if result.is_null() {
                return Ok(Ok(()));
            }
            let message = env.cast_local::<JString>(result)?.try_to_string(env)?;
            Ok(Err(PlatformError::System(message)))
        })
    }

    fn left_behind(&self, key: &str) -> Result<bool, Self::Error> {
        self.0.with_env(|env, context| {
            let key = env.new_string(key)?;
            let result = env.call_static_method(
                &self.0.class,
                jni_str!("leftBehind"),
                jni_sig!("(Landroid/content/Context;Ljava/lang/String;)Z"),
                &[JValue::Object(context), JValue::Object(key.as_ref())],
            )?;
            Ok(Ok(result.z()?))
        })
    }
}
