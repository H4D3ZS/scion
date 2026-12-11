//! Quarantined JNI entry points and the single direct-`ByteBuffer` frame flusher for Android.

// clippy 1.98 flags this module's `thread_local!` even where the initializer is already
// `const { .. }`; `STRING_INTERNER` cannot be const (it builds a `HashMap`).
#![allow(clippy::missing_const_for_thread_local)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JByteBuffer, JObject, JString, JValue};
use jni::sys::{JNI_VERSION_1_6, JavaVM, jboolean, jfloat, jint, jlong};
#[cfg(feature = "sdk-location")]
use jni::sys::jdouble;
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use scion_core::{
    EventPayload, Insets, LayoutDirection, LifecycleEvent, MainThreadWaker, NativeViewSlot,
    NavigationDecision, Runtime, Viewport, node_id_from_u64,
};
use scion_layout::{GlyphRunCache, LayoutEngine};

use crate::measure::AndroidTextMeasurer;
use crate::pack::{
    AndroidFramePacker, EventQueue, PackedBatch, StringInterner, WebPolicies, flush_frame_batch,
    navigation_event_from_wire, normalize_viewport,
    pan_event_from_wire, swipe_direction_from_code,
};

type AndroidAppBuilder = Box<dyn Fn(&mut Runtime) + Send + Sync>;

static APP_BUILDER: OnceLock<AndroidAppBuilder> = OnceLock::new();

/// Policies of the current activity's web views. Chromium asks about navigations on its own threads,
/// which cannot see [`APP_STATE`].
static WEB_POLICIES: Mutex<Option<WebPolicies>> = Mutex::new(None);

/// Builds the `android.view.View` for a slot: `(env, activity, params)`.
pub type PlatformViewCreate = Box<
    dyn for<'local> Fn(&mut Env<'local>, &JObject<'local>, &str) -> jni::errors::Result<JObject<'local>>
        + Send
        + Sync,
>;
/// Applies new parameters to a mounted view: `(env, view, params)`.
pub type PlatformViewUpdate =
    Box<dyn for<'local> Fn(&mut Env<'local>, &JObject<'local>, &str) -> jni::errors::Result<()> + Send + Sync>;
/// Runs before a mounted view is detached: `(env, view)`.
pub type PlatformViewUnmount =
    Box<dyn for<'local> Fn(&mut Env<'local>, &JObject<'local>) -> jni::errors::Result<()> + Send + Sync>;

/// What a host registers for one platform-view slot (see [`register_platform_view_with`]).
pub struct PlatformViewHandlers {
    /// Builds the view from the node's creation parameters (JSON by convention; empty when none).
    pub create: PlatformViewCreate,
    /// Applies new parameters (`patch.set_platform_params`); `None` ignores updates.
    pub update: Option<PlatformViewUpdate>,
    /// Runs when the node is removed, before the view leaves the hierarchy.
    pub unmount: Option<PlatformViewUnmount>,
}

static PLATFORM_VIEWS: Mutex<Option<HashMap<String, Arc<PlatformViewHandlers>>>> = Mutex::new(None);

/// Registers the `android.view.View` that `cx.platform_view(slot)` mounts. Call it before the app
/// builds its UI.
///
/// `factory` receives the activity, and runs on the UI thread each time the slot is mounted. The
/// view it returns fills the bounds `taffy` computes, and is released when the node is removed.
/// For creation / update parameters and an unmount callback use [`register_platform_view_with`].
pub fn register_platform_view(
    slot: impl Into<NativeViewSlot>,
    factory: impl for<'local> Fn(&mut Env<'local>, &JObject<'local>) -> jni::errors::Result<JObject<'local>>
    + Send
    + Sync
    + 'static,
) {
    register_platform_view_with(
        slot,
        PlatformViewHandlers {
            create: Box::new(move |env, activity, _params| factory(env, activity)),
            update: None,
            unmount: None,
        },
    );
}

/// Registers the full lifecycle of a platform-view slot: creation from parameters, parameter
/// updates and unmount.
pub fn register_platform_view_with(slot: impl Into<NativeViewSlot>, handlers: PlatformViewHandlers) {
    if let Ok(mut views) = PLATFORM_VIEWS.lock() {
        views
            .get_or_insert_default()
            .insert(slot.into().name().to_string(), Arc::new(handlers));
    }
}

fn platform_view_handlers(slot: &str) -> Option<Arc<PlatformViewHandlers>> {
    PLATFORM_VIEWS.lock().ok()?.as_ref()?.get(slot).cloned()
}

