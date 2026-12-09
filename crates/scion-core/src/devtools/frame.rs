//! UI-thread frame recorder: stage timings, op batches, signal writes, spans and jank capture.
//!
//! Mounters time each stage of a flush with [`StageTimer`], hand over the op batch with
//! [`record_ops`], and close every vsync with [`commit_vsync`], which writes one [`FrameSample`]
//! to the lock-free ring. When that frame was dropped, the work that preceded it (its route, op
//! batch, dirty roots and spans) is kept as a [`JankDetail`] for the `DevTools` drilldown.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::Instant;

use crate::id::SignalId;
use crate::mutation::{EventPayload, MutationOp};

use super::ring::{FRAMES, FrameSample};

/// A stage of the frame pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Events, signals and reactive updates (`flush_mutations`).
    RustState,
    /// `taffy` layout.
    TaffyLayout,
    /// Op packing for the platform.
    WireEncode,
    /// Applying ops to native views.
    NativeMount,
}

/// Measures one stage; [`StageTimer::stop`] adds the elapsed time to the pending frame.
#[derive(Debug)]
pub struct StageTimer {
    stage: Stage,
    start: Instant,
}

impl StageTimer {
    /// Starts timing `stage`.
    #[must_use]
    pub fn start(stage: Stage) -> Self {
        Self { stage, start: Instant::now() }
    }

    /// Stops and records; returns the elapsed microseconds.
    pub fn stop(self) -> u32 {
        let us = u32::try_from(self.start.elapsed().as_micros()).unwrap_or(u32::MAX);
        add_stage(self.stage, us);
        us
    }
}

/// Ops kept per frame for drilldown; a huge first mount keeps only its head.
const MAX_OPS_KEPT: usize = 400;
/// Slow frames kept for drilldown.
const MAX_JANK: usize = 64;

#[derive(Default)]
struct Pending {
    sample: FrameSample,
    ops: Vec<MutationOp>,
    ops_total: usize,
    spans: Vec<(&'static str, u32)>,
    dirty_roots: Vec<String>,
    signal_writes: BTreeMap<SignalId, u32>,
    events: BTreeMap<&'static str, u32>,
}

thread_local! {
    static PENDING: RefCell<Pending> = RefCell::new(Pending::default());
    static ROUTE: RefCell<u32> = const { RefCell::new(0) };
}

static ROUTES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static JANK: Mutex<VecDeque<JankDetail>> = Mutex::new(VecDeque::new());
static LAST_EVENTS: Mutex<Vec<(&'static str, u32)>> = Mutex::new(Vec::new());
static LAST_SIGNALS: Mutex<Vec<(String, u32)>> = Mutex::new(Vec::new());

/// What a dropped frame was doing, for the slow-frame drilldown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JankDetail {
    /// The frame sample.
    pub sample: FrameSample,
    /// Route name.
    pub route: String,
    /// Ops applied before the late vsync (first [`MAX_OPS_KEPT`]), `Debug`-formatted.
    pub ops: Vec<String>,
    /// Total ops in the batch.
    pub ops_total: usize,
    /// Ops per kind.
    pub op_histogram: Vec<(String, u32)>,
    /// Named spans (image decode, shader compile, ...) with their microseconds.
    pub spans: Vec<(String, u32)>,
    /// Roots of the subtrees that changed.
    pub dirty_roots: Vec<String>,
}

fn with_pending<R>(f: impl FnOnce(&mut Pending) -> R) -> R {
    PENDING.with(|p| f(&mut p.borrow_mut()))
}

/// Adds `us` microseconds of `stage` to the frame being built.
pub fn add_stage(stage: Stage, us: u32) {
    with_pending(|p| {
        let s = &mut p.sample;
        let slot = match stage {
            Stage::RustState => &mut s.rust_state_us,
            Stage::TaffyLayout => &mut s.taffy_layout_us,
            Stage::WireEncode => &mut s.wire_encode_us,
            Stage::NativeMount => &mut s.native_mount_us,
        };
        *slot = slot.saturating_add(us);
    });
}

/// Records a named span (`"image_decode"`, `"shader_compile"`) inside the current frame.
pub fn record_span(name: &'static str, us: u32) {
    with_pending(|p| p.spans.push((name, us)));
}

/// Records the op batch applied this frame and the live native view count after it.
pub fn record_ops(ops: &[MutationOp], native_views: usize) {
    with_pending(|p| {
        p.sample.mutation_ops = p.sample.mutation_ops.saturating_add(ops.len() as u32);
        p.sample.native_views = native_views as u32;
        p.ops_total += ops.len();
        let room = MAX_OPS_KEPT.saturating_sub(p.ops.len());
        p.ops.extend(ops.iter().take(room).cloned());
    });
}

/// Records the roots of subtrees that changed (formatted node ids).
pub fn record_dirty_roots(roots: impl IntoIterator<Item = String>) {
    with_pending(|p| p.dirty_roots.extend(roots.into_iter().take(32)));
}

/// Counts a write to `signal` (called by the signal store).
pub(crate) fn note_signal_write(signal: SignalId) {
    let _ = PENDING.try_with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            *p.signal_writes.entry(signal).or_default() += 1;
        }
    });
}

