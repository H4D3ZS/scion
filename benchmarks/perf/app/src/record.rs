//! Raw capture on a device or an emulator: every frame of the measured window, printed after it.
//!
//! Nothing is summarized here. Percentiles, missed frames and spread are computed by `perf.py` from the
//! raw rows, so a mistake in the arithmetic can be corrected without the phone.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use scion_core::devtools::{self, FRAMES, FrameSample};
use serde_json::{Value, json};

use crate::evidence;
use crate::spec::Spec;

/// Prefix of every line, so a collector can find them in a device log.
pub const PREFIX: &str = "SCION_PERF ";
/// Seconds that are thrown away: mounting, font loading and the first garbage collections.
pub const WARMUP: Duration = Duration::from_secs(3);
/// How long to wait for the frame that ends the window.
const LONGEST_STALL: Duration = Duration::from_secs(5);
/// Longest line. Apple's log cuts a message at 1,024 bytes.
const MAX_LINE: usize = 900;

/// Names of the columns of a raw row.
pub const COLUMNS: [&str; 18] = [
    "frame", "vsync_us", "budget_us", "interval_us", "state_us", "layout_us", "encode_us", "mount_us", "motion_us",
    "ops", "views", "heap_bytes", "hw_total_us", "hw_layout_us", "hw_draw_us", "hw_sync_us", "input_us", "cpu_permille",
];

/// CPU microseconds of the UI thread between two of its frames, over the window. The OS clock counts this
/// thread alone, so it leaves out the render thread and any time spent waiting for a core.
static UI_CPU: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static MEASURING: AtomicBool = AtomicBool::new(false);

/// CPU time this thread has used, in nanoseconds.
#[must_use]
pub fn thread_cpu_ns() -> u64 {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64
}

/// Called on the UI thread once a frame.
pub fn ui_frame() {
    thread_local! {
        static LAST: Cell<Option<u64>> = const { Cell::new(None) };
    }
    if !MEASURING.load(Ordering::Relaxed) {
        LAST.set(None);
        return;
    }
    let now = thread_cpu_ns();
    if let Some(last) = LAST.replace(Some(now))
        && let Ok(mut used) = UI_CPU.lock()
    {
        used.push(((now - last) / 1_000) as u32);
    }
}

/// Nanoseconds the main thread has run and has waited for a core, where the kernel says.
fn schedstat() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/self/schedstat").ok()?;
    let mut fields = text.split_whitespace().map(|f| f.parse().ok());
    Some((fields.next()??, fields.next()??))
}

/// Prints `items` in as many lines of `event` as they need.
fn say_all(event: &str, items: impl Iterator<Item = String>) {
    let send = |chunk: &str| {
        devtools::emit_bench_line(&format!("{PREFIX}{{\"event\":\"{event}\",\"rows\":[{chunk}]}}"));
        // Android drops lines from a process that floods the log.
        std::thread::sleep(Duration::from_millis(4));
    };
    let mut chunk = String::new();
    for text in items {
        if chunk.len() + text.len() + 40 > MAX_LINE {
            send(&chunk);
            chunk.clear();
        }
        if !chunk.is_empty() {
            chunk.push(',');
        }
        chunk.push_str(&text);
    }
    if !chunk.is_empty() {
        send(&chunk);
    }
}

fn row(s: &FrameSample) -> Value {
    json!([
        s.frame, s.timestamp_us, s.budget_us, s.actual_dt_us, s.rust_state_us, s.taffy_layout_us, s.wire_encode_us,
        s.native_mount_us, s.motion_step_us, s.mutation_ops, s.native_views, s.rss_bytes, s.hw_total_us, s.hw_layout_us,
        s.hw_draw_us, s.hw_sync_us, s.input_latency_us, s.cpu_permille
    ])
}

fn say(value: &Value) {
    devtools::emit_bench_line(&format!("{PREFIX}{value}"));
}

/// The first line of a run: what ran, on what.
#[must_use]
pub fn header(spec: &Spec) -> Value {
    let (class, facts) = evidence::collect();
    json!({
        "event": "start",
        "evidence": class.name(),
        "facts": facts,
        "source": crate::SOURCE,
        "workload": spec.workload.name(),
        "arm": spec.arm.name(),
        "optimized": !cfg!(debug_assertions),
        "warmup_s": WARMUP.as_secs(),
        "seconds": spec.seconds,
        "columns": COLUMNS,
        "native": crate::workloads::supported(spec),
    })
}

/// Starts the capture, once per process: a workload that rebuilds the app comes through here again.
pub fn start(spec: Spec) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let head = header(&spec);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        say(&head);
        std::thread::sleep(WARMUP - Duration::from_millis(500));
        // The runner resets the OS counters on this line, so its window is this one.
        say(&json!({ "event": "begin" }));
        MEASURING.store(true, Ordering::Relaxed);
        let (first, before) = (FRAMES.latest_frame(), schedstat());
        let (mut last, mut frames) = (first, Vec::with_capacity(4096));
        let end = Instant::now() + Duration::from_secs_f64(spec.seconds);
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
            // The ring holds 300 frames, which is 1.8 s at 165 Hz.
            std::thread::sleep(left.min(Duration::from_millis(500)));
            let fresh = FRAMES.since(last);
            last = fresh.last().map_or(last, |s| s.frame);
            frames.extend(fresh);
        }
        // A stall that is under way now has no frame yet. Take the one that ends it, or the slowest
        // frame of a slow run would be the one that is missing.
        let patience = Instant::now() + LONGEST_STALL;
        while Instant::now() < patience {
            if let Some(closing) = FRAMES.since(last).first() {
                last = closing.frame;
                frames.push(*closing);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let after = schedstat();
        MEASURING.store(false, Ordering::Relaxed);
        say(&json!({ "event": "end" }));
        // The runner reads the OS counters now, before the printing below disturbs them.
        std::thread::sleep(Duration::from_secs(2));
        say_all("rows", frames.iter().map(|sample| row(sample).to_string()));
        let ui = UI_CPU.lock().map(|used| used.clone()).unwrap_or_default();
        say_all("ui_cpu_us", ui.iter().map(u32::to_string));
        say(&json!({
            "event": "done",
            "count": frames.len(),
            "first": first + 1,
            "last": last,
            "startup_ms": devtools::startup_ms(),
            "ui_count": ui.len(),
            "ui_waited_ms": before.zip(after).map(|(b, a)| (a.1 - b.1) as f64 / 1e6),
            "refused": scion_core::native::refused().into_iter().map(|(tag, why)| json!([tag, why])).collect::<Vec<_>>(),
        }));
    });
}
