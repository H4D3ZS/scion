//! UI-thread frame recorder: stage timings, op batches, signal writes, spans and jank capture.
//!
//! Mounters time each stage of a flush with [`StageTimer`], hand over the op batch with
//! [`record_ops`], and close every vsync with [`commit_vsync`], which writes one [`FrameSample`]
//! to the lock-free ring. When that frame was dropped, the work that preceded it (its route, op
//! batch, dirty roots and spans) is kept as a [`JankDetail`] for the `DevTools` drilldown.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Mutex;
use std::time::Instant;

use crate::id::{NodeId, SignalId};
use crate::mutation::{EventPayload, ImageSource, MutationOp};
use crate::redact::REDACTION_PLACEHOLDER;
use crate::text_traits::is_masked;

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
    /// Stepping the motion engine: every running spring and timeline, and encoding the frame.
    MotionStep,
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
    /// The fields that masked their text at some time ([`note_password_fields`]).
    static PASSWORD_FIELDS: RefCell<BTreeSet<NodeId>> = const { RefCell::new(BTreeSet::new()) };
    /// Those the app says are secret ([`note_secret`]).
    static SECRET_FIELDS: RefCell<BTreeSet<NodeId>> = const { RefCell::new(BTreeSet::new()) };
    /// When the oldest input still waiting for a frame entered Rust.
    static INPUT_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// The framework's entry point, for [`startup_ms`].
static START: Mutex<Option<Instant>> = Mutex::new(None);
/// Entry point to first committed frame, in milliseconds.
static STARTUP_MS: Mutex<f64> = Mutex::new(0.0);

static ROUTES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static JANK: Mutex<VecDeque<Jank>> = Mutex::new(VecDeque::new());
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

/// A dropped frame as it is kept. It becomes the text of a [`JankDetail`] when someone asks for it: a
/// frame that is already late is no time to write one.
struct Jank {
    sample: FrameSample,
    ops: Vec<MutationOp>,
    ops_total: usize,
    spans: Vec<(&'static str, u32)>,
    dirty_roots: Vec<String>,
}

/// Follows which fields are for a password, from the ops alone: those of a wasm guest come from a runtime
/// that is not here. Called before [`noted`] with every batch, since the op that masks a field can come
/// after its text.
pub(super) fn note_password_fields(ops: &[MutationOp]) {
    PASSWORD_FIELDS.with(|fields| {
        let mut fields = fields.borrow_mut();
        for op in ops {
            match op {
                // The id may have belonged to a field of the tree before.
                MutationOp::CreateView { id, .. } => _ = fields.remove(id),
                MutationOp::SetTextStyle { id, font_family, .. } if is_masked(font_family.as_deref()) => {
                    fields.insert(*id);
                }
                _ => {}
            }
        }
    });
}

/// Has the text of a field stay out of the drilldown though it is not masked: the number of a card, a tax number.
pub(crate) fn note_secret(id: NodeId) {
    SECRET_FIELDS.with(|fields| _ = fields.borrow_mut().insert(id));
}

/// `op` for the drilldown: a copy, but with the size of an image in place of its bytes, and nothing of a
/// password.
pub(super) fn noted(op: &MutationOp) -> MutationOp {
    match op {
        MutationOp::SetImage { id, source: ImageSource::Bytes(bytes), content_mode } => MutationOp::SetImage {
            id: *id,
            source: ImageSource::Asset(format!("{} bytes", bytes.len())),
            content_mode: *content_mode,
        },
        MutationOp::SetText { id, .. } if [&PASSWORD_FIELDS, &SECRET_FIELDS].iter().any(|all| all.with(|fields| fields.borrow().contains(id))) => {
            MutationOp::SetText { id: *id, text: REDACTION_PLACEHOLDER.to_string() }
        }
        op => op.clone(),
    }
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
            Stage::MotionStep => &mut s.motion_step_us,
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
    note_password_fields(ops);
    with_pending(|p| {
        p.sample.mutation_ops = p.sample.mutation_ops.saturating_add(ops.len() as u32);
        p.sample.native_views = native_views as u32;
        p.ops_total += ops.len();
        let room = MAX_OPS_KEPT.saturating_sub(p.ops.len());
        p.ops.extend(ops.iter().take(room).map(noted));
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

/// Counts a dispatched event by kind (called by the runtime). An event a finger caused also starts
/// the touch-to-render clock, which the next [`commit_vsync`] stops.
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
        EventPayload::Value(_) => "value",
    };
    if matches!(
        payload,
        EventPayload::Click
            | EventPayload::Text(_)
            | EventPayload::Scroll { .. }
            | EventPayload::Swipe(_)
            | EventPayload::Pan(_)
            | EventPayload::Value(_)
    ) {
        note_input();
    }
    let _ = PENDING.try_with(|p| {
        if let Ok(mut p) = p.try_borrow_mut() {
            *p.events.entry(kind).or_default() += 1;
        }
    });
}

/// Starts the touch-to-render clock, unless one is already running for an earlier input this
/// frame. A platform that has the OS timestamp of the touch itself can call
/// [`note_input_at`] instead and measure the whole of it.
pub fn note_input() {
    // A wasm guest has no monotonic clock (`Instant::now` traps there), and the host that runs it
    // times the frame anyway.
    #[cfg(not(target_arch = "wasm32"))]
    let _ = INPUT_AT.try_with(|at| {
        if at.get().is_none() {
            at.set(Some(Instant::now()));
        }
    });
}

/// Starts the touch-to-render clock `age_us` microseconds ago: for a platform that knows when the
/// OS itself received the touch (`UIEvent.timestamp`, `MotionEvent.getEventTime`).
pub fn note_input_at(age_us: u64) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let started = Instant::now().checked_sub(std::time::Duration::from_micros(age_us));
        let _ = INPUT_AT.try_with(|at| {
            if at.get().is_none() {
                at.set(started.or_else(|| Some(Instant::now())));
            }
        });
    }
    #[cfg(target_arch = "wasm32")]
    let _ = age_us;
}

