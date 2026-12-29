//! The Android side of [`scion_core::motion_probe`]: reads the real `View` properties back once per
//! displayed frame and queues the gestures the acceptance app asks for where
//! `nativeDispatchPanMotion` and `nativeDispatchScrollMotion` queue theirs.
//!
//! It runs on an NDK `AChoreographer` callback of its own on the UI thread, so it keeps running
//! while `ScionHost` has stopped its frame callback, and needs no Java code.

use std::cell::{Cell, RefCell};
use std::ffi::{CString, c_char, c_int, c_long, c_void};
use std::time::Duration;

use jni::objects::{JIntArray, JObject, JString, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};
use scion_core::motion_probe::{
    self, Command, Details, Environment, ScrollDetail, ShownRect, Snapshot, TextDetail, ViewDetail, ViewReadback,
};
use scion_core::{GhostId, NodeId, Viewport, node_id_to_u64};

use super::{APP_STATE, flush_active_state};

const METHODS: [&str; 8] = [
    "readback: View getLeft/getTop/getWidth/getHeight, translation, scale, rotation and alpha; the shown box is computed from them about the view's centre, Android's default pivot",
    "interval: frameTimeNanos (CLOCK_MONOTONIC) of an AChoreographer callback the probe owns",
    "budget: 1000 / Display.getRefreshRate()",
    "step_apply: CLOCK_MONOTONIC (std Instant) around the engine step, the encoding and the JNI call that writes the View properties; RenderThread work is not included",
    "memory: resident pages in /proc/self/statm times the page size",
    "cpu: clock_gettime(CLOCK_PROCESS_CPUTIME_ID), all threads, probe included",
    "buffer_reallocs: times the direct ByteBuffer for motion was replaced, counted where it is allocated",
    "jni_calls: Java methods Rust called to flush, measure text, bind gestures and apply motion; the probe's own calls and Java's calls into Rust are not counted",
];

thread_local! {
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static LAUNCHED: Cell<bool> = const { Cell::new(false) };
    /// The size a scenario asked for, and the viewport Android last reported.
    static VIEWPORT: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
    static WINDOW: Cell<Option<Viewport>> = const { Cell::new(None) };
    static GHOSTS: RefCell<Vec<NodeId>> = const { RefCell::new(Vec::new()) };
}

#[link(name = "android")]
unsafe extern "C" {
    fn AChoreographer_getInstance() -> *mut c_void;
    fn AChoreographer_postFrameCallback(
        choreographer: *mut c_void,
        callback: extern "C" fn(c_long, *mut c_void),
        data: *mut c_void,
    );
}

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

/// The viewport to lay out at: Android's, at the size a scenario asked for if it did.
pub(super) fn viewport(window: Viewport) -> Viewport {
    WINDOW.with(|w| w.set(Some(window)));
    match VIEWPORT.with(Cell::get) {
        Some((width, height)) => Viewport { width, height, ..window },
        None => window,
    }
}

/// Counts one Java method called by the bridge.
pub(super) fn jni_call() {
    motion_probe::count(|c| c.jni_calls += 1);
}

/// Counts one motion batch crossing JNI.
pub(super) fn motion_batch(bytes: usize, reallocated: bool) {
    motion_probe::count(|c| {
        c.jni_calls += 1;
        c.motion_frames += 1;
        c.batch_bytes += bytes as u64;
        c.buffer_reallocs += u64::from(reallocated);
    });
}

/// Records the time one engine step and its native writes took.
pub(super) fn step_took(took: Duration) {
    motion_probe::record_step(took.as_secs_f32() * 1e6);
}

/// A removed node's view started its exit.
pub(super) fn ghost_started(ghost: GhostId) {
    GHOSTS.with(|g| g.borrow_mut().push(ghost.0));
}

/// The views of `ghosts` were released.
pub(super) fn ghosts_released(ghosts: &[GhostId]) {
    GHOSTS.with(|g| g.borrow_mut().retain(|node| !ghosts.iter().any(|ghost| ghost.0 == *node)));
}

/// The old tree is gone, and the exits that outlive it are the pool's.
pub(super) fn tree_replaced() {
    GHOSTS.with(|g| g.borrow_mut().clear());
}

/// Starts the probe if the app installed a driver.
pub(super) fn start() {
    tree_replaced();
    if motion_probe::installed() && !RUNNING.with(|r| r.replace(true)) {
        post();
    }
}