/// Creates the view registered for `slot`, or returns null when there is none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeCreatePlatformView<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    activity: JObject<'caller>,
    slot: JString<'caller>,
    params: JString<'caller>,
) -> JObject<'caller> {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<JObject<'caller>> {
        scion_core::crash::guard_mut("nativeCreatePlatformView", || Ok(JObject::null()), || {
        let slot = slot.try_to_string(env)?;
        let params = params.try_to_string(env)?;
        match platform_view_handlers(&slot) {
            Some(handlers) => (handlers.create)(env, &activity, &params),
            None => Ok(JObject::null()),
        }
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>()
}

/// Hands new parameters to the update handler of `slot`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeUpdatePlatformView<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    view: JObject<'caller>,
    slot: JString<'caller>,
    params: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeUpdatePlatformView", || Ok(()), || {
        let slot = slot.try_to_string(env)?;
        let params = params.try_to_string(env)?;
        if let Some(update) = platform_view_handlers(&slot).as_ref().and_then(|h| h.update.as_ref()) {
            update(env, &view, &params)?;
        }
        Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Runs the unmount handler of `slot` before the view is detached.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeUnmountPlatformView<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    view: JObject<'caller>,
    slot: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeUnmountPlatformView", || Ok(()), || {
        let slot = slot.try_to_string(env)?;
        if let Some(unmount) = platform_view_handlers(&slot).as_ref().and_then(|h| h.unmount.as_ref()) {
            unmount(env, &view)?;
        }
        Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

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
    /// The `ScionHost` this runtime draws into; receives the screen's host events.
    host: Global<JObject<'static>>,
    layout: LayoutEngine,
    glyphs: GlyphRunCache,
    packer: AndroidFramePacker,
    events: EventQueue,
    mounter: Global<JObject<'static>>,
    /// `Choreographer` frame-time clock: drift-free whole-ms steps at any refresh rate.
    frame_clock: scion_core::display::FrameClock,
    /// UI-thread waker, re-registered on the fresh runtime after a live rebuild.
    waker: Option<Arc<dyn MainThreadWaker>>,
}

thread_local! {
    static APP_STATE: RefCell<Option<AndroidAppState>> = const { RefCell::new(None) };
    /// Persistent, monotonic string-interning table for the zero-GC JNI string channel. Lives on
    /// the single JNI/UI thread (every flush runs there, as [`APP_STATE`] does), shared across the
    /// native and OTA-guest flush paths, and reset by `nativeInit` so it stays in lock-step with a
    /// freshly-created `ScionViewMounter`'s mirror cache. See [`StringInterner`] for the contract.
    static STRING_INTERNER: RefCell<StringInterner> = RefCell::new(StringInterner::new());
}

/// Platform [`MainThreadWaker`] that bounces background-task completions onto the Android UI
/// thread by invoking `ScionActivity.postToMainThread()` over JNI. The Kotlin side posts a
/// `Handler(Looper.getMainLooper())` message that calls `nativeFlushFrame`, which drains the async
/// inbox and flushes the resulting diff — keeping the framework free of polling timers.
///
/// `wake` is invoked from arbitrary background worker threads, so it attaches the current thread to
/// the JVM before the call; both held handles (`JavaVM` and the activity [`Global`] reference) are
/// `Send + Sync`.
struct AndroidMainThreadWaker {
    vm: jni::JavaVM,
    activity: Global<JObject<'static>>,
}

impl MainThreadWaker for AndroidMainThreadWaker {
    fn wake(&self) {
        // Best-effort: a failure to attach or post simply drops this wake; the next UI event or
        // frame flush will still drain the inbox. We never panic across the FFI boundary.
        let _ = self
            .vm
            .attach_current_thread(|env| -> jni::errors::Result<()> {
                let local = env.new_local_ref(self.activity.as_obj())?;
                env.call_method(&local, jni_str!("postToMainThread"), jni_sig!("()V"), &[])?;
                Ok(())
            });
    }
}

/// The frame buffer that crosses JNI: one `Vec<u8>` encoding the frame, a direct `ByteBuffer`
/// Java reads it through, and the retired backings older buffers still point at.
#[derive(Default)]
struct WireBuffer {
    /// Scratch the frame is encoded into (grows freely; reused every frame).
    scratch: Vec<u8>,
    /// Memory the live direct `ByteBuffer` wraps; replaced wholesale when a frame outgrows it.
    backing: Vec<u8>,
    /// The Java `ByteBuffer` over `backing`, created once per capacity.
    java: Option<Global<JByteBuffer<'static>>>,
    /// Backings of earlier, smaller buffers, kept alive in case the JVM still holds one.
    retired: Vec<Vec<u8>>,
}

thread_local! {
    static WIRE_BUFFER: RefCell<WireBuffer> = RefCell::new(WireBuffer::default());
}

/// Smallest direct buffer allocated (fits most frames of the comparison scenarios).
const WIRE_MIN_CAPACITY: usize = 16 * 1024;

/// Flushes `batch` to `ScionViewMounter.applyFrame(ByteBuffer, int)`: the frame is encoded
/// little-endian into one buffer (`crate::wire`), copied into the direct `ByteBuffer` Java reads
/// without any JNI array or string allocation, and applied in one JNI call.
fn push_batch_to_java<'local>(
    env: &mut Env<'local>,
    mounter: &JObject<'local>,
    batch: &PackedBatch,
) -> jni::errors::Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    // Zero-GC string channel: a slot whose id is non-negative is new and ships its UTF-8 bytes
    // this frame; a negative id (sign-bit sentinel) was already cached on the Java side.
    let string_ids =
        STRING_INTERNER.with(|interner| interner.borrow_mut().encode_table(&batch.strings));

    WIRE_BUFFER.with(|cell| -> jni::errors::Result<()> {
        let wire = &mut *cell.borrow_mut();
        wire.scratch.clear();
        crate::wire::encode_frame(batch, &string_ids, &mut wire.scratch);
        let len = wire.scratch.len();

        if wire.java.is_none() || wire.backing.len() < len {
            // Outgrown: a fresh backing (never resized while Java can see it) and a new buffer.
            let capacity = len.max(WIRE_MIN_CAPACITY).next_power_of_two();
            let old = std::mem::replace(&mut wire.backing, vec![0u8; capacity]);
            if !old.is_empty() {
                wire.retired.push(old);
            }
            let ptr = wire.backing.as_mut_ptr();
            // SAFETY: `ptr` points at `capacity` bytes owned by `wire.backing`, which is never
            // resized or dropped while this `ByteBuffer` exists (a replaced backing moves to
            // `retired`, kept for the thread's lifetime).
            let buffer = unsafe { env.new_direct_byte_buffer(ptr, capacity)? };
            wire.java = Some(env.new_global_ref(&buffer)?);
        }
        wire.backing[..len].copy_from_slice(&wire.scratch);

        let Some(java) = wire.java.as_ref() else {
            return Ok(());
        };
        let local = env.new_local_ref(java.as_obj())?;
        // Single JNI boundary crossing per frame.
        env.call_method(
            mounter,
            jni_str!("applyFrame"),
            jni_sig!("(Ljava/nio/ByteBuffer;I)V"),
            &[JValue::Object(&local), JValue::Int(len as jint)],
        )?;
        Ok(())
    })
}

