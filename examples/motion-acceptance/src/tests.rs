//! Runs every scenario against the real guest runtime, layout and motion engine, with a screen
//! that is a map from node to what its view would show. The clock is virtual, so a full run takes
//! well under a second and always takes the same course.

use std::collections::HashMap;

use scion_core::motion::{Channel, Driver, MotionPriority, SpringConfig};
use scion_core::motion_probe::{self, Command, Environment, NodeState, ShownRect, Snapshot, ViewReadback};
use scion_core::motion_wire::{self, decode_motion};
use scion_core::{LifecycleEvent, MutationOp, NodeId, Viewport};
use scion_layout::TextMeasurer;
use scion_wasm_abi::codec::{decode_mutation_ops, encode_viewport};
use scion_wasm_abi::guest::GuestRuntime;
use serde_json::Value;

use crate::LINE_PREFIX;

/// A way for the simulated platform to be wrong.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fault {
    None,
    /// The view scales about its top-left corner instead of its centre.
    TopLeftPivot,
    /// Opacity changes never reach the view.
    OpacityLost,
    /// Every translation is applied two points off.
    TranslationOff,
    /// Destroyed views stay on screen.
    Leak,
    /// A leaving view is freed at once instead of playing its exit.
    NoExit,
    /// A card resized again in the middle of its transition shows one frame at its new size.
    ReversalJump,
    /// A card resized again in the middle of its transition stops first, then starts from rest.
    ReversalStops,
    /// The recognizer reports every release as if the finger had stopped first.
    VelocityLost,
    /// Drags never reach the engine.
    DragLost,
    /// A leaving view fades where it is instead of moving.
    ExitStill,
    /// A rebuild the app asks for never happens.
    NoRebuild,
    /// A size the app was laid out at stays when the window's own should return.
    SizeKept,
    /// The frame loop's callbacks are not counted.
    LoopUncounted,
    /// The frame loop is always reported as stopped.
    LoopHidden,
    /// The host reports no engine values to compare the views with.
    EngineHidden,
}

/// Seconds between two displayed frames of a screen that keeps up.
const SMOOTH: f64 = 1.0 / 60.0;

struct Measurer;

impl TextMeasurer for Measurer {
    fn measure(&mut self, text: &str, font_size: f32, _weight: u16, max_width: Option<f32>) -> (f32, f32) {
        let width = text.len() as f32 * font_size * 0.5;
        let max = max_width.unwrap_or(f32::INFINITY).max(1.0);
        (width.min(max), (width / max).ceil().max(1.0) * font_size * 1.25)
    }
}

/// The platform: what each mounted view shows.
struct Screen {
    guest: GuestRuntime,
    /// Frames as the ops give them: relative to the window.
    views: HashMap<NodeId, ViewReadback>,
    parents: HashMap<NodeId, NodeId>,
    /// Views destroyed while [`Fault::Leak`] is on. A rebuild hands their ids out again.
    leaked: Vec<ViewReadback>,
    /// Views resized in mid-transition since the last frame, for [`Fault::ReversalJump`].
    interrupted: Vec<NodeId>,
    fault: Fault,
    viewport: Viewport,
    now_s: f64,
    frame_s: f64,
    /// Every how many frames two in a row last four times as long. 0 is never.
    stutter: u32,
    /// Every how many frames the probe's callback is told a time one frame later than the engine was, as on
    /// Android after a late frame. 0 is never.
    probe_ahead: u32,
    shown: u32,
}

impl Screen {
    fn boot(fault: Fault, frame_s: f64) -> Self {
        Self::boot_in(414.0, fault, frame_s)
    }

