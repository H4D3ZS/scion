//! Quarantined JNI entry points and single-call 3-buffer packed-array flusher for Android.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::OnceLock;

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JFloatArray, JIntArray, JObject, JObjectArray, JString, JValue};
use jni::sys::{JNI_VERSION_1_6, JavaVM, jboolean, jfloat, jint, jlong};
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use scion_core::{EventPayload, Insets, Runtime};
use scion_layout::LayoutEngine;

use crate::measure::AndroidTextMeasurer;
use crate::pack::{
    AndroidFramePacker, EventQueue, PackedBatch, flush_frame_batch, normalize_viewport,
};

type AndroidAppBuilder = Box<dyn Fn(&mut Runtime) + Send + Sync>;

static APP_BUILDER: OnceLock<AndroidAppBuilder> = OnceLock::new();

/// Registers the user application's root builder callback to be invoked by `ScionActivity.nativeInit`
/// and returns `JNI_VERSION_1_6` for use inside `JNI_OnLoad`.
pub fn on_load_register_app(
    _vm: *mut JavaVM,
    _reserved: *mut c_void,
    builder: impl Fn(&mut Runtime) + Send + Sync + 'static,
) -> jint {
    register_android_app(builder);
    JNI_VERSION_1_6
}

/// Registers the user application's root builder callback to be invoked by `ScionActivity.nativeInit`.
pub fn register_android_app(builder: impl Fn(&mut Runtime) + Send + Sync + 'static) {
    let _ = APP_BUILDER.set(Box::new(builder));
}

struct AndroidAppState {
    #[cfg(feature = "ota")]
    guest: Option<scion_ota::OtaSession>,
    runtime: Runtime,
    layout: LayoutEngine,
    packer: AndroidFramePacker,
    events: EventQueue,
    mounter: Global<JObject<'static>>,
}

thread_local! {
    static APP_STATE: RefCell<Option<AndroidAppState>> = const { RefCell::new(None) };
}

fn push_batch_to_java<'local>(
    env: &mut Env<'local>,
    mounter: &JObject<'local>,
    batch: &PackedBatch,
) -> jni::errors::Result<()> {
    if batch.is_empty() {
        return Ok(());
    }

    let j_opcodes = JIntArray::new(env, batch.opcodes.len())?;
    if !batch.opcodes.is_empty() {
        j_opcodes.set_region(env, 0, &batch.opcodes)?;
    }

    let j_floats = JFloatArray::new(env, batch.floats.len())?;
    if !batch.floats.is_empty() {
        j_floats.set_region(env, 0, &batch.floats)?;
    }

    let empty = JString::from_str(env, "")?;
    let j_strings = JObjectArray::<JString>::new(env, batch.strings.len(), &empty)?;
    for (idx, s) in batch.strings.iter().enumerate() {
        let js = JString::from_str(env, s)?;
        j_strings.set_element(env, idx, &js)?;
    }

    // Single JNI boundary crossing per frame!
    env.call_method(
        mounter,
        jni_str!("applyBatch"),
        jni_sig!("([I[F[Ljava/lang/String;)V"),
        &[
            JValue::Object(j_opcodes.as_ref()),
            JValue::Object(j_floats.as_ref()),
            JValue::Object(j_strings.as_ref()),
        ],
    )?;

    Ok(())
}

fn flush_active_state<'local>(env: &mut Env<'local>) -> jni::errors::Result<()> {
    APP_STATE.with(|cell| -> jni::errors::Result<()> {
        let mut guard = cell.borrow_mut();
        let Some(state) = guard.as_mut() else {
            return Ok(());
        };
        let mounter_local = env.new_local_ref(state.mounter.as_obj())?;
        #[cfg(feature = "ota")]
        if let Some(guest) = state.guest.as_mut() {
            let mut ops = guest
                .on_viewport(&state.runtime.viewport())
                .unwrap_or_default();
            for event in state.events.drain_all() {
                if let Ok(diff) = guest.dispatch_event(event.handler_id, event.payload) {
                    ops.extend(diff);
                }
            }
            return mount_guest_frame(env, &mounter_local, &mut state.packer, &ops);
        }
        let batch = {
            let mut measurer = AndroidTextMeasurer::new(env, &mounter_local);
            flush_frame_batch(
                &mut state.runtime,
                &mut state.layout,
                &mut measurer,
                &mut state.events,
                &mut state.packer,
            )
        };
        push_batch_to_java(env, &mounter_local, &batch)?;
        Ok(())
    })
}

