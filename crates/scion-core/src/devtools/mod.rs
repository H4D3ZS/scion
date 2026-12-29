//! First-party performance telemetry and the `DevTools` bridge.
//!
//! The protocol pieces ([`FrameSample`], [`stats`], [`json`], [`ws`]) are plain functions and
//! types, always available to host tools such as `scion devtools` and `scion bench`. Everything
//! that runs inside an app (the ring, recorder, hooks, server and inspector) is compiled only
//! into debug builds or with the `devtools` feature, so release binaries carry none of it.
//!
//! - [`ring`]: lock-free ring of the last 300 [`FrameSample`]s (stage timings, op and view
//!   counts, route, memory, vsync budget vs. actual interval).
//! - [`frame`]: the UI-thread recorder mounters call ([`StageTimer`], [`record_ops`],
//!   [`commit_vsync`]), plus slow-frame drilldown capture.
//! - [`stats`]: FPS, P50 / P95 / P99 / P99.9 and green / amber / red frame health.
//! - [`server`]: the loopback WebSocket server `scion devtools` connects to.
//! - [`inspect`]: arena snapshots and tap-to-inspect node detail.

pub mod json;
pub mod sample;
pub mod stats;
pub mod ws;

#[cfg(any(debug_assertions, feature = "devtools"))]
pub mod frame;
#[cfg(any(debug_assertions, feature = "devtools"))]
pub mod inspect;
#[cfg(any(debug_assertions, feature = "devtools"))]
pub mod ring;
#[cfg(any(debug_assertions, feature = "devtools"))]
pub mod server;

pub use sample::{FrameSample, JANK_FACTOR};
pub use stats::{FrameHealth, FrameStats, percentile};

#[cfg(any(debug_assertions, feature = "devtools"))]
mod control;

#[cfg(any(debug_assertions, feature = "devtools"))]
pub use control::{
    inspect_mode, launch, overlay_visible, pump, record_wasm, reset_commands, select_node,
    selected_node, set_inspect_mode, set_overlay_visible, stream_ops, toggle_overlay,
};
#[cfg(any(debug_assertions, feature = "devtools"))]
pub use frame::{
    JankDetail, Stage, StageTimer, add_stage, commit_vsync, jank_detail, jank_frames,
    mark_first_frame, mark_process_start, note_input, note_input_at, op_kind, record_cpu, record_dirty_roots,
    record_hw_metrics, record_ops, record_span, route_name, set_route, startup_ms,
    take_input_latency_us,
};
#[cfg(any(debug_assertions, feature = "devtools"))]
pub use ring::{FRAMES, RING_FRAMES, TelemetryRing};
#[cfg(any(debug_assertions, feature = "devtools"))]
pub use server::{
    Command, DEFAULT_PORT, has_clients, hot_pending, hot_reload_supported, port, post,
    post_hot_result, serve, serve_on, set_host_waker, set_hot_reload_supported, take_hot,
    token_matches,
};

#[cfg(any(debug_assertions, feature = "devtools"))]
type BenchLogSink = Box<dyn Fn(&str) + Send + Sync>;

#[cfg(any(debug_assertions, feature = "devtools"))]
static BENCH_LOG_SINK: std::sync::Mutex<Option<BenchLogSink>> = std::sync::Mutex::new(None);

/// Registers a platform log sink (e.g. Android logcat) that mirrors `SCION_COMPARE` benchmark
/// report lines in addition to stdout.
#[cfg(any(debug_assertions, feature = "devtools"))]
pub fn set_bench_log_sink(sink: impl Fn(&str) + Send + Sync + 'static) {
    if let Ok(mut guard) = BENCH_LOG_SINK.lock() {
        *guard = Some(Box::new(sink));
    }
}

/// Emits one benchmark report line to stdout and any registered platform log sink.
#[cfg(any(debug_assertions, feature = "devtools"))]
pub fn emit_bench_line(line: &str) {
    println!("{line}");
    if let Ok(guard) = BENCH_LOG_SINK.lock()
        && let Some(sink) = guard.as_ref()
    {
        sink(line);
    }
}
