//! Runs the scenarios one after another, one step per displayed frame.
//!
//! A scenario is an `async fn`. The host calls the driver once per frame; the driver polls the
//! scenario once, and [`Cx::frame`] is the only thing a scenario can wait for. There is no executor
//! and no thread, so a scenario behaves the same at 60 Hz, at 120 Hz and under a virtual clock.

use std::cell::RefCell;
use std::future::{Future, poll_fn};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use scion_core::NodeId;
use scion_core::devtools::{FrameSample, FrameStats, percentile};
use scion_core::motion::{Channel, MotionFrame, PanPhase, PanSample};
use scion_core::motion_probe::{self, Command, Counters, Snapshot, ViewReadback};
use serde_json::{Value, json};

use crate::LINE_PREFIX;
use crate::report::{Outcome, round, round64};
use crate::scenarios;
use crate::stage::{self, Role};

/// Frames between queueing something and being sure its effect is on screen.
pub const LATENCY: usize = 2;

/// Channels compared between the engine and the view, with how far apart they may be.
const COMPARED: [(Channel, f32); 6] = [
    (Channel::TranslateX, 0.5),
    (Channel::TranslateY, 0.5),
    (Channel::ScaleX, 0.01),
    (Channel::ScaleY, 0.01),
    (Channel::RotateDeg, 0.5),
    (Channel::Opacity, 0.02),
];

/// Installs the driver that runs every scenario and reports it.
pub fn install() {
    let shared = Rc::new(RefCell::new(Shared::default()));
    let cx = Cx { shared: Rc::clone(&shared) };
    let mut run = Some(Box::pin(run_all(cx)));
    motion_probe::install(move |snapshot| {
        shared.borrow_mut().begin_frame(snapshot);
        let mut task = Context::from_waker(Waker::noop());
        if run.as_mut().is_some_and(|run| run.as_mut().poll(&mut task).is_ready()) {
            run = None;
        }
        std::mem::take(&mut shared.borrow_mut().commands)
    });
}

#[derive(Default)]
struct Shared {
    snapshot: Snapshot,
    /// Seconds between this frame and the one before it.
    frame_s: f64,
    /// Seconds the engine was stepped by between them, and all it was stepped by until now (µs).
    engine_s: f64,
    stepped_us: u64,
    commands: Vec<Command>,
    meter: Option<Meter>,
}

impl Shared {
    fn begin_frame(&mut self, snapshot: &Snapshot) {
        if let Some(meter) = &mut self.meter {
            meter.frame(&self.snapshot, snapshot);
        }
        self.frame_s = snapshot.now_s - self.snapshot.now_s;
        let stepped_us = motion_probe::counters().stepped_us;
        self.engine_s = stepped_us.saturating_sub(self.stepped_us) as f64 / 1e6;
        self.stepped_us = stepped_us;
        self.snapshot.clone_from(snapshot);
    }
}

/// What a scenario costs, and whether the views kept up with the engine while it ran.
struct Meter {
    started_s: f64,
    samples: Vec<FrameSample>,
    memory: Option<(u64, u64, u64)>,
    cpu_start_ms: Option<f64>,
    cpu_ms: Option<f64>,
    counters: Counters,
    last_loop_frames: u64,
    idle_loop_frames: u64,
    compared: u64,
    missing: u64,
    /// The largest disagreement as a share of its tolerance, and where it was.
    worst: Option<(f32, Channel, f32, f32)>,
}

impl Meter {
    fn start(now: &Snapshot) -> Self {
        let counters = motion_probe::counters();
        let _ = motion_probe::take_steps();
        Self {
            started_s: now.now_s,
            samples: Vec::new(),
            memory: now.memory_bytes.map(|m| (m, m, m)),
            cpu_start_ms: now.cpu_ms,
            cpu_ms: None,
            counters,
            last_loop_frames: counters.loop_frames,
            idle_loop_frames: 0,
            compared: 0,
            missing: 0,
            worst: None,
        }
    }

    fn frame(&mut self, previous: &Snapshot, now: &Snapshot) {
        let budget_us = (now.budget_ms * 1000.0) as u32;
        self.samples.push(FrameSample {
            frame: self.samples.len() as u64 + 1,
            timestamp_us: (now.now_s * 1e6) as u64,
            budget_us,
            actual_dt_us: ((now.now_s - previous.now_s).max(0.0) * 1e6) as u32,
            active_hz: 1_000_000_u32.checked_div(budget_us).unwrap_or(0) as u16,
            ..FrameSample::default()
        });
        if let (Some((_, peak, end)), Some(bytes)) = (&mut self.memory, now.memory_bytes) {
            *peak = (*peak).max(bytes);
            *end = bytes;
        }
        self.cpu_ms = now.cpu_ms.zip(self.cpu_start_ms).map(|(now, start)| now - start);
        let loop_frames = motion_probe::counters().loop_frames;
        if previous.engine_idle && now.engine_idle {
            self.idle_loop_frames += loop_frames - self.last_loop_frames;
        }
        self.last_loop_frames = loop_frames;
        for state in &now.nodes {
            let Some(engine) = state.engine else { continue };
            let Some(view) = state.view else {
                self.missing += 1;
                continue;
            };
            self.compared += 1;
            for (channel, tolerance) in COMPARED {
                let (want, shown) = (engine.value(channel), view.value(channel).unwrap_or(f32::NAN));
                let off = (want - shown).abs() / tolerance;
                // A NaN is the worst disagreement there is.
                let off = if off.is_nan() { f32::INFINITY } else { off };
                if self.worst.is_none_or(|(worst, ..)| off > worst) {
                    self.worst = Some((off, channel, want, shown));
                }
            }
        }
    }

