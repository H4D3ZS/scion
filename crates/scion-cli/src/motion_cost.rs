//! What the motion engine costs, kind by kind.
//!
//! [`run_frame_budget`](crate::verify::run_frame_budget) holds the frames of one screen against a
//! budget. This asks the same of each way to move something, with [`NODES`] views moving at once, on
//! the same clock: the CPU time of the thread, never the time that passed.
//!
//! **It is a cost, not a frame rate.** One measured frame is what Rust does for it: it steps the
//! engine and writes the frame down for a host. Nothing is mounted or drawn, and it runs on the Mac
//! or PC that runs the CLI. What a phone needs for a frame has to be measured on that phone.
//!
//! To see the numbers: `cargo test --release -p scion-cli --lib motion_cost -- --nocapture`.

use scion_core::{
    Channel, Curve, MotionHost, MutationOp, NodeId, PanMotionAxis, PanMotionConfig, PanPhase, PanSample, ScrollAxis,
    ScrollMotionBinding, ScrollStop, SpringConfig, node_id_from_i32_pair,
};
use scion_ui::motion::{Keyframe, MotionLink, MotionRequest, animate, parallel, sequence};

use crate::verify::{PerfReport, measure_frames};

/// How many views move at once.
pub const NODES: i32 = 48;

/// What happens to a host before each frame, given the number of the frame.
type BeforeFrame = Box<dyn FnMut(&mut MotionHost, usize)>;

/// Prepares one kind of motion on a host.
type Scene = fn(&mut MotionHost) -> BeforeFrame;

/// Every kind of motion that is measured.
const SCENES: [(&str, Scene); 7] = [
    ("springs", springs),
    ("keyframes", keyframes),
    ("sequence with repeats", nested),
    ("scroll-linked", scroll_linked),
    ("following a drag", following),
    ("layout transitions", layout_transitions),
    ("springs, reduced motion", reduced),
];

/// The cost of one kind of motion.
#[derive(Clone, Debug)]
pub struct MotionCost {
    /// What moves.
    pub scene: &'static str,
    /// Its frames against the budget of a whole frame.
    pub report: PerfReport,
    /// How many of the frames wrote something. The rest were free because nothing moved.
    pub moving_frames: usize,
}

/// Measures every kind of motion.
#[must_use]
pub fn run_motion_cost() -> Vec<MotionCost> {
    // What an earlier screen on this thread asked for is not part of any of these.
    let _ = scion_core::drain_requests();
    SCENES.iter().map(|&(scene, prepare)| measure(scene, prepare)).collect()
}

fn measure(scene: &'static str, prepare: Scene) -> MotionCost {
    let mut host = MotionHost::new();
    let mut before_frame = prepare(&mut host);
    host.drain_requests();
    let (mut wire, mut moving_frames) = (Vec::new(), 0);
    let report = measure_frames(|frame| {
        before_frame(&mut host, frame);
        moving_frames += usize::from(host.step(frame as f64 / 60.0, &mut wire));
        // A finished play keeps a host busy until somebody hears of it.
        let _ = host.take_ended();
    });
    MotionCost { scene, report, moving_frames }
}

fn nodes() -> impl Iterator<Item = NodeId> {
    (1..=NODES).map(|n| node_id_from_i32_pair(0, n))
}

/// A view that is none of [`nodes`].
fn container() -> NodeId {
    node_id_from_i32_pair(0, NODES + 1)
}

fn nothing(_: &mut MotionHost, _: usize) {}

fn springs(_: &mut MotionHost) -> BeforeFrame {
    parallel(nodes().map(|node| animate(node).translate_x(120.0).scale(1.1).repeat_forever().auto_reverse())).play();
    Box::new(nothing)
}

fn keyframes(_: &mut MotionHost) -> BeforeFrame {
    let stops = [
        Keyframe::new(0.0, 0.0),
        Keyframe::new(0.3, -40.0).ease(Curve::ease_out()),
        Keyframe::new(0.6, 10.0).spring(SpringConfig::bouncy()),
        Keyframe::new(1.0, 0.0).ease(Curve::ease_in_out()),
    ];
    let bounce = |node| {
        animate(node)
            .keyframe_track(Channel::TranslateY, &stops, 600)
            .background_keyframes(&[(0.0, 0xFF00_00FF), (0.5, 0x00FF_00FF), (1.0, 0xFF00_00FF)], 600, Curve::linear())
    };
    parallel(nodes().map(bounce)).repeat_forever().play();
    Box::new(nothing)
}

fn nested(_: &mut MotionHost) -> BeforeFrame {
    let there_and_back = |node| {
        sequence([
            animate(node).translate_x(80.0).ease(Curve::ease_out(), 200),
            animate(node).translate_x(60.0).ease(Curve::linear(), 60).repeat_times(4).auto_reverse(),
            animate(node).translate_x(0.0).ease(Curve::ease_in(), 200),
        ])
    };
    parallel(nodes().map(there_and_back)).repeat_forever().play();
    Box::new(nothing)
}