fn post() {
    // SAFETY: called on the UI thread, which has a looper, so the instance is valid for its life;
    // the callback matches the declared signature and takes no data.
    unsafe {
        let choreographer = AChoreographer_getInstance();
        if !choreographer.is_null() {
            AChoreographer_postFrameCallback(choreographer, on_frame, std::ptr::null_mut());
        }
    }
}

extern "C" fn on_frame(frame_time_nanos: c_long, _data: *mut c_void) {
    scion_core::crash::guard_mut("motion_probe", || (), || {
        let result = JavaVM::singleton()
            .and_then(|vm| vm.attach_current_thread(|env| tick(env, frame_time_nanos as f64 / 1e9)));
        if let Err(error) = result {
            log(&format!("motion probe: {error}"));
        }
    });
    post();
}

fn tick(env: &mut Env, now_s: f64) -> jni::errors::Result<()> {
    if !LAUNCHED.with(|l| l.replace(true)) {
        motion_probe::set_environment(environment(env)?);
    }
    // Busy (a frame is being applied) or not booted: no tick this frame.
    let commands = APP_STATE.with(|cell| cell.read(|state| -> jni::errors::Result<Vec<Command>> {
        let mounter = env.new_local_ref(state.mounter.as_obj())?;
        let host = env.new_local_ref(state.host.as_obj())?;
        let density = state.runtime.viewport().scale_factor;
        let ghosts = GHOSTS.with(|g| g.borrow().clone());
        // A view the pool no longer knows about counts as mounted, so a leak shows.
        let leaving = ghosts.len() + state.exits.view_count();
        let views = env.get_field(&mounter, jni_str!("views"), jni_sig!("Ljava/util/HashMap;"))?.l()?;
        let mounted = env.call_method(&views, jni_str!("size"), jni_sig!("()I"), &[])?.i()?;

        let mut read = Vec::new();
        for node in motion_probe::watched() {
            read.push((node, read_view(env, &mounter, node, density)?));
        }
        let mut ghost_views = Vec::new();
        for node in ghosts.into_iter().chain(state.exits.roots()) {
            ghost_views.extend(read_view(env, &mounter, node, density)?);
        }
        let snapshot = Snapshot {
            now_s,
            budget_ms: 1000.0 / refresh_rate(env, &mounter)?,
            nodes: motion_probe::read_nodes(&state.motion_engine, |node| {
                read.iter().find(|(id, _)| *id == node).and_then(|(_, view)| *view)
            }),
            mounted_views: (mounted as usize).saturating_sub(leaving),
            ghosts: ghost_views,
            active_tracks: state.motion_engine.active_tracks(),
            engine_idle: state.motion_engine.is_idle(),
            loop_running: env.get_field(&host, jni_str!("vsyncRunning"), jni_sig!("Z"))?.z()?,
            memory_bytes: resident_bytes(),
            cpu_ms: clock_s(CLOCK_PROCESS_CPUTIME_ID).map(|s| s * 1000.0),
            scripted_lifecycle: false,
        };
        if motion_probe::details_wanted() {
            let mut details = Details { viewport: state.runtime.viewport(), ..Details::default() };
            for node in motion_probe::watched() {
                if let Some((detail, scale)) = read_detail(env, &mounter, node)? {
                    details.scale = scale;
                    details.views.push((node, detail));
                }
            }
            motion_probe::set_details(details);
        }
        Ok(state.runtime.enter(|| motion_probe::tick(&snapshot)))
    }));
    let commands = commands.ok().flatten().transpose()?.unwrap_or_default();
    for command in commands {
        carry_out(env, command)?;
    }
    Ok(())
}

fn carry_out(env: &mut Env, command: Command) -> jni::errors::Result<()> {
    match command {
        Command::Pan(sample) => {
            with_state(env, |state| state.pan_samples.push(sample))?;
            call_host(env, HostCall::EnsureVsync)
        }
        Command::Scroll { node, x, y } => {
            with_state(env, |state| state.scroll_samples.push((node, x, y)))?;
            call_host(env, HostCall::EnsureVsync)
        }
        Command::StopChannel(node, channel) => {
            with_state(env, |state| {
                state.motion_engine.stop_channel(node, channel);
            })
        }
        Command::ReduceMotion(Some(on)) => {
            with_state(env, |state| state.motion_engine.set_system_reduce_motion(on))
        }
        Command::ReduceMotion(None) => call_host(env, HostCall::RefreshReduceMotion),
        Command::Viewport(size) => {
            VIEWPORT.with(|v| v.set(size));
            with_state(env, |state| {
                let window = WINDOW.with(Cell::get).unwrap_or_else(|| state.runtime.viewport());
                state.runtime.set_viewport(viewport(window));
            })?;
            flush_active_state(env)?;
            call_host(env, HostCall::EnsureVsync)
        }
        Command::Flush => {
            flush_active_state(env)?;
            call_host(env, HostCall::EnsureVsync)
        }
        Command::Line(line) => {
            log(&line);
            Ok(())
        }
    }
}