    /// Adds the engine-against-view assertion to `out` and returns the performance block.
    fn finish(self, now: &Snapshot, out: &mut Outcome) -> (f64, Value) {
        out.measure("views_compared", self.compared);
        if self.compared > 0 || scenarios::drives_a_watched_view(out.id) {
            let (off, channel, engine, view) =
                self.worst.unwrap_or((0.0, Channel::Opacity, 1.0, 1.0));
            out.check(
                "every frame, every driven view shows what the engine computed",
                self.compared > 0 && off <= 1.0 && self.missing == 0,
                json!({ "compared": self.compared, "missing": self.missing, "worst": format!("{channel:?}"), "engine": round(engine), "view": round(view) }),
            );
        }
        let stats = FrameStats::from_samples(&self.samples);
        let mut steps: Vec<f64> = motion_probe::take_steps().into_iter().map(f64::from).collect();
        steps.sort_by(f64::total_cmp);
        let total = motion_probe::counters();
        let motion_frames = total.motion_frames - self.counters.motion_frames;
        let jni_calls = total.jni_calls - self.counters.jni_calls;
        let step = |q| if steps.is_empty() { Value::Null } else { round64(percentile(&steps, q)) };
        let perf = json!({
            "frames": stats.frames,
            "budget_ms": round(now.budget_ms),
            "interval_ms": { "p50": round64(stats.p50_ms), "p95": round64(stats.p95_ms), "p99": round64(stats.p99_ms), "max": round64(stats.max_ms) },
            "dropped": stats.dropped,
            "step_apply_us": { "p50": step(0.5), "p95": step(0.95), "max": step(1.0) },
            "memory_bytes": self.memory.map(|(start, peak, end)| json!({ "start": start, "peak": peak, "end": end })),
            "cpu_ms": self.cpu_ms.map(round64),
            "motion_frames": motion_frames,
            "batch_bytes": total.batch_bytes - self.counters.batch_bytes,
            "buffer_reallocs": total.buffer_reallocs - self.counters.buffer_reallocs,
            "jni_calls": jni_calls,
            "loop_frames_while_idle": self.idle_loop_frames,
        });
        ((now.now_s - self.started_s) * 1000.0, perf)
    }
}

/// A scenario's hands and eyes.
pub struct Cx {
    shared: Rc<RefCell<Shared>>,
}

impl Cx {
    /// Waits for the next displayed frame.
    pub async fn frame(&self) {
        let mut waited = false;
        poll_fn(|_| {
            if std::mem::replace(&mut waited, true) { Poll::Ready(()) } else { Poll::Pending }
        })
        .await;
    }

    pub async fn frames(&self, n: usize) {
        for _ in 0..n {
            self.frame().await;
        }
    }

    /// Looks at every frame for up to `secs`, and stops early when `done` says so.
    pub async fn until(&self, secs: f64, mut done: impl FnMut(&Self) -> bool) -> bool {
        let end = self.now() + secs;
        while self.now() < end {
            self.frame().await;
            if done(self) {
                return true;
            }
        }
        false
    }

    /// Waits until the engine has been idle for a few frames. `false` if it never was.
    pub async fn settle(&self, secs: f64) -> bool {
        self.frames(LATENCY).await;
        let mut idle = 0;
        self.until(secs, |cx| {
            idle = if cx.snapshot(|s| s.engine_idle) { idle + 1 } else { 0 };
            idle >= 3
        })
        .await
    }

    pub fn now(&self) -> f64 {
        self.shared.borrow().snapshot.now_s
    }

    /// How long the frame before this one was on screen, by the probe's callback.
    pub fn frame_secs(&self) -> f64 {
        self.shared.borrow().frame_s
    }

    /// How long the engine was told it was. On Android the probe has a vsync callback of its own beside the
    /// one that steps the engine, and after a late frame the two can be told times a frame or more apart.
    /// What a view shows follows from this one.
    pub fn engine_secs(&self) -> f64 {
        self.shared.borrow().engine_s
    }

    pub fn snapshot<T>(&self, read: impl FnOnce(&Snapshot) -> T) -> T {
        read(&self.shared.borrow().snapshot)
    }

    pub fn send(&self, command: Command) {
        self.shared.borrow_mut().commands.push(command);
    }

