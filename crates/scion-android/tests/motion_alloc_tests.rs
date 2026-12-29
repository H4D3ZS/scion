//! Heap allocations on the per-frame motion path.
//!
//! While anything animates this path runs on every display refresh, so once its buffers have grown
//! to the size of the animation it must not touch the allocator at all.
//!
//! It tests `scion-core` from here because a counting allocator needs `unsafe`, which only the
//! platform crates may use (SCION006).

// For Android targets clippy reports this on initializers that already are `const`.
#![allow(clippy::missing_const_for_thread_local)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use scion_core::{
    node_id_from_i32_pair, Channel, Curve, Driver, Ease, MotionEngine, MotionHost, MotionLink, MotionPriority,
    MotionRequest, NodeId, PanMotionAxis, PanMotionConfig, PanPhase, PanSample, Play, PlayId,
    PlayTarget, PlayTrack, RepeatCount, ScrollAxis, ScrollMotionBinding, ScrollStop, SpringConfig,
    Timeline, TimelineStep, Timing,
};

/// The system allocator, counting the calls each thread makes so parallel tests stay apart.
struct Counting;

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

fn count() {
    // Fails only while the thread is being torn down, when nothing is measuring.
    let _ = CALLS.try_with(|calls| calls.set(calls.get() + 1));
}

// SAFETY: every call is forwarded unchanged to `System`; the counter itself never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller upholds `alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `System` through this allocator with the same layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: `ptr` came from `System` through this allocator with the same layout.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const NODE_COUNTS: [i32; 3] = [1, 50, 500];
const FRAMES: u32 = 120;

fn node(n: i32) -> NodeId {
    node_id_from_i32_pair(0, n)
}

/// Two channels per node, on a curve far longer than the test so nothing settles.
fn animate(engine: &mut MotionEngine, nodes: i32) {
    let driver = Driver::Timing(Timing::new(1.0e6, Curve::linear()));
    for n in 1..=nodes {
        for channel in [Channel::TranslateY, Channel::Opacity] {
            engine.start_scalar(node(n), channel, 0.0, 0.0, 1.0, driver.clone(), MotionPriority::Standard);
        }
    }
}

/// Runs `frame` until its buffers have grown, then returns the allocator calls of `FRAMES` more.
fn steady_state_calls(mut frame: impl FnMut(f64)) -> usize {
    for i in 0..10 {
        frame(f64::from(i) / 60.0);
    }
    let before = CALLS.with(Cell::get);
    for i in 10..10 + FRAMES {
        frame(f64::from(i) / 60.0);
    }
    CALLS.with(Cell::get) - before
}

fn drag(n: i32, i: f64) -> PanSample {
    PanSample { node: node(n), phase: PanPhase::Changed, tx: 0.0, ty: i as f32, vx: 0.0, vy: 0.0 }
}

#[test]
fn the_counter_sees_an_allocation() {
    assert_eq!(steady_state_calls(|_| drop(std::hint::black_box(Box::new(1u8)))), FRAMES as usize);
}

#[test]
fn a_running_animation_does_not_allocate_per_frame() {
    let mut found = Vec::new();
    for nodes in NODE_COUNTS {
        let mut engine = MotionEngine::new();
        animate(&mut engine, nodes);
        let step = steady_state_calls(|_| {
            assert_eq!(engine.step(1.0 / 60.0).len(), nodes as usize);
        });

        let mut host = MotionHost::new();
        animate(host.engine_mut(), nodes);
        let mut wire = Vec::new();
        let host_step = steady_state_calls(|now| assert!(host.step(now, &mut wire)));

        println!("{nodes} nodes, {FRAMES} frames: MotionEngine::step {step}, MotionHost::step + encode {host_step}");
        found.push((step, host_step));
    }
    assert_eq!(found, vec![(0, 0); NODE_COUNTS.len()], "(engine, host) allocator calls at {NODE_COUNTS:?} nodes");
}