fn flush_active_state<'local>(env: &mut Env<'local>) -> jni::errors::Result<()> {
    APP_STATE.with(|cell| -> jni::errors::Result<()> {
        let mut guard = cell.borrow_mut();
        let Some(state) = guard.as_mut() else {
            return Ok(());
        };
        let mounter_local = env.new_local_ref(state.mounter.as_obj())?;
        // `scion dev` messages are applied here, between frames.
        #[cfg(scion_hot)]
        if scion_core::devtools::hot_pending() {
            hot::pump(env, &mounter_local, state)?;
        }
        #[cfg(feature = "ota")]
        if let Some(guest) = state.guest.as_mut() {
            #[cfg(any(debug_assertions, feature = "devtools"))]
            scion_core::devtools::record_wasm(guest.memory_bytes() as u64, guest.peak_fuel_used());
            let mut ops = guest
                .on_viewport(&state.runtime.viewport())
                .unwrap_or_default();
            for event in state.events.drain_all() {
                if let Ok(diff) = guest.dispatch_event(event.handler_id, event.payload) {
                    ops.extend(diff);
                }
            }
            // Network results for the guest's `scion::net` requests.
            ops.extend(guest.pump_net().unwrap_or_default());
            return mount_guest_frame(env, &mounter_local, &mut state.packer, &ops);
        }
        // Live rebuild (theme / preset switch): destroy every native view, then re-run the root
        // builder on a fresh runtime that keeps the viewport, waker, and task spawner.
        if scion_layout::lifecycle::take_rebuild_request()
            && let Some(builder) = APP_BUILDER.get()
        {
            let mut fresh = Runtime::with_viewport(state.runtime.viewport());
            if let Some(waker) = state.waker.clone() {
                fresh.set_waker(waker);
            }
            fresh.set_task_spawner(Arc::new(|task: Box<dyn FnOnce() + Send>| {
                std::thread::spawn(task);
            }));
            builder(&mut fresh);
            #[cfg(scion_hot)]
            if hot::take_preserve_request() {
                let snapshot = state.runtime.hot_snapshot();
                let _ = fresh.hot_restore(&snapshot);
                state.runtime.hot_teardown();
            }
            if fresh.adopt_mounted_from(&state.runtime) {
                // Same tree (a theme switch): keep every view, the layout engine and the packer;
                // the flush below sends only the changed styles.
                scion_layout::motion::retain_restyles();
                state.runtime = fresh;
                state.events = EventQueue::new();
            } else {
                let destroy: Vec<scion_core::MutationOp> = state
                    .runtime
                    .nodes()
                    .map(|(id, _)| scion_core::MutationOp::DestroyView { id })
                    .collect();
                let batch = state.packer.pack_frame(&destroy);
                push_batch_to_java(env, &mounter_local, &batch)?;
                state.runtime = fresh;
                state.layout = LayoutEngine::new();
                state.events = EventQueue::new();
                state.packer = AndroidFramePacker::new();
            }
        }
        // Deliver any background-task events the registered waker scheduled onto this UI thread
        // before computing the frame, so async results (fetches, timers) land in the same flush.
        let _ = state.runtime.drain_inbox();
        let batch = {
            let mut measurer = AndroidTextMeasurer::new(env, &mounter_local);
            state
                .glyphs
                .set_font_scale(state.runtime.viewport().font_scale);
            flush_frame_batch(
                &mut state.runtime,
                &mut state.layout,
                &mut state.glyphs.wrap(&mut measurer),
                &mut state.events,
                &mut state.packer,
            )
        };
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let timer = scion_core::devtools::StageTimer::start(scion_core::devtools::Stage::NativeMount);
        push_batch_to_java(env, &mounter_local, &batch)?;
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let _ = timer.stop();
        forward_host_events(env, &state.host)
    })
}

/// Hands every event the screen emitted during the flush to `ScionHost.onHostEvent`.
fn forward_host_events<'local>(env: &mut Env<'local>, host: &Global<JObject<'static>>) -> jni::errors::Result<()> {
    let events = scion_core::host::take_events();
    if events.is_empty() {
        return Ok(());
    }
    let host = env.new_local_ref(host.as_obj())?;
    for event in events {
        let name = env.new_string(&event.name)?;
        let payload = env.new_string(&event.payload)?;
        env.call_method(
            &host,
            jni_str!("onHostEvent"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(name.as_ref()), JValue::Object(payload.as_ref())],
        )?;
    }
    Ok(())
}

type ScreenBuilder = Arc<dyn Fn(&mut Runtime) + Send + Sync>;
static SCREENS: Mutex<Option<HashMap<String, ScreenBuilder>>> = Mutex::new(None);

/// Registers the screen `name` builds, for a `ScionFragment.newInstance(name, props)` in a host
/// app. Call it from `JNI_OnLoad` (`android_entry!`) or before the fragment is created.
pub fn register_screen(name: impl Into<String>, builder: impl Fn(&mut Runtime) + Send + Sync + 'static) {
    if let Ok(mut screens) = SCREENS.lock() {
        screens.get_or_insert_default().insert(name.into(), Arc::new(builder));
    }
}

fn screen(name: &str) -> Option<ScreenBuilder> {
    SCREENS.lock().ok()?.as_ref()?.get(name).cloned()
}

