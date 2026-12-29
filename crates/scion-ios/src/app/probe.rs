//! The iOS side of [`scion_core::motion_probe`]: reads the real `UIView`s back once per displayed
//! frame and queues the gestures the acceptance app asks for where the recognizers queue theirs.
//!
//! It runs on a `CADisplayLink` of its own, added after the framework's, so it sees what the frame
//! being prepared will show and keeps running while the framework's link is paused.

use std::cell::Cell;
use std::io::Write;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use objc2_core_foundation::CGRect;
use objc2_ui_kit::{UIAccessibilityIsReduceMotionEnabled, UIDevice, UIScreen, UIScrollView, UIView};
use scion_core::motion::MotionBatch;
use scion_core::motion_probe::{
    self, Command, Details, Environment, ScrollDetail, ShownRect, Snapshot, ViewDetail, ViewReadback,
};
use scion_core::{MotionFrame, PanPhase, node_id_to_u64};

use super::{APP_STATE, handle_reduce_motion_change, handle_view_controller_viewport_change, with_state};
use crate::mounter::motion::{self as gestures, push_pan_sample, push_scroll_sample};

const METHODS: [&str; 7] = [
    "readback: UIView bounds, center, frame, transform and alpha; the presentation layer when Core Animation is animating the view",
    "interval: CADisplayLink.timestamp of a link the probe owns",
    "budget: CADisplayLink.targetTimestamp - timestamp",
    "step_apply: mach_absolute_time (std Instant) around the engine step and the UIView property writes; Core Animation's commit is not included",
    "memory: task_info(TASK_VM_INFO).phys_footprint, the number Jetsam uses",
    "cpu: clock_gettime(CLOCK_PROCESS_CPUTIME_ID), all threads, probe included",
    "buffer_reallocs: times the engine's batch buffer moved, seen from its address",
];

thread_local! {
    static VIEWPORT: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
    static BATCH_AT: Cell<usize> = const { Cell::new(0) };
    static LAUNCHED: Cell<bool> = const { Cell::new(false) };
    static REPORTED: Cell<bool> = const { Cell::new(false) };
}

/// The size a scenario asked the app to be laid out at.
pub(super) fn viewport_override() -> Option<(f32, f32)> {
    VIEWPORT.with(Cell::get)
}

/// Counts one engine step and the time it and its native writes took.
pub(super) fn record_batch(batch: &MotionBatch, took: Duration) {
    if batch.is_empty() {
        return;
    }
    let at = batch.frames().as_ptr() as usize;
    let before = BATCH_AT.with(|b| b.replace(at));
    motion_probe::record_step(took.as_secs_f32() * 1e6);
    motion_probe::count(|c| {
        c.motion_frames += 1;
        c.batch_bytes += size_of_val::<[MotionFrame]>(batch.frames()) as u64;
        c.buffer_reallocs += u64::from(before != at);
    });
}

define_class!(
    /// `CADisplayLink` target of the acceptance probe.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionMotionProbe"]
    struct ScionMotionProbe;

    unsafe impl NSObjectProtocol for ScionMotionProbe {}

    impl ScionMotionProbe {
        #[unsafe(method(tick:))]
        fn tick(&self, link: &CADisplayLink) {
            scion_core::crash::guard_mut("motion_probe", || (), || tick(link, MainThreadMarker::from(self)));
        }
    }
);

/// Starts the probe if the app installed a driver.
pub(super) fn start(mtm: MainThreadMarker) {
    if !motion_probe::installed() {
        return;
    }
    // SAFETY: `NSObject::init` on a freshly allocated object without ivars.
    let probe: Retained<ScionMotionProbe> = unsafe { msg_send![mtm.alloc::<ScionMotionProbe>(), init] };
    // SAFETY: every Objective-C object is a valid `AnyObject`; the link retains its target, which
    // implements `tick:`.
    let link = unsafe {
        let target: &AnyObject = &*(Retained::as_ptr(&probe).cast::<AnyObject>());
        CADisplayLink::displayLinkWithTarget_selector(target, sel!(tick:))
    };
    link.setPreferredFrameRateRange(CAFrameRateRange { minimum: 60.0, maximum: 120.0, preferred: 120.0 });
    // SAFETY: attaching to the main run loop on the main thread with a static mode constant. The
    // run loop retains the link for the life of the process.
    unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
}

