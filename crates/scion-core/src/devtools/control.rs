//! App-side controls: HUD / inspect flags, node selection, the UI-thread pump and op streaming.

use super::frame::{note_password_fields, noted, op_kind};
use super::ring::RING_FRAMES;
use super::sample::JANK_FACTOR;
use super::server::{Command, has_clients, post, serve};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::PoisonError;

use super::{inspect, json, server};
use crate::id::NodeId;
use crate::mutation::{MutationOp, WIRE_VERSION};
use crate::runtime::Runtime;

static OVERLAY: AtomicBool = AtomicBool::new(false);
static INSPECT_MODE: AtomicBool = AtomicBool::new(false);
static STREAM_OPS: AtomicBool = AtomicBool::new(false);
/// Selected node (protocol id), `0` for none.
static SELECTED: AtomicU64 = AtomicU64::new(0);
static WASM_MEMORY: AtomicU64 = AtomicU64::new(0);
static WASM_FUEL: AtomicU64 = AtomicU64::new(0);

/// Whether the in-app perf HUD should be visible.
#[must_use]
pub fn overlay_visible() -> bool {
    OVERLAY.load(Ordering::Relaxed)
}

/// Shows or hides the in-app perf HUD (`ScionPerfOverlay`).
pub fn set_overlay_visible(visible: bool) {
    OVERLAY.store(visible, Ordering::Relaxed);
}

/// Flips the HUD (shake gesture, three-finger tap).
pub fn toggle_overlay() {
    OVERLAY.fetch_xor(true, Ordering::Relaxed);
}

/// Whether taps select nodes for inspection instead of reaching the app.
#[must_use]
pub fn inspect_mode() -> bool {
    INSPECT_MODE.load(Ordering::Relaxed)
}

/// Turns tap-to-inspect on or off.
pub fn set_inspect_mode(on: bool) {
    INSPECT_MODE.store(on, Ordering::Relaxed);
}

/// The node selected in the inspector.
#[must_use]
pub fn selected_node() -> Option<NodeId> {
    match SELECTED.load(Ordering::Relaxed) {
        0 => None,
        key => Some(inspect::node_from_key(key)),
    }
}

/// Selects `node` (tap-to-inspect or the `DevTools` tree), pushing its detail to clients.
pub fn select_node(rt: &Runtime, node: NodeId, native_class: &str) {
    SELECTED.store(inspect::node_key(node), Ordering::Relaxed);
    if let Some(detail) = inspect::node_json(rt, node, native_class) {
        post(detail);
    }
}

/// Records `wasmi` guest linear memory and fuel use (OTA sessions).
pub fn record_wasm(memory_bytes: u64, fuel_used: u64) {
    WASM_MEMORY.store(memory_bytes, Ordering::Relaxed);
    WASM_FUEL.store(fuel_used, Ordering::Relaxed);
}

pub(super) fn wasm_json() -> String {
    match WASM_MEMORY.load(Ordering::Relaxed) {
        0 => "null".to_string(),
        memory => format!("{{\"memory\":{memory},\"fuel\":{}}}", WASM_FUEL.load(Ordering::Relaxed)),
    }
}

pub(super) fn hello_json() -> String {
    format!(
        "{{\"type\":\"hello\",\"protocol\":1,\"wire_version\":{WIRE_VERSION},\"os\":{},\"pid\":{},\"ring_frames\":{RING_FRAMES},\"jank_factor\":{JANK_FACTOR},\"hot_reload\":{},\"hot_protocol\":{},\"startup_us\":{}}}",
        json::string(std::env::consts::OS),
        std::process::id(),
        server::hot_reload_supported(),
        crate::hot::protocol::VERSION,
        (super::frame::startup_ms() * 1000.0).round() as u64
    )
}

pub(super) fn apply_flag_command(command: &Command) {
    match *command {
        Command::InspectMode(on) => set_inspect_mode(on),
        Command::Overlay(on) => set_overlay_visible(on),
        Command::StreamOps(on) => STREAM_OPS.store(on, Ordering::Relaxed),
        Command::ToggleOverlay => toggle_overlay(),
        Command::Snapshot | Command::Inspect(_) => {}
    }
}

/// Starts the `DevTools` server unless `SCION_DEVTOOLS=0`, and shows the HUD when
/// `SCION_PERF_OVERLAY=1` (`scion.toml` `[dev] perf_overlay = true` sets it). Called by the
/// platform mounters at launch.
pub fn launch() {
    if std::env::var("SCION_PERF_OVERLAY").is_ok_and(|v| v == "1" || v == "true") {
        set_overlay_visible(true);
    }
    if std::env::var("SCION_DEVTOOLS").is_ok_and(|v| v == "0") {
        return;
    }
    let _ = serve();
}

/// UI-thread pump, once per frame: answers queued commands that need the arena and streams the
/// frame's op batch when asked. `native_class` names the platform view backing a node.
pub fn pump(rt: &Runtime, native_class: &dyn Fn(NodeId) -> String) {
    let commands: Vec<Command> = match server::SHARED.commands.try_lock() {
        Ok(mut queue) => queue.drain(..).collect(),
        Err(_) => return,
    };
    for command in commands {
        match command {
            Command::Snapshot => post(inspect::tree_json(rt, 5_000)),
            Command::Inspect(key) => {
                let node = inspect::node_from_key(key);
                select_node(rt, node, &native_class(node));
            }
            Command::InspectMode(false) => {
                SELECTED.store(0, Ordering::Relaxed);
            }
            _ => {}
        }
    }
}

/// Streams `ops` (one frame's batch) when a client asked for op streaming.
pub fn stream_ops(frame_hint: u64, ops: &[MutationOp]) {
    if !STREAM_OPS.load(Ordering::Relaxed) || !has_clients() || ops.is_empty() {
        return;
    }
    note_password_fields(ops);
    let mut histogram: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    for op in ops {
        *histogram.entry(op_kind(op)).or_default() += 1;
    }
    let pairs: Vec<String> = histogram.iter().map(|(k, n)| format!("[{},{n}]", json::string(k))).collect();
    let head: Vec<String> = ops.iter().take(40).map(|op| json::string(&format!("{:?}", noted(op)))).collect();
    post(format!(
        "{{\"type\":\"ops\",\"frame\":{frame_hint},\"wire_version\":{WIRE_VERSION},\"count\":{},\"histogram\":[{}],\"head\":[{}]}}",
        ops.len(), pairs.join(","), head.join(",")
    ));
}

/// Clears queued commands (tests).
#[doc(hidden)]
pub fn reset_commands() {
    server::SHARED.commands.lock().unwrap_or_else(PoisonError::into_inner).clear();
}