/// Initializes the Rust [`Runtime`], [`LayoutEngine`], and [`AndroidFramePacker`] for a
/// `ScionActivity` instance and flushes the initial native view hierarchy to `mounter`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeInit<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    activity: JObject<'caller>,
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
    rtl: jboolean,
    entry: JString<'caller>,
    props: JString<'caller>,
) {
    #[cfg(any(debug_assertions, feature = "devtools"))]
    scion_core::devtools::launch();
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeInit", || Ok(()), || {
        let entry = entry.try_to_string(env)?;
        let props = props.try_to_string(env)?;
        scion_core::host::set_props(props);
        let host_global = env.new_global_ref(&activity)?;
        let mounter_global = env.new_global_ref(&mounter)?;
        // Panics in any native entry point become `ScionHost.onCrash` reports, never an abort
        // across the JNI boundary.
        scion_core::crash::install_panic_hook();
        {
            let vm = env.get_java_vm()?;
            let host = env.new_global_ref(&activity)?;
            scion_core::crash::set_crash_sink(move |report| {
                let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
                    let host = env.new_local_ref(host.as_obj())?;
                    let entry = env.new_string(&report.entry_point)?;
                    let message = env.new_string(&report.message)?;
                    let file = env.new_string(report.file.as_deref().unwrap_or(""))?;
                    let thread = env.new_string(&report.thread)?;
                    env.call_method(
                        &host,
                        jni_str!("onCrash"),
                        jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;)V"),
                        &[
                            JValue::Object(entry.as_ref()),
                            JValue::Object(message.as_ref()),
                            JValue::Object(file.as_ref()),
                            JValue::Int(report.line.unwrap_or(0) as i32),
                            JValue::Object(thread.as_ref()),
                        ],
                    )?;
                    Ok(())
                });
            });
        }
        // Before any app code can read a secret: the Keystore-backed `SecureStorage`.
        crate::secure_storage::KeystoreStorage::install(env.get_java_vm()?, env.new_global_ref(&activity)?);
        #[cfg(any(feature = "sdk-permissions", feature = "sdk-push", feature = "sdk-haptics", feature = "sdk-filesystem", feature = "sdk-clipboard", feature = "sdk-device", feature = "sdk-network", feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-share", feature = "sdk-system-ui", feature = "sdk-document-picker", feature = "sdk-audio", feature = "sdk-media-library", feature = "sdk-photos", feature = "sdk-camera", feature = "sdk-video"))]
        {
            crate::sdk::set_host(env.get_java_vm()?, env.new_global_ref(&activity)?);
            crate::sdk::install_all();
        }
        #[cfg(any(debug_assertions, feature = "devtools"))]
        {
            let vm = env.get_java_vm()?;
            scion_core::devtools::set_bench_log_sink(move |line| {
                let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
                    let tag = env.new_string("ScionBench")?;
                    let msg = env.new_string(line)?;
                    env.call_static_method(
                        jni_str!("android/util/Log"),
                        jni_str!("i"),
                        jni_sig!("(Ljava/lang/String;Ljava/lang/String;)I"),
                        &[JValue::Object(tag.as_ref()), JValue::Object(msg.as_ref())],
                    )?;
                    Ok(())
                });
            });
        }
        // Before any app or OTA guest code can start a request.
        crate::net::install(env)?;
        // A fresh activity means a fresh `ScionViewMounter` with an empty string/bitmap cache;
        // reset the interner so Rust ids and the Kotlin mirror cache start from zero together.
        STRING_INTERNER.with(|interner| interner.borrow_mut().reset());
        let waker: Arc<dyn MainThreadWaker> = Arc::new(AndroidMainThreadWaker {
            vm: env.get_java_vm()?,
            activity: env.new_global_ref(&activity)?,
        });
        let viewport = Viewport {
            direction: layout_direction(rtl),
            ..normalize_viewport(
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
            )
        };

        let mut runtime = Runtime::with_viewport(viewport);
        // Register the UI-thread waker and a thread-based background spawner so `Effect::task`
        // runs off the UI thread and completions bounce back through `postToMainThread`.
        runtime.set_waker(waker.clone());
        runtime.set_task_spawner(Arc::new(|task: Box<dyn FnOnce() + Send>| {
            std::thread::spawn(task);
        }));
        let packer = AndroidFramePacker::new();
        if let Ok(mut policies) = WEB_POLICIES.lock() {
            *policies = Some(packer.web_policies());
        }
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
            // A registered screen (brownfield `ScionFragment`), else the app's root builder.
            match screen(&entry) {
                Some(builder) => builder(&mut runtime),
                None if entry.is_empty() => {
                    if let Some(builder) = APP_BUILDER.get() {
                        builder(&mut runtime);
                    }
                }
                None => eprintln!("[scion] no screen registered as `{entry}`; call scion::brownfield::register_screen first"),
            }
        }
        #[cfg(feature = "ota")]
        let mut guest = guest;
        #[cfg(feature = "ota")]
        if let Some(guest) = guest.as_mut() {
            let net_waker = waker.clone();
            guest.set_net_waker(move || net_waker.wake());
        }
        #[cfg(scion_hot)]
        {
            scion_core::devtools::set_hot_reload_supported(true);
            let hot_waker = waker.clone();
            scion_core::devtools::set_host_waker(move || hot_waker.wake());
        }
        APP_STATE.with(|cell| {
            *cell.borrow_mut() = Some(AndroidAppState {
                #[cfg(feature = "ota")]
                guest,
                runtime,
                layout: LayoutEngine::new(),
                glyphs: GlyphRunCache::default(),
                packer,
                events: EventQueue::new(),
                mounter: mounter_global,
                host: host_global,
                frame_clock: scion_core::display::FrameClock::new(),
                waker: Some(waker),
            });
        });

        flush_active_state(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Updates [`scion_core::Viewport`] metrics from Android's `WindowInsets` / `Configuration`
/// listeners and flushes any resulting layout diffs in one batched JNI call.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnViewportChanged<'caller>(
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
    rtl: jboolean,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnViewportChanged", || Ok(()), || {
        let next = Viewport {
            direction: layout_direction(rtl),
            ..normalize_viewport(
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
            )
        };

        let changed = APP_STATE.with(|cell| {
            let mut guard = cell.borrow_mut();
            if let Some(state) = guard.as_mut()
                && state.runtime.viewport() != next
            {
                state.runtime.set_viewport(next);
                return true;
            }
            false
        });

        if changed {
            flush_active_state(env)?;
        }
        Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches an Android `View.OnClickListener` event into Rust's reactive signal graph
/// and flushes the minimal packed diff batch back to `ScionViewMounter`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchClick<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchClick", || Ok(()), || {
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.events.push(handler_id as u64, EventPayload::Click);
            }
        });
        flush_active_state(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches an Android `EditText` `TextWatcher` update into Rust's reactive signal graph
/// and flushes the minimal packed diff batch back to `ScionViewMounter`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchText<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
    text: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchText", || Ok(()), || {
        let rust_text = text.try_to_string(env)?;
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state
                    .events
                    .push(handler_id as u64, EventPayload::Text(rust_text));
            }
        });
        flush_active_state(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches a scroll offset (logical points) from a `ScrollView` / `HorizontalScrollView`
/// scroll-change listener into Rust and flushes the resulting diff (recyclers rebind here).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchScroll<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
    x: jfloat,
    y: jfloat,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchScroll", || Ok(()), || {
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.events.push(handler_id as u64, EventPayload::Scroll { x, y });
            }
        });
        flush_active_state(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches a payload-less native gesture (`LongPress`, pull-to-`Refresh`, keyboard `Submit`)
/// into Rust's reactive signal graph and flushes the resulting diff. All three bind handlers whose
/// callbacks ignore the payload, so [`EventPayload::Empty`] carries them uniformly.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchSimple<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchSimple", || Ok(()), || {
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.events.push(handler_id as u64, EventPayload::Empty);
            }
        });
        flush_active_state(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches a recognized directional swipe (`direction_code` per `pack::SWIPE_*`) into Rust.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchSwipe<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
    direction_code: jint,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchSwipe", || Ok(()), || {
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.events.push(
                    handler_id as u64,
                    EventPayload::Swipe(swipe_direction_from_code(direction_code)),
                );
            }
        });
        flush_active_state(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches an interactive pan phase (`phase` per `pack::PAN_*`) with cumulative translation
/// `(dx, dy)` and velocity `(vx, vy)` in logical points into Rust for velocity-retaining gestures.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchPan<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
    phase: jint,
    dx: jfloat,
    dy: jfloat,
    vx: jfloat,
    vy: jfloat,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchPan", || Ok(()), || {
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.events.push(
                    handler_id as u64,
                    EventPayload::Pan(pan_event_from_wire(phase, dx, dy, vx, vy)),
                );
            }
        });
        flush_active_state(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

fn layout_direction(rtl: jboolean) -> LayoutDirection {
    if rtl {
        LayoutDirection::Rtl
    } else {
        LayoutDirection::Ltr
    }
}

/// Delivers `event` to a running OTA guest, or returns `None` when there is not one.
#[cfg(feature = "ota")]
fn guest_lifecycle(event: LifecycleEvent) -> Option<Vec<scion_core::MutationOp>> {
    APP_STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        let guest = state.as_mut()?.guest.as_mut()?;
        Some(guest.on_lifecycle(event).unwrap_or_default())
    })
}