    /// [`boot`](Self::boot) in a window `width` points wide.
    fn boot_in(width: f32, fault: Fault, frame_s: f64) -> Self {
        motion_probe::set_environment(Environment {
            platform: "host",
            startup_ms: Some(1.0),
            ..Environment::default()
        });
        // The driver of an earlier run on this thread has finished.
        crate::run::install();
        let viewport = Viewport {
            width,
            height: 896.0,
            ..Viewport::default()
        };
        let Ok((mut guest, ops)) =
            GuestRuntime::init(&encode_viewport(&viewport), crate::build, &mut Measurer)
        else {
            panic!("the app does not boot");
        };
        if fault != Fault::NoRebuild {
            guest.set_rebuild_builder(crate::build);
        }
        let mut screen = Self {
            guest,
            views: HashMap::new(),
            parents: HashMap::new(),
            leaked: Vec::new(),
            interrupted: Vec::new(),
            fault,
            viewport,
            now_s: 1.0,
            frame_s,
            stutter: 0,
            probe_ahead: 0,
            shown: 0,
        };
        screen.apply(&ops);
        screen
    }

    fn apply(&mut self, ops: &[u8]) {
        for op in decode_mutation_ops(ops).unwrap_or_default() {
            match op {
                MutationOp::CreateView { id, .. } => {
                    self.views.insert(id, ViewReadback::at(0.0, 0.0, 0.0, 0.0));
                }
                MutationOp::DestroyView { id } => {
                    let view = self.views.remove(&id);
                    if self.fault == Fault::Leak {
                        self.leaked.extend(view);
                    }
                }
                MutationOp::RetainGhost { id, .. } if self.fault == Fault::NoExit => {
                    self.views.remove(&id);
                }
                MutationOp::RetainGhost { id, ghost } => {
                    if let Some(view) = self.views.remove(&id) {
                        self.views.insert(ghost, view);
                    }
                    if let Some(parent) = self.parents.remove(&id) {
                        self.parents.insert(ghost, parent);
                    }
                    for parent in self.parents.values_mut().filter(|parent| **parent == id) {
                        *parent = ghost;
                    }
                }
                MutationOp::AttachChild { parent, child, .. } => {
                    self.parents.insert(child, parent);
                }
                MutationOp::SetFrame { id, x, y, width, height, .. } => {
                    if let Some(view) = self.views.get_mut(&id) {
                        if self.fault == Fault::ReversalJump && view.height != height && view.scale_y != 1.0 {
                            self.interrupted.push(id);
                        }
                        (view.x, view.y, view.width, view.height) = (x, y, width, height);
                    }
                }
                _ => {}
            }
        }
    }

    fn step(&mut self) {
        let bytes = self.guest.step_motion(self.now_s).to_vec();
        if bytes.is_empty() {
            return;
        }
        motion_probe::count(|c| {
            c.loop_frames += u64::from(self.fault != Fault::LoopUncounted);
            c.motion_frames += 1;
            c.batch_bytes += bytes.len() as u64;
        });
        let batch = decode_motion(&bytes).unwrap_or_default();
        for frame in batch.frames {
            let still = self.fault == Fault::ExitStill
                && self.guest.runtime().get_node(frame.node).is_none();
            let Some(view) = self.views.get_mut(&frame.node) else {
                continue;
            };
            let off = if self.fault == Fault::TranslationOff {
                2.0
            } else {
                0.0
            };
            for (bit, field, value) in [
                (motion_wire::CH_TRANSLATE_X, &mut view.translate_x, frame.translate_x + off),
                (motion_wire::CH_TRANSLATE_Y, &mut view.translate_y, frame.translate_y + off),
                (motion_wire::CH_SCALE_X, &mut view.scale_x, frame.scale_x),
                (motion_wire::CH_SCALE_Y, &mut view.scale_y, frame.scale_y),
                (motion_wire::CH_ROTATE, &mut view.rotate_deg, frame.rotate_deg),
            ] {
                if frame.has(bit) && !(still && bit == motion_wire::CH_TRANSLATE_Y) {
                    *field = value;
                }
            }
            if frame.has(motion_wire::CH_OPACITY) && self.fault != Fault::OpacityLost {
                view.opacity = frame.opacity;
            }
        }
        for id in self.interrupted.drain(..) {
            if let Some(view) = self.views.get_mut(&id) {
                (view.scale_x, view.scale_y, view.translate_x, view.translate_y) = (1.0, 1.0, 0.0, 0.0);
            }
        }
        for ghost in batch.completed_ghosts {
            self.views.remove(&ghost.0);
        }
    }

