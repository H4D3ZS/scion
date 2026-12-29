//! The browser side of [`scion_core::motion_probe`]: JSON in from the loader, commands out.

use scion_core::motion_probe::{
    self, Command, Counters, Details, Environment, NodeState, ScrollDetail, ShownRect, Snapshot, TextDetail, ViewDetail,
    ViewReadback,
};
use scion_core::{NodeId, PanPhase, node_id_to_i32_pair};
use serde_json::{Value, json};

use super::{GUEST_STATE, alloc_and_write, log_to_host, read_linear_slice};

/// How the loader measures each number.
const METHODS: [&str; 6] = [
    "interval: requestAnimationFrame timestamps, which are per displayed frame",
    "budget: median of the last 120 intervals, since a browser does not expose the refresh rate",
    "step_apply: performance.now() from the engine step to the last style write; no browser layout or paint",
    "memory: size of the guest's linear memory; it never shrinks and excludes the DOM and the JS heap",
    "cpu: not available to a page",
    "buffer_reallocs: times the guest's linear memory grew",
];

fn key(node: NodeId) -> String {
    let (hi, lo) = node_id_to_i32_pair(node);
    ((u64::from(hi.cast_unsigned()) << 32) | u64::from(lo.cast_unsigned())).to_string()
}

fn float(v: &Value) -> f32 {
    v.as_f64().unwrap_or(f64::NAN) as f32
}

/// `[x, y, width, height, a, b, c, d, tx, ty, opacity, shown x, shown y, shown width, shown height]`
fn readback(v: &Value) -> Option<ViewReadback> {
    let n = v.as_array().filter(|n| n.len() == 15)?;
    let matrix = [4, 5, 6, 7, 8, 9].map(|i| n[i].as_f64().unwrap_or(f64::NAN));
    Some(ViewReadback {
        opacity: float(&n[10]),
        shown: ShownRect { x: float(&n[11]), y: float(&n[12]), width: float(&n[13]), height: float(&n[14]) },
        ..ViewReadback::at(float(&n[0]), float(&n[1]), float(&n[2]), float(&n[3])).with_affine(matrix)
    })
}

fn rect(v: &Value) -> Option<ShownRect> {
    let n = v.as_array().filter(|n| n.len() == 4)?;
    Some(ShownRect { x: float(&n[0]), y: float(&n[1]), width: float(&n[2]), height: float(&n[3]) })
}

fn detail(v: &Value) -> Option<ViewDetail> {
    let part = |name: &str| rect(&v[name]);
    Some(ViewDetail {
        window: part("window")?,
        seen: part("seen"),
        scroll: part("scroll").map(|r| ScrollDetail { x: r.x, y: r.y, content_width: r.width, content_height: r.height }),
        text: v["text"].as_array().filter(|n| n.len() == 3).map(|n| TextDetail {
            font_size: float(&n[0]),
            needed_width: float(&n[1]),
            needed_height: float(&n[2]),
        }),
    })
}

/// Whether the app asked for the details that go into the next tick.
#[unsafe(no_mangle)]
pub extern "C" fn scion_probe_wants_details() -> u32 {
    u32::from(motion_probe::details_wanted())
}

/// The nodes to read back and every node in the tree, as JSON; empty when no app installed a
/// driver, which tells the loader not to start its probe.
#[unsafe(no_mangle)]
pub extern "C" fn scion_probe_nodes() -> u64 {
    if !motion_probe::installed() {
        return 0;
    }
    GUEST_STATE.with(|slot| {
        let guard = slot.borrow();
        let Some(guest) = guard.as_ref() else { return 0 };
        let watch: Vec<String> = motion_probe::watched().into_iter().map(key).collect();
        let live: Vec<String> = guest.runtime().nodes().map(|(id, _)| key(id)).collect();
        alloc_and_write(json!({ "watch": watch, "live": live }).to_string().as_bytes())
    })
}

/// Records the launch facts before the first tick.
#[unsafe(no_mangle)]
pub extern "C" fn scion_probe_environment(ptr: u32, len: u32) {
    let Ok(facts) = serde_json::from_slice::<Value>(&read_linear_slice(ptr, len)) else {
        log_to_host(3, "scion_probe_environment: not JSON");
        return;
    };
    motion_probe::set_environment(Environment {
        platform: "web",
        device: facts["device"].as_str().unwrap_or_default().to_string(),
        startup_ms: facts["startup_ms"].as_f64(),
        startup_method: "navigation start (performance.timeOrigin) to the first frame callback after mounting",
        reduce_motion: facts["reduce_motion"].as_bool().unwrap_or_default(),
        methods: METHODS.to_vec(),
    });
}

