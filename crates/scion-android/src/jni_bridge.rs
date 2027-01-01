//! Quarantined JNI entry points and the single direct-`ByteBuffer` frame flusher for Android.

// clippy 1.98 flags this module's `thread_local!` even where the initializer is already
// `const { .. }`; `STRING_INTERNER` cannot be const (it builds a `HashMap`).
#![allow(clippy::missing_const_for_thread_local)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{Global, JByteArray, JByteBuffer, JClass, JObject, JString, JValue};
use jni::sys::{JNI_VERSION_1_6, JavaVM, jboolean, jfloat, jint, jlong};
#[cfg(feature = "sdk-location")]
use jni::sys::jdouble;
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use scion_core::ingress::{HostCell, Ingress, WithError};
use scion_core::{
    Arrivals, EventPayload, Insets, LaunchReason, LayoutDirection, LifecycleEvent, MainThreadWaker, NativeViewSlot,
    NavigationDecision, Runtime, Viewport, node_id_from_u64,
};
use scion_layout::{GlyphRunCache, LayoutEngine};

use crate::logcat;
use crate::measure::AndroidTextMeasurer;
use crate::pack::{
    AndroidFramePacker, EventQueue, PackedBatch, StringInterner, WebPolicies, event_haptic,
    navigation_event_from_wire, normalize_viewport, pan_event_from_wire,
    swipe_direction_from_code,
};

#[cfg(feature = "motion-acceptance")]
mod probe;

type ScreenBuilder = Arc<dyn Fn(&mut Runtime) + Send + Sync>;

static APP_BUILDER: OnceLock<ScreenBuilder> = OnceLock::new();

/// Policies of the current activity's web views. Chromium asks about navigations on its own threads,
/// which cannot see [`APP_STATE`].
static WEB_POLICIES: Mutex<Option<WebPolicies>> = Mutex::new(None);

/// Makes `nativeDecideNavigation` ask `packer`. Every new packer needs this: it starts with its own
/// empty policy map.
fn publish_web_policies(packer: &AndroidFramePacker) {
    if let Ok(mut policies) = WEB_POLICIES.lock() {
        *policies = Some(packer.web_policies());
    }
}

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

/// The VM that the system passes to `JNI_OnLoad`, as it comes. Safe code cannot make one, so whoever has one
/// was called by the system.
#[repr(transparent)]
pub struct LoadingVm(*mut JavaVM);

/// What `JNI_OnLoad` does, once per process: runs the app's `launch` function, registers its root
/// builder for `ScionActivity.nativeInit` and returns `JNI_VERSION_1_6`. The system may have started
/// the process for a background task, with no activity to follow.
pub fn on_load_register_app(
    vm: LoadingVm,
    _reserved: *mut c_void,
    launch: impl FnOnce(),
    builder: impl Fn(&mut Runtime) + Send + Sync + 'static,
) -> jint {
    // Until `nativeInit` has a host to tell. A panic here would otherwise end the process in silence.
    scion_core::crash::set_crash_sink(|report| {
        logcat::error(&format!("Rust panic in {}: {}", report.entry_point, report.message));
    });
    if std::env::var_os("SCION_APP_DATA_DIR").is_none() {
        logcat::error(
            "this library was loaded without a word of where the app keeps its files, so what `on_launch` reads is not there and \
             what it writes is lost: load it with `ScionHost.loadNativeLibrary(context, name)`, not with `System.loadLibrary` (the guide \
             \"Brownfield\", under Android)",
        );
    }
    #[cfg(feature = "sdk-filesystem")]
    crate::sdk::dirs::install();
    scion_core::crash::guard_mut("JNI_OnLoad", || (), launch);
    #[cfg(any(feature = "background", feature = "sdk-notifications", feature = "sdk-transfers"))]
    if !vm.0.is_null() {
        // SAFETY: a `LoadingVm` is the VM that loads this library, and it lives as long as the process.
        let vm = unsafe { jni::JavaVM::from_raw(vm.0) };
        #[cfg(feature = "background")]
        crate::background::install(&vm);
        #[cfg(feature = "sdk-notifications")]
        crate::push::find(&vm);
        #[cfg(feature = "sdk-transfers")]
        crate::transfers::find(&vm);
    }
    #[cfg(not(any(feature = "background", feature = "sdk-notifications", feature = "sdk-transfers")))]
    let _ = vm.0;
    register_android_app(builder);
    JNI_VERSION_1_6
}

/// Registers the user application's root builder callback to be invoked by `ScionActivity.nativeInit`.
pub fn register_android_app(builder: impl Fn(&mut Runtime) + Send + Sync + 'static) {
    let _ = APP_BUILDER.set(Arc::new(builder));
}

struct AndroidAppState {
    /// The screen this runtime shows (see [`builder_of`]).
    entry: String,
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
    /// In a cell, because whether the next frame is needed is asked of a state that is only read.
    frame_clock: std::cell::Cell<scion_core::display::FrameClock>,
    /// Rust-driven physics engine stepped once per `Choreographer` frame; emits a per-frame
    /// view-property batch. Shared engine with iOS and Web — Android adds no second physics.
    motion_engine: scion_core::MotionEngine,
    /// Inter-frame delta for [`Self::motion_engine`], re-based across pauses so a resume never
    /// replays the time spent backgrounded.
    motion_clock: scion_core::MotionClock,
    /// Exits that outlive a rebuild of the tree they were declared in.
    exits: scion_core::ExitPool,
    /// Reused copy of the step's frames, so the engine's `&mut` borrow can be released before the
    /// completed exits are taken. Grows once to the working set, then never allocates again.
    motion_frames: Vec<scion_core::MotionFrame>,
    /// The pictures cropped by the last step, copied out for the same reason.
    motion_crops: Vec<(scion_core::NodeId, Option<scion_core::motion::Crop>)>,
    /// Pan recognizer samples reported since the last vsync, applied to the engine at the top of
    /// the next frame. Buffering them means a 240 Hz touch stream costs one engine pass, not one
    /// per `MotionEvent`.
    pan_samples: Vec<scion_core::PanSample>,
    /// Scroll offsets (node, x, y in points) reported since the last vsync.
    scroll_samples: Vec<(scion_core::NodeId, f32, f32)>,
    /// What fingers did to views that zoom since the last frame.
    zoom_inputs: Vec<scion_core::ZoomInput>,
    /// UI-thread waker, re-registered on the fresh runtime after a live rebuild.
    waker: Option<Arc<dyn MainThreadWaker>>,
    /// The appearance last reported to the host, so the system bars are told only when it moves.
    bars_appearance: Option<bool>,
}

thread_local! {
    /// The app state, and the input that waits while `applyFrame` holds it: `View.scrollTo` tells
    /// its scroll listener before it returns, from inside the frame (`scion_core::ingress`).
    static APP_STATE: HostCell<AndroidAppState> = const { HostCell::new() };
    /// What opened the app, until there is a runtime to tell.
    static ARRIVALS: RefCell<Arrivals> = const { RefCell::new(Arrivals::new()) };
    /// The notifications that opened the app, for `push::on_response`, while they wait for the same runtime.
    #[cfg(feature = "sdk-notifications")]
    static TAPS: RefCell<Vec<scion_platform::sdk::push::Response>> = const { RefCell::new(Vec::new()) };
    /// What the process before left ([`Java_dev_scion_runner_ScionHost_nativeSaveState`]), until the app is built.
    static LEFT: RefCell<Option<scion_core::StateSnapshot>> = const { RefCell::new(None) };
    /// Whether this start was given a state and has been in front since.
    static IS_IN_FRONT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    /// The motion channel's own direct buffer, independent of the mutation-frame buffer so a
    /// vsync property batch never disturbs a structural frame mid-flush.
    static MOTION_BUFFER: RefCell<WireBuffer> = RefCell::new(WireBuffer::default());
}

/// Smallest direct buffer allocated (fits most frames of the comparison scenarios).
const WIRE_MIN_CAPACITY: usize = 16 * 1024;