/// Initializes the Rust [`Runtime`], [`LayoutEngine`], and [`AndroidFramePacker`] for a
/// `ScionActivity` instance and flushes the initial native view hierarchy to `mounter`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionActivity_nativeInit<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    mounter: JObject<'caller>,
    width: jfloat,
    height: jfloat,
    density: jfloat,
    font_scale: jfloat,
    dark_mode: jboolean,
    inset_top: jfloat,
    inset_bottom: jfloat,
    inset_left: jfloat,
    inset_right: jfloat,
    keyboard_height: jfloat,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        let mounter_global = env.new_global_ref(&mounter)?;
        let viewport = normalize_viewport(
            width,
            height,
            density,
            font_scale,
            dark_mode,
            Insets {
                top: inset_top,
                bottom: inset_bottom,
                left: inset_left,
                right: inset_right,
            },
            keyboard_height,
        );

        let mut runtime = Runtime::with_viewport(viewport);
        let packer = AndroidFramePacker::new();
        #[cfg(feature = "ota")]
        let mut packer = packer;
        #[cfg(feature = "ota")]
        let guest = {
            let measurer = GuestMeasurer(env.get_java_vm()?, env.new_global_ref(&mounter)?);
            scion_ota::boot_configured(viewport, Box::new(measurer), |ops| {
                mount_guest_frame(env, &mounter, &mut packer, ops).map_err(|e| e.to_string())
            })
        };
        #[cfg(not(feature = "ota"))]
        let use_native = true;
        #[cfg(feature = "ota")]
        let use_native = guest.is_none();
        if use_native {
            if let Some(builder) = APP_BUILDER.get() {
                builder(&mut runtime);
            }
        }
        APP_STATE.with(|cell| {
            *cell.borrow_mut() = Some(AndroidAppState {
                #[cfg(feature = "ota")]
                guest,
                runtime,
                layout: LayoutEngine::new(),
                packer,
                events: EventQueue::new(),
                mounter: mounter_global,
            });
        });

        flush_active_state(env)
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Updates [`scion_core::Viewport`] metrics from Android's `WindowInsets` / `Configuration`
/// listeners and flushes any resulting layout diffs in one batched JNI call.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionActivity_nativeOnViewportChanged<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    width: jfloat,
    height: jfloat,
    density: jfloat,
    font_scale: jfloat,
    dark_mode: jboolean,
    inset_top: jfloat,
    inset_bottom: jfloat,
    inset_left: jfloat,
    inset_right: jfloat,
    keyboard_height: jfloat,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        let next = normalize_viewport(
            width,
            height,
            density,
            font_scale,
            dark_mode,
            Insets {
                top: inset_top,
                bottom: inset_bottom,
                left: inset_left,
                right: inset_right,
            },
            keyboard_height,
        );

        let changed = APP_STATE.with(|cell| {
            let mut guard = cell.borrow_mut();
            if let Some(state) = guard.as_mut() {
                if state.runtime.viewport() != next {
                    state.runtime.set_viewport(next);
                    return true;
                }
            }
            false
        });

        if changed {
            flush_active_state(env)?;
        }
        Ok(())
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches an Android `View.OnClickListener` event into Rust's reactive signal graph
/// and flushes the minimal packed diff batch back to `ScionViewMounter`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionActivity_nativeDispatchClick<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.events.push(handler_id as u64, EventPayload::Click);
            }
        });
        flush_active_state(env)
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches an Android `EditText` `TextWatcher` update into Rust's reactive signal graph
/// and flushes the minimal packed diff batch back to `ScionViewMounter`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionActivity_nativeDispatchText<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
    text: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        let rust_text = text.try_to_string(env)?;
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state
                    .events
                    .push(handler_id as u64, EventPayload::Text(rust_text));
            }
        });
        flush_active_state(env)
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Flushes any pending reactive mutations and layout deltas to `ScionViewMounter.applyBatch`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionActivity_nativeFlushFrame<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
) {
    let outcome = unowned_env.with_env(flush_active_state);
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Applies one interpreted frame through the activity's batched JNI mounter.
/// Keep the packer for the lifetime of the guest view hierarchy.
pub fn mount_guest_frame<'local>(
    env: &mut Env<'local>,
    mounter: &JObject<'local>,
    packer: &mut AndroidFramePacker,
    frame: &[scion_core::MutationOp],
) -> jni::errors::Result<()> {
    push_batch_to_java(env, mounter, &packer.pack_frame(frame))
}

#[cfg(feature = "ota")]
struct GuestMeasurer(jni::JavaVM, Global<JObject<'static>>);

#[cfg(feature = "ota")]
impl scion_layout::TextMeasurer for GuestMeasurer {
    fn measure(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.0
            .attach_current_thread(|env| -> jni::errors::Result<_> {
                let local = env.new_local_ref(self.1.as_obj())?;
                Ok(AndroidTextMeasurer::new(env, &local)
                    .measure(text, font_size, weight, max_width))
            })
            .unwrap_or((0.0, font_size))
    }
}