/// `change` on the app state; nothing when a frame holds it (the probe tries again next tick).
fn with_state(env: &mut Env, change: impl FnOnce(&mut super::AndroidAppState)) -> jni::errors::Result<()> {
    super::with_state(env, |state, _| {
        change(state);
        Ok(())
    })
    .map(|_| ())
}

#[derive(Clone, Copy)]
enum HostCall {
    /// What `ScionHost` does after every sample a recognizer reports.
    EnsureVsync,
    RefreshReduceMotion,
}

fn call_host(env: &mut Env, call: HostCall) -> jni::errors::Result<()> {
    // The reference is taken first: Java calls back into Rust, which borrows the state again.
    let host = APP_STATE.with(|cell| cell.read(|state| env.new_local_ref(state.host.as_obj())));
    let Some(host) = host.ok().flatten().transpose()? else {
        return Ok(());
    };
    let name = match call {
        HostCall::EnsureVsync => jni_str!("ensureVsync"),
        HostCall::RefreshReduceMotion => jni_str!("refreshReduceMotion"),
    };
    env.call_method(&host, name, jni_sig!("()V"), &[])?;
    Ok(())
}

fn read_view(env: &mut Env, mounter: &JObject, node: NodeId, density: f32) -> jni::errors::Result<Option<ViewReadback>> {
    env.with_local_frame(8, |env| {
        let view = env
            .call_method(
                mounter,
                jni_str!("viewForNode"),
                jni_sig!("(J)Landroid/view/View;"),
                &[JValue::Long(node_id_to_u64(node).cast_signed())],
            )?
            .l()?;
        if view.is_null() {
            return Ok(None);
        }
        let mut int = |name| env.call_method(&view, name, jni_sig!("()I"), &[])?.i();
        let x = int(jni_str!("getLeft"))? as f32 / density;
        let y = int(jni_str!("getTop"))? as f32 / density;
        let width = int(jni_str!("getWidth"))? as f32 / density;
        let height = int(jni_str!("getHeight"))? as f32 / density;
        let mut float = |name| env.call_method(&view, name, jni_sig!("()F"), &[])?.f();
        let translate_x = float(jni_str!("getTranslationX"))? / density;
        let translate_y = float(jni_str!("getTranslationY"))? / density;
        let scale_x = float(jni_str!("getScaleX"))?;
        let scale_y = float(jni_str!("getScaleY"))?;
        let rotate_deg = float(jni_str!("getRotation"))?;
        let opacity = float(jni_str!("getAlpha"))?;

        let (sin, cos) = rotate_deg.to_radians().sin_cos();
        let (w, h) = (width * scale_x, height * scale_y);
        let shown_w = (w * cos).abs() + (h * sin).abs();
        let shown_h = (w * sin).abs() + (h * cos).abs();
        Ok(Some(ViewReadback {
            translate_x,
            translate_y,
            scale_x,
            scale_y,
            rotate_deg,
            opacity,
            shown: ShownRect {
                x: x + translate_x + (width - shown_w) / 2.0,
                y: y + translate_y + (height - shown_h) / 2.0,
                width: shown_w,
                height: shown_h,
            },
            ..ViewReadback::at(x, y, width, height)
        }))
    })
}

