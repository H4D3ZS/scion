//! The Rust half of a frame, timed in a desktop process.
//!
//! There is no display here, no native view and no real text measurement, so nothing below is a frame
//! time. The rows have their own names (`cpu_ns`, never `interval_us`) and no refresh rate, and `perf.py`
//! refuses a host report that has either.
//!
//! This asks what work costs, so it reads the thread's CPU clock (`cpu_ns`), which another process cannot
//! slow down, and keeps wall time (`wall_ns`) beside it. A frame on a screen is the other way round: see
//! "Two clocks" in `../README.md`, and do not make the two agree.

use std::time::Instant;

use scion_android::pack::flush_frame_batch_with_motion;
use scion_android::{AndroidFramePacker, StringInterner};
use scion_core::{EventKind, EventPayload, MotionClock, MotionEngine, MotionRequest, MutationOp, Runtime, Viewport, devtools, native};
use scion_layout::motion::MotionKind;
use scion_layout::{LayoutEngine, MockTextMeasurer};
use serde_json::{Value, json};

use crate::evidence;
use crate::record::thread_cpu_ns;
use crate::spec::Spec;

/// Columns of a host row. iOS applies ops without packing them, so it has the first five.
pub const COLUMNS: [&str; 9] =
    ["step", "cpu_ns", "wall_ns", "motion_ns", "ops", "wire_bytes", "state_us", "layout_us", "encode_us"];

/// The host whose list of native components a run answers with, and whose Rust half of a frame it times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// `scion-android`: flush, lay out, and pack for the wire.
    Android,
    /// `scion-ios`: flush and lay out.
    Ios,
}

/// The state either host keeps between frames.
struct Host {
    profile: Profile,
    layout: LayoutEngine,
    measurer: MockTextMeasurer,
    packer: AndroidFramePacker,
    strings: StringInterner,
    wire: Vec<u8>,
}

impl Host {
    /// One frame's flush, as the host does it. Returns the number of ops.
    fn flush(&mut self, rt: &mut Runtime, engine: &mut MotionEngine) -> usize {
        self.wire.clear();
        match self.profile {
            Profile::Android => {
                let mut events = scion_android::EventQueue::default();
                let batch = flush_frame_batch_with_motion(
                    rt, &mut self.layout, &mut self.measurer, &mut events, &mut self.packer, Some(&mut *engine),
                );
                for id in self.packer.take_destroyed() {
                    engine.stop_node(id);
                }
                if !batch.is_empty() {
                    let ids = self.strings.encode_table(&batch.strings);
                    scion_android::wire::encode_frame(&batch, &ids, &mut self.wire);
                }
                0
            }
            Profile::Ios => {
                let mut events = scion_ios::EventQueue::default();
                let ops = scion_ios::flush_frame_cycle(rt, &mut self.layout, &mut self.measurer, &mut events);
                for op in &ops {
                    if let MutationOp::DestroyView { id } = op {
                        engine.stop_node(*id);
                    }
                }
                // What the mounter would hand to Core Animation.
                let _ = scion_layout::motion::drain();
                ops.len()
            }
        }
    }
}