    /// Every layout transition goes on from where it is and to where it was going, but from rest.
    fn forget_speed(&mut self) {
        let engine = self.guest.motion_host_mut().engine_mut();
        for node in motion_probe::watched() {
            for (channel, rest) in [(Channel::TranslateY, 0.0), (Channel::ScaleY, 1.0)] {
                if let Some((value, _)) = engine.take_channel(node, channel) {
                    let spring = Driver::Spring(SpringConfig::snappy());
                    engine.start_scalar(node, channel, value, 0.0, rest, spring, MotionPriority::HighImpact);
                }
            }
        }
    }

    fn read(&self, id: &NodeId) -> Option<ViewReadback> {
        let mut view = *self.views.get(id)?;
        if let Some(parent) = self.parents.get(id).and_then(|parent| self.views.get(parent)) {
            view.x -= parent.x;
            view.y -= parent.y;
        }
        let (width, height) = (view.width * view.scale_x, view.height * view.scale_y);
        let pivot = if self.fault == Fault::TopLeftPivot { 0.0 } else { 0.5 };
        let shown = ShownRect {
            x: view.x + view.translate_x + (view.width - width) * pivot,
            y: view.y + view.translate_y + (view.height - height) * pivot,
            width,
            height,
        };
        Some(ViewReadback { shown, ..view })
    }

    /// Shows one frame and lets the app act on it. Returns the lines it printed.
    fn frame(&mut self) -> Vec<String> {
        self.shown += 1;
        let long = self.stutter > 0 && self.shown % self.stutter < 2;
        self.now_s += if long { self.frame_s * 4.0 } else { self.frame_s };
        self.step();
        let nodes = motion_probe::watched()
            .into_iter()
            .map(|node| NodeState {
                node,
                view: self.read(&node),
                engine: self
                    .guest
                    .motion_host_mut()
                    .engine()
                    .pose(node)
                    .copied()
                    .filter(|_| self.fault != Fault::EngineHidden),
            })
            .collect();
        let live = |id: &NodeId| self.guest.runtime().get_node(*id).is_some();
        let mounted_views = self.views.keys().filter(|id| live(id)).count() + self.leaked.len();
        let leaving = |id: &NodeId| self.views.contains_key(id) && !live(id);
        let ghosts = self
            .views
            .keys()
            .filter(|id| leaving(id) && !self.parents.get(id).is_some_and(leaving))
            .filter_map(|id| self.read(id))
            .collect();
        let idle = self.guest.motion_is_idle();
        let ahead = self.probe_ahead > 0 && self.shown % self.probe_ahead == 0;
        let snapshot = Snapshot {
            now_s: if ahead { self.now_s + self.frame_s } else { self.now_s },
            budget_ms: 1000.0 / 60.0,
            nodes,
            ghosts,
            mounted_views,
            active_tracks: self.guest.motion_host_mut().engine().active_tracks(),
            engine_idle: idle,
            loop_running: !idle && self.fault != Fault::LoopHidden,
            memory_bytes: Some(1),
            cpu_ms: None,
            scripted_lifecycle: true,
        };
        let commands = self.guest.runtime().enter(|| motion_probe::tick(&snapshot));
        let mut lines = Vec::new();
        for command in commands {
            match command {
                Command::Pan(_) if self.fault == Fault::DragLost => {}
                Command::Pan(mut sample) => {
                    if self.fault == Fault::VelocityLost {
                        (sample.vx, sample.vy) = (0.0, 0.0);
                    }
                    self.guest.push_pan_sample(sample);
                }
                Command::Scroll { node, x, y } => self.guest.push_scroll_offset(node, x, y),
                Command::StopChannel(node, channel) => {
                    self.guest.motion_host_mut().engine_mut().stop_channel(node, channel);
                }
                Command::ReduceMotion(on) => self.guest.set_reduce_motion(on.unwrap_or(false)),
                Command::Viewport(None) if self.fault == Fault::SizeKept => {}
                Command::Viewport(size) => {
                    let (width, height) = size.unwrap_or((self.viewport.width, self.viewport.height));
                    let bytes = encode_viewport(&Viewport { width, height, ..self.viewport });
                    let ops = self.guest.on_viewport(&bytes, &mut Measurer).unwrap_or_default();
                    self.apply(&ops);
                }
                Command::Flush => {
                    if self.fault == Fault::ReversalStops {
                        self.forget_speed();
                    }
                    let ops = self.guest.flush(&mut Measurer);
                    self.apply(&ops);
                }
                Command::Line(line) => lines.push(line),
            }
        }
        lines
    }