/// What Android says about the view of `node`, and the density it uses for it. `None` without a view.
fn read_detail(env: &mut Env, mounter: &JObject, node: NodeId) -> jni::errors::Result<Option<(ViewDetail, f32)>> {
    env.with_local_frame(24, |env| {
        let id = JValue::Long(node_id_to_u64(node).cast_signed());
        let view = env.call_method(mounter, jni_str!("viewForNode"), jni_sig!("(J)Landroid/view/View;"), &[id])?.l()?;
        if view.is_null() {
            return Ok(None);
        }
        let resources =
            env.call_method(&view, jni_str!("getResources"), jni_sig!("()Landroid/content/res/Resources;"), &[])?.l()?;
        let metrics = env
            .call_method(&resources, jni_str!("getDisplayMetrics"), jni_sig!("()Landroid/util/DisplayMetrics;"), &[])?
            .l()?;
        let density = env.get_field(&metrics, jni_str!("density"), jni_sig!("F"))?.f()?;

        let at = env.new_int_array(2)?;
        env.call_method(&view, jni_str!("getLocationOnScreen"), jni_sig!("([I)V"), &[JValue::Object(at.as_ref())])?;
        let mut corner = [0_i32; 2];
        JIntArray::get_region(&at, env, 0, &mut corner)?;
        let mut int = |object: &JObject, name| env.call_method(object, name, jni_sig!("()I"), &[])?.i();
        let points = |px: i32| px as f32 / density;
        let window = ShownRect {
            x: points(corner[0]),
            y: points(corner[1]),
            width: points(int(&view, jni_str!("getWidth"))?),
            height: points(int(&view, jni_str!("getHeight"))?),
        };
        let padding = [
            int(&view, jni_str!("getPaddingLeft"))?,
            int(&view, jni_str!("getPaddingRight"))?,
            int(&view, jni_str!("getPaddingTop"))?,
            int(&view, jni_str!("getPaddingBottom"))?,
        ];

        let mut seen = None;
        if env.call_method(&view, jni_str!("isShown"), jni_sig!("()Z"), &[])?.z()? {
            let rect = env.new_object(jni_str!("android/graphics/Rect"), jni_sig!("()V"), &[])?;
            let some = env
                .call_method(
                    &view,
                    jni_str!("getGlobalVisibleRect"),
                    jni_sig!("(Landroid/graphics/Rect;)Z"),
                    &[JValue::Object(&rect)],
                )?
                .z()?;
            if some {
                let mut edge = |name| -> jni::errors::Result<f32> {
                    Ok(points(env.get_field(&rect, name, jni_sig!("I"))?.i()?))
                };
                let (left, top) = (edge(jni_str!("left"))?, edge(jni_str!("top"))?);
                let (width, height) = (edge(jni_str!("right"))? - left, edge(jni_str!("bottom"))? - top);
                seen = Some(ShownRect { x: left, y: top, width, height });
            }
        }

        let is = |env: &mut Env, class| env.is_instance_of(&view, class);
        let scrolls = |env: &mut Env, view: &JObject| -> jni::errors::Result<bool> {
            Ok(env.is_instance_of(view, jni_str!("android/widget/ScrollView"))?
                || env.is_instance_of(view, jni_str!("android/widget/HorizontalScrollView"))?)
        };
        let mut scroller = env.new_local_ref(&view)?;
        // A platform view's container holds the native view it was given.
        if !scrolls(env, &view)? && is(env, jni_str!("android/view/ViewGroup"))? {
            let first = [JValue::Int(0)];
            scroller = env.call_method(&view, jni_str!("getChildAt"), jni_sig!("(I)Landroid/view/View;"), &first)?.l()?;
        }
        let mut scroll = None;
        if !scroller.is_null() && scrolls(env, &scroller)? {
            let content = env
                .call_method(&scroller, jni_str!("getChildAt"), jni_sig!("(I)Landroid/view/View;"), &[JValue::Int(0)])?
                .l()?;
            let mut int = |object: &JObject, name| env.call_method(object, name, jni_sig!("()I"), &[])?.i();
            scroll = Some(ScrollDetail {
                x: points(int(&scroller, jni_str!("getScrollX"))?),
                y: points(int(&scroller, jni_str!("getScrollY"))?),
                content_width: points(int(&content, jni_str!("getWidth"))?),
                content_height: points(int(&content, jni_str!("getHeight"))?),
            });
        }

        let mut text = None;
        if is(env, jni_str!("android/widget/TextView"))? && !is(env, jni_str!("android/widget/EditText"))? {
            let layout = env.call_method(&view, jni_str!("getLayout"), jni_sig!("()Landroid/text/Layout;"), &[])?.l()?;
            // A hidden text is never laid out, so it has nothing to say.
            if !layout.is_null() {
                let lines = env.call_method(&layout, jni_str!("getLineCount"), jni_sig!("()I"), &[])?.i()?;
                let mut widest = 0.0_f32;
                for line in 0..lines {
                    let line = [JValue::Int(line)];
                    // `getLineWidth` would count the space a wrapped line ends with, which needs no room.
                    widest = widest.max(env.call_method(&layout, jni_str!("getLineMax"), jni_sig!("(I)F"), &line)?.f()?);
                }
                let height = env.call_method(&layout, jni_str!("getHeight"), jni_sig!("()I"), &[])?.i()?;
                text = Some(TextDetail {
                    font_size: env.call_method(&view, jni_str!("getTextSize"), jni_sig!("()F"), &[])?.f()? / density,
                    needed_width: widest / density + points(padding[0] + padding[1]),
                    needed_height: points(height + padding[2] + padding[3]),
                });
            }
        }
        Ok(Some((ViewDetail { window, seen, scroll, text }, density)))
    })
}