/// Smallest direct motion buffer: 4 KiB holds ~92 animating nodes at the fixed 44-byte stride,
/// far beyond any realistic simultaneous-animation count.
const MOTION_MIN_CAPACITY: usize = 4 * 1024;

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
    let string_ids = STRING_INTERNER.with(|interner| interner.borrow_mut().encode_batch(batch));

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
        #[cfg(feature = "motion-acceptance")]
        probe::jni_call();
        env.call_method(
            mounter,
            jni_str!("applyFrame"),
            jni_sig!("(Ljava/nio/ByteBuffer;I)V"),
            &[JValue::Object(&local), JValue::Int(len as jint)],
        )?;
        Ok(())
    })
}

/// Flushes one `Choreographer` frame's motion batch to
/// `ScionViewMounter.applyMotion(ByteBuffer, int)`.
///
/// Separate from [`push_batch_to_java`] on purpose: motion frames are fixed-stride property
/// mutations emitted every vsync while something animates, so they carry no string or blob table
/// and reuse their own direct buffer. One JNI crossing per frame, never one per animated property.
fn push_motion_to_java<'local>(
    env: &mut Env<'local>,
    mounter: &JObject<'local>,
    frames: &[scion_core::MotionFrame],
    completed_ghosts: &[scion_core::GhostId],
) -> jni::errors::Result<()> {
    if frames.is_empty() && completed_ghosts.is_empty() {
        return Ok(());
    }
    // A scroll listener told from inside `applyMotion` is reported against it.
    scion_core::ingress::set_applying("applyMotion");
    let pushed = push_motion_frames(env, mounter, frames, completed_ghosts);
    scion_core::ingress::set_applying("");
    pushed
}

/// Tells Java how large the place is that a picture covers now, for those in a box that is on its way to other proportions. Not in the buffer of
/// [`push_motion_to_java`], because nearly no frame has one.
fn push_crops_to_java<'local>(
    env: &mut Env<'local>,
    mounter: &JObject<'local>,
    crops: &[(scion_core::NodeId, Option<scion_core::motion::Crop>)],
) -> jni::errors::Result<()> {
    for (node, crop) in crops {
        let [width, height] = crop.unwrap_or_default();
        env.call_method(
            mounter,
            jni_str!("cropPicture"),
            jni_sig!("(JZFF)V"),
            &[
                JValue::Long(scion_core::node_id_to_u64(*node) as jlong),
                JValue::Bool(crop.is_some()),
                JValue::Float(width),
                JValue::Float(height),
            ],
        )?;
    }
    Ok(())
}

fn push_motion_frames<'local>(
    env: &mut Env<'local>,
    mounter: &JObject<'local>,
    frames: &[scion_core::MotionFrame],
    completed_ghosts: &[scion_core::GhostId],
) -> jni::errors::Result<()> {
    MOTION_BUFFER.with(|cell| -> jni::errors::Result<()> {
        let wire = &mut *cell.borrow_mut();
        crate::motion_wire::encode_motion(frames, completed_ghosts, &mut wire.scratch);
        let len = wire.scratch.len();
        #[cfg(feature = "motion-acceptance")]
        probe::motion_batch(len, wire.java.is_none() || wire.backing.len() < len);

        if wire.java.is_none() || wire.backing.len() < len {
            let capacity = len.max(MOTION_MIN_CAPACITY).next_power_of_two();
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
        env.call_method(
            mounter,
            jni_str!("applyMotion"),
            jni_sig!("(Ljava/nio/ByteBuffer;I)V"),
            &[JValue::Object(&local), JValue::Int(len as jint)],
        )?;
        Ok(())
    })
}

/// Drains the thread-local [`scion_core::MotionRequest`] queue produced by the
/// `.entering` / `.exiting` / `.layout_transition` builder modifiers and starts engine tracks.
///
/// Mirrors the iOS contract: entrances play exactly once per (re-)mount (only nodes whose view was
/// created by this flush start), exits are registered as a policy the packer consults when the
/// node is destroyed, and FLIP play-backs spring every inverted channel back to identity.
fn drain_motion_requests(state: &mut AndroidAppState) {
    use scion_core::MotionRequest;

    let created = state.packer.take_created();
    for req in scion_core::drain_requests() {
        match req {
            MotionRequest::Enter { node, preset } => {
                if !created.contains(&node) {
                    continue;
                }
                let size = state.packer.node_size(node).unwrap_or((0.0, 0.0));
                state.motion_engine.enter(node, &preset, size);
            }
            MotionRequest::Exit { node, preset } => state.packer.register_exit(node, preset),
            MotionRequest::LayoutTransition { node, spring } => {
                state.packer.register_layout_transition(node, spring);
            }
            MotionRequest::NoLayoutTransition { node } => {
                state.packer.drop_layout_transition(node);
                state.motion_engine.land_flip(node);
            }
            MotionRequest::Nudge { node, dx, dy } => state.motion_engine.nudge(node, dx, dy),
            MotionRequest::LetGo { node } => state.motion_engine.let_go(node),
            // Registering queues a recognizer for Java to attach; the samples it reports back are
            // what actually drives the engine, in `drain_gesture_motion`.
            MotionRequest::PanMotion { node, config } => state.packer.register_pan_motion(node, config),
            MotionRequest::ZoomMotion { node, config } => state.packer.register_zoom_motion(node, config),
            MotionRequest::ScrollMotion { node, binding } => {
                state.packer.register_scroll_motion(node, binding);
            }
            MotionRequest::Play(play) => {
                for node in play.nodes() {
                    state.motion_engine.take_back(node, |_| None);
                }
                state.motion_engine.play(play);
            }
            MotionRequest::Cancel(id) => state.motion_engine.cancel(id),
            MotionRequest::Finish(id) => state.motion_engine.finish(id),
        }
    }

    // Exit tracks for ghosts the packer rescued from this flush's teardown. Their view is still
    // mounted; the engine owns it until the exit settles, then the motion frame frees it.
    for (ghost, preset, (w, h), opacity) in state.packer.take_pending_ghost_exits() {
        #[cfg(feature = "motion-acceptance")]
        probe::ghost_started(ghost);
        let plan = preset.resolve(w, h).with_opacity(opacity);
        // As when its whole tree is replaced: it fades where it is, so that something says that it went.
        let plan = if state.motion_engine.reduce_motion_active() { plan.in_place(opacity) } else { plan };
        for track in &plan.tracks {
            state.motion_engine.start_exit(
                ghost,
                track.channel,
                track.from,
                0.0,
                track.to,
                plan.driver.clone(),
                plan.priority,
            );
        }
    }

    // FLIP: spring every inverted channel back to identity.
    for (node, pre, post, spring) in state.packer.take_pending_flips() {
        let inverted = state.motion_engine.flip_from_pose(node, pre, post);
        state.motion_engine.start_flip(node, inverted, spring);
        let after = state.runtime.get_node(node).and_then(|node| node.frame);
        if let Some(after) = after.filter(|_| (pre.2, pre.3) != (post.2, post.3)) {
            let before = state.runtime.frame_before(node).unwrap_or(after);
            let items = scion_core::shape_items(&state.runtime, node, |id| state.packer.has_layout_transition(id));
            state.motion_engine.keep_shapes(node, before, after, &items);
        }
    }
}

/// Asks the Java mounter to attach the gesture recognizers queued by `.on_pan_motion(..)` /
/// `.on_scroll_motion(..)` since the last frame.
///
/// Only newly bound (or re-axed) nodes are reported, so a steady UI issues no calls here at all.
/// The recognizers Java installs are pure reporters: they forward raw translation and velocity and
/// make no decision of their own.
fn attach_gesture_bindings<'local>(
    env: &mut Env<'local>,
    state: &mut AndroidAppState,
) -> jni::errors::Result<()> {
    let binds = state.packer.take_pending_gesture_binds();
    if binds.is_empty() {
        return Ok(());
    }
    let mounter = env.new_local_ref(state.mounter.as_obj())?;
    for bind in binds {
        #[cfg(feature = "motion-acceptance")]
        probe::jni_call();
        match bind {
            crate::pack::GestureBind::Pan(node) => {
                // Unbound between the request and this frame (the node was destroyed).
                let Some(config) = state.packer.pan_motion(node) else { continue };
                let axis = match config.axis {
                    scion_core::PanMotionAxis::X => 0,
                    scion_core::PanMotionAxis::Y => 1,
                    scion_core::PanMotionAxis::Both => 2,
                };
                let lifted = config.start == scion_core::PanStart::LongPress;
                env.call_method(
                    &mounter,
                    jni_str!("bindPanMotion"),
                    jni_sig!("(JIZ)V"),
                    &[JValue::Long(scion_core::node_id_to_u64(node) as jlong), JValue::Int(axis), JValue::Bool(lifted)],
                )?;
            }
            crate::pack::GestureBind::Zoom(node) => {
                let Some(config) = state.packer.zoom_motion(node) else { continue };
                let (turns, double_tap) = (!config.angles.is_empty(), config.double_tap.is_some());
                let (closer, further) = (env.new_string(&config.actions.0)?, env.new_string(&config.actions.1)?);
                env.call_method(
                    &mounter,
                    jni_str!("bindZoomMotion"),
                    jni_sig!("(JZZLjava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Long(scion_core::node_id_to_u64(node) as jlong),
                        JValue::Bool(turns),
                        JValue::Bool(double_tap),
                        JValue::Object(&closer),
                        JValue::Object(&further),
                    ],
                )?;
            }
            crate::pack::GestureBind::Scroll(node) => {
                if state.packer.scroll_motion(node).is_none() {
                    continue;
                }
                env.call_method(
                    &mounter,
                    jni_str!("bindScrollMotion"),
                    jni_sig!("(J)V"),
                    &[JValue::Long(scion_core::node_id_to_u64(node) as jlong)],
                )?;
            }
        }
    }
    Ok(())
}