fn tick(link: &CADisplayLink, mtm: MainThreadMarker) {
    if !LAUNCHED.with(|l| l.replace(true)) {
        motion_probe::set_environment(environment(mtm));
    }
    let commands = APP_STATE.with(|cell| cell.read(|state| {
        let snapshot = Snapshot {
            now_s: link.timestamp(),
            budget_ms: ((link.targetTimestamp() - link.timestamp()) * 1000.0) as f32,
            nodes: motion_probe::read_nodes(&state.motion_engine, |node| state.mounter.view_for(node).map(read_view)),
            ghosts: state
                .mounter
                .ghost_views()
                .chain(state.exits.roots().filter_map(|root| state.mounter.view_for(root)))
                .map(read_view)
                .collect(),
            // A view the pool no longer knows about counts as mounted, so a leak shows.
            mounted_views: state.mounter.mounted_view_count().saturating_sub(state.exits.view_count()),
            active_tracks: state.motion_engine.active_tracks(),
            engine_idle: state.motion_engine.is_idle(),
            loop_running: state._display_link.as_ref().is_some_and(|link| !link.isPaused()),
            memory_bytes: Some(crate::footprint::phys_footprint_bytes()),
            cpu_ms: cpu_ms(),
            scripted_lifecycle: false,
        };
        if motion_probe::details_wanted() {
            #[allow(deprecated, reason = "the only screen an acceptance run is on; there may be no window yet")]
            let screen = UIScreen::mainScreen(mtm);
            motion_probe::set_details(Details {
                viewport: state.runtime.viewport(),
                scale: screen.scale() as f32,
                views: motion_probe::watched()
                    .into_iter()
                    .filter_map(|node| {
                        let view = state.mounter.view_for(node)?;
                        Some((node, ViewDetail { text: state.mounter.text_detail(node), ..read_detail(view) }))
                    })
                    .collect(),
            });
        }
        state.runtime.enter(|| motion_probe::tick(&snapshot))
    }));
    // Busy (a flush holds the state) or not booted: no tick this frame.
    for command in commands.ok().flatten().into_iter().flatten() {
        carry_out(command, mtm);
    }
}

fn carry_out(command: Command, mtm: MainThreadMarker) {
    match command {
        Command::Pan(s) => push_pan_sample(gestures::PanSample {
            node: node_id_to_u64(s.node),
            phase: match s.phase {
                PanPhase::Began => gestures::PanPhase::Began,
                PanPhase::Changed => gestures::PanPhase::Changed,
                PanPhase::Ended => gestures::PanPhase::Ended,
                PanPhase::Cancelled => gestures::PanPhase::Cancelled,
            },
            tx: s.tx,
            ty: s.ty,
            vx: s.vx,
            vy: s.vy,
        }),
        Command::Scroll { node, x, y } => {
            push_scroll_sample(gestures::ScrollSample { node: node_id_to_u64(node), x, y });
        }
        Command::StopChannel(node, channel) => {
            with_state(|state| {
                state.motion_engine.stop_channel(node, channel);
            });
        }
        Command::ReduceMotion(on) => {
            handle_reduce_motion_change(on.unwrap_or_else(|| UIAccessibilityIsReduceMotionEnabled()));
        }
        Command::Viewport(size) => {
            VIEWPORT.with(|v| v.set(size));
            handle_view_controller_viewport_change(mtm, None);
        }
        Command::Flush => {
            with_state(|state| state.flush_all(false));
        }
        Command::Line(line) => report(&line),
    }
}

/// Writes a report line to stderr, which `devicectl … --console` attaches to (NSLog would cut a
/// long line short), and to `tmp/scion-accept.log` in the app's container. A console that detaches
/// closes stderr, so a failed write must not end the run as `eprintln!` would.
fn report(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
    let path = std::env::temp_dir().join("scion-accept.log");
    let first = !REPORTED.with(|r| r.replace(true));
    let file = std::fs::OpenOptions::new().create(true).write(true).truncate(first).append(!first).open(path);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{line}");
    }
}

/// Where `view` is in its window, and what of it a person can see. The text is the mounter's to read.
fn read_detail(view: &UIView) -> ViewDetail {
    let in_window = |view: &UIView| view.convertRect_toView(view.bounds(), None);
    let window = shown_rect(in_window(view));
    let mut seen = Some(window);
    let mut cursor = view.window().is_some().then(|| view.retain());
    if cursor.is_none() {
        seen = None;
    }
    while let Some(current) = cursor {
        let parent = current.superview();
        if current.isHidden() || current.alpha() < 0.01 {
            seen = None;
        } else if current.clipsToBounds() || parent.is_none() {
            seen = seen.and_then(|seen| overlap(seen, shown_rect(in_window(&current))));
        }
        cursor = parent;
    }
    // A platform view's container holds the native view it was given.
    let held = view.subviews().firstObject();
    let scroll = view.downcast_ref().or_else(|| held.as_deref()?.downcast_ref::<UIScrollView>());
    ViewDetail {
        window,
        seen,
        scroll: scroll.map(|scroll| {
            let (at, content) = (scroll.contentOffset(), scroll.contentSize());
            ScrollDetail {
                x: at.x as f32,
                y: at.y as f32,
                content_width: content.width as f32,
                content_height: content.height as f32,
            }
        }),
        text: None,
    }
}