/// Counts a dispatched event by kind (called by the runtime).
pub(crate) fn note_event(payload: &EventPayload) {
    let kind = match payload {
        EventPayload::Empty => "empty",
        EventPayload::Click => "click",
        EventPayload::Text(_) => "text",
        EventPayload::Focus(_) => "focus",
        EventPayload::Scroll { .. } => "scroll",
        EventPayload::Swipe(_) => "swipe",
        EventPayload::Pan(_) => "pan",
        EventPayload::Navigation(_) => "navigation",
    };
    let _ = PENDING.try_with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            *p.events.entry(kind).or_default() += 1;
        }
    });
}

/// Sets the current route name shown in telemetry (interned once per distinct name).
pub fn set_route(name: &str) {
    let index = {
        let mut routes = ROUTES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = routes.iter().position(|r| r == name) {
            i
        } else {
            routes.push(name.to_string());
            routes.len() - 1
        }
    };
    ROUTE.with(|r| *r.borrow_mut() = index as u32 + 1);
}

/// The route name for an interned index (`""` for none).
#[must_use]
pub fn route_name(index: u32) -> String {
    if index == 0 {
        return String::new();
    }
    let routes = ROUTES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    routes.get(index as usize - 1).cloned().unwrap_or_default()
}

/// Android `FrameMetrics` for the frame being built (they arrive after the vsync they describe).
pub fn record_hw_metrics(total_us: u32, layout_measure_us: u32, draw_us: u32, sync_us: u32) {
    with_pending(|p| {
        p.sample.hw_total_us = total_us;
        p.sample.hw_layout_us = layout_measure_us;
        p.sample.hw_draw_us = draw_us;
        p.sample.hw_sync_us = sync_us;
    });
}