/// Microseconds since the oldest input waiting for a frame, clearing it; `0` when none waited.
/// [`commit_vsync`] calls this; a host loop that writes its own samples calls it itself.
#[must_use]
pub fn take_input_latency_us() -> u32 {
    INPUT_AT
        .try_with(|at| at.take().map_or(0, |t| u32::try_from(t.elapsed().as_micros()).unwrap_or(u32::MAX)))
        .unwrap_or(0)
}

/// Records the process's CPU use over the vsync interval, in thousandths of one core, for the
/// frame being built. Platforms sample it where they sample memory.
pub fn record_cpu(permille: u16) {
    with_pending(|p| p.sample.cpu_permille = permille);
}

/// Marks the framework's entry point, as early as a platform can: `main` on iOS and the host,
/// `onCreate` on Android. [`startup_ms`] then reports how long the first frame took to arrive.
pub fn mark_process_start() {
    let mut start = START.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if start.is_none() {
        *start = Some(Instant::now());
    }
}

/// Closes the startup measurement at the first frame. [`commit_vsync`] calls this; a host loop
/// that writes its own samples calls it itself.
pub fn mark_first_frame() {
    let mut startup = STARTUP_MS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if *startup == 0.0
        && let Some(start) = *START.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        *startup = start.elapsed().as_secs_f64() * 1000.0;
    }
}

/// Milliseconds from [`mark_process_start`] to the first committed frame, `0.0` until both have
/// happened. The platform's own work before the entry point (dyld, zygote, the splash window) is
/// not in it.
#[must_use]
pub fn startup_ms() -> f64 {
    *STARTUP_MS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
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
    sample.input_latency_us = take_input_latency_us();
    mark_first_frame();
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
        let detail = Jank {
            sample,
            ops: pending.ops,
            ops_total: pending.ops_total,
            spans: pending.spans,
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
    /// Takes a name and stops at what follows it, so that an op's text is never written out.
    struct Name(String);
    impl std::fmt::Write for Name {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            let end = text.find([' ', '{', '(']);
            self.0.push_str(&text[..end.unwrap_or(text.len())]);
            if end.is_some() { Err(std::fmt::Error) } else { Ok(()) }
        }
    }
    let mut name = Name(String::new());
    let _ = std::fmt::Write::write_fmt(&mut name, format_args!("{op:?}"));
    name.0
}