fn shown_rect(rect: CGRect) -> ShownRect {
    ShownRect {
        x: rect.origin.x as f32,
        y: rect.origin.y as f32,
        width: rect.size.width as f32,
        height: rect.size.height as f32,
    }
}

fn overlap(a: ShownRect, b: ShownRect) -> Option<ShownRect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let width = (a.x + a.width).min(b.x + b.width) - x;
    let height = (a.y + a.height).min(b.y + b.height) - y;
    (width > 0.0 && height > 0.0).then_some(ShownRect { x, y, width, height })
}

fn read_view(view: &UIView) -> ViewReadback {
    let (bounds, center, shown) = (view.bounds(), view.center(), view.frame());
    let (width, height) = (bounds.size.width, bounds.size.height);
    let layer = view.layer();
    // The model values are what was asked for. If Core Animation animates the layer itself, the
    // screen shows something else, which only the presentation layer knows.
    // SAFETY: `presentationLayer` is only read, on the main thread.
    let animated = if layer.animationKeys().is_some_and(|keys| keys.count() > 0) {
        unsafe { layer.presentationLayer() }
    } else {
        None
    };
    let (t, opacity) = match &animated {
        Some(layer) => (layer.affineTransform(), layer.opacity()),
        None => (view.transform(), view.alpha() as f32),
    };
    let shown = animated.map_or(shown, |layer| layer.frame());
    ViewReadback {
        opacity,
        shown: shown_rect(shown),
        ..ViewReadback::at(
            (center.x - width / 2.0) as f32,
            (center.y - height / 2.0) as f32,
            width as f32,
            height as f32,
        )
        .with_affine([t.a, t.b, t.c, t.d, t.tx, t.ty])
    }
}

fn environment(mtm: MainThreadMarker) -> Environment {
    Environment {
        platform: "ios",
        device: format!("iOS {}, {}", UIDevice::currentDevice(mtm).systemVersion(), machine().unwrap_or_default()),
        startup_ms: startup_ms(),
        startup_method: "kernel process start (KERN_PROC p_starttime) to the first display link callback after mounting; includes prewarming if iOS prewarmed the app",
        reduce_motion: UIAccessibilityIsReduceMotionEnabled(),
        methods: METHODS.to_vec(),
    }
}

fn cpu_ms() -> Option<f64> {
    let used = crate::footprint::cpu_time_us();
    (used > 0).then(|| used as f64 / 1000.0)
}

/// Milliseconds since the kernel started this process.
fn startup_ms() -> Option<f64> {
    const CTL_KERN: i32 = 1;
    const KERN_PROC: i32 = 14;
    const KERN_PROC_PID: i32 = 1;
    unsafe extern "C" {
        fn sysctl(name: *mut i32, names: u32, old: *mut u8, old_len: *mut usize, new: *const u8, new_len: usize) -> i32;
    }
    let mut name = [CTL_KERN, KERN_PROC, KERN_PROC_PID, std::process::id().cast_signed()];
    // `kinfo_proc` is 648 bytes and starts with `p_starttime`: i64 seconds, i32 microseconds.
    let mut info = [0_i64; 128];
    let mut len = size_of_val(&info);
    // SAFETY: `name` holds four integers and `info` is `len` writable bytes.
    let ok = unsafe { sysctl(name.as_mut_ptr(), 4, info.as_mut_ptr().cast(), &mut len, std::ptr::null(), 0) } == 0;
    if !ok || len < 16 || info[0] == 0 {
        return None;
    }
    let started_ms = info[0] as f64 * 1000.0 + f64::from(info[1] as i32) / 1000.0;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(now.as_secs_f64() * 1000.0 - started_ms)
}

/// The hardware model, such as `iPhone11,8`.
fn machine() -> Option<String> {
    unsafe extern "C" {
        fn sysctlbyname(name: *const i8, old: *mut u8, old_len: *mut usize, new: *const u8, new_len: usize) -> i32;
    }
    let mut buffer = [0_u8; 64];
    let mut len = buffer.len();
    // SAFETY: the name is NUL-terminated and `buffer` is `len` writable bytes.
    let ok = unsafe { sysctlbyname(c"hw.machine".as_ptr(), buffer.as_mut_ptr(), &mut len, std::ptr::null(), 0) } == 0;
    ok.then(|| String::from_utf8_lossy(&buffer[..len.saturating_sub(1)]).into_owned())
}