/// Applies the pan and scroll samples buffered since the last vsync to the engine.
///
/// Every decision — rubber-band resistance, which snap detent a flick lands on, whether a release
/// decays or springs, catching an in-flight card on touch-down — is made by
/// [`scion_core::MotionEngine::apply_pan_sample`], the same call iOS makes. Android contributes a
/// recognizer and nothing else. Returns whether an `.on_pan(..)` heard of a drag, and may have changed
/// something that has to be flushed.
fn drain_gesture_motion(state: &mut AndroidAppState) -> bool {
    let mut told = false;
    // Take the buffers so the engine can be borrowed mutably, then hand the allocation back.
    let mut pans = std::mem::take(&mut state.pan_samples);
    for sample in pans.drain(..) {
        let Some(config) = state.packer.pan_motion(sample.node) else {
            continue;
        };
        state.motion_engine.take_back(sample.node, |_| None);
        state.motion_engine.apply_pan_sample(sample, config);
        told |= state.runtime.dispatch_pan(&sample);
    }
    state.pan_samples = pans;

    let mut zooms = std::mem::take(&mut state.zoom_inputs);
    for input in zooms.drain(..) {
        let node = input.node();
        let (Some(config), Some(size)) = (state.packer.zoom_motion(node), state.packer.node_size(node)) else {
            continue;
        };
        state.motion_engine.take_back(node, |_| None);
        state.motion_engine.apply_zoom_input(input, config, size);
    }
    state.zoom_inputs = zooms;

    let mut scrolls = std::mem::take(&mut state.scroll_samples);
    for (node, x, y) in scrolls.drain(..) {
        let Some(binding) = state.packer.scroll_motion(node) else {
            continue;
        };
        for one in binding.each() {
            state.motion_engine.take_back(one.target, |_| None);
        }
        state.motion_engine.apply_scroll_offset(binding, x, y);
    }
    state.scroll_samples = scrolls;
    told
}

/// Drains builder-enqueued motion requests into the engine, steps it on this vsync and applies the
/// resulting property batch to native views.
///
/// Mirrors the iOS `on_vsync` contract exactly, including the idle rule: an idle engine re-bases
/// the clock and performs no work at all, so a still UI costs nothing per frame and the
/// `Choreographer` callback can stop being posted.
/// Steps the motion engine for the frame being prepared and writes the result to the views.
fn step_state<'local>(env: &mut Env<'local>, state: &mut AndroidAppState, frame_time_secs: f64) -> jni::errors::Result<()> {
    {
        // Requests queued by this frame's builders can wake an idle engine, so drain first.
        drain_motion_requests(state);
        attach_gesture_bindings(env, state)?;
        // A touch sample also wakes an idle engine, so it has to land before the idle check.
        if drain_gesture_motion(state) {
            flush_state(env, state)?;
        }
        if state.motion_engine.is_idle() {
            // Nothing live: drop the pause gap so a resume measures from the next frame.
            state.motion_clock.reset();
            return Ok(());
        }
        let mounter_local = env.new_local_ref(state.mounter.as_obj())?;
        let dt = state.motion_clock.tick(frame_time_secs);
        #[cfg(feature = "motion-acceptance")]
        let started = std::time::Instant::now();
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let timer = scion_core::devtools::StageTimer::start(scion_core::devtools::Stage::MotionStep);
        // Copy the step's frames into the reused scratch so the engine's `&mut` borrow ends here:
        // the exits that completed *during this step* can only be taken afterwards.
        state.motion_frames.clear();
        state.motion_crops.clear();
        let batch = state.motion_engine.step(dt);
        state.motion_frames.extend_from_slice(batch.frames());
        state.motion_crops.extend_from_slice(batch.crops());
        // The pump stops at the frame that settles, so no idle tick re-bases the clock for the
        // next motion.
        if state.motion_engine.is_idle() {
            state.motion_clock.reset();
        }
        let settled = state.motion_engine.take_completed_exits();
        let ghosts = state.exits.release(settled, &mut state.motion_engine);
        state.packer.release_ghosts(&ghosts);
        push_motion_to_java(env, &mounter_local, &state.motion_frames, &ghosts)?;
        push_crops_to_java(env, &mounter_local, &state.motion_crops)?;
        // Stepping plus the one JNI call that writes the View properties, as on iOS.
        #[cfg(any(debug_assertions, feature = "devtools"))]
        timer.stop();
        if state.runtime.end_plays(state.motion_engine.take_ended()) {
            flush_state(env, state)?;
        }
        #[cfg(feature = "motion-acceptance")]
        {
            probe::step_took(started.elapsed());
            probe::ghosts_released(&ghosts);
        }
        Ok(())
    }
}

/// Runs `f` on the app state, then delivers what Java callbacks left while it ran (a scroll
/// listener told from inside `applyFrame`), flushing again for them. `None` when a flush holds the
/// state or none is installed: the caller leaves its input with [`leave`].
fn with_state<'local, R>(
    env: &mut Env<'local>,
    f: impl FnOnce(&mut AndroidAppState, &mut Env<'local>) -> jni::errors::Result<R>,
) -> jni::errors::Result<Option<R>> {
    let caught_up = |state: &mut AndroidAppState, env: &mut Env<'local>| {
        state.catch_up();
        f(state, env)
    };
    match APP_STATE.with(|cell| cell.with(env, caught_up)) {
        Ok(ran) => ran.transpose(),
        Err(WithError::Busy) => Ok(None),
        Err(WithError::Sink(error)) => Err(error),
    }
}

/// Leaves input for the state; the flush that holds it delivers it before it returns. Debug and
/// devtools builds say what came in and during which native work, so a re-entry has a name in logcat.
fn leave(what: &'static str, f: impl FnOnce(&mut Ingress)) {
    #[cfg(any(debug_assertions, feature = "devtools"))]
    logcat::info(&format!("{what} arrived during a flush (applying {}); delivered after it", scion_core::ingress::applying()));
    let _ = what;
    APP_STATE.with(|cell| cell.ingress(f));
}