/// Hands one displayed frame to the app and returns the commands the loader must carry out.
#[unsafe(no_mangle)]
pub extern "C" fn scion_probe_tick(ptr: u32, len: u32) -> u64 {
    let Ok(frame) = serde_json::from_slice::<Value>(&read_linear_slice(ptr, len)) else {
        log_to_host(3, "scion_probe_tick: not JSON");
        return 0;
    };
    let total = |name: &str| frame[name].as_u64().unwrap_or_default();
    motion_probe::count(|c| {
        *c = Counters {
            loop_frames: total("loop_frames"),
            motion_frames: total("motion_frames"),
            batch_bytes: total("batch_bytes"),
            buffer_reallocs: total("grown"),
            jni_calls: 0,
        };
    });
    for step in frame["steps_us"].as_array().into_iter().flatten() {
        motion_probe::record_step(float(step));
    }
    GUEST_STATE.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(guest) = guard.as_mut() else { return 0 };
        let idle = guest.motion_is_idle();
        let engine = guest.motion_host_mut().engine();
        let active_tracks = engine.active_tracks();
        let nodes = motion_probe::watched()
            .into_iter()
            .map(|node| NodeState { node, view: readback(&frame["views"][key(node)]), engine: engine.pose(node).copied() })
            .collect();
        let snapshot = Snapshot {
            now_s: frame["now_s"].as_f64().unwrap_or_default(),
            budget_ms: float(&frame["budget_ms"]),
            nodes,
            ghosts: frame["ghosts"].as_array().into_iter().flatten().filter_map(readback).collect(),
            mounted_views: total("mounted") as usize,
            active_tracks,
            engine_idle: idle,
            loop_running: frame["loop_running"].as_bool().unwrap_or_default(),
            memory_bytes: frame["memory_bytes"].as_u64(),
            cpu_ms: None,
            scripted_lifecycle: frame["scripted_lifecycle"].as_bool().unwrap_or_default(),
        };
        if let Some(details) = frame["details"].as_object() {
            motion_probe::set_details(Details {
                viewport: guest.runtime().viewport(),
                scale: float(&details["scale"]),
                views: motion_probe::watched()
                    .into_iter()
                    .filter_map(|node| Some((node, detail(&details["views"][key(node)])?)))
                    .collect(),
            });
        }
        let mut out = Vec::new();
        for command in guest.runtime().enter(|| motion_probe::tick(&snapshot)) {
            out.push(match command {
                Command::Pan(s) => {
                    let (hi, lo) = node_id_to_i32_pair(s.node);
                    let phase = match s.phase {
                        PanPhase::Began => 0,
                        PanPhase::Changed => 1,
                        PanPhase::Ended => 2,
                    };
                    json!({ "do": "pan", "sample": { "hi": hi, "lo": lo, "phase": phase, "tx": s.tx, "ty": s.ty, "vx": s.vx, "vy": s.vy } })
                }
                Command::Scroll { node, x, y } => {
                    let (hi, lo) = node_id_to_i32_pair(node);
                    json!({ "do": "scroll", "sample": { "hi": hi, "lo": lo, "x": x, "y": y } })
                }
                // The engine lives here, so there is nothing for the loader to do.
                Command::StopChannel(node, channel) => {
                    guest.motion_host_mut().engine_mut().stop_channel(node, channel);
                    continue;
                }
                Command::ReduceMotion(on) => json!({ "do": "reduce", "on": on }),
                Command::Viewport(size) => json!({ "do": "viewport", "size": size }),
                Command::Flush => json!({ "do": "flush" }),
                Command::Line(text) => json!({ "do": "line", "text": text }),
            });
        }
        alloc_and_write(Value::Array(out).to_string().as_bytes())
    })
}

/// Flushes the reactive graph and returns the encoded diff, like the end of an event handler.
#[unsafe(no_mangle)]
pub extern "C" fn scion_probe_flush() -> u64 {
    GUEST_STATE.with(|slot| match slot.borrow_mut().as_mut() {
        Some(guest) => alloc_and_write(&guest.flush(&mut super::HostImportMeasurer)),
        None => 0,
    })
}