    fn lifecycle(&mut self, event: LifecycleEvent) {
        let ops = self.guest.on_lifecycle(event, &mut Measurer);
        self.apply(&ops);
    }

    /// Runs to the end, backgrounding the app when asked to. Returns every line as JSON.
    fn run(fault: Fault, background: bool) -> Vec<Value> {
        Self::run_at(SMOOTH, fault, background)
    }

    /// [`run`](Self::run) on a screen that shows a frame every `frame_s` seconds.
    fn run_at(frame_s: f64, fault: Fault, background: bool) -> Vec<Value> {
        Self::boot(fault, frame_s).run_to_end(background)
    }

    fn run_to_end(mut self, background: bool) -> Vec<Value> {
        let screen = &mut self;
        let mut lines = Vec::new();
        let mut asked: Option<u32> = None;
        // Ten virtual minutes is far more than a run needs.
        for _ in 0..36_000 {
            for line in screen.frame() {
                let Some(json) = line.strip_prefix(LINE_PREFIX) else { panic!("no prefix: {line}") };
                assert!(line.len() < 4000, "a log line would be cut: {} bytes", line.len());
                let Ok(value) = serde_json::from_str::<Value>(json) else { panic!("not JSON: {json}") };
                if value["event"] == "awaiting_background" && background {
                    asked = Some(0);
                }
                lines.push(value);
            }
            if let Some(frames) = &mut asked {
                *frames += 1;
                match *frames {
                    33 => screen.lifecycle(LifecycleEvent::Background),
                    34 => {
                        screen.now_s += 5.0;
                        screen.lifecycle(LifecycleEvent::Foreground);
                        asked = None;
                    }
                    _ => {}
                }
            }
            if lines.last().is_some_and(|l| l["event"] == "done") {
                return lines;
            }
        }
        panic!("the run never finished: {lines:#?}");
    }
}

fn status(lines: &[Value], id: u64) -> &str {
    lines.iter().find(|l| l["id"] == id).and_then(|l| l["status"].as_str()).unwrap_or("missing")
}

/// Whether the check of scenario `id` whose text starts with `what` held. `None` if there is none.
fn held(lines: &[Value], id: u64, what: &str) -> Option<bool> {
    let checks = lines.iter().find(|l| l["id"] == id)?["checks"].as_array()?;
    checks.iter().find(|check| {
        check["what"]
            .as_str()
            .is_some_and(|text| text.starts_with(what))
    })?["ok"]
        .as_bool()
}

/// Asserts that each check in `checks` holds on a correct platform and fails on one with `fault`.
fn assert_caught(fault: Fault, checks: &[(u64, &str)]) {
    let (right, wrong) = (Screen::run(Fault::None, true), Screen::run(fault, true));
    for (id, what) in checks {
        assert_eq!(
            held(&right, *id, what),
            Some(true),
            "scenario {id} on a correct platform: {what}"
        );
        assert_eq!(
            held(&wrong, *id, what),
            Some(false),
            "scenario {id} on a wrong platform: {what}"
        );
    }
}

#[test]
fn every_scenario_passes_on_a_correct_platform() {
    let lines = Screen::run(Fault::None, true);
    let reported: Vec<u64> = lines.iter().filter_map(|l| l["id"].as_u64()).collect();
    assert_eq!(reported.len(), 18, "one line per scenario: {reported:?}");
    for id in 1..=18 {
        let line = lines.iter().find(|l| l["id"] == id);
        assert_eq!(status(&lines, id), "pass", "{line:#?}");
    }
    let done = &lines[lines.len() - 1];
    assert_eq!((done["pass"].as_u64(), done["fail"].as_u64()), (Some(18), Some(0)));
}