/// The refresh rate of the display the app is on; 60 while no watched view is attached to one.
fn refresh_rate(env: &mut Env, mounter: &JObject) -> jni::errors::Result<f32> {
    for node in motion_probe::watched() {
        let id = JValue::Long(node_id_to_u64(node).cast_signed());
        let view = env.call_method(mounter, jni_str!("viewForNode"), jni_sig!("(J)Landroid/view/View;"), &[id])?.l()?;
        if view.is_null() {
            continue;
        }
        let display = env.call_method(&view, jni_str!("getDisplay"), jni_sig!("()Landroid/view/Display;"), &[])?.l()?;
        if !display.is_null() {
            return env.call_method(&display, jni_str!("getRefreshRate"), jni_sig!("()F"), &[])?.f();
        }
    }
    Ok(60.0)
}

fn environment(env: &mut Env) -> jni::errors::Result<Environment> {
    let mut field = |class, name| -> jni::errors::Result<String> {
        let value = env.get_static_field(class, name, jni_sig!("Ljava/lang/String;"))?.l()?;
        env.cast_local::<JString>(value)?.try_to_string(env)
    };
    let model = field(jni_str!("android/os/Build"), jni_str!("MODEL"))?;
    let release = field(jni_str!("android/os/Build$VERSION"), jni_str!("RELEASE"))?;
    let reduce_motion = APP_STATE
        .with(|cell| cell.read(|state| state.motion_engine.reduce_motion_active()))
        .ok()
        .flatten()
        .unwrap_or(false);
    Ok(Environment {
        platform: "android",
        device: format!("Android {release}, {model}"),
        startup_ms: startup_ms(),
        startup_method: "kernel process start (/proc/self/stat starttime, 10 ms steps) to the first AChoreographer callback after mounting; a forked zygote child starts at the fork",
        reduce_motion,
        methods: METHODS.to_vec(),
    })
}

const CLOCK_PROCESS_CPUTIME_ID: c_int = 2;
const CLOCK_BOOTTIME: c_int = 7;

fn clock_s(clock: c_int) -> Option<f64> {
    unsafe extern "C" {
        fn clock_gettime(clock: c_int, time: *mut [c_long; 2]) -> c_int;
    }
    let mut time: [c_long; 2] = [0; 2];
    // SAFETY: `timespec` is two `long`s in the Android ABIs, and `time` is writable.
    let ok = unsafe { clock_gettime(clock, &mut time) } == 0;
    ok.then(|| time[0] as f64 + time[1] as f64 / 1e9)
}

/// Milliseconds since the kernel started this process.
fn startup_ms() -> Option<f64> {
    /// `USER_HZ`, fixed at 100 by the Linux ABI on every Android architecture.
    const TICKS_PER_SECOND: f64 = 100.0;
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // The command in field 2 may hold spaces, so count from its closing parenthesis.
    let started: f64 = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()?;
    Some((clock_s(CLOCK_BOOTTIME)? - started / TICKS_PER_SECOND) * 1000.0)
}

fn resident_bytes() -> Option<u64> {
    unsafe extern "C" {
        safe fn getpagesize() -> c_int;
    }
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * u64::from(getpagesize().unsigned_abs()))
}

/// Writes one line to logcat under the tag `ScionAccept`, in as many entries as its length needs.
fn log(line: &str) {
    const INFO: c_int = 4;
    // logcat cuts an entry at about 4000 bytes, and a scenario's line can be longer.
    for part in motion_probe::log_parts(line, 3500) {
        let Ok(text) = CString::new(part) else {
            return;
        };
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe { __android_log_write(INFO, c"ScionAccept".as_ptr(), text.as_ptr()) };
    }
}