/// Closes the frame at a vsync: writes the sample to the ring and returns it. A dropped frame
/// keeps its drilldown detail.
pub fn commit_vsync(timestamp_us: u64, budget_us: u32, actual_dt_us: u32, rss_bytes: u64) -> FrameSample {
    let pending = with_pending(std::mem::take);
    let mut sample = pending.sample;
    sample.timestamp_us = timestamp_us;
    sample.budget_us = budget_us;
    sample.actual_dt_us = actual_dt_us;
    sample.rss_bytes = rss_bytes;
    // Every rate derives from the vsync's own budget; nothing assumes 60 or 120Hz.
    let hz = crate::display::hz_for_budget(budget_us);
    sample.active_hz = hz as u16;
    sample.max_hz = crate::display::caps().max_hz.round() as u16;
    if hz > 0.0 {
        crate::display::set_active_hz(hz);
    }
    sample.route = ROUTE.with(|r| *r.borrow());
    if sample.native_views == 0 {
        sample.native_views = LAST_VIEWS.with(|v| *v.borrow());
    } else {
        LAST_VIEWS.with(|v| *v.borrow_mut() = sample.native_views);
    }
    sample.frame = FRAMES.push(sample);
    if !pending.events.is_empty() {
        *LAST_EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            pending.events.into_iter().collect();
    }
    if !pending.signal_writes.is_empty() {
        *LAST_SIGNALS.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            pending.signal_writes.into_iter().map(|(id, n)| (format!("{id:?}"), n)).collect();
    }
    if sample.dropped() {
        let mut histogram: BTreeMap<String, u32> = BTreeMap::new();
        for op in &pending.ops {
            *histogram.entry(op_kind(op)).or_default() += 1;
        }
        let detail = JankDetail {
            sample,
            route: route_name(sample.route),
            ops: pending.ops.iter().map(|op| format!("{op:?}")).collect(),
            ops_total: pending.ops_total,
            op_histogram: histogram.into_iter().collect(),
            spans: pending.spans.iter().map(|(n, us)| ((*n).to_string(), *us)).collect(),
            dirty_roots: pending.dirty_roots,
        };
        let mut jank = JANK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if jank.len() == MAX_JANK {
            jank.pop_front();
        }
        jank.push_back(detail);
    }
    sample
}

thread_local! {
    static LAST_VIEWS: RefCell<u32> = const { RefCell::new(0) };
}

/// The variant name of `op` (`"SetFrame"`).
#[must_use]
pub fn op_kind(op: &MutationOp) -> String {
    let debug = format!("{op:?}");
    debug.split([' ', '{', '(']).next().unwrap_or_default().to_string()
}

/// Drilldown detail for `frame`, if it was dropped and is still retained.
#[must_use]
pub fn jank_detail(frame: u64) -> Option<JankDetail> {
    let jank = JANK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    jank.iter().find(|j| j.sample.frame == frame).cloned()
}

/// Frame indices of every retained dropped frame.
#[must_use]
pub fn jank_frames() -> Vec<u64> {
    let jank = JANK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    jank.iter().map(|j| j.sample.frame).collect()
}

/// Event counts by kind from the most recent frame that had events.
#[must_use]
pub fn last_events() -> Vec<(&'static str, u32)> {
    LAST_EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// Signal write counts from the most recent frame that wrote signals.
#[must_use]
pub fn last_signal_writes() -> Vec<(String, u32)> {
    LAST_SIGNALS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::NodeId;

    #[test]
    fn a_dropped_frame_keeps_its_cause() {
        set_route("checkout");
        let t = StageTimer::start(Stage::TaffyLayout);
        let _ = t.stop();
        add_stage(Stage::RustState, 1_500);
        record_span("image_decode", 4_200);
        record_ops(&[MutationOp::DestroyView { id: NodeId::default() }], 42);
        let ok = commit_vsync(1, 8_333, 8_333, 1 << 20);
        assert!(!ok.dropped());
        assert_eq!((ok.native_views, ok.mutation_ops), (42, 1));
        assert_eq!(route_name(ok.route), "checkout");
        assert!(jank_detail(ok.frame).is_none());

        record_ops(&vec![MutationOp::DestroyView { id: NodeId::default() }; 3], 40);
        record_span("shader_compile", 9_000);
        let late = commit_vsync(2, 8_333, 30_000, 1 << 20);
        let detail = jank_detail(late.frame).expect("captured");
        assert_eq!(detail.route, "checkout");
        assert_eq!(detail.ops_total, 3);
        assert_eq!(detail.op_histogram, vec![("DestroyView".to_string(), 3)]);
        assert_eq!(detail.spans, vec![("shader_compile".to_string(), 9_000)]);
        assert!(jank_frames().contains(&late.frame));
        let idle = commit_vsync(3, 8_333, 8_333, 0);
        assert_eq!(idle.native_views, 40, "idle frames carry the live view count");
    }
}