/// Delivers an activity lifecycle change ([`LifecycleEvent::code`]) to Rust and flushes the
/// resulting diff.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnLifecycle<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    code: jint,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnLifecycle", || Ok(()), || {
        let event = u32::try_from(code).ok().and_then(LifecycleEvent::from_code);
        let Some(event) = event else {
            return Ok(());
        };
        #[cfg(feature = "ota")]
        if let Some(ops) = guest_lifecycle(event) {
            return APP_STATE.with(|cell| match cell.borrow_mut().as_mut() {
                Some(state) => {
                    let mounter = env.new_local_ref(state.mounter.as_obj())?;
                    mount_guest_frame(env, &mounter, &mut state.packer, &ops)
                }
                None => Ok(()),
            });
        }
        let delivered = APP_STATE.with(|cell| {
            cell.borrow_mut().as_mut().is_some_and(|state| {
                if event == LifecycleEvent::LowMemory {
                    state.glyphs.clear();
                }
                state.runtime.dispatch_lifecycle(event)
            })
        });
        if delivered {
            flush_active_state(env)?;
        }
        Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Applies web view `node_id`'s policy to a navigation: `1` to load it, `2` to hand it to the app,
/// and `0`, which is also the result of any error, to block it. Safe to call from any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDecideNavigation<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    node_id: jlong,
    url: JString<'caller>,
) -> jint {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<jint> {
        scion_core::crash::guard_mut("nativeDecideNavigation", || Ok(0), || {
        let url = url.try_to_string(env)?;
        let policies = WEB_POLICIES.lock().ok().and_then(|policies| policies.clone());
        let decision =
            policies.map(|policies| policies.decide(node_id_from_u64(node_id as u64), &url));
        Ok(match decision {
            Some(NavigationDecision::Allow) => 1,
            Some(NavigationDecision::Callback) => 2,
            Some(NavigationDecision::Block(_)) | None => 0,
        })
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>()
}

/// Dispatches a web view navigation (`phase` per `pack::navigation_event_from_wire`) into Rust.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchNavigation<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
    phase: jint,
    url: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchNavigation", || Ok(()), || {
        let url = url.try_to_string(env)?;
        APP_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().as_mut() {
                state.events.push(
                    handler_id as u64,
                    EventPayload::Navigation(navigation_event_from_wire(phase, url)),
                );
            }
        });
        flush_active_state(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Flushes any pending reactive mutations and layout deltas to `ScionViewMounter.applyFrame`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeFlushFrame<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
) {
    let outcome = unowned_env.with_env(|env| scion_core::crash::guard_mut("nativeFlushFrame", || Ok(()), || flush_active_state(env)));
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// `onResume` -> hook bus.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnResume<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
) {
    scion_core::crash::guard_mut("nativeOnResume", || (), || crate::hook_bus::fire(crate::hook_bus::RESUME, ""));
}

/// `onPause` -> hook bus.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnPause<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
) {
    scion_core::crash::guard_mut("nativeOnPause", || (), || crate::hook_bus::fire(crate::hook_bus::PAUSE, ""));
}

/// `onNewIntent` with the intent's data URI -> hook bus.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnNewIntent<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    data: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnNewIntent", || Ok(()), || {
            let uri = data.try_to_string(env).unwrap_or_default();
            crate::hook_bus::fire(crate::hook_bus::NEW_INTENT, &uri);
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// `onRequestPermissionsResult` -> hook bus (one `<permission>=granted|denied` event per result).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnRequestPermissionsResult<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    permissions: JObject<'caller>,
    granted: JObject<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnRequestPermissionsResult", || Ok(()), || {
            let perms = env.cast_local::<jni::objects::JObjectArray<JString>>(permissions)?;
            let grants = env.cast_local::<jni::objects::JIntArray>(granted)?;
            let count = perms.len(env)?.min(grants.len(env)?);
            let mut grant_buf = vec![0i32; count];
            if count > 0 {
                grants.get_region(env, 0, &mut grant_buf)?;
            }
            for (i, &grant) in grant_buf.iter().enumerate() {
                let name = perms.get_element(env, i)?.try_to_string(env).unwrap_or_default();
                // `PackageManager.PERMISSION_GRANTED` is 0.
                let state = if grant == 0 { "granted" } else { "denied" };
                crate::hook_bus::fire(crate::hook_bus::PERMISSIONS_RESULT, &format!("{name}={state}"));
            }
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// `onActivityResult` -> hook bus (`<requestCode>:<resultCode>`).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnActivityResult<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    request_code: jint,
    result_code: jint,
) {
    scion_core::crash::guard_mut("nativeOnActivityResult", || (), || {
        crate::hook_bus::fire(crate::hook_bus::ACTIVITY_RESULT, &format!("{request_code}:{result_code}"));
    });
}

/// `ConnectivityManager` default-network change -> `sdk::network` subscribers.
#[cfg(feature = "sdk-network")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnNetworkChange<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
) {
    scion_core::crash::guard_mut("nativeOnNetworkChange", || (), crate::sdk::dispatch_network_change);
}

/// BiometricPrompt result -> `sdk::biometrics`. `code`: 0 success, 1 success-with-device-credential,
/// 2 cancelled, otherwise failed.
#[cfg(feature = "sdk-biometrics")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnBiometricResult<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    code: jint,
) {
    scion_core::crash::guard_mut("nativeOnBiometricResult", || (), || crate::sdk::dispatch_biometric_result(code));
}

/// A `LocationListener` fix -> `sdk::location`.
#[cfg(feature = "sdk-location")]
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnLocationUpdate<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    lat: jdouble,
    lng: jdouble,
    accuracy: jdouble,
    altitude: jdouble,
    speed: jdouble,
    heading: jdouble,
    timestamp_ms: jlong,
) {
    scion_core::crash::guard_mut("nativeOnLocationUpdate", || (), || {
        crate::sdk::dispatch_location_update(lat, lng, accuracy, altitude, speed, heading, timestamp_ms);
    });
}