    /// The end of a native event handler: what a tap that changed state does.
    pub fn flush(&self) {
        self.send(Command::Flush);
    }

    fn state<T>(&self, role: Role, read: impl FnOnce(&motion_probe::NodeState) -> Option<T>) -> Option<T> {
        let node = stage::node(role)?;
        self.snapshot(|s| s.nodes.iter().find(|state| state.node == node).and_then(read))
    }

    /// What the native view of `role` shows.
    pub fn view(&self, role: Role) -> Option<ViewReadback> {
        self.state(role, |s| s.view)
    }

    /// What the engine last computed for `role`; `None` if it never drove it.
    pub fn engine(&self, role: Role) -> Option<MotionFrame> {
        self.state(role, |s| s.engine)
    }

    /// One channel as shown, NaN when there is no view, so that no comparison with it holds.
    pub fn shown(&self, role: Role, channel: Channel) -> f32 {
        self.view(role).and_then(|v| v.value(channel)).unwrap_or(f32::NAN)
    }

    /// Reports one recognizer sample for `role`.
    pub fn pan(&self, role: Role, phase: PanPhase, (tx, ty): (f32, f32), (vx, vy): (f32, f32)) {
        if let Some(node) = stage::node(role) {
            self.send(Command::Pan(PanSample { node, phase, tx, ty, vx, vy }));
        }
    }

    /// Moves the finger from `from` to `to` over `frames` frames, one sample per frame.
    pub async fn drag(&self, role: Role, from: (f32, f32), to: (f32, f32), frames: usize) {
        for i in 1..=frames {
            let t = i as f32 / frames as f32;
            self.pan(role, PanPhase::Changed, (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t), (0.0, 0.0));
            self.frame().await;
        }
    }

    /// A whole drag: grabs `role` where it is, takes it to `to` and lets go at `velocity`.
    pub async fn throw(&self, role: Role, to: (f32, f32), velocity: (f32, f32), frames: usize) {
        let by = (to.0 - self.shown(role, Channel::TranslateX), to.1 - self.shown(role, Channel::TranslateY));
        self.pan(role, PanPhase::Began, (0.0, 0.0), (0.0, 0.0));
        self.drag(role, (0.0, 0.0), by, frames).await;
        self.pan(role, PanPhase::Ended, by, velocity);
    }

    /// A fresh stage: recreated views, the default list, a collapsed card, everything at rest.
    pub async fn reset(&self) {
        stage::remount(stage::DEFAULT_ITEMS);
        self.flush();
        self.settle(5.0).await;
    }

    pub fn line(&self, value: &Value) {
        self.send(Command::Line(format!("{LINE_PREFIX}{value}")));
    }

    fn start_meter(&self) {
        let mut shared = self.shared.borrow_mut();
        shared.meter = Some(Meter::start(&shared.snapshot));
    }

    fn finish_meter(&self, out: &mut Outcome) -> (f64, Value) {
        let mut shared = self.shared.borrow_mut();
        match shared.meter.take() {
            Some(meter) => meter.finish(&shared.snapshot, out),
            None => (0.0, Value::Null),
        }
    }
}

/// `node`'s stop command, for the cancellation scenario.
pub fn stop(node: NodeId, channel: Channel) -> Command {
    Command::StopChannel(node, channel)
}

async fn run_all(cx: Cx) {
    let env = motion_probe::environment();
    // The scenarios need motion whatever this device is set to; 13 covers the reduced case.
    cx.send(Command::ReduceMotion(Some(false)));
    cx.line(&json!({
        "event": "start",
        "schema": 1,
        "platform": env.platform,
        "device": env.device,
        "build": if cfg!(debug_assertions) { "debug-assertions" } else { "release" },
        "os_reduce_motion": env.reduce_motion,
        "methods": env.methods,
    }));
    let mut totals = [0_u32; 3];
    const STATUSES: [&str; 3] = ["pass", "fail", "not_run"];
    for (id, name, evidence) in scenarios::ORDER {
        if id > 1 {
            cx.reset().await;
            stage::set_status(format!("{id}. {name}"));
            cx.flush();
            cx.frames(LATENCY).await;
        }
        let mut out = Outcome::new(id, name, evidence);
        cx.start_meter();
        scenarios::run(&cx, &mut out).await;
        let (duration_ms, perf) = cx.finish_meter(&mut out);
        if let Some(i) = STATUSES.iter().position(|s| *s == out.status()) {
            totals[i] += 1;
        }
        cx.line(&out.into_json(duration_ms, perf));
    }
    cx.reset().await;
    // Back to what the device is set to, so the manual checklist can use the same launch.
    cx.send(Command::ReduceMotion(None));
    let [pass, fail, not_run] = totals;
    stage::set_status(format!("done: {pass} pass, {fail} fail, {not_run} not run"));
    cx.flush();
    cx.line(&json!({ "event": "done", "pass": pass, "fail": fail, "not_run": not_run }));
}