/// Drilldown detail for `frame`, if it was dropped and is still retained.
#[must_use]
pub fn jank_detail(frame: u64) -> Option<JankDetail> {
    let jank = JANK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let kept = jank.iter().find(|j| j.sample.frame == frame)?;
    let mut histogram: BTreeMap<String, u32> = BTreeMap::new();
    for op in &kept.ops {
        *histogram.entry(op_kind(op)).or_default() += 1;
    }
    Some(JankDetail {
        sample: kept.sample,
        route: route_name(kept.sample.route),
        ops: kept.ops.iter().map(|op| format!("{op:?}")).collect(),
        ops_total: kept.ops_total,
        op_histogram: histogram.into_iter().collect(),
        spans: kept.spans.iter().map(|(name, us)| ((*name).to_string(), *us)).collect(),
        dirty_roots: kept.dirty_roots.clone(),
    })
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
    use crate::runtime::Runtime;

    /// The jank ring, the route table and the frame ids are process-global while `ROUTE` is
    /// thread-local, and `jank_detail` looks an entry up by frame id alone. Two tests committing
    /// overlapping frame ids on two threads can therefore read each other's entries (seen as
    /// `a_dropped_frame_keeps_its_cause` finding route "" from its sibling's frame 2). Every test
    /// that touches the ring holds this, so they run one at a time.
    static RING_TESTS: Mutex<()> = Mutex::new(());

    #[test]
    fn a_dropped_frame_costs_little_to_record() {
        let _ring = RING_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A photograph per op. Writing one out byte by byte as text takes milliseconds and hundreds of
        // kilobytes, on the UI thread, in the frame that is already late.
        let photo = crate::ImageSource::Bytes(vec![200; 80_000]);
        let ops = vec![
            MutationOp::SetImage { id: NodeId::default(), source: photo, content_mode: crate::ContentMode::Cover };
            8
        ];
        // Other tests share the ring, so the time is that of this thread's own calls.
        let start = Instant::now();
        let mut late = FrameSample::default();
        for i in 0..20 {
            record_ops(&ops, 8);
            late = commit_vsync(i + 1, 8_333, 30_000, 0);
        }
        let each = start.elapsed() / 20;
        let detail = jank_detail(late.frame).expect("captured");
        let size: usize = detail.ops.iter().map(String::len).sum();
        assert!(size < 4_000, "{size} bytes of text for 8 ops, {each:?} a frame");
        assert!(detail.ops[0].contains("80000 bytes"), "{}", detail.ops[0]);
        assert_eq!(detail.op_histogram, vec![("SetImage".to_string(), 8)]);
    }

    /// Every keystroke is a `SetText`. The op that masks a field comes after its text when it is mounted,
    /// and the one that shows it again leaves it a password.
    #[test]
    fn a_dropped_frame_does_not_repeat_what_was_typed_into_a_password_field() {
        let _ring = RING_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut rt = Runtime::new();
        let (secret, shown) = rt.build(|cx| {
            let (secret, name) = (cx.create_signal("hunter2".to_string()), cx.create_signal("ada".to_string()));
            let shown = cx.create_signal(false);
            cx.screen(|cx| {
                cx.text_input(name);
                cx.text_input(secret).font_family("scion:secure").reactive(move |patch| {
                    let family = if shown.get() { None } else { Some("scion:secure".to_string()) };
                    patch.set_text_style(crate::ResolvedTextStyle { font_family: family, ..Default::default() });
                });
            });
            (secret, shown)
        });
        let late = |rt: &mut Runtime, vsync| {
            record_ops(&rt.flush_mutations(), 3);
            jank_detail(commit_vsync(vsync, 8_333, 30_000, 0).frame).expect("captured").ops.join("\n")
        };
        let mounted = late(&mut rt, 1);
        assert!(!mounted.contains("hunter2") && mounted.contains("ada"), "{mounted}");
        shown.set(true);
        secret.set("hunter22".to_string());
        let typed = late(&mut rt, 2);
        assert!(!typed.contains("hunter2") && typed.contains("SetText"), "{typed}");
    }

    #[test]
    fn a_dropped_frame_keeps_its_cause() {
        let _ring = RING_TESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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