#[test]
fn a_running_play_timeline_does_not_allocate_per_frame() {
    let mut engine = MotionEngine::new();
    let tracks: Vec<PlayTrack> = (1..=50)
        .map(|n| PlayTrack {
            node: node(n),
            target: PlayTarget::Channel(Channel::TranslateX),
            start: None,
            timeline: Timeline {
                delay: 0.0,
                steps: vec![
                    TimelineStep { at: 0.0, secs: 5.0, to: 100.0, ease: Ease::Curve(Curve::ease_in_out()) },
                    TimelineStep { at: 5.0, secs: 5.0, to: 0.0, ease: Ease::Spring(SpringConfig::movement()) },
                ],
                pass_secs: 10.0,
                count: RepeatCount::Infinite,
                auto_reverse: false,
            },
            priority: MotionPriority::Standard,
        })
        .collect();
    engine.play(Play { id: PlayId::next(), tracks });
    let allocs = steady_state_calls(|_| {
        assert_eq!(engine.step(1.0 / 60.0).len(), 50);
    });
    assert_eq!(allocs, 0, "steady-state Play timeline stepped with {allocs} allocations");
}

#[test]
fn a_drag_and_a_linked_scroll_do_not_allocate_per_frame() {
    let mut found = Vec::new();
    for nodes in NODE_COUNTS {
        let _ = scion_core::drain_requests();
        let mut host = MotionHost::new();
        // The scroll container, then the draggable nodes it also drives.
        let scroller = node(1_000_000);
        for n in 1..=nodes {
            scion_core::request_motion(MotionRequest::PanMotion {
                node: node(n),
                config: PanMotionConfig::new(PanMotionAxis::Y).bounds_y(-50.0, 50.0).snap_y(vec![0.0, 40.0]),
            });
        }
        let map = ScrollStop::new(Channel::Opacity, vec![0.0, 100.0], vec![1.0, 0.0]);
        scion_core::request_motion(MotionRequest::ScrollMotion {
            node: scroller,
            binding: ScrollMotionBinding::new(node(1), ScrollAxis::Vertical, vec![map]),
        });
        // And one that follows the first of them.
        let grows = ScrollStop::new(Channel::ScaleX, vec![-50.0, 50.0], vec![0.9, 1.1]);
        scion_core::follow_motion(MotionLink::new(node(1), Channel::TranslateY, node(2_000_000), vec![grows]));
        host.drain_requests();

        let mut wire = Vec::new();
        let calls = steady_state_calls(|now| {
            for n in 1..=nodes {
                host.push_pan_sample(drag(n, now));
            }
            host.push_scroll_offset(scroller, 0.0, now as f32);
            host.step(now, &mut wire);
        });
        println!("{nodes} dragged nodes, {FRAMES} frames: {calls}");
        found.push(calls);
    }
    assert_eq!(found, vec![0; NODE_COUNTS.len()], "allocator calls at {NODE_COUNTS:?} dragged nodes");
}

/// Prints the cost of a frame, for `cargo test --release -- --ignored --nocapture`. It asserts
/// nothing: a time limit would depend on the machine.
#[test]
#[ignore = "prints timings; run in release"]
fn frame_cost_by_node_count() {
    for nodes in NODE_COUNTS {
        let mut engine = MotionEngine::new();
        animate(&mut engine, nodes);
        let mut host = MotionHost::new();
        animate(host.engine_mut(), nodes);
        let mut wire = Vec::new();
        let mut best = [f64::MAX; 2];
        for round in 0..20 {
            let start = std::time::Instant::now();
            for _ in 0..FRAMES {
                std::hint::black_box(engine.step(1.0 / 60.0).len());
            }
            best[0] = best[0].min(start.elapsed().as_secs_f64());
            let start = std::time::Instant::now();
            for i in 0..FRAMES {
                host.step(f64::from(round * FRAMES + i) / 60.0, &mut wire);
            }
            best[1] = best[1].min(start.elapsed().as_secs_f64());
        }
        let us = |total: f64| total * 1.0e6 / f64::from(FRAMES);
        println!("{nodes} nodes: MotionEngine::step {:.2} us/frame, MotionHost::step + encode {:.2} us/frame", us(best[0]), us(best[1]));
    }
}