fn scroll_linked(_: &mut MotionHost) -> BeforeFrame {
    for node in nodes() {
        let stops = |channel, to| ScrollStop::new(channel, vec![0.0, 200.0, 2000.0], vec![0.0, to, 0.0]);
        let maps = vec![stops(Channel::TranslateY, 90.0), stops(Channel::Opacity, 1.0)];
        let binding = ScrollMotionBinding::new(node, ScrollAxis::Vertical, maps);
        scion_core::request_motion(MotionRequest::ScrollMotion { node: container(), binding });
    }
    Box::new(|host, frame| host.push_scroll_offset(container(), 0.0, frame as f32 * 12.0))
}

fn following(_: &mut MotionHost) -> BeforeFrame {
    let config = PanMotionConfig::new(PanMotionAxis::Y).bounds_y(0.0, 400.0).snap_y(vec![0.0, 400.0]);
    scion_core::request_motion(MotionRequest::PanMotion { node: container(), config });
    for node in nodes() {
        let clears = ScrollStop::new(Channel::Opacity, vec![0.0, 400.0], vec![1.0, 0.0]);
        let grows = ScrollStop::new(Channel::ScaleX, vec![0.0, 400.0], vec![0.92, 1.0]);
        scion_core::follow_motion(MotionLink::new(container(), Channel::TranslateY, node, vec![clears, grows]));
    }
    Box::new(|host, frame| {
        let phase = if frame == 0 { PanPhase::Began } else { PanPhase::Changed };
        host.push_pan_sample(PanSample { node: container(), phase, tx: 0.0, ty: frame as f32 * 4.0, vx: 0.0, vy: 0.0 });
    })
}

/// Every view gets another place every ten frames, as a grid does that is sorted again.
fn layout_transitions(host: &mut MotionHost) -> BeforeFrame {
    fn place(host: &mut MotionHost, shift: f32) {
        let frame = |(i, id): (usize, NodeId)| {
            let (x, y) = (shift, i as f32 * 20.0 + shift);
            MutationOp::SetFrame { id, x, y, width: 100.0 + shift, height: 18.0, transition: None }
        };
        host.observe(&mut nodes().enumerate().map(frame).collect());
    }
    for node in nodes() {
        scion_core::request_motion(MotionRequest::LayoutTransition { node, spring: SpringConfig::snappy() });
    }
    place(host, 60.0);
    Box::new(|host, frame| {
        if frame.is_multiple_of(10) {
            place(host, (frame / 10 % 2) as f32 * 60.0);
        }
    })
}

fn reduced(host: &mut MotionHost) -> BeforeFrame {
    host.set_reduce_motion(true);
    springs(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cost measured while nothing moves is the cost of nothing. The budget is for what ships: without
    /// optimization a new layout of every view costs eight times as much, which is about all of it, so
    /// a debug build is not held to it. The release step of `scripts/gate/full-gate.sh` is.
    #[test]
    fn every_scene_moves_for_as_long_as_it_is_measured_and_stays_within_the_budget() {
        for MotionCost { scene, report, moving_frames } in run_motion_cost() {
            let us = report.p99_frame_ms * 1000.0;
            println!("{scene:<24} P99 {us:7.1} us of thread CPU for {NODES} views, {moving_frames} moving frames");
            if scene.contains("reduced") {
                assert!(moving_frames < 5, "{scene}: {moving_frames} frames, and it should have landed at once");
            } else {
                assert!(moving_frames >= report.frames - 1, "{scene}: only {moving_frames} frames moved");
            }
            assert!(cfg!(debug_assertions) || report.passed, "{scene}: {report:?}");
        }
    }

    /// Starting one looked through the motions of every view, for each view: sixteen times as many took 230 times as long
    /// (docs/evidence/framework-10/motion-performance.md). A cost that grows with the views is 16, one that grows with their square is
    /// 256, and 48 is three times the first, for what else the machine does. Each count is compared with the other on the same machine, so no
    /// machine is too slow for this, and only a cost that grows by itself is.
    #[test]
    fn a_grid_sixteen_times_as_large_starts_its_transitions_in_less_than_forty_eight_times_the_time() {
        fn cost(views: i32) -> f64 {
            let nodes = || (1..=views).map(|n| node_id_from_i32_pair(0, n));
            let mut host = MotionHost::new();
            for node in nodes() {
                scion_core::request_motion(MotionRequest::LayoutTransition { node, spring: SpringConfig::snappy() });
            }
            host.drain_requests();
            let mut starts = |shift: f32| {
                let frame = |(i, id): (usize, NodeId)| {
                    MutationOp::SetFrame { id, x: shift, y: i as f32 * 20.0 + shift, width: 100.0 + shift, height: 18.0, transition: None }
                };
                let mut ops = nodes().enumerate().map(frame).collect();
                host.observe(&mut ops);
                host.step(f64::from(shift), &mut Vec::new());
            };
            starts(0.0);
            measure_frames(|frame| starts(if frame % 2 == 0 { 60.0 } else { 0.0 })).p99_frame_ms
        }
        let (small, large) = (cost(48), cost(768));
        assert!(large < 48.0 * small, "{small} ms for 48 views, and {large} ms for 768");
    }
}