/// A handler event: delivered and flushed now, or left for the end of the flush that is running.
fn dispatch_event<'local>(env: &mut Env<'local>, handler: u64, payload: EventPayload) -> jni::errors::Result<()> {
    let mut payload = Some(payload);
    let ran = with_state(env, |state, env| {
        state.take_event(handler, payload.take().expect("pushed once"));
        flush_state(env, state)
    })?;
    if ran.is_none() && let Some(payload) = payload {
        leave("an event", |ingress| ingress.push_event(handler, payload));
    }
    Ok(())
}

impl AndroidAppState {
    fn tick(&self, with: impl FnOnce(&mut scion_core::display::FrameClock) -> u64) -> u64 {
        let mut clock = self.frame_clock.get();
        let ms = with(&mut clock);
        self.frame_clock.set(clock);
        ms
    }

    /// The time that passed while no frames were asked for, before anything looks at the clock or sets a timer. No timer is
    /// waiting then, or frames would run.
    fn catch_up(&mut self) {
        let rested = self.tick(|clock| clock.wake(std::time::Instant::now()));
        if rested > 0 {
            self.runtime.advance_clock(rested);
        }
    }

    /// Queues a handler event, with the haptic its node asked for.
    fn take_event(&mut self, handler: u64, payload: EventPayload) {
        if let Some(style) = event_haptic(&self.runtime, handler, &payload) {
            self.runtime.perform_haptic(style);
        }
        self.events.push(handler, payload);
    }

    /// A new viewport from Android's listeners; `true` when it changed.
    fn apply_viewport<'local>(&mut self, env: &mut Env<'local>, next: Viewport) -> jni::errors::Result<bool> {
        let last = self.runtime.host_viewport();
        if last == next {
            return Ok(false);
        }
        self.runtime.set_viewport(next);
        // The colors were chosen while the tree was built, and so were sizes computed from the text size.
        if self.runtime.needs_restyle() {
            scion_layout::lifecycle::request_rebuild();
        }
        let redensified = last.scale_factor != next.scale_factor;
        if redensified {
            // Text was measured in the old pixels.
            self.glyphs.clear();
        }
        flush_state(env, self)?;
        if redensified {
            // Motion keeps its pose in points; the views still hold it in the old pixels.
            let mounter = env.new_local_ref(self.mounter.as_obj())?;
            push_motion_to_java(env, &mounter, self.motion_engine.snapshot().frames(), &[])?;
        }
        Ok(true)
    }

    /// What brings the app back to where it is, with how far each scroller is scrolled.
    fn saved(&self, env: &mut Env<'_>) -> jni::errors::Result<scion_core::StateSnapshot> {
        let is_scroller = |kind| matches!(kind, scion_core::WidgetKind::ScrollView | scion_core::WidgetKind::LazyList);
        let points = self.runtime.viewport().scale_factor.max(0.1);
        let mut offsets = std::collections::HashMap::new();
        for (id, _) in self.runtime.nodes().filter(|(_, node)| is_scroller(node.kind)) {
            let at = env
                .call_method(&self.mounter, jni_str!("hotScrollOffset"), jni_sig!("(J)[I"), &[JValue::Long(scion_core::node_id_to_u64(id) as jlong)])?
                .l()?;
            if !at.is_null() {
                let at = env.cast_local::<jni::objects::JIntArray>(at)?;
                let mut pixels = [0_i32; 2];
                at.get_region(env, 0, &mut pixels)?;
                offsets.insert(id, (pixels[0] as f32 / points, pixels[1] as f32 / points));
            }
        }
        Ok(self.runtime.snapshot_state(|id| offsets.get(&id).copied()))
    }

    /// An activity lifecycle change; `true` when the runtime wants a flush.
    fn apply_lifecycle<'local>(&mut self, env: &mut Env<'local>, event: LifecycleEvent) -> jni::errors::Result<bool> {
        #[cfg(feature = "ota")]
        if let Some(guest) = self.guest.as_mut() {
            let ops = guest.on_lifecycle(event).unwrap_or_default();
            let mounter = env.new_local_ref(self.mounter.as_obj())?;
            mount_guest_frame(env, &mounter, &mut self.packer, &ops)?;
            return Ok(false);
        }
        #[cfg(not(feature = "ota"))]
        let _ = env;
        if event == LifecycleEvent::LowMemory {
            self.glyphs.clear();
        }
        // The system ends the largest app in the background first.
        if matches!(event, LifecycleEvent::LowMemory | LifecycleEvent::Background) {
            self.layout.give_back();
        }
        // Leaving the foreground stops the Choreographer callback, so the next frame after a
        // resume would otherwise carry the whole backgrounded gap as one `dt` and teleport every
        // live track. Re-base the clock instead.
        if event == LifecycleEvent::Background {
            self.frame_clock.take();
        }
        if event != LifecycleEvent::Foreground {
            self.motion_clock.reset();
            scion_core::motion::keep_drag_edges(&mut self.pan_samples);
        }
        // The app first, then the plugins, and neither for a repeat.
        let told = self.runtime.dispatch_lifecycle(event);
        if told {
            scion_platform::plugin_bridge::lifecycle(event);
        }
        Ok(told)
    }
}

impl<'local> scion_core::ingress::IngressSink<Env<'local>> for AndroidAppState {
    type Error = jni::errors::Error;

    /// Delivers in this order: the reduced-motion switch, the viewport, lifecycle changes, handler
    /// events, then the gesture samples; one flush follows when anything asked for it.
    fn absorb(&mut self, env: &mut Env<'local>, pending: &mut Ingress) -> jni::errors::Result<()> {
        let mut flush = false;
        if let Some(reduced) = pending.take_reduce_motion() {
            self.motion_engine.set_system_reduce_motion(reduced);
        }
        if let Some(viewport) = pending.take_viewport_value() {
            self.apply_viewport(env, viewport)?;
        }
        for event in pending.drain_lifecycle() {
            flush |= self.apply_lifecycle(env, event)?;
        }
        for (handler, payload) in pending.drain_events() {
            self.take_event(handler, payload);
            flush = true;
        }
        for sample in pending.drain_scroll_samples() {
            self.scroll_samples.push((sample.node, sample.x, sample.y));
        }
        self.pan_samples.extend(pending.drain_pan_samples());
        self.zoom_inputs.extend(pending.drain_zoom_inputs());
        if flush {
            flush_state(env, self)?;
        }
        let dropped = pending.take_dropped_events();
        if dropped > 0 {
            logcat::error(&format!("{dropped} events arrived faster than a flush could take them and were dropped"));
        }
        Ok(())
    }
}

/// Flushes the app state, then what Java left during the flush, round by round.
fn flush_active_state<'local>(env: &mut Env<'local>) -> jni::errors::Result<()> {
    // Busy means a flush is running: it delivers what this would have.
    with_state(env, |state, env| flush_state(env, state)).map(|_| ())
}

/// One flush of `state`: events into the runtime, a rebuild if one was asked for, layout, and the
/// packed frame to `ScionViewMounter`.
/// Tells the host which appearance the app is painting, when that is not what the system chose.
///
/// An app may hold a light theme under a dark system, and then white status-bar icons sit on a
/// white page. The host decides the bar icons from the surface, not from the configuration, but
/// only Rust knows which viewport the app settled on.
fn push_bar_appearance<'local>(
    env: &mut Env<'local>,
    state: &mut AndroidAppState,
) -> jni::errors::Result<()> {
    let dark = state.runtime.viewport().dark_mode;
    if state.bars_appearance == Some(dark) {
        return Ok(());
    }
    state.bars_appearance = Some(dark);
    let host = env.new_local_ref(state.host.as_obj())?;
    env.call_method(
        &host,
        jni_str!("scionSetSurfaceAppearance"),
        jni_sig!("(Z)V"),
        &[JValue::Bool(dark)],
    )?;
    Ok(())
}

fn flush_state<'local>(env: &mut Env<'local>, state: &mut AndroidAppState) -> jni::errors::Result<()> {
    // What a listener that comes back in is reported against; the Java frame names itself.
    scion_core::ingress::set_applying("Flush");
    let flushed = flush_state_inner(env, state);
    scion_core::ingress::set_applying("");
    flushed
}