/// A location error -> `sdk::location`.
#[cfg(feature = "sdk-location")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnLocationError<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    message: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnLocationError", || Ok(()), || {
            let msg = message.try_to_string(env).unwrap_or_default();
            crate::sdk::dispatch_location_error(msg);
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Document picker result -> `sdk::document_picker` (tab-separated records, one per line).
#[cfg(feature = "sdk-document-picker")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnDocumentPicked<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    records: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnDocumentPicked", || Ok(()), || {
            let records = records.try_to_string(env).unwrap_or_default();
            crate::sdk::dispatch_documents_picked(&records);
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Photo-picker result -> `sdk::photos` (tab-separated `path\tmime\tisVideo` records, one per line).
#[cfg(feature = "sdk-photos")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnPhotosPicked<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    records: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnPhotosPicked", || Ok(()), || {
            let records = records.try_to_string(env).unwrap_or_default();
            crate::sdk::dispatch_photos_picked(&records);
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Camera still/clip capture result -> `sdk::camera` (`path`, empty = failure/cancel).
#[cfg(feature = "sdk-camera")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnCameraCapture<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    path: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnCameraCapture", || Ok(()), || {
            let path = path.try_to_string(env).unwrap_or_default();
            crate::sdk::dispatch_camera_capture(&path);
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// `ScionCamera` `ImageReader` grayscale `Y`-plane frame -> pure-Rust `rqrr` QR decoding (zero
/// MLKit / Play Services). Decoded payloads are delivered to [`scion_platform::qr`]; the decoded
/// string (or null) is returned so the Java side can react immediately.
#[cfg(feature = "sdk-camera")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnQrLumaFrame<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    width: jint,
    height: jint,
    luma_bytes: jni::objects::JByteArray<'caller>,
    timestamp_ms: jlong,
) -> jni::sys::jstring {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<jni::sys::jstring> {
        scion_core::crash::guard_mut("nativeOnQrLumaFrame", || Ok(std::ptr::null_mut()), || {
            let bytes = env.convert_byte_array(&luma_bytes)?;
            let Some(decoded) = scion_platform::qr::decode_and_deliver_luma(
                width.max(0) as usize,
                height.max(0) as usize,
                &bytes,
                timestamp_ms.max(0) as u64,
            ) else {
                return Ok(std::ptr::null_mut());
            };
            Ok(env.new_string(decoded)?.into_raw())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>()
}

/// `Choreographer` vsync tick (parity with the iOS `CADisplayLink` pump): advances the reactive
/// [`VirtualClock`](scion_core::VirtualClock) by the real inter-frame delta only when timers are
/// pending, then flushes the resulting diff. An idle UI advances no clock and does no work, so the
/// Choreographer callback is cheap every frame.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnVsync<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    frame_time_nanos: jlong,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnVsync", || Ok(()), || {
        let should_flush = APP_STATE.with(|cell| {
            let mut guard = cell.borrow_mut();
            let Some(state) = guard.as_mut() else {
                return false;
            };
            // `frameTimeNanos` is the vsync this frame is being prepared for.
            let dt_ms = state.frame_clock.advance(frame_time_nanos.max(0) as u64);
            #[cfg(feature = "ota")]
            if state.guest.is_some() {
                return false;
            }
            if state.runtime.pending_restyles() > 0 {
                return true;
            }
            if state.runtime.clock().pending_count() == 0 || dt_ms == 0 {
                return false;
            }
            let fired = state.runtime.advance_clock(dt_ms);
            !fired.is_empty() || state.runtime.is_layout_dirty()
        });
        if should_flush {
            flush_active_state(env)?;
        }
        Ok(())
        })
    });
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

/// Whether this library was built with frame telemetry, the perf HUD and `DevTools` (debug
/// builds, or the `devtools` feature). The runner only installs its hooks when it is.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDevtoolsEnabled<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
) -> jboolean {
    cfg!(any(debug_assertions, feature = "devtools"))
}

#[cfg(any(debug_assertions, feature = "devtools"))]
mod devtools_jni {
    //! `Choreographer` / `FrameMetrics` telemetry, the HUD snapshot and tap-to-inspect.

    use jni::errors::ThrowRuntimeExAndDefault;
    use jni::objects::{JFloatArray, JObject, JString};
    use jni::sys::{jboolean, jlong};
    use jni::EnvUnowned;
    use scion_core::devtools::{self, FRAMES, FrameHealth, FrameStats};
    use scion_core::{WidgetKind, node_id_from_u64, node_id_to_u64};

    use super::APP_STATE;

    /// Bars in the HUD sparkline.
    const BARS: usize = 60;

    fn android_class(kind: Option<WidgetKind>) -> String {
        match kind {
            Some(WidgetKind::Text) => "android.widget.TextView",
            Some(WidgetKind::Button) => "android.widget.Button",
            Some(WidgetKind::TextInput) => "android.widget.EditText",
            Some(WidgetKind::ScrollView) => "android.widget.ScrollView",
            Some(WidgetKind::LazyList) => "androidx.recyclerview.widget.RecyclerView",
            Some(WidgetKind::Image) => "android.widget.ImageView",
            Some(_) => "android.widget.FrameLayout",
            None => "unmounted",
        }
        .to_string()
    }

