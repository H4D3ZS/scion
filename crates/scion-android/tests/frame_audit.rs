//! Audit of what one Android frame costs on the wire for the comparison scenarios
//! (`benchmarks/compare`): mutation ops, `SetFrame` records, duplicate frames for one node, and
//! the JNI calls the flush needs. Runs on the host against the same scenarios `scion bench` runs.
//!
//!     cargo test -p scion-android --test frame_audit -- --nocapture

use std::collections::HashMap;

use scion_android::{AndroidFramePacker, PackedBatch, StringInterner};
use scion_core::{EventKind, EventPayload, MutationOp, Runtime, Viewport};
use scion_layout::motion::MotionKind;
use scion_layout::{LayoutEngine, MockTextMeasurer};
use scion_ui::bench::Scenario;

const HZ: f64 = 60.0;
const FRAMES: usize = 600;

/// Per-frame wire statistics.
#[derive(Clone, Copy, Debug, Default)]
struct FrameCost {
    ops: usize,
    set_frames: usize,
    /// `SetFrame` records beyond the first for the same node in one frame.
    duplicate_set_frames: usize,
    /// `SetFrame` records that repeat the frame the node already has.
    unchanged_set_frames: usize,
    new_strings: usize,
    /// JNI calls the array protocol made: 10 fixed (arrays, regions, the call) + 2 per new
    /// string + 3 per blob.
    jni_calls_arrays: usize,
    /// JNI calls the `ByteBuffer` protocol makes: the one `applyFrame` call.
    jni_calls_wire: usize,
    wire_bytes: usize,
}

fn host_viewport() -> Viewport {
    Viewport { width: 402.0, height: 874.0, scale_factor: 3.0, ..Viewport::default() }
}

/// Mirrors `scion_cli::bench::run_host`: drives the scenario frame by frame and returns the ops of
/// every frame after the mount.
fn run(scenario: Scenario) -> Vec<Vec<MutationOp>> {
    let mut frame_clock = scion_core::display::FrameClock::new();
    let frame_ns = 1_000_000_000_f64 / HZ;
    let _ = frame_clock.advance(0);
    let _ = scion_layout::motion::drain();
    let fresh = || {
        let mut rt = Runtime::with_viewport(host_viewport());
        scenario.mount(&mut rt);
        rt
    };
    let mut rt = fresh();
    let mut layout = LayoutEngine::new();
    let mut measurer = MockTextMeasurer::new();
    let mut frames = Vec::with_capacity(FRAMES + 1);
    let mut first = rt.flush_mutations();
    first.extend(layout.compute(&mut rt, &mut measurer));
    frames.push(first);
    for frame in 1..=FRAMES {
        if scion_layout::lifecycle::take_rebuild_request() {
            let mut next = fresh();
            if next.adopt_mounted_from(&rt) {
                scion_layout::motion::retain_restyles();
            } else {
                layout = LayoutEngine::new();
            }
            rt = next;
        }
        rt.advance_clock(frame_clock.advance((frame as f64 * frame_ns) as u64));
        for command in scion_layout::motion::drain() {
            if let MotionKind::ScrollTo { y, .. } = command.kind
                && let Some(&handler) =
                    rt.get_node(command.node).and_then(|n| n.event_handlers.get(&EventKind::Scroll))
            {
                rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y });
            }
        }
        let mut ops = rt.flush_mutations();
        if rt.is_layout_dirty() || !ops.is_empty() {
            ops.extend(layout.compute(&mut rt, &mut measurer));
        }
        frames.push(ops);
    }
    frames
}