fn flush_state_inner<'local>(env: &mut Env<'local>, state: &mut AndroidAppState) -> jni::errors::Result<()> {
    push_bar_appearance(env, state)?;
    {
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
        // First of all: what an earlier sign-out owes is cleared before anybody can have typed.
        scion_platform::storage::owed::finish();
        // Events go to the tree they came from, before a rebuild replaces it. One of them may be what
        // asks for the rebuild, and then the new tree shows in this flush.
        state.events.flush_into(&mut state.runtime);
        // Live rebuild (theme / preset switch): destroy every native view, then re-run the root
        // builder on the successor of the runtime, which keeps the state of the app when it is only
        // the appearance that switched.
        let mut replaced = false;
        // The day and the region change without a viewport, and are asked about here.
        if (scion_layout::lifecycle::take_rebuild_request() || state.runtime.needs_restyle())
            && let Some(builder) = builder_of(&state.entry)
        {
            // Collect what the mounted tree registered before the build below queues the next
            // tree's requests under the same node ids.
            drain_motion_requests(state);
            let mut fresh = state.runtime.successor();
            if let Some(waker) = state.waker.clone() {
                fresh.set_waker(waker);
            }
            fresh.set_task_spawner(Arc::new(|task: Box<dyn FnOnce() + Send>| {
                std::thread::spawn(task);
            }));
            crate::hook_bus::begin_runtime();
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
                // The mounted views keep only what the new build asks for, which is drained with this flush.
                state.packer.forget_transitions();
            } else {
                // The tree is replaced: exiting views are handed over under ids the fresh runtime
                // cannot reissue and the rest are destroyed. Clearing the registrations first keeps
                // those destroys real instead of letting the packer withhold them.
                let (exits, transitions) = state.packer.motion_registrations();
                let teardown =
                    state.exits.begin(&state.runtime, &fresh, exits, transitions, &mut state.motion_engine);
                state.packer.reset_motion_for_rebuild();
                state.pan_samples.clear();
                state.scroll_samples.clear();
                state.zoom_inputs.clear();
                let batch = state.packer.pack_frame(&teardown);
                push_batch_to_java(env, &mounter_local, &batch)?;
                state.runtime = fresh;
                state.layout = LayoutEngine::new();
                state.events = EventQueue::new();
                state.packer = AndroidFramePacker::new();
                publish_web_policies(&state.packer);
                replaced = true;
                #[cfg(feature = "motion-acceptance")]
                probe::tree_replaced();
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
            crate::pack::flush_frame_batch_with_motion(
                &mut state.runtime,
                &mut state.layout,
                &mut state.glyphs.wrap(&mut measurer),
                &mut state.events,
                &mut state.packer,
                Some(&mut state.motion_engine),
            )
        };
        // A destroyed view cannot be animated: drop its tracks before the next vsync so the
        // engine neither integrates physics for it nor holds the frame clock awake.
        for id in state.packer.take_destroyed() {
            state.motion_engine.stop_node(id);
        }
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let timer = scion_core::devtools::StageTimer::start(scion_core::devtools::Stage::NativeMount);
        // What a listener that comes back in during `applyFrame` will be reported against.
        scion_core::ingress::set_applying("applyFrame");
        let applied = push_batch_to_java(env, &mounter_local, &batch);
        scion_core::ingress::set_applying("Flush");
        applied?;
        #[cfg(any(debug_assertions, feature = "devtools"))]
        let _ = timer.stop();
        run_native_view_hooks(env, &mounter_local, state)?;
        if replaced {
            place_motion(env, &mounter_local, state)?;
        }
        forward_host_events(env, &state.host)
    }
}

/// Runs the `.with_native_view(..)` hooks of the views this flush mounted, each with a
/// `Global<JObject<'static>>` to its `android.view.View` (as iOS hands over a `Retained<UIView>`).
/// The frame has been applied by then, so what a hook sets is not styled over in the same flush.
///
/// A hook gets its `Env` from `JavaVM::singleton()`. An exception it leaves behind is logged and
/// cleared here, or it would surface in the next unrelated JNI call.
fn run_native_view_hooks<'local>(
    env: &mut Env<'local>,
    mounter: &JObject<'local>,
    state: &mut AndroidAppState,
) -> jni::errors::Result<()> {
    for id in state.packer.take_hooked() {
        let node = JValue::Long(scion_core::node_id_to_u64(id) as jlong);
        let view = env
            .call_method(mounter, jni_str!("viewForNode"), jni_sig!("(J)Landroid/view/View;"), &[node])?
            .l()?;
        if view.is_null() {
            logcat::error(&format!("with_native_view: {id:?} has no Android view, so its hooks did not run"));
            continue;
        }
        let mut handle: Global<JObject<'static>> = env.new_global_ref(&view)?;
        state.runtime.invoke_native_view_hooks(id, &mut handle);
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
            logcat::error(&format!("with_native_view: a hook of {id:?} left a Java exception; it was cleared"));
        }
    }
    Ok(())
}