/// The Android emulator renders in software at about ten frames a second.
#[test]
fn slow_frames_fail_nothing() {
    let mut failed = Vec::new();
    for frame_s in [1.0 / 120.0, 1.0 / 30.0, 0.05, 0.1, 0.15] {
        for line in Screen::run_at(frame_s, Fault::None, true) {
            let checks = line["checks"].as_array().cloned().unwrap_or_default();
            for check in checks.iter().filter(|check| check["ok"] == false) {
                failed.push(format!("{frame_s:.3} s a frame, scenario {}: {check}", line["id"]));
            }
            if line["status"] == "not_run" {
                failed.push(format!("{frame_s:.3} s a frame, scenario {}: not run", line["id"]));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The emulator shows a few smooth frames and then some that last four. A fixed allowance took
/// the long spring step of such a frame for a jump.
///
/// A card that stops before it turns round is wrong as well. The check used to ask for exactly
/// that, and so failed on a correct engine and passed on this one.
#[test]
fn a_reversal_is_judged_by_how_long_its_frame_lasted() {
    let reversal = |frame_s, stutter, fault| {
        let lines = Screen { stutter, ..Screen::boot(fault, frame_s) }.run_to_end(false);
        held(&lines, 4, "a reversed transition continues")
    };
    let smooth = [0, 3, 4, 5, 6, 7, 8, 9].map(|stutter| (SMOOTH, stutter));
    // The odd one is no whole number of the engine's steps.
    let rates = [1.0 / 120.0, 0.0137, 1.0 / 30.0, 0.1].map(|frame_s| (frame_s, 0));
    for (frame_s, stutter) in smooth.into_iter().chain(rates) {
        for (fault, right) in [(Fault::None, true), (Fault::ReversalJump, false), (Fault::ReversalStops, false)] {
            let saw = reversal(frame_s, stutter, fault);
            assert_eq!(saw, Some(right), "{fault:?} at {frame_s} s a frame, stutter {stutter}");
        }
    }
}

/// One run in six failed on the emulator: the engine had been stepped by two frames and the probe was told
/// of three. The card was where two frames put it, to a thousandth of a point.
#[test]
fn a_reversal_is_judged_by_the_time_the_engine_was_told() {
    for ahead in 2..=5 {
        for (fault, right) in [(Fault::None, true), (Fault::ReversalJump, false), (Fault::ReversalStops, false)] {
            let lines = Screen { probe_ahead: ahead, ..Screen::boot(fault, SMOOTH) }.run_to_end(false);
            let saw = held(&lines, 4, "a reversed transition continues");
            assert_eq!(saw, Some(right), "{fault:?}, the probe a frame ahead every {ahead}");
        }
    }
}

#[test]
fn a_release_that_loses_its_velocity_fails_at_any_frame_rate() {
    for frame_s in [SMOOTH, 0.1] {
        assert_eq!(status(&Screen::run_at(frame_s, Fault::VelocityLost, false), 7), "fail", "at {frame_s} s a frame");
    }
}

#[test]
fn a_run_nobody_backgrounds_says_so_instead_of_passing() {
    assert_eq!(status(&Screen::run(Fault::None, false), 12), "not_run");
}

#[test]
fn a_platform_that_scales_about_a_corner_fails_the_layout_scenario() {
    assert_eq!(status(&Screen::run(Fault::TopLeftPivot, false), 4), "fail");
}

#[test]
fn a_view_that_does_not_show_the_engines_values_fails() {
    let lines = Screen::run(Fault::OpacityLost, false);
    assert_eq!(status(&lines, 2), "fail");
    assert_eq!(status(&lines, 6), "fail");
    let lines = Screen::run(Fault::TranslationOff, false);
    for id in [2, 5, 6, 8, 9] {
        assert_eq!(status(&lines, id), "fail", "scenario {id}");
    }
}

/// Under reduced motion an entrance fades where it is. Landing at once and travelling are both wrong.
#[test]
fn an_entrance_under_reduced_motion_has_to_fade_and_must_not_travel() {
    let fades = ["FadeIn", "FadeInUp", "SlideInRight", "ZoomIn"].map(|name| (13, format!("{name} fades in")));
    let fades: Vec<(u64, &str)> = fades.iter().map(|(id, what)| (*id, what.as_str())).collect();
    assert_caught(Fault::OpacityLost, &fades);
    assert_caught(Fault::TranslationOff, &[(13, "entrances do not travel")]);
}

#[test]
fn views_left_behind_fail() {
    let lines = Screen::run(Fault::Leak, false);
    for id in [3, 11, 15] {
        assert_eq!(status(&lines, id), "fail", "scenario {id}");
    }
}

#[test]
fn a_platform_without_exits_fails_instead_of_being_excused() {
    let lines = Screen::run(Fault::NoExit, false);
    for id in [3, 15] {
        assert_eq!(status(&lines, id), "fail", "scenario {id}");
    }
}

#[test]
fn drags_that_never_arrive_fail_what_depends_on_them() {
    assert_caught(
        Fault::DragLost,
        &[
            (4, "a card is dragged away before layout moves it"),
            (12, "the card was being thrown when the app left"),
            (12, "a drag after returning works"),
            (17, "the drags move the cards"),
            (18, "every throw takes the card to its side"),
        ],
    );
}

#[test]
fn a_boot_entrance_nobody_saw_fails() {
    assert_caught(
        Fault::OpacityLost,
        &[(1, "a boot entrance was seen on its way")],
    );
}

#[test]
fn an_exit_that_only_fades_fails() {
    assert_caught(
        Fault::ExitStill,
        &[(3, "the removed row moves down as it fades")],
    );
}

#[test]
fn a_remount_that_never_happens_fails() {
    assert_caught(
        Fault::NoRebuild,
        &[
            (
                11,
                "every round rebuilt the tree, and the new one was shown",
            ),
            (13, "the entrance cards were mounted again"),
        ],
    );
}

#[test]
fn a_loop_that_cannot_be_seen_running_fails() {
    assert_caught(
        Fault::LoopUncounted,
        &[(16, "frames asked for are counted")],
    );
    assert_caught(
        Fault::LoopHidden,
        &[(16, "the loop is seen running while the card moves")],
    );
}

#[test]
fn a_run_that_compares_nothing_fails() {
    let what = "every frame, every driven view shows what the engine computed";
    assert_caught(
        Fault::EngineHidden,
        &[(2, what), (5, what), (11, what), (18, what)],
    );
    let lines = Screen::run(Fault::None, true);
    // The row that leaves in 3 is out of the tree, and the tree is all the engine is asked about.
    for line in lines
        .iter()
        .filter(|line| line["id"].is_u64() && line["id"] != 3)
    {
        assert_ne!(line["measured"]["views_compared"], 0, "{line}");
    }
}

/// A phone, a window as wide as the tablet size the scenario asks for, and a wider one.
#[test]
fn a_window_that_does_not_come_back_fails_at_any_width() {
    let what = "the real window's layout returns";
    for width in [414.0, 834.0, 900.0] {
        let run = |fault| Screen::boot_in(width, fault, SMOOTH).run_to_end(false);
        let right = run(Fault::None);
        assert_eq!(status(&right, 14), "pass", "{width} pt wide");
        assert_eq!(held(&right, 14, what), Some(true), "{width} pt wide");
        assert_eq!(
            held(&run(Fault::SizeKept), 14, what),
            Some(false),
            "{width} pt wide"
        );
    }
}

#[test]
fn an_outcome_without_a_check_is_never_a_pass() {
    let mut out = crate::report::Outcome::new(1, "x", crate::report::READBACK);
    assert_eq!(out.status(), "not_run");
    out.near("missing view", f32::NAN, 0.0, 1.0);
    out.not_run("nothing here");
    assert_eq!(out.status(), "fail");
}