    /// Closes one frame at a `Choreographer` vsync: `budget_nanos` is the display's refresh
    /// period, `rss_bytes` the process's native + Java heap. Then answers `DevTools` commands.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeFrameTelemetry<'caller>(
        _unowned_env: EnvUnowned<'caller>,
        _activity: JObject<'caller>,
        frame_time_nanos: jlong,
        dt_nanos: jlong,
        budget_nanos: jlong,
        rss_bytes: jlong,
    ) {
        let us = |ns: jlong| u32::try_from(ns.max(0) / 1_000).unwrap_or(u32::MAX);
        devtools::commit_vsync(
            (frame_time_nanos.max(0) / 1_000) as u64,
            us(budget_nanos),
            us(dt_nanos),
            rss_bytes.max(0) as u64,
        );
        APP_STATE.with(|cell| {
            if let Ok(guard) = cell.try_borrow()
                && let Some(state) = guard.as_ref()
            {
                let rt = &state.runtime;
                devtools::pump(rt, &|id| android_class(rt.get_node(id).map(|n| n.kind)));
            }
        });
    }

    /// `Window.OnFrameMetricsAvailableListener` (API 24+) durations for the latest frame.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeFrameMetrics<'caller>(
        _unowned_env: EnvUnowned<'caller>,
        _activity: JObject<'caller>,
        total_nanos: jlong,
        layout_measure_nanos: jlong,
        draw_nanos: jlong,
        sync_nanos: jlong,
    ) {
        let us = |ns: jlong| u32::try_from(ns.max(0) / 1_000).unwrap_or(u32::MAX);
        devtools::record_hw_metrics(us(total_nanos), us(layout_measure_nanos), us(draw_nanos), us(sync_nanos));
    }

    /// Flips the HUD (shake, three-finger tap).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeToggleOverlay<'caller>(
        _unowned_env: EnvUnowned<'caller>,
        _activity: JObject<'caller>,
    ) {
        devtools::toggle_overlay();
    }

    /// HUD state: `[visible, inspect_mode, fps, dropped, busy_frames, rust_taffy_us, mount_ms,
    /// rss_mb, max_hz, active_hz, bars, heights[bars]..., health[bars]...]` (heights in `0..=1`,
    /// health 0 / 1 / 2).
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeHudSnapshot<'caller>(
        mut unowned_env: EnvUnowned<'caller>,
        _activity: JObject<'caller>,
    ) -> JFloatArray<'caller> {
        let outcome = unowned_env.with_env(|env| -> jni::errors::Result<JFloatArray<'caller>> {
            let stats = FrameStats::from_samples(&FRAMES.recent(120));
            let recent = FRAMES.recent(BARS);
            let flag = |b: bool| if b { 1.0 } else { 0.0 };
            let mut out = vec![
                flag(devtools::overlay_visible()),
                flag(devtools::inspect_mode()),
                stats.fps as f32,
                stats.dropped as f32,
                stats.busy_frames as f32,
                stats.rust_taffy_us as f32,
                stats.native_mount_ms as f32,
                (stats.rss_bytes as f64 / 1_048_576.0) as f32,
                scion_core::display::caps().max_hz,
                f32::from(stats.active_hz),
                recent.len() as f32,
            ];
            out.extend(recent.iter().map(|s| {
                let budget = f64::from(s.budget_us.max(1));
                (s.frame_ms() * 1000.0 / (budget * 2.0)).clamp(0.08, 1.0) as f32
            }));
            out.extend(recent.iter().map(|s| match FrameHealth::of(s) {
                FrameHealth::Good => 0.0,
                FrameHealth::Warn => 1.0,
                FrameHealth::Jank => 2.0,
            }));
            let array = JFloatArray::new(env, out.len())?;
            array.set_region(env, 0, &out)?;
            Ok(array)
        });
        outcome.resolve::<ThrowRuntimeExAndDefault>()
    }

    /// Tap-to-inspect: selects `node_id` (found by hit-testing the real view hierarchy), sends it
    /// to `DevTools`, and returns `[padding t r b l, margin t r b l]` for the highlight.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeInspectNode<'caller>(
        mut unowned_env: EnvUnowned<'caller>,
        _activity: JObject<'caller>,
        node_id: jlong,
        class_name: JString<'caller>,
    ) -> JFloatArray<'caller> {
        let outcome = unowned_env.with_env(|env| -> jni::errors::Result<JFloatArray<'caller>> {
            let class_name = class_name.try_to_string(env)?;
            let node = node_id_from_u64(node_id as u64);
            let boxes = APP_STATE.with(|cell| {
                let guard = cell.try_borrow().ok()?;
                let state = guard.as_ref()?;
                devtools::select_node(&state.runtime, node, &class_name);
                let n = state.runtime.get_node(node)?;
                let (p, m) = (n.layout.padding, n.layout.margin);
                Some(vec![p.top, p.right, p.bottom, p.left, m.top, m.right, m.bottom, m.left])
            });
            let boxes = boxes.unwrap_or_else(|| vec![0.0; 8]);
            let array = JFloatArray::new(env, boxes.len())?;
            array.set_region(env, 0, &boxes)?;
            Ok(array)
        });
        outcome.resolve::<ThrowRuntimeExAndDefault>()
    }

    /// The node selected in `DevTools` (`0` for none), so the runner can highlight it.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeSelectedNode<'caller>(
        _unowned_env: EnvUnowned<'caller>,
        _activity: JObject<'caller>,
    ) -> jlong {
        devtools::selected_node().map_or(0, |id| node_id_to_u64(id) as jlong)
    }

    /// Whether tap-to-inspect is on.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeInspectMode<'caller>(
        _unowned_env: EnvUnowned<'caller>,
        _activity: JObject<'caller>,
    ) -> jboolean {
        devtools::inspect_mode()
    }
}

/// Publishes the display: `max_hz` from `Display.getSupportedModes()` at the current
/// resolution, Battery Saver, and adaptive refresh (`Display.hasArrSupport`, API 36+).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDisplayCaps<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    max_hz: jfloat,
    low_power: jboolean,
    adaptive: jboolean,
) {
    scion_core::display::set_caps(scion_core::display::DisplayCaps { max_hz, low_power, adaptive });
}

/// How much the app needs frames: `0` idle (stop the `Choreographer` pump and release frame-rate
/// votes), `1` ambient, `2` interactive (timers, async work, DevTools-driven HUD).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeFrameDemand<'caller>(
    _unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
) -> jint {
    use scion_core::display::Demand;
    let demand = scion_core::crash::guard_mut("nativeFrameDemand", || None, || APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let state = guard.as_ref()?;
        let busy = state.runtime.clock().pending_count() > 0
            || state.runtime.pending_tasks() > 0
            || state.runtime.pending_restyles() > 0;
        Some(if busy { Demand::Interactive } else { Demand::Idle })
    }));
    #[allow(unused_mut)]
    let mut demand = demand.unwrap_or(Demand::Interactive);
    #[cfg(any(debug_assertions, feature = "devtools"))]
    if demand == Demand::Idle && (scion_core::devtools::overlay_visible() || scion_core::devtools::has_clients()) {
        demand = Demand::Ambient;
    }
    match demand {
        Demand::Idle => 0,
        Demand::Ambient => 1,
        Demand::Interactive => 2,
    }
}

/// `scion dev` hot reload, hot restart and asset patching on Android.
#[cfg(scion_hot)]
mod hot {
    use std::cell::Cell;
    use std::time::Instant;