/// Puts the motion a replaced tree carried over onto the views just mounted: ghosts into their new
/// parents, then every live track at its current value, so nothing shows at rest for a frame before
/// the next `Choreographer` callback steps it.
fn place_motion<'local>(
    env: &mut Env<'local>,
    mounter: &JObject<'local>,
    state: &mut AndroidAppState,
) -> jni::errors::Result<()> {
    let placed = state.exits.finish(&state.runtime, &mut state.motion_engine, true);
    if !placed.is_empty() {
        let batch = state.packer.pack_frame(&placed);
        push_batch_to_java(env, mounter, &batch)?;
    }
    drain_motion_requests(state);
    let pose = state.motion_engine.snapshot();
    if pose.is_empty() {
        return Ok(());
    }
    push_motion_to_java(env, mounter, pose.frames(), &[])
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

/// What builds the tree of `entry`: a registered screen, or the app's root builder for `""`. A
/// rebuild asks too, or an embedded screen would turn into the app at the next theme switch.
fn builder_of(entry: &str) -> Option<ScreenBuilder> {
    screen(entry).or_else(|| APP_BUILDER.get().filter(|_| entry.is_empty()).cloned())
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
    // The framework's entry point on Android: `devtools::startup_ms` measures from here to the
    // first frame, not from the zygote fork or the splash window.
    #[cfg(any(debug_assertions, feature = "devtools"))]
    scion_core::devtools::mark_process_start();
    #[cfg(any(debug_assertions, feature = "devtools"))]
    scion_core::devtools::launch();
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeInit", || Ok(()), || {
        let entry = entry.try_to_string(env)?;
        let props = props.try_to_string(env)?;
        scion_layout::motion::set_played(true);
        scion_core::native::declare(&crate::native::declared());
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
                // Before any Java call: one can fail, and a panic must never be silent.
                logcat::error(&format!(
                    "Rust panic in {}: {} ({}:{}, thread {})",
                    report.entry_point,
                    report.message,
                    report.file.as_deref().unwrap_or("unknown file"),
                    report.line.unwrap_or(0),
                    report.thread,
                ));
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
        #[cfg(any(feature = "sdk-permissions", feature = "sdk-notifications", feature = "sdk-haptics", feature = "sdk-filesystem", feature = "sdk-clipboard", feature = "sdk-device", feature = "sdk-network", feature = "sdk-biometrics", feature = "sdk-location", feature = "sdk-share", feature = "sdk-browser", feature = "sdk-system-ui", feature = "sdk-document-picker", feature = "sdk-audio", feature = "sdk-media-library", feature = "sdk-photos", feature = "sdk-camera", feature = "sdk-video"))]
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
        crate::plugins::install(env, &activity);
        // Before any app code can read a secret, and after everything that a handler of the app may use: this one starts them.
        let _is_first = crate::process::ready(env, &activity)?;
        #[cfg(feature = "sdk-notifications")]
        if !_is_first {
            // The process is older than its screen, and a push service may be there only now.
            crate::push::install();
        }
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

        // The one before ends here if its activity did not end it, with the input that was for it.
        drop(APP_STATE.with(HostCell::uninstall).ok().flatten());
        crate::hook_bus::begin_runtime();
        let mut runtime = Runtime::with_viewport(viewport);
        runtime.set_launch_reason(ARRIVALS.with(|arrivals| {
            let mut arrivals = arrivals.borrow_mut();
            arrivals.hold(false);
            // An embedded screen is opened by its host app, which gives no reason.
            if arrivals.first().is_none() {
                arrivals.arrive(LaunchReason::User, None);
            }
            arrivals.first().cloned().unwrap_or_default()
        }));
        let person = scion_platform::storage::person::Person::of_this_app();
        runtime.set_last_start_did_not_leave(person.last_start_did_not_leave());
        if let Some(left) = LEFT.with(RefCell::take).and_then(|left| person.take(left)) {
            runtime.restore_state(&left);
            IS_IN_FRONT.set(true);
        }
        // Register the UI-thread waker and a thread-based background spawner so `Effect::task`
        // runs off the UI thread and completions bounce back through `postToMainThread`.
        runtime.set_waker(waker.clone());
        runtime.set_task_spawner(Arc::new(|task: Box<dyn FnOnce() + Send>| {
            std::thread::spawn(task);
        }));
        let packer = AndroidFramePacker::new();
        publish_web_policies(&packer);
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
            scion_platform::storage::owed::app_is_about_to_be_built();
            // A registered screen (brownfield `ScionFragment`), else the app's root builder.
            match builder_of(&entry) {
                Some(builder) => builder(&mut runtime),
                None if entry.is_empty() => {
                    logcat::error("no app builder is registered; add `scion_ui::android_entry!(build_app);` to the app's lib.rs");
                }
                None => logcat::error(&format!("no screen registered as `{entry}`; call scion::brownfield::register_screen first")),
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
            drop(cell.install(AndroidAppState {
                entry,
                #[cfg(feature = "ota")]
                guest,
                runtime,
                layout: LayoutEngine::new(),
                glyphs: GlyphRunCache::default(),
                packer,
                events: EventQueue::new(),
                mounter: mounter_global,
                host: host_global,
                bars_appearance: None,
                frame_clock: std::cell::Cell::default(),
                motion_engine: scion_core::MotionEngine::new(),
                exits: scion_core::ExitPool::default(),
                motion_clock: scion_core::MotionClock::new(),
                motion_frames: Vec::new(),
                motion_crops: Vec::new(),
                pan_samples: Vec::new(),
                scroll_samples: Vec::new(),
                zoom_inputs: Vec::new(),
                waker: Some(waker),
            }));
        });

        #[cfg(feature = "motion-acceptance")]
        probe::start();
        flush_active_state(env)?;
        deliver_launches(env)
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
        #[cfg(feature = "motion-acceptance")]
        let next = probe::viewport(next);

        // The listeners run from the traversal and the main looper, never from inside a frame;
        // should one, the frame reads the viewport before it returns.
        if with_state(env, |state, env| state.apply_viewport(env, next))?.is_none() {
            leave("a viewport change", |ingress| ingress.set_viewport(next));
        }
        Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// The packed drawings of the system symbols, for `ScionSymbol` to unpack when the first one is shown.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionSymbol_nativeDrawings<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> JByteArray<'caller> {
    unowned_env
        .with_env(|env| -> jni::errors::Result<_> { env.byte_array_from_slice(scion_core::SYMBOL_DRAWINGS) })
        .resolve::<ThrowRuntimeExAndDefault>()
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
        scion_core::crash::guard_mut(
            "nativeDispatchClick",
            || Ok(()),
            || {
                dispatch_event(env, handler_id as u64, EventPayload::Click)
            },
        )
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
        dispatch_event(env, handler_id as u64, EventPayload::Text(rust_text))
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches a value the user gave a `SeekBar`, or a `Switch` as 0 or 1.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchValue<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
    value: jfloat,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchValue", || Ok(()), || {
        dispatch_event(env, handler_id as u64, EventPayload::Value(value))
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
        // A frame that scrolls this view (`ScrollTo`) is told here before `scrollTo` returns: the
        // handler sees the offset right after that frame.
        dispatch_event(env, handler_id as u64, EventPayload::Scroll { x, y })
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
        dispatch_event(env, handler_id as u64, EventPayload::Empty)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Dispatches a view gaining or losing input focus into Rust and flushes the resulting diff.
/// Java posts this, because focus also moves while a frame is being applied.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchFocus<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    handler_id: jlong,
    focused: jboolean,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut(
            "nativeDispatchFocus",
            || Ok(()),
            || {
                dispatch_event(env, handler_id as u64, EventPayload::Focus(focused))
            },
        )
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
        dispatch_event(env, handler_id as u64, EventPayload::Swipe(swipe_direction_from_code(direction_code)))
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
        dispatch_event(env, handler_id as u64, EventPayload::Pan(pan_event_from_wire(phase, dx, dy, vx, vy)))
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Reports one pan recognizer sample for a motion-driven node: cumulative translation `(tx, ty)`
/// and velocity `(vx, vy)` in logical points, with `phase` per [`scion_core::PanPhase`]
/// (0 began, 1 changed, 2 ended).
///
/// This buffers only. A drag changes no Rust state and triggers no diff — the engine consumes the
/// samples on the next `Choreographer` frame, so a fast finger cannot outrun the display.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchPanMotion<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    node: jlong,
    phase: jint,
    tx: jfloat,
    ty: jfloat,
    vx: jfloat,
    vy: jfloat,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchPanMotion", || Ok(()), || {
        let phase = match phase {
            0 => scion_core::PanPhase::Began,
            1 => scion_core::PanPhase::Changed,
            3 => scion_core::PanPhase::Cancelled,
            _ => scion_core::PanPhase::Ended,
        };
        let sample = scion_core::PanSample { node: scion_core::node_id_from_u64(node as u64), phase, tx, ty, vx, vy };
        // Buffered only: the engine takes the samples on the next frame.
        let ran = with_state(env, |state, _| {
            state.pan_samples.push(sample);
            Ok(())
        })?;
        if ran.is_none() {
            leave("a pan sample", |ingress| ingress.push_pan_sample(sample));
        }
        Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Reports what the fingers on a node with `.on_zoom_motion(..)` did since the last report, as [`scion_core::ZoomSample`] has it.
/// A `phase` of 4 is a double tap at `(x, y)`. Buffered for the next frame, as a drag is.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchZoomMotion<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    node: jlong,
    phase: jint,
    x: jfloat,
    y: jfloat,
    dx: jfloat,
    dy: jfloat,
    scale_by: jfloat,
    turn_by: jfloat,
    vx: jfloat,
    vy: jfloat,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchZoomMotion", || Ok(()), || {
        let node = scion_core::node_id_from_u64(node as u64);
        let moved = |phase| scion_core::ZoomInput::Moved(scion_core::ZoomSample { node, phase, x, y, dx, dy, scale_by, turn_by, vx, vy });
        let input = match phase {
            0 => moved(scion_core::PanPhase::Began),
            1 => moved(scion_core::PanPhase::Changed),
            2 => moved(scion_core::PanPhase::Ended),
            4 => scion_core::ZoomInput::DoubleTap { node, x, y },
            5 | 6 => scion_core::ZoomInput::Step { node, closer: phase == 5 },
            7 => scion_core::ZoomInput::Shows { node, aspect: x },
            _ => moved(scion_core::PanPhase::Cancelled),
        };
        let ran = with_state(env, |state, _| {
            state.zoom_inputs.push(input);
            Ok(())
        })?;
        if ran.is_none() {
            leave("a zoom", |ingress| ingress.push_zoom_input(input));
        }
        Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Reports a scroll-linked container's offset `(x, y)` in logical points, buffered for the next
/// frame exactly like [`Java_dev_scion_runner_ScionHost_nativeDispatchPanMotion`].
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeDispatchScrollMotion<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    node: jlong,
    x: jfloat,
    y: jfloat,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeDispatchScrollMotion", || Ok(()), || {
        let node = scion_core::node_id_from_u64(node as u64);
        let ran = with_state(env, |state, _| {
            state.scroll_samples.push((node, x, y));
            Ok(())
        })?;
        // A frame that scrolls this view (`ScrollTo`) is told here: the sample waits for its end.
        if ran.is_none() {
            leave("a scroll sample", |ingress| ingress.push_scroll_sample(scion_core::ingress::ScrollSample { node, x, y }));
        }
        Ok(())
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
        let ran = with_state(env, |state, env| {
            if state.apply_lifecycle(env, event)? {
                flush_state(env, state)?;
            }
            Ok(())
        })?;
        if ran.is_none() {
            leave("a lifecycle event", |ingress| ingress.push_lifecycle(event));
        }
        Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Reports the system "remove animations" preference (`Settings.Global.ANIMATOR_DURATION_SCALE`
/// of `0`, which is what Android's accessibility toggle sets) to the shared motion engine.
///
/// The engine, not the host, decides what a reduced-motion track becomes: its
/// [`ReduceMotionPolicy`](scion_core::ReduceMotionPolicy) can honour, ignore or soften the
/// preference per track, so Android never second-guesses it here.
///
/// It is also what the app builds with: a transition made from a spring, a route change and the
/// effects that are played by the runner ask `scion_layout::motion`, as they do on iOS. The host says
/// it once before `nativeInit`, when there is no engine to tell yet.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeSetReduceMotion<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    reduced: jboolean,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeSetReduceMotion", || Ok(()), || {
        scion_layout::motion::set_reduced_motion(reduced);
        let ran = with_state(env, |state, _| {
            state.motion_engine.set_system_reduce_motion(reduced);
            Ok(())
        })?;
        if ran.is_none() {
            leave("the reduced-motion switch", |ingress| ingress.set_reduce_motion(reduced));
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
        dispatch_event(env, handler_id as u64, EventPayload::Navigation(navigation_event_from_wire(phase, url)))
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
    let outcome = unowned_env.with_env(|env| {
        scion_core::crash::guard_mut("nativeFlushFrame", || Ok(()), || {
            deliver_launches(env)?;
            flush_active_state(env)
        })
    });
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
    scion_core::crash::guard_mut("nativeOnPause", || (), || {
        // Android saves no state of an activity that finishes, so this is the last that is heard of one the user closes.
        if IS_IN_FRONT.take() {
            scion_platform::storage::person::Person::of_this_app().left_the_front();
        }
        crate::hook_bus::fire(crate::hook_bus::PAUSE, "");
    });
}

/// Gives the openings that wait to the runtime, and their links to [`crate::hook_bus::NEW_INTENT`],
/// which the router listens to: a link and a tapped notification take the same way in. Without a
/// runtime, or from inside a flush, they go on waiting.
fn deliver_launches<'local>(env: &mut Env<'local>) -> jni::errors::Result<()> {
    if APP_STATE.with(|cell| !cell.is_installed() || cell.is_busy()) {
        return Ok(());
    }
    let reasons = ARRIVALS.with(|arrivals| arrivals.borrow_mut().take());
    if reasons.is_empty() {
        return Ok(());
    }
    let links: Vec<String> = reasons.iter().filter_map(|reason| reason.link().map(str::to_owned)).collect();
    #[cfg(feature = "sdk-notifications")]
    let taps = TAPS.with(RefCell::take);
    with_state(env, |state, env| {
        let mut heard = false;
        for reason in reasons {
            scion_platform::plugin_bridge::launched(&reason);
            heard |= state.runtime.dispatch_launch(reason);
        }
        if heard { flush_state(env, state) } else { Ok(()) }
    })?;
    #[cfg(feature = "sdk-notifications")]
    for tap in taps {
        // Android's intent has the payload, not what the notification said.
        scion_platform::sdk::push::dispatch_tap(scion_platform::sdk::push::PushMessage {
            title: None,
            body: None,
            payload_json: tap.payload_json.clone(),
        });
        scion_platform::sdk::push::run_response(tap, || {});
    }
    for link in links {
        crate::hook_bus::fire(crate::hook_bus::NEW_INTENT, &link);
    }
    Ok(())
}

/// Whether the runtime there is draws into `host`. `None` without one, or from inside a flush.
fn shows(env: &mut Env<'_>, host: &JObject<'_>) -> Option<bool> {
    APP_STATE
        .with(|cell| cell.read(|state| env.is_same_object(state.host.as_obj(), host).unwrap_or(false)))
        .ok()
        .flatten()
}

/// Why the app was opened: the codes and fields of `ScionLaunch`. It may come before `nativeInit`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnLaunch<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    host: JObject<'caller>,
    kind: jint,
    claim: JString<'caller>,
    key: JString<'caller>,
    id: JString<'caller>,
    button: JString<'caller>,
    typed: JString<'caller>,
    link: JString<'caller>,
    payload: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnLaunch", || Ok(()), || {
            let text = |value: &JString<'caller>| value.try_to_string(env).unwrap_or_default();
            let (claim, id, link, payload) = (text(&claim), text(&id), text(&link), text(&payload));
            let (button, key) = (text(&button), text(&key));
            #[cfg(feature = "sdk-notifications")]
            let typed = if typed.is_null() { None } else { Some(text(&typed)) };
            // The app opens at its first screen: where the notification leads is somebody else's.
            #[cfg(feature = "sdk-notifications")]
            let kind = if crate::push::drops_launch(env, &host, &payload, &key)? { 0 } else { kind };
            let reason = crate::pack::launch_reason_from_wire(kind, id, button, link, payload);
            #[cfg(feature = "sdk-notifications")]
            let tap = crate::push::tap_of(&reason, key.clone(), typed);
            #[cfg(not(feature = "sdk-notifications"))]
            let _ = (key, typed);
            let claim = (!claim.is_empty()).then_some(claim.as_str());
            let shown = shows(env, &host);
            ARRIVALS.with(|arrivals| {
                let mut arrivals = arrivals.borrow_mut();
                // A new activity is told before the old one is destroyed: this is not for the old tree.
                if let Some(shown) = shown {
                    arrivals.hold(!shown);
                }
                let is_new = arrivals.arrive(reason, claim);
                #[cfg(feature = "sdk-notifications")]
                if let Some(tap) = tap.filter(|_| is_new) {
                    // On its way: nobody gives it again before it was given once.
                    scion_platform::sdk::push::expect(&tap.key);
                    TAPS.with(|taps| taps.borrow_mut().push(tap));
                } else if !is_new {
                    // A second tap at the same moment. The runner has written it down, and nobody gives it.
                    scion_platform::sdk::push::settle(&key);
                }
                #[cfg(not(feature = "sdk-notifications"))]
                let _ = is_new;
            });
            deliver_launches(env)
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// The activity or fragment of `host` is gone: ends the runtime that drew into it, with every task,
/// timer and subscription it started. A new activity can be up before the old one goes, and its
/// runtime is left alone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnDestroy<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    host: JObject<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnDestroy", || Ok(()), || {
            if shows(env, &host) == Some(true) {
                let ended = APP_STATE.with(HostCell::uninstall).ok().flatten();
                crate::hook_bus::begin_runtime();
                drop(ended);
            }
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// What brings the app of `host` back to where it is ([`Runtime::snapshot_state`]), for the bundle that Android keeps
/// while the app does not run. Before the app is built it is what the last process left. `null` for the host of an app
/// that is not the one that is up, and while a flush holds it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeSaveState<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    host: JObject<'caller>,
) -> JByteArray<'caller> {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<JByteArray<'caller>> {
        scion_core::crash::guard_mut("nativeSaveState", || Ok(JByteArray::null()), || {
            let state = if shows(env, &host) == Some(true) {
                let saved = APP_STATE.with(|cell| cell.read(|state| state.saved(env))).ok().flatten().transpose()?;
                let person = scion_platform::storage::person::Person::of_this_app();
                saved.and_then(|mut state| person.mark(&mut state).then_some(state))
            } else {
                // With the mark it came with: it may be somebody else's.
                LEFT.with(|left| left.borrow().clone())
            };
            match state {
                Some(state) => env.byte_array_from_slice(&state.to_bytes()),
                None => Ok(JByteArray::null()),
            }
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>()
}

/// Takes what [`Java_dev_scion_runner_ScionHost_nativeSaveState`] gave, for the app that `nativeInit` builds next. An
/// empty or damaged one stands for none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeRestoreState<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _host: JObject<'caller>,
    state: JByteArray<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeRestoreState", || Ok(()), || {
            let bytes = env.convert_byte_array(&state)?;
            LEFT.with(|left| left.replace(scion_core::StateSnapshot::from_bytes(&bytes).ok()));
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
    request: jint,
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
            // By its number, and not by the names in the answer: there are none when another question was open.
            #[cfg(feature = "sdk-notifications")]
            if request == crate::push::ASK_NOTIFICATIONS {
                crate::push::permission_answered();
            }
            #[cfg(not(feature = "sdk-notifications"))]
            let _ = request;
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
    request: jlong,
    code: jint,
) {
    scion_core::crash::guard_mut(
        "nativeOnBiometricResult",
        || (),
        || crate::sdk::dispatch_biometric_result(Some(request), code),
    );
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

/// Document picker result -> `sdk::document_picker` (the records of [`crate::picks`]).
#[cfg(feature = "sdk-document-picker")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnDocumentPicked<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    records: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnDocumentPicked", || Ok(()), || {
            crate::sdk::dispatch_documents_picked(crate::sdk::answer(env, &records));
            Ok(())
        })
    });
    outcome.resolve::<ThrowRuntimeExAndDefault>();
}

