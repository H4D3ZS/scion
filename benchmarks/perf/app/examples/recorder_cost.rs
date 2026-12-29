//! CPU cost of recording one frame in DevTools, on time and dropped, for the ops that `scion bench` scenarios
//! produce. Point the crate's `path` dependencies at another checkout to measure the recorder there.
//!
//!     cargo run --release --example recorder_cost

#[cfg(any(target_os = "ios", target_os = "android"))]
fn main() {}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn main() {
    use scion_core::devtools;
    use scion_perf::record::thread_cpu_ns;
    use scion_ui::bench::Scenario;

    for scenario in [Scenario::ThemeRebuild, Scenario::VirtualList1000, Scenario::ScrollMotionState, Scenario::NavigationChurn] {
        let batches = batches(scenario);
        let most = batches.iter().map(Vec::len).max().unwrap_or(0);
        for (what, interval_us) in [("on time", 16_667), ("dropped", 40_000)] {
            let mut us = Vec::new();
            for ops in batches.iter().cycle().take(batches.len() * 10) {
                let start = thread_cpu_ns();
                devtools::record_ops(ops, 100);
                let _ = devtools::commit_vsync(1, 16_667, interval_us, 0);
                us.push((thread_cpu_ns() - start) as f64 / 1e3);
            }
            us.sort_by(f64::total_cmp);
            let [p50, p95, max] = [0.5, 0.95, 1.0].map(|q| devtools::percentile(&us, q));
            println!(
                "{:20} {what:8} {:3} of 300 frames have ops, at most {most:3} | cpu us p50 {p50:7.1} p95 {p95:7.1} max {max:7.1}",
                scenario.name(),
                batches.len()
            );
        }
    }
}

/// The ops of each of 300 frames that had any.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn batches(scenario: scion_ui::bench::Scenario) -> Vec<Vec<scion_core::MutationOp>> {
    use scion_core::{EventKind, EventPayload, Runtime, Viewport};
    use scion_layout::{LayoutEngine, MockTextMeasurer, motion::MotionKind};

    let viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 3.0, ..Viewport::default() };
    let fresh = || {
        let mut rt = Runtime::with_viewport(viewport);
        scenario.mount(&mut rt);
        rt
    };
    let (mut rt, mut layout, mut measurer) = (fresh(), LayoutEngine::new(), MockTextMeasurer::new());
    let _ = rt.flush_mutations();
    let _ = layout.compute(&mut rt, &mut measurer);
    let mut out = Vec::new();
    for _ in 0..300 {
        if scion_layout::lifecycle::take_rebuild_request() {
            let mut next = fresh();
            if next.adopt_mounted_from(&rt) {
                scion_layout::motion::retain_restyles();
            } else {
                layout = LayoutEngine::new();
            }
            rt = next;
        }
        rt.advance_clock(16);
        for command in scion_layout::motion::drain() {
            if let MotionKind::ScrollTo { y, .. } = command.kind
                && let Some(&handler) = rt.get_node(command.node).and_then(|n| n.event_handlers.get(&EventKind::Scroll))
            {
                rt.dispatch_event(handler, EventPayload::Scroll { x: 0.0, y });
            }
        }
        let mut ops = rt.flush_mutations();
        if rt.is_layout_dirty() || !ops.is_empty() {
            ops.extend(layout.compute(&mut rt, &mut measurer));
        }
        let _ = scion_core::drain_requests();
        if !ops.is_empty() {
            out.push(ops);
        }
    }
    out
}