    use jni::objects::{JIntArray, JObject, JString, JValue};
    use jni::{Env, jni_sig, jni_str};
    use scion_core::hot::protocol::{DiagnosticKind, HotDiagnostic, HotMessage, HotResult, ShaderLang, ShaderSource};
    use scion_core::{NodeId, node_id_to_u64};
    use scion_ota::hot::Previous;

    use super::{AndroidAppState, EventQueue, GuestMeasurer, mount_guest_frame};

    thread_local! {
        /// Set by a native-mode token patch: the next rebuild restores the old runtime's state.
        static PRESERVE_REBUILD: Cell<bool> = const { Cell::new(false) };
    }

    /// Whether the pending rebuild comes from a token patch (consumes the request).
    pub(super) fn take_preserve_request() -> bool {
        PRESERVE_REBUILD.with(|p| p.replace(false))
    }

    type Outcome = Result<(), HotDiagnostic>;

    /// Applies every queued `scion dev` message and posts a result for each.
    pub(super) fn pump<'local>(env: &mut Env<'local>, mounter: &JObject<'local>, state: &mut AndroidAppState) -> jni::errors::Result<()> {
        for message in scion_core::devtools::take_hot() {
            let started = Instant::now();
            let mut result = HotResult { build_id: message.build_id(), kind: message.label().into(), ..HotResult::default() };
            let outcome = match message {
                HotMessage::ReloadWasm { wasm, .. } => swap(env, mounter, state, &wasm, true, &mut result)?,
                HotMessage::RestartWasm { wasm, .. } => swap(env, mounter, state, &wasm, false, &mut result)?,
                HotMessage::PatchAssets { tokens, shaders, .. } => assets(env, mounter, state, &tokens, &shaders, &mut result)?,
                HotMessage::BuildError { diagnostic, .. } => Err(diagnostic),
            };
            match outcome {
                Ok(()) => {
                    result.ok = true;
                    env.call_method(mounter, jni_str!("hotHideError"), jni_sig!("()V"), &[])?;
                }
                Err(diag) => {
                    let text = JString::from_str(env, diag.to_string())?;
                    env.call_method(mounter, jni_str!("hotShowError"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(text.as_ref())])?;
                    result.error = Some(diag);
                }
            }
            result.apply_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            scion_core::devtools::post_hot_result(&result);
        }
        Ok(())
    }

    fn java_id(id: NodeId) -> i64 {
        node_id_to_u64(id) as i64
    }

    /// Replaces the running code with `wasm` and patches the mounted views in place.
    fn swap<'local>(
        env: &mut Env<'local>,
        mounter: &JObject<'local>,
        state: &mut AndroidAppState,
        wasm: &[u8],
        preserve: bool,
        result: &mut HotResult,
    ) -> jni::errors::Result<Outcome> {
        let viewport = state.runtime.viewport();
        let measurer = GuestMeasurer(env.get_java_vm()?, env.new_global_ref(mounter)?);
        let previous = match state.guest.as_mut() {
            Some(guest) => Previous::Guest(guest),
            None => Previous::Native(&mut state.runtime),
        };
        let swapped = match state.packer.hot.swap(previous, wasm, &viewport, Box::new(measurer), preserve) {
            Ok(swapped) => swapped,
            Err(diag) => return Ok(Err(diag)),
        };
        let mut offsets = Vec::new();
        for (old, new) in &swapped.stats.scroll_moves {
            let found = env
                .call_method(mounter, jni_str!("hotScrollOffset"), jni_sig!("(J)[I"), &[JValue::Long(java_id(*old))])?
                .l()?;
            if !found.is_null() {
                let array = env.cast_local::<JIntArray>(found)?;
                let mut xy = [0i32; 2];
                array.get_region(env, 0, &mut xy)?;
                offsets.push((*new, xy));
            }
        }
        mount_guest_frame(env, mounter, &mut state.packer, &swapped.ops)?;
        for (id, [x, y]) in offsets {
            env.call_method(mounter, jni_str!("hotSetScrollOffset"), jni_sig!("(JII)V"), &[JValue::Long(java_id(id)), JValue::Int(x), JValue::Int(y)])?;
        }
        let mut session = swapped.session;
        if let Some(waker) = state.waker.clone() {
            session.set_net_waker(move || waker.wake());
        }
        // Dropping the old guest cancels its open requests and sockets.
        state.guest = Some(session);
        state.events = EventQueue::new();
        let (report, stats) = (swapped.report, swapped.stats);
        result.preserved = report.preserved;
        result.defaulted = report.defaulted;
        result.warnings = report.warnings;
        result.reused = stats.reused;
        result.created = stats.created;
        result.destroyed = stats.destroyed;
        result.patched = stats.patched;
        Ok(Ok(()))
    }

    /// Swaps AGSL shader sources and design tokens with no Rust compile.
    fn assets<'local>(
        env: &mut Env<'local>,
        mounter: &JObject<'local>,
        state: &mut AndroidAppState,
        tokens: &[(String, String)],
        shaders: &[ShaderSource],
        result: &mut HotResult,
    ) -> jni::errors::Result<Outcome> {
        for shader in shaders {
            if shader.lang == ShaderLang::Metal {
                result.warnings.push(format!("{}.metal applies on iOS only", shader.name));
                continue;
            }
            let (name, source) = (JString::from_str(env, &shader.name)?, JString::from_str(env, &shader.source)?);
            let error = env
                .call_method(
                    mounter,
                    jni_str!("hotSetShader"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                    &[JValue::Object(name.as_ref()), JValue::Object(source.as_ref())],
                )?
                .l()?;
            if !error.is_null() {
                let message = env.cast_local::<JString>(error)?.try_to_string(env)?;
                return Ok(Err(HotDiagnostic { kind: DiagnosticKind::Shader, file: format!("{}.agsl", shader.name), line: 0, column: 0, message }));
            }
        }
        if tokens.is_empty() {
            return Ok(Ok(()));
        }
        if let Some(guest) = state.guest.as_mut() {
            let ops = match state.packer.hot.patch_tokens(guest, tokens) {
                Ok(ops) => ops,
                Err(diag) => return Ok(Err(diag)),
            };
            result.patched = u32::try_from(ops.len()).unwrap_or(u32::MAX);
            mount_guest_frame(env, mounter, &mut state.packer, &ops)?;
        } else {
            scion_core::hot::set_token_overrides(tokens.iter().cloned());
            // The flush this runs in rebuilds with state preserved, adopting the mounted views.
            PRESERVE_REBUILD.with(|p| p.set(true));
            scion_layout::lifecycle::request_rebuild();
        }
        Ok(Ok(()))
    }
}