/// Runs `spec` for `steps` steps of `1 / rate` seconds and returns its report.
#[must_use]
pub fn run(spec: Spec, profile: Profile, steps: usize, rate: f64) -> Value {
    match profile {
        Profile::Android => native::declare(&scion_android::native::declared()),
        Profile::Ios => native::declare(&scion_ios::native::DECLARED),
    }
    // Components build what they build on a phone, where a motion player exists.
    scion_layout::motion::set_played(true);
    let viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 3.0, ..Viewport::default() };
    let fresh = || {
        let mut rt = Runtime::with_viewport(viewport);
        spec.workload.mount(&mut rt, spec.arm);
        rt
    };
    let mut host = Host {
        profile,
        layout: LayoutEngine::new(),
        measurer: MockTextMeasurer::new(),
        packer: AndroidFramePacker::new(),
        strings: StringInterner::new(),
        wire: Vec::new(),
    };
    let (mut engine, mut clock) = (MotionEngine::new(), MotionClock::new());

    let _ = crate::workloads::photos();
    let (mounting, mounting_cpu) = (Instant::now(), thread_cpu_ns());
    let mut rt = fresh();
    let mount_ops = host.flush(&mut rt, &mut engine);
    let (mount_cpu, mount_wall) = (thread_cpu_ns() - mounting_cpu, mounting.elapsed().as_nanos() as u64);
    // Android's flush counts its own ops, for the telemetry; this empties that counter too.
    let counted = devtools::commit_vsync(0, 0, 0, 0).mutation_ops as usize;
    let mut mount = json!({
        "cpu_ns": mount_cpu,
        "wall_ns": mount_wall,
        "ops": mount_ops + counted,
        "nodes": rt.node_count(),
    });
    if profile == Profile::Android {
        mount["wire_bytes"] = json!(host.wire.len());
    }

    let mut time = scion_core::display::FrameClock::new();
    let _ = time.advance(0);
    let mut rows = Vec::with_capacity(steps);
    for step in 1..=steps {
        let seconds = step as f64 / rate;
        let (start, start_cpu) = (Instant::now(), thread_cpu_ns());
        if scion_layout::lifecycle::take_rebuild_request() {
            let mut next = fresh();
            if next.adopt_mounted_from(&rt) {
                scion_layout::motion::retain_restyles();
            } else {
                host.layout = LayoutEngine::new();
            }
            rt = next;
        }
        rt.advance_clock(time.advance((seconds * 1e9) as u64));
        // Stands in for the scroll view: a programmatic scroll comes back as a scroll event.
        for command in scion_layout::motion::drain() {
            let MotionKind::ScrollTo { y, .. } = command.kind else {
                scion_layout::motion::enqueue(command);
                continue;
            };
            if let Some(&handler) = rt.get_node(command.node).and_then(|n| n.event_handlers.get(&EventKind::Scroll)) {
                rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y });
            }
        }
        let ops = host.flush(&mut rt, &mut engine);
        let stepping = Instant::now();
        for request in scion_core::drain_requests() {
            match request {
                MotionRequest::Play(play) => engine.play(play),
                MotionRequest::Cancel(id) => engine.cancel(id),
                MotionRequest::Finish(id) => engine.finish(id),
                // Exits, layout transitions and gestures belong to a mounter's views.
                _ => {}
            }
        }
        if engine.is_idle() {
            clock.reset();
        } else {
            let dt = clock.tick(seconds);
            let _ = engine.step(dt);
        }
        let ended = rt.end_plays(engine.take_ended());
        let motion_ns = stepping.elapsed().as_nanos() as u64;
        let (cpu_ns, wall_ns) = (thread_cpu_ns() - start_cpu, start.elapsed().as_nanos() as u64);
        if ended {
            let _ = rt.flush_mutations();
        }
        // Only the stage counters are read back; the sample's interval and rate stay empty.
        let stages = devtools::commit_vsync(0, 0, 0, 0);
        let ops = ops + stages.mutation_ops as usize;
        rows.push(match profile {
            Profile::Android => json!([
                step, cpu_ns, wall_ns, motion_ns, ops, host.wire.len(), stages.rust_state_us, stages.taffy_layout_us,
                stages.wire_encode_us
            ]),
            Profile::Ios => json!([step, cpu_ns, wall_ns, motion_ns, ops]),
        });
    }
    let (class, facts) = evidence::collect();
    json!({
        "evidence": class.name(),
        "facts": facts,
        "source": crate::SOURCE,
        "workload": spec.workload.name(),
        "arm": spec.arm.name(),
        "optimized": !cfg!(debug_assertions),
        "native": crate::workloads::supported(&spec),
        "profile": if profile == Profile::Android { "android" } else { "ios" },
        "measures": "Rust state, layout, motion and (Android) packing in a desktop process; no display, no native views, mock text",
        "steps_per_second": rate,
        "columns": if profile == Profile::Android { &COLUMNS[..] } else { &COLUMNS[..5] },
        "mount": mount,
        "rows": rows,
    })
}