/// Photo-picker result -> `sdk::photos` (the records of [`crate::picks`]).
#[cfg(feature = "sdk-photos")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_scion_runner_ScionHost_nativeOnPhotosPicked<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _activity: JObject<'caller>,
    records: JString<'caller>,
) {
    let outcome = unowned_env.with_env(|env| -> jni::errors::Result<()> {
        scion_core::crash::guard_mut("nativeOnPhotosPicked", || Ok(()), || {
            crate::sdk::dispatch_photos_picked(crate::sdk::answer(env, &records));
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
        #[cfg(feature = "motion-acceptance")]
        scion_core::motion_probe::count(|c| c.loop_frames += 1);
        // Busy means a frame is being applied by the callback that asked for this vsync.
        with_state(env, |state, env| {
            // `frameTimeNanos` is the vsync this frame is being prepared for.
            #[cfg(feature = "ota")]
            let guest = state.guest.is_some();
            #[cfg(not(feature = "ota"))]
            let guest = false;
            let dt_ms = state.tick(|clock| clock.advance(frame_time_nanos.max(0) as u64));
            // The time goes on without a timer, too: somebody may ask how long something has been.
            let waits = state.runtime.clock().pending_count() > 0;
            let fired = !guest && dt_ms > 0 && !state.runtime.advance_clock(dt_ms).is_empty();
            let should_flush = !guest
                && (state.runtime.pending_restyles() > 0
                    || scion_layout::lifecycle::rebuild_requested()
                    || (waits && dt_ms > 0 && (fired || state.runtime.is_layout_dirty())));
            if should_flush {
                flush_state(env, state)?;
            }
            #[cfg(feature = "ota")]
            if dt_ms > 0
                && let Some(guest) = state.guest.as_mut()
                && guest.clock_pending()
            {
                let ops = guest.advance_clock(dt_ms).unwrap_or_default();
                if !ops.is_empty() {
                    let mounter = env.new_local_ref(state.mounter.as_obj())?;
                    mount_guest_frame(env, &mounter, &mut state.packer, &ops)?;
                }
            }
            // Step the shared Rust motion engine on this same vsync and mutate native view properties
            // directly. An idle engine makes this a no-op, so a still UI costs nothing per frame.
            step_state(env, state, frame_time_nanos.max(0) as f64 / 1_000_000_000.0)
        })?;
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
impl GuestMeasurer {
    fn with<T>(&self, measure: impl FnOnce(&mut AndroidTextMeasurer<'_, '_>) -> T) -> Option<T> {
        self.0
            .attach_current_thread(|env| -> jni::errors::Result<T> {
                let local = env.new_local_ref(self.1.as_obj())?;
                Ok(measure(&mut AndroidTextMeasurer::new(env, &local)))
            })
            .ok()
    }
}

#[cfg(feature = "ota")]
impl scion_layout::TextMeasurer for GuestMeasurer {
    fn measure(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.measure_with_traits(text, font_size, weight, scion_layout::TextTraits::default(), max_width)
    }

    fn measure_with_traits(
        &mut self,
        text: &str,
        font_size: f32,
        weight: u16,
        traits: scion_layout::TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.with(|measurer| measurer.measure_with_traits(text, font_size, weight, traits, max_width))
            .unwrap_or((0.0, font_size))
    }

    fn measure_rich(
        &mut self,
        spans: &[scion_layout::rich::RichSpan],
        font_size: f32,
        weight: u16,
        traits: scion_layout::TextTraits,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.with(|measurer| measurer.measure_rich(spans, font_size, weight, traits, max_width))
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
        match kind.map(|kind| kind.component().android.class) {
            Some(class @ ("SurfaceView" | "TextureView")) => format!("android.view.{class}"),
            Some("WebView") => "android.webkit.WebView".to_string(),
            Some(class) => format!("android.widget.{class}"),
            None => "unmounted".to_string(),
        }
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
        scion_core::devtools::record_cpu(crate::cpu::permille_since_last_frame(frame_time_nanos.max(0) as u64));
        devtools::commit_vsync(
            (frame_time_nanos.max(0) / 1_000) as u64,
            us(budget_nanos),
            us(dt_nanos),
            rss_bytes.max(0) as u64,
        );
        APP_STATE.with(|cell| {
            let _ = cell.read(|state| {
                let rt = &state.runtime;
                devtools::pump(rt, &|id| android_class(rt.get_node(id).map(|n| n.kind)));
            });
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
            let boxes = APP_STATE.with(|cell| cell.read(|state| {
                devtools::select_node(&state.runtime, node, &class_name);
                let n = state.runtime.get_node(node)?;
                let (p, m) = (n.layout.padding, n.layout.margin);
                Some(vec![p.top, p.right, p.bottom, p.left, m.top, m.right, m.bottom, m.left])
            }))
            .ok()
            .flatten()
            .flatten();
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
    let demand = scion_core::crash::guard_mut("nativeFrameDemand", || None, || APP_STATE.with(|cell| cell.read(|state| {
        let busy = state.runtime.clock().pending_count() > 0
            || state.runtime.pending_tasks() > 0
            || state.runtime.pending_restyles() > 0
            || scion_layout::lifecycle::rebuild_requested()
            // An entrance or layout transition queued by a flush starts on the next frame.
            || scion_core::pending_requests() > 0
            // Samples that arrived after this frame's drain must not sit until the next touch.
            || !state.pan_samples.is_empty()
            || !state.scroll_samples.is_empty()
            || !state.zoom_inputs.is_empty()
            // What a callback left during a frame is delivered on the next one.
            || cell.pending();
        #[cfg(feature = "ota")]
        let busy = busy || state.guest.as_ref().is_some_and(scion_ota::OtaSession::clock_pending);
        // A live engine must keep the Choreographer callback posted, otherwise an animation
        // would stall the moment nothing else asked for frames.
        let demand = match state.motion_engine.frame_rate_hint() {
            scion_core::FrameRateHint::HighImpact | scion_core::FrameRateHint::Standard => {
                Demand::Interactive
            }
            scion_core::FrameRateHint::Idle if busy => Demand::Interactive,
            scion_core::FrameRateHint::Idle => Demand::Idle,
        };
        if demand == Demand::Idle {
            state.tick(|clock| {
                clock.rest(std::time::Instant::now());
                0
            });
        }
        Some(demand)
    }).ok().flatten().flatten()));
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