fn cost(batch: &PackedBatch, interner: &mut StringInterner, last_frames: &mut HashMap<u64, [f32; 4]>) -> FrameCost {
    let ops = scion_android::unpack_batch(batch).expect("packed batch decodes");
    let mut seen = HashMap::new();
    let mut c = FrameCost { ops: ops.len(), ..FrameCost::default() };
    for op in &ops {
        if let MutationOp::SetFrame { id, x, y, width, height, .. } = op {
            c.set_frames += 1;
            let key = scion_core::node_id_to_u64(*id);
            if *seen.entry(key).or_insert(0usize) >= 1 {
                c.duplicate_set_frames += 1;
            }
            *seen.get_mut(&key).unwrap() += 1;
            let frame = [*x, *y, *width, *height];
            if last_frames.insert(key, frame) == Some(frame) {
                c.unchanged_set_frames += 1;
            }
        }
    }
    let ids = interner.encode_table(&batch.strings);
    c.new_strings = ids.iter().filter(|id| **id >= 0).count();
    c.jni_calls_arrays = if batch.is_empty() { 0 } else { 10 + 2 * c.new_strings + 3 * batch.blobs.len() };
    c.jni_calls_wire = usize::from(!batch.is_empty());
    let mut wire = Vec::new();
    scion_android::wire::encode_frame(batch, &ids, &mut wire);
    c.wire_bytes = wire.len();
    c
}

fn audit(scenario: Scenario) -> (FrameCost, FrameCost, usize) {
    let frames = run(scenario);
    let mut packer = AndroidFramePacker::new();
    let mut interner = StringInterner::new();
    let mut last_frames = HashMap::new();
    let mut total = FrameCost::default();
    let mut worst = FrameCost::default();
    let mut busy_frames = 0usize;
    for ops in &frames[1..] {
        let batch = packer.pack_frame(ops);
        let c = cost(&batch, &mut interner, &mut last_frames);
        if c.ops > 0 {
            busy_frames += 1;
        }
        total.ops += c.ops;
        total.set_frames += c.set_frames;
        total.duplicate_set_frames += c.duplicate_set_frames;
        total.unchanged_set_frames += c.unchanged_set_frames;
        total.new_strings += c.new_strings;
        total.jni_calls_arrays += c.jni_calls_arrays;
        total.jni_calls_wire += c.jni_calls_wire;
        total.wire_bytes += c.wire_bytes;
        if c.ops > worst.ops {
            worst = c;
        }
    }
    (total, worst, busy_frames)
}

#[test]
fn android_frame_costs_for_the_comparison_scenarios() {
    for scenario in [Scenario::VirtualList1000, Scenario::ThemeRebuild] {
        let (total, worst, busy) = audit(scenario);
        let per = |n: usize| n as f64 / FRAMES as f64;
        println!(
            "SCION_ANDROID_AUDIT {{\"scenario\":\"{}\",\"frames\":{FRAMES},\"busy_frames\":{busy},\
             \"ops_per_frame\":{:.1},\"set_frames_per_frame\":{:.1},\"duplicate_set_frames\":{},\
             \"unchanged_set_frames\":{},\"new_strings\":{},\"jni_calls_per_frame_arrays\":{:.1},\
             \"jni_calls_per_frame_wire\":{:.1},\"wire_bytes_per_frame\":{:.0},\
             \"worst_frame\":{{\"ops\":{},\"set_frames\":{},\"jni_calls_arrays\":{},\"wire_bytes\":{}}}}}",
            scenario.name(),
            per(total.ops),
            per(total.set_frames),
            total.duplicate_set_frames,
            total.unchanged_set_frames,
            total.new_strings,
            per(total.jni_calls_arrays),
            per(total.jni_calls_wire),
            per(total.wire_bytes),
            worst.ops,
            worst.set_frames,
            worst.jni_calls_arrays,
            worst.wire_bytes,
        );
        assert!(busy > 0, "{} produced no mutations", scenario.name());
        // A parent move must not re-frame a child twice in one frame, and a frame the view already
        // has is not sent again.
        assert_eq!(total.duplicate_set_frames, 0, "{}: duplicate SetFrame records", scenario.name());
        assert_eq!(total.unchanged_set_frames, 0, "{}: unchanged SetFrame records", scenario.name());
        // One JNI call per frame.
        assert_eq!(total.jni_calls_wire, busy, "{}: more than one JNI call per frame", scenario.name());
    }
}
